//! Daily and shift-close backup copies. Callers hold the `Store` lock and run
//! this outside any write transaction (`Store::before_write` or
//! `register::daily_backup_warning` before the write's `Immediate` transaction).

#[cfg(windows)]
use crate::{
    backup::{DailyDirectory, DailyFile, Fingerprint, fingerprint},
    db::{Database, Paths},
    dto::{BackupResult, BackupStatus},
    error::{ApiError, Result},
    time::UtcMicros,
};
#[cfg(windows)]
use rusqlite::{OptionalExtension, TransactionBehavior};
#[cfg(windows)]
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::{
    fs,
    path::Path,
    sync::{Mutex, PoisonError},
};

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

/// The open dataset's folder of automatic copies, as the saved marker writes it.
#[cfg(windows)]
fn daily_relative(source: &Database) -> String {
    format!(
        "backups/daily/{}/{}",
        source.identity.database_uuid, source.identity.dataset_epoch
    )
}

/// The newest automatic copy as recorded in the shop database. None when nothing, or nothing
/// readable, is recorded.
#[cfg(windows)]
fn saved_marker(source: &Database) -> Result<Option<Marker>> {
    let saved: Option<Option<String>> = source
        .connection
        .query_row(
            "SELECT value FROM app_meta WHERE key='last_daily_backup'",
            [],
            |r| Ok(r.get(0).ok()),
        )
        .optional()?;
    Ok(saved
        .flatten()
        .and_then(|value| serde_json::from_str(&value).ok()))
}

