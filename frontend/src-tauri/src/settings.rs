//! Raw settings snapshots and merges. Callers hold Store exclusion throughout.
#![cfg(windows)]

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use crate::{
    dto::{Setting, SettingsSave},
    error::{ApiError, Result},
    state::{Gate, Store},
    time::UtcMicros,
};

pub fn get(store: &Store, session_id: &str) -> Result<Vec<Setting>> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let settings = project(&transaction)?;
    transaction.commit()?;
    Ok(settings)
}

pub fn save(store: &Store, session_id: &str, input: &SettingsSave) -> Result<Vec<Setting>> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Immediate, Gate::Admin)?;
    let values = input
        .values
        .iter()
        .map(|(key, value)| Ok((key, validated_value(key, value)?)))
        .collect::<Result<Vec<_>>>()?;

    let now = UtcMicros::now().value();
    for (key, value) in values {
        let current: Option<String> = transaction
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |row| {
                row.get(0)
            })
            .optional()?;
        match current {
            Some(current) if current == value => {}
            Some(_) => {
                transaction.execute(
                    "UPDATE settings SET value=?2, updated_at=?3 WHERE key=?1",
                    params![key, value, now],
                )?;
            }
            None => {
                transaction.execute(
                    "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
                    params![key, value, now],
                )?;
            }
        }
    }

    let settings = project(&transaction)?;
    transaction.commit()?;
    Ok(settings)
}

fn project(transaction: &Transaction<'_>) -> Result<Vec<Setting>> {
    let mut statement = transaction
        .prepare("SELECT key, value, updated_at FROM settings ORDER BY key COLLATE BINARY")?;
    let mut rows = statement.query([])?;
    let mut settings = Vec::new();
    while let Some(row) = rows.next()? {
        settings.push(Setting {
            key: row.get(0)?,
            value: row.get(1)?,
            updated_at: UtcMicros::new(row.get(2)?)
                .map_err(|_| ApiError::new("storage_error", "Storage is unavailable."))?,
        });
    }
    Ok(settings)
}

pub(crate) fn validated_value(key: &str, value: &str) -> Result<String> {
    match key {
        "language" if matches!(value, "ar" | "en") => Ok(value.to_owned()),
        "auto_print" if matches!(value, "0" | "1") => Ok(value.to_owned()),
        "shop_name" => {
            let value = value.trim();
            if (1..=255).contains(&value.chars().count()) {
                return Ok(value.to_owned());
            }
            Err(ApiError::validation(
                "shop_name",
                "Shop name must contain 1 to 255 characters.",
            ))
        }
        "currency" => {
            let value = value.trim().to_uppercase();
            if (1..=12).contains(&value.chars().count()) && !value.chars().any(char::is_control) {
                return Ok(value);
            }
            Err(ApiError::validation(
                "currency",
                "Currency must contain 1 to 12 uppercase display characters.",
            ))
        }
        "receipt_header" | "receipt_footer" if value.chars().count() <= 2000 => {
            Ok(value.to_owned())
        }
        "language" | "auto_print" | "receipt_header" | "receipt_footer" => {
            Err(ApiError::validation(key, "Invalid setting value."))
        }
        _ => Err(ApiError::validation("values", "Unknown setting key.")),
    }
}
