//! Audit history snapshots. Callers hold Store exclusion throughout.
#![cfg(windows)]

use rusqlite::{Transaction, TransactionBehavior, params};
use serde_json::value::RawValue;

use crate::{
    dto::{AuditEntry, AuditFilter, Id},
    error::{ApiError, Result},
    search::literal_search_term,
    state::{Gate, Store},
    time::UtcMicros,
};

pub fn list(store: &Store, session_id: &str, input: &AuditFilter) -> Result<Vec<AuditEntry>> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Admin)?;
    let entries = project(&transaction, input)?;
    transaction.commit()?;
    Ok(entries)
}

fn project(transaction: &Transaction<'_>, input: &AuditFilter) -> Result<Vec<AuditEntry>> {
    let search = literal_search_term(input.search.as_deref());
    let mut statement = transaction.prepare(
        r"SELECT a.id, a.user_id, u.username, a.action, a.entity_type, a.entity_id,
                 a.occurred_at, a.details_json
          FROM audit_log a LEFT JOIN users u ON u.id = a.user_id
          WHERE (?1 IS NULL OR a.action = ?1)
            AND (?2 IS NULL OR a.entity_type = ?2)
            AND (?3 IS NULL OR a.user_id = ?3)
            AND (?4 IS NULL OR instr(lower(a.action), lower(?4)) > 0
                 OR instr(lower(a.entity_type), lower(?4)) > 0
                 OR instr(lower(u.username), lower(?4)) > 0)
          ORDER BY a.occurred_at DESC, a.id DESC",
    )?;
    let mut rows = statement.query(params![
        input.action,
        input.entity_type,
        input.user.map(Id::value),
        search
    ])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        let details: String = row.get(7)?;
        serde_json::from_str::<&RawValue>(&details).map_err(invalid_stored_value)?;
        entries.push(AuditEntry {
            id: Id::new(row.get(0)?).map_err(invalid_stored_value)?,
            user: row
                .get::<_, Option<i64>>(1)?
                .map(Id::new)
                .transpose()
                .map_err(invalid_stored_value)?,
            username: row.get(2)?,
            action: row.get(3)?,
            entity_type: row.get(4)?,
            entity_id: row
                .get::<_, Option<i64>>(5)?
                .map(u64::try_from)
                .transpose()
                .map_err(invalid_stored_value)?,
            occurred_at: UtcMicros::new(row.get(6)?).map_err(invalid_stored_value)?,
            details,
        });
    }
    Ok(entries)
}

fn invalid_stored_value<T>(_: T) -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}
