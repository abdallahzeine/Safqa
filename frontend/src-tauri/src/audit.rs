//! Audit history snapshots. Callers hold Store exclusion throughout.
#![cfg(windows)]

use rusqlite::{Transaction, TransactionBehavior, params};
use serde_json::value::RawValue;

use crate::{
    dto::{AuditEntry, AuditFilter, Id, Page, Paging},
    error::{ApiError, Result},
    search::literal_search_term,
    state::{Gate, Store},
    time::UtcMicros,
};

pub fn list(store: &Store, session_id: &str, input: &AuditFilter) -> Result<Page<AuditEntry>> {
    let paging = Paging::new(input.limit.as_ref(), input.offset.as_ref())?;
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Admin)?;
    let entries = project(&transaction, input, paging)?;
    transaction.commit()?;
    Ok(Page::cut(entries, paging))
}

// One page of the log, newest first. The `audit_occurred` index gives that order, so the page is
// read without sorting the log. `LIMIT` is one entry more than the page: it says whether another
// page follows. A search also reads the entry's label and the typed text saved in its details
// (never the details' keys); `fold` is the app's Arabic spelling rule and takes only text.
const PAGE_SQL: &str = r"SELECT a.id, a.user_id, u.username, a.action, a.entity_type, a.entity_id,
                 a.occurred_at, a.details_json,
                 COALESCE(target_user.username, product.name, '#' || sale.order_number, customer.name, debt_customer.name,
                          CASE WHEN a.entity_type = 'register_session' THEN '#' || a.entity_id END) AS entity_label
          FROM audit_log a
          LEFT JOIN users u ON u.id = a.user_id
          LEFT JOIN users target_user ON a.entity_type = 'user' AND target_user.id = a.entity_id
          LEFT JOIN products product ON a.entity_type = 'product' AND product.id = a.entity_id
          LEFT JOIN sales sale ON a.entity_type = 'sale' AND sale.id = a.entity_id
          LEFT JOIN debts debt ON a.entity_type = 'debt' AND debt.id = a.entity_id
          LEFT JOIN customers customer ON a.entity_type='customer' AND customer.id=a.entity_id
          LEFT JOIN customers debt_customer ON debt_customer.id=debt.customer_id
          WHERE (?1 IS NULL OR a.action = ?1)
            AND (?2 IS NULL OR a.entity_type = ?2)
            AND (?3 IS NULL OR a.user_id = ?3)
            AND (?4 IS NULL OR instr(lower(a.action), lower(?4)) > 0
                 OR instr(lower(a.entity_type), lower(?4)) > 0
                 OR instr(lower(u.username), lower(?4)) > 0
                 OR instr(fold(entity_label), fold(?4)) > 0
                 OR EXISTS (SELECT 1 FROM json_each(a.details_json) detail
                            WHERE detail.key IN ('reason', 'name', 'product', 'customer_name', 'source_name')
                              AND instr(fold(CASE WHEN detail.type = 'text' THEN detail.value END), fold(?4)) > 0))
          ORDER BY a.occurred_at DESC, a.id DESC
          LIMIT ?5 OFFSET ?6";

fn project(
    transaction: &Transaction<'_>,
    input: &AuditFilter,
    paging: Paging,
) -> Result<Vec<AuditEntry>> {
    let search = literal_search_term(input.search.as_deref());
    let mut statement = transaction.prepare(PAGE_SQL)?;
    let mut rows = statement.query(params![
        input.action,
        input.entity_type,
        input.user.map(Id::value),
        search,
        paging.fetch_limit(),
        paging.sql_offset(),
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
            entity_label: row.get(8)?,
            occurred_at: UtcMicros::new(row.get(6)?).map_err(invalid_stored_value)?,
            details,
        });
    }
    Ok(entries)
}

fn invalid_stored_value<T>(_: T) -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations::MIGRATIONS;

    // The point of reading the log by its time index: the newest page, and a page far back, come
    // from the index in order, and the log is not sorted whole.
    #[test]
    fn a_page_of_the_log_reads_the_time_index_and_does_not_sort_the_whole_log() {
        use rusqlite::types::Value;
        let connection = rusqlite::Connection::open_in_memory().expect("memory database");
        crate::search::register_sql_functions(&connection).expect("register fold");
        for migration in MIGRATIONS {
            connection
                .execute_batch(migration.sql)
                .expect("the schema applies");
        }
        let values = [
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Integer(51),
            Value::Integer(50_000),
        ];
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {PAGE_SQL}"))
            .expect("the query is valid SQL");
        let lines: Vec<String> = statement
            .query_map(rusqlite::params_from_iter(values), |row| row.get::<_, String>(3))
            .expect("the plan")
            .map(|detail| detail.expect("a plan line"))
            .collect();

        assert!(
            lines.iter().any(|line| line == "SCAN a USING INDEX audit_occurred"),
            "{lines:?}"
        );
        assert!(!lines.iter().any(|line| line.contains("TEMP B-TREE")), "{lines:?}");
    }
}
