//! Internal pre-finance policy. The caller holds Store/single-instance exclusion
//! across this call and the subsequent financial work, before its transaction.
//! Supply a Rust-owned UTC clock sample taken under that lock. Errors must be
//! surfaced separately; a healthy later financial transaction may still commit.

#[cfg(windows)]
use crate::{
    backup::{DailyDirectory, DailyFile, Fingerprint, fingerprint},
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
    #[serde(default)]
    created_at: Option<UtcMicros>,
    #[serde(default)]
    fingerprint: Option<Fingerprint>,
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

/// A copy that was still being written: `.safqa-manual-<id>.sqlite3.pending` (and its SQLite
/// side files) in the automatic folder, or `.safqa-copy-<id>.pending` in the second folder.
#[cfg(windows)]
pub(crate) fn unfinished_copy(name: &str) -> bool {
    let name = ["-journal", "-wal", "-shm"]
        .iter()
        .find_map(|suffix| name.strip_suffix(suffix))
        .unwrap_or(name);
    name.strip_prefix(".safqa-manual-")
        .and_then(|rest| rest.strip_suffix(".sqlite3.pending"))
        .or_else(|| {
            name.strip_prefix(".safqa-copy-")
                .and_then(|rest| rest.strip_suffix(".pending"))
        })
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok_and(|parsed| parsed.to_string() == id))
}

/// Delete copies left half-written when the app closed or a copy failed. Call only while no
/// copy into `folder` can be running: under the store lock for the automatic folder, and on
/// the second-folder worker for the second folder. Plain files only; never a link.
#[cfg(windows)]
pub(crate) fn remove_unfinished_copies(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_str().is_some_and(unfinished_copy)
            && entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            let _ = fs::remove_file(entry.path());
        }
    }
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
    write_copy(source, paths, now, CopyKind::Daily, Pruning::Immediate)
}

