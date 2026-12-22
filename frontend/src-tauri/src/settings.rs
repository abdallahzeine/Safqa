//! Raw settings snapshots and merges. Callers hold Store exclusion throughout.

use rusqlite::Connection;
#[cfg(windows)]
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use crate::{
    db::Paths,
    dto::Language,
    error::{ApiError, Result},
    failure_log,
    state::{Mode, Store},
    time::{self, ShopClock, UtcMicros},
};
#[cfg(windows)]
use crate::{
    dto::{Setting, SettingsSave},
    state::Gate,
};

/// Every shop setting the app reads, as saved. A missing or invalid value reads as its default.
#[derive(Debug, Clone)]
pub struct ShopSettings {
    pub shop_name: String,
    pub language: Language,
    /// Empty when none is saved; documents read an empty currency as SYP.
    pub currency: String,
    pub receipt_header: String,
    pub receipt_footer: String,
    /// `None` is the Windows default printer.
    pub printer_name: Option<String>,
    /// The roll's width in millimetres: "58" or "80".
    pub paper_width: &'static str,
    pub idle_lock_minutes: i64,
    pub clock: ShopClock,
    saved: Vec<String>,
}

impl Default for ShopSettings {
    fn default() -> Self {
        Self {
            shop_name: "صفقة".into(),
            language: Language::Ar,
            currency: String::new(),
            receipt_header: "صفقة".into(),
            receipt_footer: "شكراً لكم".into(),
            printer_name: None,
            paper_width: "80",
            idle_lock_minutes: 10,
            clock: ShopClock::default(),
            saved: Vec::new(),
        }
    }
}

impl ShopSettings {
    /// How long the till may sit idle before it locks, in microseconds. `None` when the owner
    /// turned the automatic lock off.
    pub(crate) fn idle_limit_micros(&self) -> Option<i64> {
        (self.idle_lock_minutes > 0).then(|| self.idle_lock_minutes * 60 * 1_000_000)
    }

    /// Whether a valid value for `key` is saved, rather than its default standing in.
    pub(crate) fn is_saved(&self, key: &str) -> bool {
        self.saved.iter().any(|saved| saved == key)
    }

    /// Take one saved value if it is valid; `false` leaves the default in place.
    fn apply(&mut self, key: &str, value: &str) -> bool {
        let Ok(value) = validated_value(key, value) else {
            return false;
        };
        match key {
            "shop_name" => self.shop_name = value,
            "language" => {
                self.language = if value == "en" {
                    Language::En
                } else {
                    Language::Ar
                }
            }
            "currency" => self.currency = value,
            "receipt_header" => self.receipt_header = value,
            "receipt_footer" => self.receipt_footer = value,
            "printer_name" => self.printer_name = Some(value).filter(|name| !name.is_empty()),
            "paper_width" => self.paper_width = if value == "58" { "58" } else { "80" },
            "idle_lock_minutes" => match value.parse() {
                Ok(minutes) => self.idle_lock_minutes = minutes,
                Err(_) => return false,
            },
            "time_zone" => match time::parse_zone(&value) {
                Some(zone) => self.clock.zone = zone,
                None => return false,
            },
            "day_ends_at" => match time::parse_day_end(&value) {
                Some(minutes) => self.clock.day_end_minutes = minutes,
                None => return false,
            },
            _ => return false,
        }
        true
    }
}

/// The texts a receipt prints. The failure log notes the ones that fell back to their default.
const RECEIPT_TEXT_KEYS: [&str; 3] = ["shop_name", "receipt_header", "receipt_footer"];

/// Every setting in one read. A missing or invalid value reads as its default, so reading
/// settings never fails for a bad value.
pub(crate) fn load(connection: &Connection) -> Result<ShopSettings> {
    let mut statement = connection.prepare("SELECT key, value FROM settings")?;
    let mut rows = statement.query([])?;
    let mut settings = ShopSettings::default();
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        let value: String = row.get(1)?;
        if settings.apply(&key, &value) {
            settings.saved.push(key);
        }
    }
    Ok(settings)
}

/// `load` for a document: a shop name, header or footer that is missing or invalid prints its
/// default, and the keys that did are written to the failure log, in one entry per read.
pub(crate) fn load_logged(connection: &Connection, paths: &Paths) -> Result<ShopSettings> {
    let settings = load(connection)?;
    let fallbacks: Vec<&str> = RECEIPT_TEXT_KEYS
        .into_iter()
        .filter(|key| !settings.is_saved(key))
        .collect();
    if !fallbacks.is_empty() {
        failure_log::record(
            paths,
            UtcMicros::now(),
            "receipt_settings",
            "default_used",
            &fallbacks.join(","),
        );
    }
    Ok(settings)
}