/// What the owner is told about the automatic copies. A time that cannot be vouched for is None.
#[cfg(windows)]
pub(crate) fn status(source: &Database, paths: &Paths) -> Result<BackupStatus> {
    let relative = daily_relative(source);
    let epoch = &source.identity.dataset_epoch;
    let last_copy_at = saved_marker(source)?
        .filter(|marker| &marker.dataset_epoch == epoch)
        .filter(|marker| {
            marker_name(marker, Path::new(&relative)).is_some_and(|name| {
                fs::symlink_metadata(paths.root.join(&relative).join(name))
                    .is_ok_and(|found| found.is_file())
            })
        })
        .and_then(|marker| marker.created_at);
    let second_folder = second_location(paths)?.is_some();
    Ok(BackupStatus {
        last_copy_at,
        second_folder,
        second_copy_at: second_copy_at(paths, epoch).filter(|_| second_folder),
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
    let clock = crate::settings::load(&source.connection)
        .unwrap_or_default()
        .clock;
    let shop_day = crate::time::shop_day(now, clock)?
        .format("%Y-%m-%d")
        .to_string();
    let relative = daily_relative(source);
    let previous = saved_marker(source)?;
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
    let epoch = &source.identity.dataset_epoch;
    let warnings = match pruning {
        Pruning::Immediate => {
            enqueue_secondary(&directory, paths, &backup, epoch, None);
            prune(&directory, name, entries)
        }
        Pruning::Background(events) => {
            enqueue_secondary(&directory, paths, &backup, epoch, events);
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
    let copies: Vec<(String, UtcMicros)> = verified
        .iter()
        .map(|(name, file)| (name.clone(), file.created_at))
        .collect();
    let kept = keep(&copies, Some(marker_name));
    for (name, file) in verified {
        if kept.contains(name.as_str()) {
            continue;
        }
        if file.remove().is_err() {
            warnings.delete_failed += 1;
        }
    }
    warnings
}

#[cfg(windows)]
fn keep<'a>(
    copies: &'a [(String, UtcMicros)],
    marker: Option<&'a str>,
) -> std::collections::HashSet<&'a str> {
    use chrono::Datelike;
    let mut newest: Vec<&(String, UtcMicros)> = copies.iter().collect();
    newest.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
    let mut kept: std::collections::HashSet<&str> = newest
        .iter()
        .take(14)
        .map(|copy| copy.0.as_str())
        .chain(marker)
        .collect();
    let mut days = std::collections::HashSet::new();
    let mut months = std::collections::HashSet::new();
    for (name, at) in newest {
        let Ok(time) = at.datetime() else {
            continue;
        };
        if days.len() < 30 && days.insert(time.date_naive()) {
            kept.insert(name);
        }
        if months.len() < 12 && months.insert((time.year(), time.month())) {
            kept.insert(name);
        }
    }
    kept
}

#[cfg(windows)]
pub type BackupEvents =
    std::sync::Arc<dyn Fn(&crate::register::RegisterBackupWarning) + Send + Sync>;

#[cfg(windows)]
pub(crate) fn second_location(paths: &Paths) -> Result<Option<std::path::PathBuf>> {
    Ok(
        crate::local_storage::read(&paths.root.join("backup-location"), 32768)?
            .filter(|value| !value.is_empty())
            .map(Into::into),
    )
}

/// This PC's note of the last copy that reached the chosen second folder. It is kept outside the
/// shop database, so no backup or restore carries it.
#[cfg(windows)]
const SECOND_NOTE: &str = "backup-location-last";

/// Choosing the folder and noting a finished copy must not happen at the same time.
#[cfg(windows)]
static SECOND_NOTE_LOCK: Mutex<()> = Mutex::new(());

#[cfg(windows)]
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SecondNote {
    dataset_epoch: String,
    copied_at: UtcMicros,
}

/// Note a copy that reached `folder`, unless the owner has chosen something else since. A failure
/// loses only the time shown to the owner: the copy itself is good.
#[cfg(windows)]
fn record_second_copy(paths: &Paths, folder: &Path, epoch: &str, at: UtcMicros) {
    let _guard = SECOND_NOTE_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if !second_location(paths).is_ok_and(|chosen| chosen.as_deref() == Some(folder)) {
        return;
    }
    let note = SecondNote {
        dataset_epoch: epoch.to_owned(),
        copied_at: at,
    };
    if let Ok(value) = serde_json::to_string(&note) {
        let _ = crate::local_storage::write(&paths.root.join(SECOND_NOTE), &value);
    }
}

#[cfg(windows)]
fn second_copy_at(paths: &Paths, epoch: &str) -> Option<UtcMicros> {
    let value = crate::local_storage::read(&paths.root.join(SECOND_NOTE), 1024).ok()??;
    let note: SecondNote = serde_json::from_str(&value).ok()?;
    (note.dataset_epoch == epoch).then_some(note.copied_at)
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
    let _guard = SECOND_NOTE_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    // The time noted belongs to the choice that ends here, even when the same folder is chosen.
    match fs::remove_file(paths.root.join(SECOND_NOTE)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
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
    epoch: &str,
    events: Option<&BackupEvents>,
) {
    use crate::backup::SecondaryCopy;
    use crate::register::RegisterBackupWarning;
    static WORKER: Worker = Worker::new();

    let location = second_location(paths);
    let noted = paths.clone();
    let epoch = epoch.to_owned();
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
            .map(|folder| {
                SecondaryCopy::new(directory, backup, folder.clone()).map(|copy| (copy, folder))
            })
            .transpose()
    });
    let (copy, folder) = match copy {
        Ok(Some(copy)) => copy,
        Ok(None) => return,
        Err(error) => return warn(error.code, error.message),
    };
    let queue_warning = warn.clone();
    let job = Box::new(move || match copy.publish() {
        Ok(warnings) => {
            record_second_copy(&noted, &folder, &epoch, at);
            if warnings.has_issues() {
                warn(
                    "pruning_warnings",
                    "Some secondary copies could not be pruned.",
                );
            }
        }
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::{
        backup::{
            DailyDirectory, SecondaryCopy, create_manual_snapshot, create_pre_restore_snapshot,
        },
        dto::{Language, SetupCreate},
        local_storage::{TEST_FREE_BYTES, automatic_copy_bytes, database_bytes},
        setup::setup_create,
        state::Store,
    };
    use chrono::NaiveDate;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn date(text: &str) -> NaiveDate {
        NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("test date")
    }

    fn times(from: &str, to: &str, hours: &[&str]) -> Vec<String> {
        let to = date(to);
        date(from)
            .iter_days()
            .take_while(|day| *day <= to)
            .flat_map(|day| {
                hours
                    .iter()
                    .map(move |hour| format!("{day}T{hour}:00:00.000000Z"))
            })
            .collect()
    }

    fn kept(times: &[String], marker: Option<&str>) -> Vec<String> {
        let copies: Vec<(String, UtcMicros)> = times
            .iter()
            .map(|time| {
                (
                    format!("copy-{time}"),
                    UtcMicros::parse(time).expect("test time"),
                )
            })
            .collect();
        let marker = marker.map(|time| format!("copy-{time}"));
        let mut kept: Vec<String> = keep(&copies, marker.as_deref())
            .into_iter()
            .map(|name| name.trim_start_matches("copy-").to_owned())
            .collect();
        kept.sort();
        kept
    }

    fn sorted(mut times: Vec<String>) -> Vec<String> {
        times.sort();
        times
    }

    #[test]
    fn a_year_of_daily_copies_keeps_thirty_days_and_one_copy_for_each_other_month() {
        let all = times("2026-01-01", "2026-12-31", &["08"]);
        assert_eq!(all.len(), 365);

        let mut expected = times("2026-12-02", "2026-12-31", &["08"]);
        expected.extend(
            [
                "01-31", "02-28", "03-31", "04-30", "05-31", "06-30", "07-31", "08-31", "09-30",
                "10-31", "11-30",
            ]
            .map(|day| format!("2026-{day}T08:00:00.000000Z")),
        );

        let kept = kept(&all, Some("2026-12-31T08:00:00.000000Z"));
        assert_eq!(kept.len(), 41);
        assert_eq!(kept, sorted(expected));
    }

    #[test]
    fn two_copies_a_day_keep_both_of_the_newest_fourteen_and_the_last_of_each_older_day() {
        let all = times("2026-12-01", "2026-12-20", &["08", "20"]);
        assert_eq!(all.len(), 40);

        let mut expected = times("2026-12-14", "2026-12-20", &["08", "20"]);
        expected.extend(times("2026-12-01", "2026-12-13", &["20"]));

        let kept = kept(&all, Some("2026-12-20T20:00:00.000000Z"));
        assert_eq!(kept.len(), 27);
        assert_eq!(kept, sorted(expected));
    }

    #[test]
    fn one_copy_on_the_fifteenth_of_each_month_keeps_all_twenty() {
        let all: Vec<String> = (5..=12)
            .map(|month| format!("2025-{month:02}-15T08:00:00.000000Z"))
            .chain((1..=12).map(|month| format!("2026-{month:02}-15T08:00:00.000000Z")))
            .collect();
        assert_eq!(all.len(), 20);

        assert_eq!(kept(&all, None), sorted(all));
    }

    #[test]
    fn a_copy_the_clock_set_back_to_stays_because_it_is_the_recorded_one() {
        let all = times("2026-11-01", "2026-12-10", &["08"]);
        assert_eq!(all.len(), 40);

        let mut expected = times("2026-11-11", "2026-12-10", &["08"]);
        expected.push("2026-11-01T08:00:00.000000Z".into());

        let kept = kept(&all, Some("2026-11-01T08:00:00.000000Z"));
        assert_eq!(kept.len(), 31);
        assert_eq!(kept, sorted(expected));
    }

    #[test]
    fn no_copies_keep_nothing() {
        assert_eq!(kept(&[], None), Vec::<String>::new());
    }

    fn shop() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().expect("temp folder");
        let mut store = Store::startup(Paths::app_local(dir.path().to_path_buf()));
        setup_create(
            &mut store,
            &SetupCreate {
                username: "owner".into(),
                password: "password1".into(),
                shop_name: "Test".into(),
                language: Language::En,
                currency: "SYP".into(),
            },
        )
        .expect("setup_create");
        (dir, store)
    }

    fn database(store: &Store) -> &Database {
        store.database.as_ref().expect("shop database")
    }

    /// Run `run` on a disk that has only `free` bytes left, as far as this thread can tell.
    fn with_free<T>(free: u64, run: impl FnOnce() -> T) -> T {
        TEST_FREE_BYTES.set(Some(free));
        let result = run();
        TEST_FREE_BYTES.set(None);
        result
    }

    /// The room a manual copy needs, and the room an automatic one needs.
    fn room(store: &Store) -> (u64, u64) {
        let bytes = database_bytes(&database(store).connection).expect("database size");
        (bytes + 65536, 2 * bytes + 65536)
    }

    #[test]
    fn an_automatic_copy_needs_room_for_one_more_whole_database() {
        assert_eq!(automatic_copy_bytes(0), 65536);
        assert_eq!(automatic_copy_bytes(1_000_000), 2_065_536);
        assert_eq!(automatic_copy_bytes(u64::MAX), u64::MAX);
    }

    #[test]
    fn automatic_copies_of_both_kinds_leave_the_database_its_room_and_manual_ones_need_less() {
        let (_dir, store) = shop();
        let outside = tempfile::tempdir().expect("backup folder");
        let now = UtcMicros::parse("2026-12-22T07:38:00.000000Z").expect("test time");

        let (manual, _) = room(&store);
        with_free(manual, || {
            create_manual_snapshot(
                database(&store),
                &store.paths,
                &outside.path().join("manual.sqlite3"),
            )
        })
        .expect("a manual backup");
        with_free(manual, || {
            create_pre_restore_snapshot(database(&store), &store.paths)
        })
        .expect("the copy before a restore");

        for kind in [CopyKind::Daily, CopyKind::ShiftClose] {
            let (_, automatic) = room(&store);
            let refused = with_free(automatic - 1, || {
                write_copy(
                    database(&store),
                    &store.paths,
                    now,
                    kind,
                    Pruning::Immediate,
                )
            });
            assert_eq!(refused.expect_err("no room").code, "storage_full");
        }
        let (_, automatic) = room(&store);
        let made = with_free(automatic, || {
            ensure_daily_backup(database(&store), &store.paths, now)
        });
        assert!(matches!(made, Ok(DailyBackup::Created { .. })));
    }

    #[test]
    fn a_change_goes_on_and_the_window_is_told_when_there_is_no_room_for_a_copy() {
        let (_dir, mut store) = shop();
        let told = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&told);
        store.backup_events = Some(Arc::new(move |warning| {
            seen.lock()
                .unwrap()
                .push(serde_json::to_value(warning).unwrap());
        }));

        let (manual, _) = room(&store);
        with_free(manual, || store.before_write()).expect("the change goes on");

        assert_eq!(*told.lock().unwrap(), [json!({"code": "storage_full"})]);
    }

    #[test]
    fn the_copy_to_the_second_folder_needs_twice_its_length() {
        let (_dir, store) = shop();
        let external = tempfile::tempdir().expect("second folder");
        let now = UtcMicros::parse("2026-12-22T07:38:00.000000Z").expect("test time");
        let Ok(DailyBackup::Created { backup, .. }) =
            ensure_daily_backup(database(&store), &store.paths, now)
        else {
            panic!("expected a daily copy");
        };
        let length = fs::metadata(&backup.path).expect("the copy").len();
        let directory = DailyDirectory::open(database(&store), &store.paths).expect("daily folder");
        let copy = || {
            SecondaryCopy::new(&directory, &backup, external.path().to_path_buf())
                .expect("second copy")
        };

        let first = copy();
        let refused = with_free(2 * length - 1, || first.publish());
        assert_eq!(refused.expect_err("no room").code, "storage_full");
        let second = copy();
        with_free(2 * length, || second.publish()).expect("room enough");
    }

    #[test]
    fn the_second_copys_time_counts_only_for_the_chosen_folder_and_dataset() {
        let (_dir, store) = shop();
        let paths = &store.paths;
        let first = tempfile::tempdir().expect("first folder");
        let other = tempfile::tempdir().expect("other folder");
        let at = UtcMicros::parse("2026-12-22T07:38:00.000000Z").expect("test time");
        set_second_location(paths, Some(first.path())).expect("choose");
        assert_eq!(second_copy_at(paths, "epoch"), None);

        // A copy that was on its way to a folder the owner has since replaced.
        record_second_copy(paths, other.path(), "epoch", at);
        assert_eq!(second_copy_at(paths, "epoch"), None);
        record_second_copy(paths, first.path(), "epoch", at);
        assert_eq!(second_copy_at(paths, "epoch"), Some(at));
        assert_eq!(second_copy_at(paths, "another epoch"), None);

        set_second_location(paths, Some(first.path())).expect("choose again");
        assert_eq!(second_copy_at(paths, "epoch"), None);
        record_second_copy(paths, first.path(), "epoch", at);
        set_second_location(paths, None).expect("remove");
        assert_eq!(second_copy_at(paths, "epoch"), None);
        record_second_copy(paths, first.path(), "epoch", at);
        assert_eq!(second_copy_at(paths, "epoch"), None);
    }
}