#[cfg(windows)]
pub(crate) fn write_copy(
    source: &Database,
    paths: &Paths,
    now: UtcMicros,
    kind: CopyKind,
    pruning: Pruning<'_>,
) -> Result<DailyBackup> {
    if !source.connection.is_autocommit() {
        return Err(ApiError::new(
            "database_busy",
            "Storage is busy. Retry the same request.",
        ));
    }
    let local = now
        .datetime()?
        .with_timezone(&crate::settings::shop_zone(&source.connection));
    let shop_day = local.format("%Y-%m-%d").to_string();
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
    let previous = saved.and_then(|value| serde_json::from_str::<Marker>(&value).ok());
    if matches!(kind, CopyKind::Daily)
        && let Some(marker) = &previous
        && marker.shop_day == shop_day
        && marker.dataset_epoch == source.identity.dataset_epoch
        && let Some(name) = marker_name(marker, Path::new(&relative))
        && let Some(verified) = &marker.fingerprint
        && fingerprint(&paths.root.join(&relative).join(name))
            .is_ok_and(|current| &current == verified)
    {
        return Ok(DailyBackup::Skipped);
    }
    let directory = DailyDirectory::open(source, paths)?;
    remove_unfinished_copies(directory.path());
    let created_at = previous
        .filter(|marker| marker.shop_day == shop_day)
        .and_then(|marker| marker.created_at)
        .filter(|previous| *previous >= now)
        .map_or(Ok(now), |previous| UtcMicros::new(previous.value() + 1))?;
    let (backup, verified) = directory.snapshot(source, created_at)?;
    let name = Path::new(&backup.path)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(ApiError::internal)?;
    let marker = Marker {
        shop_day,
        dataset_epoch: source.identity.dataset_epoch.clone(),
        relative_path: format!("{relative}/{name}"),
        sha256: backup.sha256.clone(),
        created_at: Some(created_at),
        fingerprint: Some(verified),
    };
    let value = serde_json::to_string(&marker).map_err(|_| ApiError::internal())?;
    let transaction =
        rusqlite::Transaction::new_unchecked(&source.connection, TransactionBehavior::Immediate)?;
    transaction.execute(
        "INSERT INTO app_meta(key,value) VALUES('last_daily_backup',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [value])?;
    transaction.commit()?;
    let entries = retention_entries(&directory);
    let warnings = match pruning {
        Pruning::Immediate => {
            enqueue_secondary(&directory, paths, &backup, None);
            prune(&directory, name, entries)
        }
        Pruning::Background(events) => {
            enqueue_secondary(&directory, paths, &backup, events);
            enqueue_pruning(
                directory.for_pruning(),
                name.to_owned(),
                paths.clone(),
                now,
                entries,
                events.cloned(),
            );
            PruningWarnings::default()
        }
    };
    Ok(DailyBackup::Created { backup, warnings })
}

#[cfg(windows)]
pub(crate) type RetentionEntries = std::io::Result<Vec<std::io::Result<std::ffi::OsString>>>;

#[cfg(windows)]
pub(crate) fn retention_entries(directory: &DailyDirectory) -> RetentionEntries {
    Ok(fs::read_dir(directory.path())?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect())
}

#[cfg(windows)]
pub(crate) fn prune(
    directory: &DailyDirectory,
    marker_name: &str,
    entries: RetentionEntries,
) -> PruningWarnings {
    let mut warnings = PruningWarnings::default();
    let Ok(entries) = entries else {
        warnings.scan_failed = true;
        return warnings;
    };
    let mut verified: Vec<(String, DailyFile)> = Vec::new();
    for entry in entries {
        let Ok(name) = entry else {
            warnings.scan_failed = true;
            continue;
        };
        // A copy being written right now (or left over, removed by the next copy) is not a stranger.
        if name.to_str().is_some_and(unfinished_copy) {
            continue;
        }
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

#[cfg(windows)]
pub(crate) type BackupEvents =
    std::sync::Arc<dyn Fn(&crate::register::RegisterBackupWarning) + Send + Sync>;

#[cfg(windows)]
pub(crate) fn second_location(paths: &Paths) -> Result<Option<std::path::PathBuf>> {
    Ok(
        crate::local_storage::read(&paths.root.join("backup-location"), 32768)?
            .filter(|value| !value.is_empty())
            .map(Into::into),
    )
}

#[cfg(windows)]
pub(crate) fn set_second_location(paths: &Paths, folder: Option<&Path>) -> Result<Option<String>> {
    let value = folder
        .map(|folder| {
            crate::backup::validate_second_location(folder, paths)?;
            folder
                .to_str()
                .map(str::to_owned)
                .ok_or_else(ApiError::internal)
        })
        .transpose()?;
    crate::local_storage::write(
        &paths.root.join("backup-location"),
        value.as_deref().unwrap_or_default(),
    )?;
    Ok(value)
}

#[cfg(windows)]
fn enqueue_secondary(
    directory: &DailyDirectory,
    paths: &Paths,
    backup: &BackupResult,
    events: Option<&BackupEvents>,
) {
    use crate::backup::SecondaryCopy;
    use crate::register::RegisterBackupWarning;
    static WORKER: Worker = Worker::new();

    let location = second_location(paths);
    let paths = paths.clone();
    let events = events.cloned();
    let at = backup.created_at;
    let warn = move |code: &'static str, detail: &str| {
        crate::failure_log::record(&paths, at, "secondary_backup_failed", code, detail);
        if let Some(events) = &events {
            events(&RegisterBackupWarning::Secondary {
                secondary_code: code,
            });
        }
    };

    let copy = location.and_then(|folder| {
        folder
            .map(|folder| SecondaryCopy::new(directory, backup, folder))
            .transpose()
    });
    let copy = match copy {
        Ok(Some(copy)) => copy,
        Ok(None) => return,
        Err(error) => return warn(error.code, error.message),
    };
    let queue_warning = warn.clone();
    let job = Box::new(move || match copy.publish() {
        Ok(warnings) if warnings.has_issues() => warn(
            "pruning_warnings",
            "Some secondary copies could not be pruned.",
        ),
        Ok(_) => {}
        Err(error) => warn(error.code, error.message),
    });
    if !queue(&WORKER, "secondary-backup", job) {
        queue_warning("storage_error", "The second backup could not be queued.");
    }
}

#[cfg(windows)]
impl PruningWarnings {
    pub(crate) fn has_issues(&self) -> bool {
        self.unrecognized != 0
            || self.unverifiable != 0
            || self.delete_failed != 0
            || self.scan_failed
    }
}

#[cfg(windows)]
pub(crate) enum CopyKind {
    Daily,
    ShiftClose,
}

#[cfg(windows)]
pub(crate) enum Pruning<'a> {
    Immediate,
    Background(Option<&'a BackupEvents>),
}

#[cfg(windows)]
type Job = Box<dyn FnOnce() + Send>;
#[cfg(windows)]
type Worker = std::sync::OnceLock<Option<std::sync::mpsc::Sender<Job>>>;

#[cfg(windows)]
fn queue(worker: &Worker, name: &str, job: Job) -> bool {
    let sender = worker.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                for job in receiver {
                    job();
                }
            })
            .ok()
            .map(|_| sender)
    });
    sender
        .as_ref()
        .is_some_and(|sender| sender.send(job).is_ok())
}

#[cfg(windows)]
fn enqueue_pruning(
    directory: DailyDirectory,
    name: String,
    paths: Paths,
    now: UtcMicros,
    entries: RetentionEntries,
    events: Option<BackupEvents>,
) {
    static WORKER: Worker = Worker::new();
    // Freeze the list at publication. A delayed job cannot prune a newer write's marker.
    let report = move |warnings: PruningWarnings| {
        if !warnings.has_issues() {
            return;
        }
        let detail = format!(
            "unrecognized={} unverifiable={} delete_failed={} scan_failed={}",
            warnings.unrecognized,
            warnings.unverifiable,
            warnings.delete_failed,
            u8::from(warnings.scan_failed)
        );
        crate::failure_log::record(
            &paths,
            now,
            "daily_backup_pruning",
            "pruning_warnings",
            &detail,
        );
        if let Some(events) = &events {
            events(&crate::register::RegisterBackupWarning::Pruning(warnings));
        }
    };
    let queue_report = report.clone();
    if !queue(
        &WORKER,
        "backup-retention",
        Box::new(move || {
            report(prune(&directory, &name, entries));
        }),
    ) {
        queue_report(PruningWarnings {
            scan_failed: true,
            ..Default::default()
        });
    }
}
