//! Internal pre-finance policy. The caller holds Store/single-instance exclusion
//! across this call and the subsequent financial work, before its transaction.
//! Supply a Rust-owned UTC clock sample taken under that lock. Errors must be
//! surfaced separately; a healthy later financial transaction may still commit.

#[cfg(windows)]
use crate::{
    backup::{DailyDirectory, DailyFile},
    db::{Database, Paths},
    dto::BackupResult,
    error::{ApiError, Result},
    time::UtcMicros,
};
#[cfg(windows)]
use rusqlite::{OptionalExtension, TransactionBehavior};
#[cfg(windows)]
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::{fs, path::Path};

#[cfg(windows)]
#[derive(Debug)]
pub enum DailyBackup {
    Skipped,
    Created {
        backup: BackupResult,
        warnings: PruningWarnings,
    },
}

/// Counts/reasons only: no paths, SQL, file contents or customer data in logs.
#[cfg(windows)]
#[derive(Debug, Default, Serialize)]
pub struct PruningWarnings {
    pub unrecognized: usize,
    pub unverifiable: usize,
    pub delete_failed: usize,
    pub scan_failed: bool,
}

#[cfg(windows)]
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    shop_day: String,
    dataset_epoch: String,
    relative_path: String,
    sha256: String,
}

#[cfg(windows)]
pub(crate) fn daily_filename(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.len() != 65
        || !name.is_ascii()
        || &bytes[..5] != b"auto-"
        || bytes[13] != b'-'
        || bytes[20] != b'-'
        || &bytes[57..] != b".sqlite3"
        || !bytes[5..13]
            .iter()
            .chain(&bytes[14..20])
            .all(u8::is_ascii_digit)
    {
        return false;
    }
    chrono::NaiveDateTime::parse_from_str(&name[5..20], "%Y%m%d-%H%M%S").is_ok()
        && uuid::Uuid::parse_str(&name[21..57]).is_ok_and(|id| {
            id.get_version_num() == 4
                && id.get_variant() == uuid::Variant::RFC4122
                && id.to_string() == name[21..57]
        })
}

#[cfg(windows)]
fn marker_name<'a>(marker: &'a Marker, relative: &Path) -> Option<&'a str> {
    let tail = Path::new(&marker.relative_path)
        .strip_prefix(relative)
        .ok()?;
    if tail.components().count() != 1 {
        return None;
    }
    let name = tail.to_str()?;
    daily_filename(name).then_some(name)
}

/// Synchronous Windows storage API, with no scheduler, auth or public command.
/// Refuses caller transactions untouched. A successful Created means both the
/// published snapshot and the source marker committed; pruning is best effort.
#[cfg(windows)]
pub fn ensure_daily_backup(
    source: &Database,
    paths: &Paths,
    now: UtcMicros,
) -> Result<DailyBackup> {
    if !source.connection.is_autocommit() {
        return Err(ApiError::new(
            "database_busy",
            "Storage is busy. Retry the same request.",
        ));
    }
    let local = now.datetime()?.with_timezone(&chrono_tz::Asia::Damascus);
    let shop_day = local.format("%Y-%m-%d").to_string();
    let directory = DailyDirectory::open(source, paths)?;
    let relative = format!(
        "backups/daily/{}/{}",
        source.identity.database_uuid, source.identity.dataset_epoch
    );
    let saved: Option<String> = source
        .connection
        .query_row(
            "SELECT value FROM app_meta WHERE key='last_daily_backup'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(marker) = saved.and_then(|s| serde_json::from_str::<Marker>(&s).ok()) {
        if marker.shop_day == shop_day && marker.dataset_epoch == source.identity.dataset_epoch {
            if let Some(name) = marker_name(&marker, Path::new(&relative)) {
                if directory.marker_matches(name, &marker.sha256) {
                    return Ok(DailyBackup::Skipped);
                }
            }
        }
    }
    let backup = directory.snapshot(source, now)?;
    let name = Path::new(&backup.path)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(ApiError::internal)?;
    let marker = Marker {
        shop_day,
        dataset_epoch: source.identity.dataset_epoch.clone(),
        relative_path: format!("{relative}/{name}"),
        sha256: backup.sha256.clone(),
    };
    let value = serde_json::to_string(&marker).map_err(|_| ApiError::internal())?;
    let transaction =
        rusqlite::Transaction::new_unchecked(&source.connection, TransactionBehavior::Immediate)?;
    transaction.execute(
        "INSERT INTO app_meta(key,value) VALUES('last_daily_backup',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [value])?;
    transaction.commit()?;
    let warnings = prune(&directory, name);
    Ok(DailyBackup::Created { backup, warnings })
}

#[cfg(windows)]
fn prune(directory: &DailyDirectory, marker_name: &str) -> PruningWarnings {
    let mut warnings = PruningWarnings::default();
    let entries = match fs::read_dir(directory.path()) {
        Ok(entries) => entries,
        Err(_) => {
            warnings.scan_failed = true;
            return warnings;
        }
    };
    let mut verified: Vec<(String, DailyFile)> = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                warnings.scan_failed = true;
                continue;
            }
        };
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|name| daily_filename(name)) else {
            warnings.unrecognized += 1;
            continue;
        };
        match directory.inspect(name) {
            Ok(file) => verified.push((name.to_owned(), file)),
            Err(_) => warnings.unverifiable += 1,
        }
    }
    verified.sort_by(|a, b| {
        b.1.created_at
            .cmp(&a.1.created_at)
            .then_with(|| b.0.cmp(&a.0))
    });
    // Keep the newest 14 AND the marker if a backwards clock put it earlier.
    // An unverifiable marker is already protected by the inspection refusal.
    for (index, (name, file)) in verified.into_iter().enumerate() {
        if index < 14 || name == marker_name {
            continue;
        }
        if file.remove().is_err() {
            warnings.delete_failed += 1;
        }
    }
    warnings
}