/// Pick the title language after authorization, without opening a database in Recovery.
pub(crate) fn dialog_language(store: &Store, screen_language: Option<Language>) -> Language {
    let fallback = screen_language.unwrap_or(Language::Ar);
    if !matches!(store.mode, Mode::Ready) {
        return fallback;
    }
    store
        .database
        .as_ref()
        .and_then(|database| load(&database.connection).ok())
        .filter(|settings| settings.is_saved("language"))
        .map_or(fallback, |settings| settings.language)
}

#[cfg(windows)]
pub fn get(store: &Store, session_id: &str) -> Result<Vec<Setting>> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let settings = project(&transaction)?;
    transaction.commit()?;
    Ok(settings)
}

#[cfg(windows)]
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

#[cfg(windows)]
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

fn validated_value(key: &str, value: &str) -> Result<String> {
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
        // Whole minutes without a leading zero, 1 to 60. "0" turns the automatic lock off.
        "idle_lock_minutes"
            if value == "0"
                || !value.starts_with('0')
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations::MIGRATIONS;
    use rusqlite::params;

    fn shop_with(rows: &[(&str, &str)]) -> Connection {
        let connection = Connection::open_in_memory().expect("memory database");
        crate::search::register_sql_functions(&connection).expect("register fold");
        for migration in MIGRATIONS {
            connection
                .execute_batch(migration.sql)
                .expect("the schema applies");
        }
        for (key, value) in rows {
            connection
                .execute(
                    "INSERT INTO settings(key, value, updated_at) VALUES(?1, ?2, 0)",
                    params![key, value],
                )
                .expect("a setting");
        }
        connection
    }

    fn same(left: &ShopSettings, right: &ShopSettings) -> bool {
        format!("{left:?}") == format!("{right:?}")
    }

    #[test]
    fn an_empty_table_gives_the_defaults() {
        let settings = load(&shop_with(&[])).expect("load");

        assert_eq!(settings.shop_name, "صفقة");
        assert!(matches!(settings.language, Language::Ar));
        assert_eq!(settings.currency, "");
        assert_eq!(settings.receipt_header, "صفقة");
        assert_eq!(settings.receipt_footer, "شكراً لكم");
        assert_eq!(settings.printer_name, None);
        assert_eq!(settings.paper_width, "80");
        assert_eq!(settings.idle_lock_minutes, 10);
        assert_eq!(settings.clock, ShopClock::default());
        assert!(same(&settings, &ShopSettings::default()));
    }

    #[test]
    fn a_valid_value_for_every_key_comes_through() {
        let settings = load(&shop_with(&[
            ("shop_name", "  Corner Shop "),
            ("language", "en"),
            ("currency", "usd"),
            ("receipt_header", "Welcome"),
            ("receipt_footer", ""),
            ("printer_name", " Kitchen "),
            ("paper_width", "58"),
            ("idle_lock_minutes", "7"),
            ("time_zone", "Europe/Berlin"),
            ("day_ends_at", "03:30"),
        ]))
        .expect("load");

        assert_eq!(settings.shop_name, "Corner Shop");
        assert!(matches!(settings.language, Language::En));
        assert_eq!(settings.currency, "USD");
        assert_eq!(settings.receipt_header, "Welcome");
        assert_eq!(settings.receipt_footer, "");
        assert_eq!(settings.printer_name.as_deref(), Some("Kitchen"));
        assert_eq!(settings.paper_width, "58");
        assert_eq!(settings.idle_lock_minutes, 7);
        assert_eq!(settings.clock.zone, chrono_tz::Europe::Berlin);
        assert_eq!(settings.clock.day_end_minutes, 210);
        for key in [
            "shop_name",
            "language",
            "currency",
            "receipt_header",
            "receipt_footer",
            "printer_name",
            "paper_width",
            "idle_lock_minutes",
            "time_zone",
            "day_ends_at",
        ] {
            assert!(settings.is_saved(key), "{key} is saved");
        }
    }

    #[test]
    fn an_empty_printer_name_is_the_windows_default_printer() {
        let settings = load(&shop_with(&[("printer_name", "  ")])).expect("load");

        assert_eq!(settings.printer_name, None);
        assert!(settings.is_saved("printer_name"));
    }

    #[test]
    fn an_invalid_value_reads_as_the_default() {
        let long = |length: usize| "x".repeat(length);
        let invalid = [
            ("shop_name", "   ".to_owned()),
            ("shop_name", long(256)),
            ("language", "fr".to_owned()),
            ("currency", " ".to_owned()),
            ("currency", long(13)),
            ("receipt_header", long(2001)),
            ("receipt_footer", long(2001)),
            ("printer_name", "bell\u{7}".to_owned()),
            ("printer_name", long(256)),
            ("paper_width", "70".to_owned()),
            ("idle_lock_minutes", "00".to_owned()),
            ("idle_lock_minutes", "".to_owned()),
            ("idle_lock_minutes", "61".to_owned()),
            ("idle_lock_minutes", "05".to_owned()),
            ("idle_lock_minutes", "-5".to_owned()),
            ("idle_lock_minutes", "ten".to_owned()),
            ("time_zone", "Nowhere/Land".to_owned()),
            ("day_ends_at", "07:00".to_owned()),
            ("day_ends_at", "3:30".to_owned()),
        ];
        for (key, value) in invalid {
            let settings = load(&shop_with(&[(key, &value)])).expect("load");

            assert!(
                same(&settings, &ShopSettings::default()),
                "{key}={value:?} changed {settings:?}"
            );
            assert!(!settings.is_saved(key), "{key}={value:?} is not saved");
        }
    }

    #[test]
    fn an_invalid_value_does_not_spoil_the_valid_ones() {
        let settings = load(&shop_with(&[
            ("language", "en"),
            ("idle_lock_minutes", "ten"),
            ("paper_width", "58"),
        ]))
        .expect("load");

        assert!(matches!(settings.language, Language::En));
        assert_eq!(settings.idle_lock_minutes, 10);
        assert_eq!(settings.paper_width, "58");
        assert!(settings.is_saved("language"));
        assert!(!settings.is_saved("idle_lock_minutes"));
    }

    #[test]
    fn zero_idle_minutes_means_no_idle_limit() {
        let settings = load(&shop_with(&[("idle_lock_minutes", "0")])).expect("load");

        assert!(settings.is_saved("idle_lock_minutes"));
        assert_eq!(settings.idle_limit_micros(), None);
        assert_eq!(
            ShopSettings::default().idle_limit_micros(),
            Some(600_000_000)
        );
    }

    #[test]
    fn a_row_the_snapshot_does_not_read_is_ignored() {
        let settings = load(&shop_with(&[("auto_print", "1"), ("theme", "dark")])).expect("load");

        assert!(same(&settings, &ShopSettings::default()));
    }

    fn logged(rows: &[(&str, &str)]) -> (ShopSettings, Vec<serde_json::Value>) {
        let folder = tempfile::tempdir().expect("temp folder");
        let paths = Paths::app_local(folder.path().to_path_buf());
        let settings = load_logged(&shop_with(rows), &paths).expect("load");
        let entries = std::fs::read_to_string(paths.logs.join("failures.jsonl"))
            .map(|text| {
                text.lines()
                    .map(|line| serde_json::from_str(line).expect("a log line"))
                    .collect()
            })
            .unwrap_or_default();
        (settings, entries)
    }

    #[test]
    fn the_logged_load_writes_nothing_when_the_receipt_texts_are_saved() {
        let (settings, entries) = logged(&[
            ("shop_name", "Corner"),
            ("receipt_header", "Welcome"),
            ("receipt_footer", ""),
        ]);

        assert_eq!(settings.shop_name, "Corner");
        assert_eq!(entries, Vec::<serde_json::Value>::new());
    }

    #[test]
    fn the_logged_load_writes_one_entry_naming_the_receipt_texts_that_fell_back() {
        let (settings, entries) = logged(&[("shop_name", "Corner")]);

        assert_eq!(settings.receipt_header, "صفقة");
        assert_eq!(settings.receipt_footer, "شكراً لكم");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["kind"], "receipt_settings");
        assert_eq!(entries[0]["code"], "default_used");
        assert_eq!(entries[0]["detail"], "receipt_header,receipt_footer");

        let (_, entries) = logged(&[]);
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0]["detail"],
            "shop_name,receipt_header,receipt_footer"
        );

        let too_long = "x".repeat(2001);
        let (_, entries) = logged(&[
            ("shop_name", "Corner"),
            ("receipt_header", "Welcome"),
            ("receipt_footer", &too_long),
        ]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["detail"], "receipt_footer");
    }

    #[test]
    fn the_logged_load_leaves_the_other_defaults_out_of_the_log() {
        let (settings, entries) = logged(&[
            ("shop_name", "Corner"),
            ("receipt_header", "Welcome"),
            ("receipt_footer", "Bye"),
            ("language", "fr"),
            ("paper_width", "70"),
        ]);

        assert_eq!(settings.paper_width, "80");
        assert_eq!(entries, Vec::<serde_json::Value>::new());
    }

    #[test]
    fn a_saved_language_is_told_from_the_default() {
        let saved =
            |rows: &[(&str, &str)]| load(&shop_with(rows)).expect("load").is_saved("language");

        assert!(!saved(&[]));
        assert!(!saved(&[("language", "fr")]));
        assert!(saved(&[("language", "ar")]));
    }
}
