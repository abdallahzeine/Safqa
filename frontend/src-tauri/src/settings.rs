//! Raw settings snapshots and merges. Callers hold Store exclusion throughout.
#![cfg(windows)]

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use crate::{
    dto::{Language, Setting, SettingsSave},
    error::{ApiError, Result},
    state::{Gate, Mode, Store},
    time::{self, ShopClock, UtcMicros},
};

pub(crate) fn saved_language(connection: &Connection) -> Result<Option<String>> {
    Ok(connection
        .query_row(
            "SELECT value FROM settings WHERE key = 'language'",
            [],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn paper_width(connection: &Connection) -> Result<&'static str> {
    let width: Option<String> = connection
        .query_row(
            "SELECT value FROM settings WHERE key = 'paper_width'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(if width.as_deref() == Some("58") {
        "58"
    } else {
        "80"
    })
}

/// The saved currency setting as it is now, for documents. Missing is empty; the document
/// builders read an empty currency as SYP, like the screen.
pub(crate) fn shop_currency(connection: &Connection) -> Result<String> {
    Ok(connection
        .query_row(
            "SELECT value FROM settings WHERE key = 'currency'",
            [],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_default())
}

/// The shop's time zone and day end. A missing or invalid value reads as its default.
pub(crate) fn shop_clock(connection: &Connection) -> Result<ShopClock> {
    let value = |key: &str| -> Result<Option<String>> {
        Ok(connection
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?)
    };
    let fallback = ShopClock::default();
    Ok(ShopClock {
        zone: value("time_zone")?
            .and_then(|name| time::parse_zone(&name))
            .unwrap_or(fallback.zone),
        day_end_minutes: value("day_ends_at")?
            .and_then(|text| time::parse_day_end(&text))
            .unwrap_or(fallback.day_end_minutes),
    })
}

/// The shop's time zone, or the default when it cannot be read. For file names and copy days.
pub(crate) fn shop_zone(connection: &Connection) -> chrono_tz::Tz {
    shop_clock(connection).unwrap_or_default().zone
}

/// Pick the title language after authorization, without opening a database in Recovery.
pub(crate) fn dialog_language(store: &Store, screen_language: Option<Language>) -> Language {
    let fallback = screen_language.unwrap_or(Language::Ar);
    if !matches!(store.mode, Mode::Ready) {
        return fallback;
    }
    let saved = store
        .database
        .as_ref()
        .and_then(|database| saved_language(&database.connection).ok().flatten());
    match saved.as_deref() {
        Some("ar") => Language::Ar,
        Some("en") => Language::En,
        _ => fallback,
    }
}

pub fn get(store: &Store, session_id: &str) -> Result<Vec<Setting>> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let settings = project(&transaction)?;
    transaction.commit()?;
    Ok(settings)
}

pub fn save(store: &Store, session_id: &str, input: &SettingsSave) -> Result<Vec<Setting>> {
    let (transaction, actor) = store.authorized_write(session_id, Gate::Admin)?;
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
        if current.as_deref() == Some(value.as_str()) {
            continue;
        }
        // Who changed which setting, from what to what.
        transaction.execute(
            "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json)              VALUES(?1,'update','setting',NULL,?2,?3)",
            params![
                actor.value(),
                now,
                serde_json::json!({"key": key, "from": current, "to": value}).to_string()
            ],
        )?;
        match current {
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
        // Empty means the Windows default printer.
        "printer_name" => {
            let value = value.trim();
            if value.chars().count() <= 255 && !value.chars().any(char::is_control) {
                return Ok(value.to_owned());
            }
            Err(ApiError::validation(
                "printer_name",
                "Printer name must be at most 255 characters without control characters.",
            ))
        }
        // The roll's width in millimetres.
        "paper_width" if matches!(value, "58" | "80") => Ok(value.to_owned()),
        // Whole minutes without a leading zero, 1 to 60.
        "idle_lock_minutes"
            if !value.starts_with('0')
                && value.bytes().all(|b| b.is_ascii_digit())
                && value
                    .parse::<u8>()
                    .is_ok_and(|minutes| (1..=60).contains(&minutes)) =>
        {
            Ok(value.to_owned())
        }
        // An IANA zone name, such as "Asia/Damascus".
        "time_zone" if time::parse_zone(value).is_some() => Ok(value.to_owned()),
        // When the business day ends: "00:00" to "06:00".
        "day_ends_at" if time::parse_day_end(value).is_some() => Ok(value.to_owned()),
        "language" | "auto_print" | "receipt_header" | "receipt_footer" | "paper_width"
        | "idle_lock_minutes" | "time_zone" | "day_ends_at" => {
            Err(ApiError::validation(key, "Invalid setting value."))
        }
        _ => Err(ApiError::validation("values", "Unknown setting key.")),
    }
}
