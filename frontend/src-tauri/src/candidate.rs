//! Rust-only legacy/restore candidates and Windows fresh activation. No public commands.
//! Call these blocking services while holding the Store lock (see AppState below).

use crate::{
    db::{self, Identity},
    dto::{Anomaly, Candidate, CandidateKind, Id},
    error::{ApiError, Result},
    import::{self, ImportRequest},
    password,
    state::{Gate, Mode, Store},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

const DATABASE_NAME: &str = "candidate.sqlite3";
const REPORT_NAME: &str = "import-report.json";
const SIDECARS: &[&str] = &["-wal", "-shm", "-journal"];

/// Paths/fingerprints remain in Rust memory and expire on process restart.
/// Deliberately neither serializable nor Debug; only Candidate is a wire DTO.
pub struct PreparedCandidate {
    id: Uuid,
    binding: Uuid,
    staging: PathBuf,
    directory: PathBuf,
    database: PathBuf,
    scope: Scope,
    payload: Payload,
    identity: Identity,
    sha256: String,
}

/// One Rust-owned dialog attempt. Not cloneable, serializable or frontend input.
/// Consumed after the caller reacquires the Store lock, including cancellation.
#[cfg(windows)]
pub struct LegacyImportSelection {
    binding: Uuid,
    root: PathBuf,
    pub(crate) language: crate::dto::Language,
}

/// Rust-owned restore dialog attempt, consumed under Store after the picker.
/// Private fields and no Clone/serde prevent replay or caller-supplied authority.
#[cfg(windows)]
pub struct RestoreSelection {
    binding: Uuid,
    root: PathBuf,
    scope: Scope,
    pub(crate) language: crate::dto::Language,
}

enum Payload {
    Legacy {
        report: PathBuf,
        sha256: String,
    },
    Restore {
        staff_changes: Option<Vec<crate::dto::StaffChange>>,
    },
}

#[derive(Clone, PartialEq, Eq)]
enum Scope {
    FirstRun,
    Recovery,
    Ready {
        session_id: Uuid,
        epoch: String,
        actor: Id,
    },
}

pub(crate) struct DiscardedCandidate {
    id: Uuid,
    binding: Uuid,
    scope: Scope,
    legacy: bool,
}

/// A read-only decision, not a login, session, consumed handle or activation.
/// A future activator must recheck the held candidate/binding/bytes under the lock.
pub struct OwnerAuthorization {
    candidate_id: Uuid,
    owner_id: Id,
}

impl OwnerAuthorization {
    pub fn candidate_id(&self) -> Uuid {
        self.candidate_id
    }

    pub fn owner_id(&self) -> Id {
        self.owner_id
    }
}

fn expired() -> ApiError {
    ApiError::new("candidate_expired", "Prepare the candidate again.")
}

// Public recovery never queries the live file, even when it is unreadable.
fn scope(store: &Store, session_id: Option<&str>) -> Result<Scope> {
    match store.mode {
        Mode::Ready => {
            let session_id = session_id
                .ok_or_else(|| ApiError::new("unauthenticated", "Sign in to continue."))?;
            let generation = store.generation(session_id)?;
            let actor = store.authorize(&generation, Gate::Admin)?;
            Ok(Scope::Ready {
                session_id: generation.session_id,
                epoch: generation.dataset_epoch,
                actor: actor.id,
            })
        }
        Mode::FirstRun | Mode::Recovery(_) => {
            if session_id.is_some() {
                return Err(ApiError::new("stale_session", "Sign in again."));
            }
            if matches!(store.mode, Mode::FirstRun) {
                first_run(store)?;
                Ok(Scope::FirstRun)
            } else if store.database.is_none()
                && store.session.get().is_none()
                && store.dataset_epoch.is_none()
            {
                Ok(Scope::Recovery)
            } else {
                Err(ApiError::new(
                    "recovery_required",
                    "Storage recovery is required.",
                ))
            }
        }
        Mode::Maintenance => Err(ApiError::new(
            "maintenance_in_progress",
            "Storage maintenance is in progress.",
        )),
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    let normalized = |p: &Path| {
        p.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('/', "\\")
            .to_lowercase()
    };
    normalized(a) == normalized(b)
}

fn legacy_report(candidate: &PreparedCandidate) -> Result<(&Path, &str)> {
    match &candidate.payload {
        Payload::Legacy { report, sha256 } => Ok((report, sha256)),
        Payload::Restore { .. } => Err(expired()),
    }
}

// A new authorized attempt expires old authority. Stale evidence stays untouched.
fn retire_previous(store: &mut Store, current: &Scope, selected: &Path) -> Result<()> {
    let previous_binding = store.candidate_binding;
    // A preparation (even a failed one) also expires dialogs opened before it.
    store.candidate_binding = Uuid::new_v4();
    store.discarded_candidate = None;
    if let Some(previous) = store.candidate.take() {
        let selected = selected
            .canonicalize()
            .unwrap_or_else(|_| selected.to_owned());
        let is_source = same_path(&selected, &previous.database)
            || legacy_report(&previous).is_ok_and(|(report, _)| same_path(&selected, report));
        if previous.binding == previous_binding && previous.scope == *current && !is_source {
            cleanup(&previous)?;
        }
    }
    Ok(())
}

fn invalid_credentials() -> ApiError {
    ApiError::new(
        "invalid_credentials",
        "Owner credentials could not be verified.",
    )
}

fn first_run(store: &Store) -> Result<()> {
    match store.mode {
        Mode::FirstRun => {}
        Mode::Ready => {
            return Err(ApiError::new(
                "setup_already_completed",
                "Shop setup has already completed.",
            ));
        }
        Mode::Maintenance => {
            return Err(ApiError::new(
                "maintenance_in_progress",
                "Storage maintenance is in progress.",
            ));
        }
        Mode::Recovery(_) => {
            return Err(ApiError::new(
                "recovery_required",
                "Storage recovery is required.",
            ));
        }
    }
    // Refuse even an empty existing live file; never SQLite-open it here.
    if store.database.is_some() || exists(&store.paths.database)? {
        return Err(ApiError::new(
            "setup_already_completed",
            "Shop setup has already completed.",
        ));
    }
    if store.session.get().is_some()
        || store.dataset_epoch.is_some()
        || db::replacement_pending(&store.paths)?
    {
        return Err(ApiError::new(
            "recovery_required",
            "Storage recovery is required.",
        ));
    }
    Ok(())
}

fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn ordinary(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !metadata.file_type().is_symlink()
}

// Validate every existing ancestor before creating or accessing an owned path.
fn directory(path: &Path, create: bool) -> Result<PathBuf> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(ApiError::new(
            "storage_error",
            "Staging storage is unavailable.",
        ));
    }
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return Err(ApiError::new(
            "storage_error",
            "Staging storage is unavailable.",
        ));
    }
    let mut part = PathBuf::new();
    for component in path.components() {
        part.push(component);
        if matches!(component, Component::Prefix(_)) {
            continue;
        }
        if create && !exists(&part)? {
            fs::create_dir(&part)?;
        }
        let metadata = fs::symlink_metadata(&part)?;
        if !ordinary(&metadata) || !metadata.is_dir() {
            return Err(ApiError::new(
                "storage_error",
                "Staging storage is unavailable.",
            ));
        }
    }
    Ok(path.canonicalize()?)
}

fn no_sidecars(path: &Path) -> Result<bool> {
    for suffix in SIDECARS {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        if exists(Path::new(&name))? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn owned_directory(candidate: &PreparedCandidate) -> Result<()> {
    let staging = directory(&candidate.staging, false)?;
    let owned = directory(&candidate.directory, false)?;
    let (prefix, database_name) = match candidate.payload {
        Payload::Legacy { .. } => ("legacy-import", DATABASE_NAME),
        Payload::Restore { .. } => ("restore", "restore.sqlite3"),
    };
    if staging != candidate.staging
        || owned != candidate.directory
        || owned.parent() != Some(staging.as_path())
        || owned.file_name() != Some(std::ffi::OsStr::new(&format!("{prefix}-{}", candidate.id)))
        || candidate.database != owned.join(database_name)
    {
        return Err(expired());
    }
    if let Payload::Legacy { report, .. } = &candidate.payload {
        if *report != owned.join(REPORT_NAME) {
            return Err(expired());
        }
    }
    Ok(())
}

// Pin existing ancestors without DELETE sharing while reading/checking owned bytes.
fn ancestry_guards(path: &Path) -> Result<Vec<File>> {
    directory(path, false)?;
    let mut guards = Vec::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY,
            FILE_READ_ATTRIBUTES,
        };
        let mut part = PathBuf::new();
        for component in path.components() {
            part.push(component);
            if matches!(component, Component::Prefix(_)) {
                continue;
            }
            let guard = OpenOptions::new()
                .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
                .share_mode(3)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&part)?;
            if !ordinary(&guard.metadata()?) || !guard.metadata()?.is_dir() {
                return Err(expired());
            }
            guards.push(guard);
        }
    }
    Ok(guards)
}

fn cleanup(candidate: &PreparedCandidate) -> Result<()> {
    if !exists(&candidate.directory)? {
        return Ok(());
    }
    owned_directory(candidate)?;
    let _pins = ancestry_guards(&candidate.directory)?;
    // Unexpected SQLite evidence is preserved as a complete set, never unlinked.
    if !no_sidecars(&candidate.database)? {
        return Ok(());
    }
    let mut files = vec![(candidate.database.as_path(), candidate.sha256.as_str())];
    if let Payload::Legacy { report, sha256 } = &candidate.payload {
        if !no_sidecars(report)? {
            return Ok(());
        }
        files.push((report, sha256));
    }
    for (path, hash) in files {
        if !exists(path)? {
            continue;
        }
        let metadata = fs::symlink_metadata(path)?;
        // Replaced/modified/unrecognized files are no longer ours to delete.
        if ordinary(&metadata) && metadata.is_file() && db::file_sha256(path)? == hash {
            if path == candidate.database {
                let (_guard, connection) = readonly(candidate)?;
                connection.close().map_err(|_| expired())?;
                image_unchanged(candidate)?;
            }
            fs::remove_file(path)?;
        }
    }
    // Non-recursive: unrelated files and subdirectories remain untouched.
    drop(_pins);
    match fs::remove_dir(&candidate.directory) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// The source is an already-frozen, Rust-held snapshot, never an IPC path input.
/// Each accepted attempt invalidates the previous handle before starting empty.
/// Failed attempts retain isolated diagnostics, publish no handle and are not scanned.
pub fn prepare_legacy_import(store: &mut Store, frozen_snapshot: &Path) -> Result<Candidate> {
    first_run(store)?;
    retire_previous(store, &Scope::FirstRun, frozen_snapshot)?;
    let source_filename = frozen_snapshot
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| {
            !name.is_empty() && !name.chars().any(|c| c.is_control() || "/\\:".contains(c))
        })
        .unwrap_or("legacy-snapshot.sqlite3")
        .to_owned();
    let (candidate, response) = build_legacy_import(store, frozen_snapshot, source_filename)?;
    first_run(store)?;
    if candidate.binding != store.candidate_binding {
        return Err(expired());
    }
    store.candidate = Some(candidate);
    Ok(response)
}

/// No directory creation, retirement, storage writes or password work.
/// Caller holds Store for this call, then releases it for the native picker.
#[cfg(windows)]
pub fn begin_legacy_import_selection(
    store: &Store,
    screen_language: Option<crate::dto::Language>,
) -> Result<LegacyImportSelection> {
    first_run(store)?;
    Ok(LegacyImportSelection {
        binding: store.candidate_binding,
        root: store.paths.root.clone(),
        language: crate::settings::dialog_language(store, screen_language),
    })
}

/// Caller holds Store again. The selected path is Rust-only, never a wire input.
/// Capture directories (successful or failed) remain archived parity evidence;
/// the candidate owns only its separate imported image and report.
#[cfg(windows)]
pub fn complete_legacy_import_selection(
    store: &mut Store,
    selection: LegacyImportSelection,
    selected: Option<PathBuf>,
) -> Result<Option<Candidate>> {
    if selection.binding != store.candidate_binding
        || !same_path(&selection.root, &store.paths.root)
    {
        return Err(expired());
    }
    first_run(store)?;
    let Some(selected) = selected else {
        return Ok(None);
    };
    // Check every app-local Paths field before changing candidate authority.
    restore_paths(&store.paths)
        .map_err(|_| ApiError::new("import_invalid", "Staging storage is invalid."))?;
    directory(&store.paths.root, true)?;
    let _root_pins = ancestry_guards(&store.paths.root)?;
    first_run(store)?;
    // Protect a selected old candidate/report from its own retirement cleanup.
    retire_previous(store, &Scope::FirstRun, &selected)?;
    let captured = crate::legacy_snapshot::capture(&store.paths, &selected)?;

    // capture returns closed legacy bytes WITHOUT guards. Freeze them afresh,
    // checking the returned hash before the importer opens/compares any bytes.
    // Do not call readonly(candidate)/db::validate on a legacy SQLite image.
    let _capture_pins = ancestry_guards(captured.path().parent().ok_or_else(expired)?)?;
    let mut capture_guard = read_guard(captured.path())?;
    closed_header(&mut capture_guard)?;
    let unchanged = || -> Result<()> {
        if !no_sidecars(captured.path())? || db::file_sha256(captured.path())? != captured.sha256()
        {
            return Err(expired());
        }
        Ok(())
    };
    unchanged()?;
    let (candidate, response) = build_legacy_import(
        store,
        captured.path(),
        captured.source_filename().to_owned(),
    )?;
    unchanged()?;
    first_run(store)?;
    if candidate.binding != store.candidate_binding {
        return Err(expired());
    }
    store.candidate = Some(candidate);
    Ok(Some(response))
}

// Shared frozen-input orchestration; caller has already retired the old handle.
// Return unpublished state so selection can finish its source checks first.
fn build_legacy_import(
    store: &Store,
    frozen_snapshot: &Path,
    source_filename: String,
) -> Result<(PreparedCandidate, Candidate)> {
    let root = directory(&store.paths.root, true)?;
    let staging = directory(&store.paths.staging, true)?;
    if staging != root.join("staging") {
        return Err(ApiError::new(
            "storage_error",
            "Staging storage is unavailable.",
        ));
    }
    let id = Uuid::new_v4();
    let owned = staging.join(format!("legacy-import-{id}"));
    fs::create_dir(&owned)?;
    let database = owned.join(DATABASE_NAME);
    let report = owned.join(REPORT_NAME);
    let imported = import::import_legacy(ImportRequest {
        source_snapshot: frozen_snapshot,
        staging_database: &database,
        report_path: &report,
    })?;
    let candidate = PreparedCandidate {
        id,
        binding: store.candidate_binding,
        staging,
        directory: owned,
        database: imported.database_path,
        scope: Scope::FirstRun,
        payload: Payload::Legacy {
            report: imported.report_path,
            sha256: db::file_sha256(&report)?,
        },
        identity: imported.identity,
        sha256: imported.sha256,
    };
    owned_directory(&candidate)?;
    let response = Candidate {
        candidate_id: id.to_string(),
        kind: CandidateKind::LegacyImport,
        source_filename,
        schema_version: candidate.identity.schema_version,
        backup_created_at: None,
        shop_name: None,
        time_zone: None,
        counts: imported
            .counts
            .into_iter()
            .map(|(k, v)| (k, v as u64))
            .collect(),
        anomalies: imported
            .warnings
            .into_iter()
            .map(|warning| {
                Ok(Anomaly {
                    code: warning.code,
                    entity: warning.table,
                    id: warning.id.map(Id::new).transpose()?,
                })
            })
            .collect::<Result<_>>()?,
        report_path: legacy_report(&candidate)?.0.to_string_lossy().into_owned(),
        requires_owner_login: true,
        staff_changes: None,
    };
    Ok((candidate, response))
}

#[cfg(windows)]
fn restore_paths(paths: &db::Paths) -> Result<()> {
    let owned = db::Paths::app_local(paths.root.clone());
    for (actual, expected) in [
        (&paths.database, &owned.database),
        (&paths.staging, &owned.staging),
        (&paths.backups, &owned.backups),
        (&paths.recovery, &owned.recovery),
        (&paths.logs, &owned.logs),
    ] {
        if !same_path(actual, expected) {
            return Err(ApiError::new(
                "invalid_backup",
                "Staging storage is invalid.",
            ));
        }
    }
    Ok(())
}

/// Authorize and capture only; no creation, retirement or password work.
#[cfg(windows)]
pub fn begin_restore_selection(
    store: &Store,
    session_id: Option<&str>,
    screen_language: Option<crate::dto::Language>,
) -> Result<RestoreSelection> {
    let scope = scope(store, session_id)?;
    Ok(RestoreSelection {
        binding: store.candidate_binding,
        root: store.paths.root.clone(),
        scope,
        language: crate::settings::dialog_language(store, screen_language),
    })
}

#[cfg(windows)]
pub(crate) fn list_daily_copies(
    store: &Store,
    session_id: Option<&str>,
) -> Result<Vec<crate::dto::DailyCopy>> {
    scope(store, session_id)?;
    let mut names = std::collections::HashSet::new();
    Ok(crate::restore::daily_copy_sources(&store.paths, None)?
        .into_iter()
        .map(|source| source.copy)
        .filter(|copy| names.insert(copy.name.clone()))
        .collect())
}

#[cfg(windows)]
pub(crate) fn prepare_daily_restore(
    store: &mut Store,
    session_id: Option<&str>,
    name: &str,
) -> Result<Candidate> {
    scope(store, session_id)?;
    let source = crate::restore::daily_copy_sources(&store.paths, Some(name))?
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::new("not_found", "The daily copy is unavailable."))?;
    prepare_restore_candidate(store, &source.path, session_id)
}

/// Reacquire Store and revalidate even cancellation before touching candidate state.
#[cfg(windows)]
pub fn complete_restore_selection(
    store: &mut Store,
    selection: RestoreSelection,
    selected: Option<PathBuf>,
) -> Result<Option<Candidate>> {
    if selection.binding != store.candidate_binding
        || !same_path(&selection.root, &store.paths.root)
    {
        return Err(expired());
    }
    let session_id = match &selection.scope {
        Scope::Ready { session_id, .. } => Some(session_id.to_string()),
        _ => None,
    };
    if scope(store, session_id.as_deref())? != selection.scope {
        return Err(expired());
    }
    let Some(selected) = selected else {
        return Ok(None);
    };
    // The accepted service checks exact Paths before retirement and preserves
    // selected candidate evidence. Keep its single preparation algorithm.
    prepare_restore_candidate(store, &selected, session_id.as_deref()).map(Some)
}

/// What the owner checks before replacing the shop: the backup's settings and four counts,
/// read from the closed, read-only backup image.
/// - products: every product.
/// - sales: sales that are not cancelled.
/// - open_debts: debts still owing money and not cancelled (same rule as the Debts page).
/// - users: every user.
#[cfg(windows)]
fn restore_preview(
    connection: &Connection,
) -> Result<(crate::settings::ShopSettings, BTreeMap<String, u64>)> {
    let shop = crate::settings::load(connection)?;
    let counts = connection.query_row(
        "SELECT (SELECT count(*) FROM products),
                (SELECT count(*) FROM sales WHERE is_cancelled=0),
                (SELECT count(*) FROM debts d WHERE status='open' AND remaining_balance_cents>0
                   AND NOT EXISTS(SELECT 1 FROM sales s WHERE s.id=d.sale_id AND s.is_cancelled=1)),
                (SELECT count(*) FROM users)",
        [],
        |r| {
            Ok([
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ])
        },
    )?;
    let mut named = BTreeMap::new();
    for (key, count) in ["products", "sales", "open_debts", "users"]
        .into_iter()
        .zip(counts)
    {
        named.insert(
            key.to_owned(),
            u64::try_from(count).map_err(|_| ApiError::internal())?,
        );
    }
    Ok((shop, named))
}

#[cfg(windows)]
fn restore_staff_changes(
    store: &Store,
    backup: &Connection,
) -> Result<Option<Vec<crate::dto::StaffChange>>> {
    use crate::dto::{StaffAccessChange::*, StaffChange};

    #[derive(PartialEq, Eq)]
    struct Access {
        active: bool,
        admin: bool,
        password_hash: String,
        must_change_password: bool,
    }

    fn staff(connection: &Connection) -> Result<BTreeMap<String, Access>> {
        let mut statement = connection.prepare(
            "SELECT u.username, u.is_active, (u.is_superuser OR p.role='admin'),
                    u.password_hash, p.must_change_password
             FROM users u JOIN user_profiles p ON p.user_id=u.id",
        )?;
        Ok(statement
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    Access {
                        active: row.get(1)?,
                        admin: row.get(2)?,
                        password_hash: row.get(3)?,
                        must_change_password: row.get(4)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    let Some(database) = store.database.as_ref() else {
        return Ok(None);
    };
    let live = staff(&database.connection)?;
    let saved = staff(backup)?;
    let names: std::collections::BTreeSet<_> = live.keys().chain(saved.keys()).collect();
    let mut result = Vec::new();
    for username in names {
        let changes = match (live.get(username), saved.get(username)) {
            (Some(_), None) => vec![Removed],
            (None, Some(after)) if after.active => vec![Reactivated],
            (Some(before), Some(after)) => {
                let mut changes = Vec::new();
                if before.active != after.active {
                    changes.push(if after.active {
                        Reactivated
                    } else {
                        Deactivated
                    });
                }
                if before.admin != after.admin {
                    changes.push(RoleChanged);
                }
                if before.password_hash != after.password_hash
                    || before.must_change_password != after.must_change_password
                {
                    changes.push(PasswordChanged);
                }
                changes
            }
            _ => Vec::new(),
        };
        if !changes.is_empty() {
            result.push(StaffChange {
                username: username.clone(),
                changes,
            });
        }
    }
    Ok(Some(result))
}

/// Rust-held selection only. Eligibility precedes all filesystem creation/cleanup.
/// Caller holds the Store lock; a dialog caller must also recheck its captured generation.
#[cfg(windows)]
pub fn prepare_restore_candidate(
    store: &mut Store,
    selected_backup: &Path,
    session_id: Option<&str>,
) -> Result<Candidate> {
    let expected = scope(store, session_id)?;
    // The builder requires this exact Paths shape and an existing ordinary root.
    restore_paths(&store.paths)?;
    retire_previous(store, &expected, selected_backup)?;
    directory(&store.paths.root, true)?;
    let _root_pins = ancestry_guards(&store.paths.root)?;
    let prepared = crate::restore::build_staging(&store.paths, selected_backup)?;
    let database = prepared.path().to_owned();
    let owned = database.parent().ok_or_else(expired)?.to_owned();
    let id = owned
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("restore-"))
        .and_then(|name| Uuid::parse_str(name).ok())
        .ok_or_else(expired)?;
    let mut candidate = PreparedCandidate {
        id,
        binding: store.candidate_binding,
        staging: directory(&store.paths.staging, false)?,
        directory: owned,
        database,
        scope: expected.clone(),
        payload: Payload::Restore {
            staff_changes: None,
        },
        identity: prepared.identity().clone(),
        sha256: prepared.sha256().to_owned(),
    };
    // PreparedRestore returned no guards: obtain fresh pins and validate final bytes.
    // The same read-only connection also reads the preview shown before the owner confirms.
    let (_guard, connection) = readonly(&candidate).map_err(|_| expired())?;
    let (shop, counts) = restore_preview(&connection)?;
    // The backup's own zone (not this shop's), so the restore note shows its time on the right clock.
    let time_zone = shop.clock.zone.name().to_owned();
    // A backup with no valid shop name shows none, not the default.
    let shop_name = shop.is_saved("shop_name").then_some(shop.shop_name);
    let staff_changes = restore_staff_changes(store, &connection)?;
    connection.close().map_err(|_| expired())?;
    image_unchanged(&candidate).map_err(|_| expired())?;
    if scope(store, session_id)? != expected {
        return Err(expired());
    }
    // Only the owner-login gate depends on where the restore is prepared; the date,
    // shop name and counts are shown in all three places.
    let public = !matches!(expected, Scope::Ready { .. });
    let response = Candidate {
        candidate_id: id.to_string(),
        kind: CandidateKind::BackupRestore,
        source_filename: selected_backup
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty() && !n.chars().any(|c| c.is_control() || "/\\:".contains(c)))
            .unwrap_or("backup.sqlite3")
            .to_owned(),
        schema_version: candidate.identity.schema_version,
        backup_created_at: prepared.backup_created_at().copied(),
        shop_name,
        time_zone: Some(time_zone),
        counts,
        anomalies: Vec::new(),
        report_path: String::new(),
        requires_owner_login: public,
        staff_changes: staff_changes.clone(),
    };
    candidate.payload = Payload::Restore { staff_changes };
    store.candidate = Some(candidate);
    Ok(response)
}

fn restore_held<'a>(
    store: &'a Store,
    candidate_id: &str,
    expected: &Scope,
) -> Result<&'a PreparedCandidate> {
    let candidate = held(store, candidate_id, expected)?;
    if !matches!(candidate.payload, Payload::Restore { .. }) {
        return Err(expired());
    }
    Ok(candidate)
}

/// Read-only recovery owner decision, never a login or reusable apply capability.
/// Ready callers must use their live Admin session instead of backup credentials.
#[cfg(windows)]
pub fn authorize_restore_owner(
    store: &Store,
    candidate_id: &str,
    username: Option<&str>,
    password: Option<&str>,
) -> Result<OwnerAuthorization> {
    let expected = scope(store, None)?;
    let candidate = restore_held(store, candidate_id, &expected)?;
    let (_guard, connection) = readonly(candidate).map_err(|_| expired())?;
    let decision = owner_decision(candidate, &connection, username, password);
    connection.close().map_err(|_| expired())?;
    if scope(store, None)? != expected {
        return Err(expired());
    }
    restore_held(store, candidate_id, &expected)?;
    image_unchanged(candidate).map_err(|_| expired())?;
    decision
}

/// Minimum internal Ready check for later apply. No credentials, path or durable grant.
/// Apply must obtain fresh guards and recheck under the SAME lock before storage work.
#[cfg(windows)]
pub fn revalidate_ready_restore(store: &Store, candidate_id: &str, session_id: &str) -> Result<()> {
    let expected = scope(store, Some(session_id))?;
    let candidate = restore_held(store, candidate_id, &expected)?;
    let (_guard, connection) = readonly(candidate).map_err(|_| expired())?;
    connection.close().map_err(|_| expired())?;
    if scope(store, Some(session_id))? != expected {
        return Err(expired());
    }
    restore_held(store, candidate_id, &expected)?;
    image_unchanged(candidate).map_err(|_| expired())
}

// Check the actual connection without configuring it or finishing caller work.
// Also used for an explicitly returned old connection: ownership alone is not health.
#[cfg(windows)]
fn healthy_connection(database: &db::Database, paths: &db::Paths) -> Result<()> {
    let connection = &database.connection;
    if !connection.is_autocommit() || connection.is_busy() {
        return Err(ApiError::new(
            "database_busy",
            "Storage is busy. Retry the same request.",
        ));
    }
    let invalid = || ApiError::new("recovery_required", "Storage recovery is required.");
    let filename = connection.path().ok_or_else(invalid)?;
    if !same_path(
        &Path::new(filename).canonicalize()?,
        &paths.database.canonicalize()?,
    ) || connection.is_readonly("main")?
        || connection.pragma_query_value(None, "query_only", |r| r.get::<_, i64>(0))? != 0
    {
        return Err(invalid());
    }
    let values = db::pragmas(connection)?;
    if values.foreign_keys != 1
        || values.synchronous != 3
        || values.busy_timeout != 5000
        || !(values.journal_mode.eq_ignore_ascii_case("delete")
            || values.journal_mode.eq_ignore_ascii_case("wal"))
    {
        return Err(invalid());
    }
    let attached: i64 = connection.query_row(
        "SELECT count(*) FROM pragma_database_list WHERE name NOT IN ('main','temp')",
        [],
        |r| r.get(0),
    )?;
    let temporary: i64 =
        connection.query_row("SELECT count(*) FROM sqlite_temp_schema", [], |r| r.get(0))?;
    if attached != 0
        || temporary != 0
        || db::validate(connection).map_err(|_| invalid())? != database.identity
    {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(windows)]
fn restore_recovery(store: &mut Store, error: &ApiError) {
    store.database = None;
    store.session.set(None);
    store.dataset_epoch = None;
    store.mode = Mode::Recovery(db::OpenFailure {
        reason: match error.code {
            "storage_error" | "storage_full" | "database_busy" => {
                crate::dto::RecoveryReason::StorageError
            }
            _ => crate::dto::RecoveryReason::ReplacementInterrupted,
        },
        schema_version: None,
    });
}

/// Internal restore only. Caller holds the SAME Store mutex through publication.
/// The validated scope selects fresh, healthy or opaque corrupt-file-set replacement.
#[cfg(windows)]
pub fn apply_restore(
    store: &mut Store,
    candidate_id: &str,
    session_id: Option<&str>,
    username: Option<&str>,
    password: Option<&str>,
    confirm_staff_changes: bool,
) -> Result<crate::dto::AppStatus> {
    use crate::maintenance::{self, CorruptRestoreOutcome, PreparedImage, RestoreOutcome};

    let expected = scope(store, session_id)?;
    restore_paths(&store.paths)?;
    if matches!(expected, Scope::Ready { .. }) {
        let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
        if store.dataset_epoch.as_deref() != Some(database.identity.dataset_epoch.as_str()) {
            return Err(expired());
        }
        healthy_connection(database, &store.paths)?;
    }
    let candidate = restore_held(store, candidate_id, &expected)?;
    let (_image_guard, connection) = readonly(candidate).map_err(|_| expired())?;
    if let Payload::Restore { staff_changes } = &candidate.payload {
        let current = restore_staff_changes(store, &connection)?;
        if &current != staff_changes {
            return Err(expired());
        }
        if current.is_some_and(|changes| !changes.is_empty()) && !confirm_staff_changes {
            return Err(ApiError::validation(
                "confirm_staff_changes",
                "Confirm the staff access changes before restoring.",
            ));
        }
    }
    // This is the protected decision, not the earlier read-only authorization helper.
    // Ready never reads candidate credentials as a substitute for live authority.
    let decision = if matches!(expected, Scope::FirstRun | Scope::Recovery) {
        owner_decision(candidate, &connection, username, password).map(|_| ())
    } else {
        Ok(())
    };
    connection.close().map_err(|_| expired())?;
    decision?;
    if scope(store, session_id)? != expected {
        return Err(expired());
    }
    let candidate = restore_held(store, candidate_id, &expected)?;
    image_unchanged(candidate).map_err(|_| expired())?;
    if matches!(expected, Scope::Ready { .. }) {
        healthy_connection(
            store.database.as_ref().ok_or_else(ApiError::internal)?,
            &store.paths,
        )?;
    }

    // All pre-engine refusals above preserve memory/bytes and any caller transaction.
    // Guards stay alive across every engine boundary; no replay authority survives entry.
    let candidate = store.candidate.take().ok_or_else(expired)?;
    let original = store.database.take();
    store.discarded_candidate = None;
    store.candidate_binding = Uuid::new_v4();
    store.session.set(None);
    store.dataset_epoch = None;
    store.mode = Mode::Maintenance;
    let image = PreparedImage {
        path: &candidate.database,
        identity: &candidate.identity,
        sha256: &candidate.sha256,
    };
    let outcome = match expected {
        Scope::Recovery => maintenance::prepare_corrupt_restore(&store.paths, image)
            .and_then(|prepared| maintenance::retire_corrupt_restore(&store.paths, prepared))
            .and_then(|retired| maintenance::publish_corrupt_restore(&store.paths, retired))
            .and_then(|outcome| match outcome {
                CorruptRestoreOutcome::Replaced(activated) => {
                    Ok(RestoreOutcome::Replaced(activated))
                }
                // Restored old names contain opaque evidence, never a healthy rollback.
                CorruptRestoreOutcome::RecoveryAborted { error, .. } => Err(error),
            }),
        Scope::FirstRun => maintenance::prepare_fresh(&store.paths, image)
            .and_then(|prepared| maintenance::publish_fresh(&store.paths, prepared))
            .map(RestoreOutcome::Replaced),
        Scope::Ready { .. } => {
            let Some(database) = original else {
                let error = ApiError::internal();
                restore_recovery(store, &error);
                return Err(error);
            };
            let old_identity = database.identity.clone();
            let prepared = match maintenance::prepare_healthy_restore(&store.paths, database, image)
            {
                Ok(prepared) => prepared,
                Err(failure) => {
                    // No moves occurred. Some may have changed PRAGMAs or failed close;
                    // reinstall only the same idle, configured, fully validated OLD DB.
                    if let Some(database) = failure.database {
                        if database.identity == old_identity
                            && healthy_connection(&database, &store.paths).is_ok()
                            && matches!(maintenance::unfinished_operation(&store.paths), Ok(false))
                        {
                            store.install_fresh(database);
                        } else {
                            // Entry rejected caller transactions before taking ownership.
                            // The engine cannot introduce a caller transaction; uncertain
                            // returned storage is released, never presented as Ready.
                            if let Err((connection, _)) = database.connection.close() {
                                drop(connection);
                            }
                            restore_recovery(store, &failure.error);
                        }
                    } else {
                        restore_recovery(store, &failure.error);
                    }
                    return Err(failure.error);
                }
            };
            maintenance::retire_healthy_restore(&store.paths, prepared)
                .and_then(|retired| maintenance::publish_healthy_restore(&store.paths, retired))
        }
    };
    match outcome {
        Ok(RestoreOutcome::Replaced(activated)) => {
            store.install_fresh(activated.database);
            store.status()
        }
        Ok(RestoreOutcome::RolledBack {
            database, error, ..
        }) => {
            store.install_fresh(database);
            Err(error)
        }
        Err(error) => {
            restore_recovery(store, &error);
            Err(error)
        }
    }
}

fn held<'a>(
    store: &'a Store,
    candidate_id: &str,
    expected: &Scope,
) -> Result<&'a PreparedCandidate> {
    let id = Uuid::parse_str(candidate_id).map_err(|_| expired())?;
    let candidate = store.candidate.as_ref().ok_or_else(expired)?;
    if candidate.id != id
        || candidate.binding != store.candidate_binding
        || candidate.scope != *expected
    {
        return Err(expired());
    }
    if !same_path(&store.paths.staging, &candidate.staging) {
        return Err(expired());
    }
    Ok(candidate)
}

// Windows read sharing only: deny writes and deletion for this handle's lifetime.
fn read_guard(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options
            .share_mode(1)
            .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let guard = options.open(path)?;
    if !ordinary(&guard.metadata()?) || !guard.metadata()?.is_file() {
        return Err(expired());
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(guard.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
        if info.nNumberOfLinks != 1 {
            return Err(expired());
        }
    }
    Ok(guard)
}

fn report_guard(candidate: &PreparedCandidate) -> Result<File> {
    owned_directory(candidate)?;
    let (report, _) = legacy_report(candidate)?;
    let metadata = fs::symlink_metadata(report)?;
    if !ordinary(&metadata) || !metadata.is_file() {
        return Err(expired());
    }
    let guard = read_guard(report)?;
    report_unchanged(candidate)?;
    Ok(guard)
}

fn report_unchanged(candidate: &PreparedCandidate) -> Result<()> {
    owned_directory(candidate)?;
    let (report, hash) = legacy_report(candidate)?;
    if !no_sidecars(report)? || db::file_sha256(report)? != hash {
        return Err(expired());
    }
    Ok(())
}

struct ImageGuard {
    _file: File,
    _ancestry: Vec<File>,
}

fn closed_header(guard: &mut File) -> Result<()> {
    let mut header = [0u8; 100];
    guard.read_exact(&mut header).map_err(|_| expired())?;
    let raw_page_size = u16::from_be_bytes([header[16], header[17]]);
    let page_size = if raw_page_size == 1 {
        65536
    } else {
        u64::from(raw_page_size)
    };
    let pages = u32::from_be_bytes(header[28..32].try_into().map_err(|_| expired())?);
    if &header[..16] != b"SQLite format 3\0"
        || header[18..20] != [1, 1]
        || !(512..=65536).contains(&page_size)
        || !page_size.is_power_of_two()
        || pages == 0
        || header[24..28] != header[92..96]
        || guard.metadata()?.len() != u64::from(pages) * page_size
    {
        return Err(expired());
    }
    Ok(())
}

fn image_unchanged(candidate: &PreparedCandidate) -> Result<()> {
    owned_directory(candidate)?;
    if !no_sidecars(&candidate.database)?
        || db::file_sha256(&candidate.database)? != candidate.sha256
    {
        return Err(expired());
    }
    Ok(())
}

fn readonly(candidate: &PreparedCandidate) -> Result<(ImageGuard, Connection)> {
    owned_directory(candidate)?;
    let pins = ancestry_guards(&candidate.directory)?;
    let metadata = fs::symlink_metadata(&candidate.database)?;
    if !ordinary(&metadata) || !metadata.is_file() || !no_sidecars(&candidate.database)? {
        return Err(expired());
    }
    let mut guard = read_guard(&candidate.database)?;
    closed_header(&mut guard)?;
    image_unchanged(candidate)?;
    let connection = Connection::open_with_flags(
        &candidate.database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(Duration::from_millis(5000))?;
    connection.pragma_update(None, "query_only", true)?;
    if connection.pragma_query_value(None, "query_only", |r| r.get::<_, i64>(0))? != 1
        || db::validate(&connection).map_err(|_| expired())? != candidate.identity
    {
        return Err(expired());
    }
    Ok((
        ImageGuard {
            _file: guard,
            _ancestry: pins,
        },
        connection,
    ))
}

/// Candidate owner eligibility intentionally bypasses the normal Staff/forced-change gate.
/// Missing credentials are safe failures; an existing empty legacy password may verify.
pub fn authorize_legacy_owner(
    store: &Store,
    candidate_id: &str,
    username: Option<&str>,
    password: Option<&str>,
) -> Result<OwnerAuthorization> {
    first_run(store)?;
    let candidate = held(store, candidate_id, &Scope::FirstRun)?;
    legacy_report(candidate)?;
    let (_guard, connection) = readonly(candidate).map_err(|_| expired())?;
    let _report_guard = report_guard(candidate).map_err(|_| expired())?;
    let decision = owner_decision(candidate, &connection, username, password);
    connection.close().map_err(|_| expired())?;
    held(store, candidate_id, &Scope::FirstRun)?;
    image_unchanged(candidate).map_err(|_| expired())?;
    report_unchanged(candidate).map_err(|_| expired())?;
    decision
}

fn owner_decision(
    candidate: &PreparedCandidate,
    connection: &Connection,
    username: Option<&str>,
    password: Option<&str>,
) -> Result<OwnerAuthorization> {
    let (username, password) = username.zip(password).ok_or_else(invalid_credentials)?;
    // Typed as at sign-in, so it is tidied the same way.
    let username = crate::auth::normalized_username(username);
    let owner = connection.query_row(
        "SELECT u.id,u.password_hash,u.is_active,u.is_superuser,p.role FROM users u JOIN user_profiles p ON p.user_id=u.id WHERE u.username=?1 COLLATE BINARY",
        [username], |row| Ok((row.get::<_,i64>(0)?,row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,bool>(3)?,row.get::<_,String>(4)?)),
    ).optional().map_err(|_| invalid_credentials())?.ok_or_else(invalid_credentials)?;
    if !owner.2 || !(owner.3 || owner.4 == "admin") {
        return Err(invalid_credentials());
    }
    let verified = password::verify_password(password, &owner.1);
    if !verified.verified || verified.hash_kind.is_none() {
        return Err(invalid_credentials());
    }
    Ok(OwnerAuthorization {
        candidate_id: candidate.id,
        owner_id: Id::new(owner.0).map_err(|_| invalid_credentials())?,
    })
}

/// Internal Windows activation. Caller holds the Store lock for this entire operation.
/// Pre-engine refusals retain the handle; the first engine call consumes it permanently.
#[cfg(windows)]
pub fn apply_legacy_import(
    store: &mut Store,
    candidate_id: &str,
    username: Option<&str>,
    password: Option<&str>,
) -> Result<crate::dto::AppStatus> {
    use crate::{dto::RecoveryReason, maintenance};

    first_run(store)?;
    let candidate = held(store, candidate_id, &Scope::FirstRun)?;
    legacy_report(candidate)?;
    let (_database_guard, connection) = readonly(candidate).map_err(|_| expired())?;
    let _report_guard = report_guard(candidate).map_err(|_| expired())?;
    let decision = owner_decision(candidate, &connection, username, password);
    connection.close().map_err(|_| expired())?;
    decision?;

    // Final mode/binding/closed-image/report checks remain under the same Store lock.
    first_run(store)?;
    let candidate = held(store, candidate_id, &Scope::FirstRun)?;
    if !no_sidecars(&candidate.database).map_err(|_| expired())?
        || db::file_sha256(&candidate.database).map_err(|_| expired())? != candidate.sha256
    {
        return Err(expired());
    }
    report_unchanged(candidate).map_err(|_| expired())?;

    let candidate = store.candidate.take().ok_or_else(expired)?;
    store.discarded_candidate = None;
    store.candidate_binding = Uuid::new_v4();
    store.mode = Mode::Maintenance;
    // Both immutable file guards outlive preparation AND publication. The engine
    // pins ancestry and holds/rechecks the same source hash, so no second KDF is needed.
    let attempt = (|| {
        let prepared = maintenance::prepare_fresh(
            &store.paths,
            maintenance::PreparedImage {
                path: &candidate.database,
                identity: &candidate.identity,
                sha256: &candidate.sha256,
            },
        )?;
        report_unchanged(&candidate).map_err(|_| expired())?;
        maintenance::publish_fresh(&store.paths, prepared)
    })();
    match attempt {
        Ok(activated) => {
            store.install_fresh(activated.database);
            store.status()
        }
        Err(error) => {
            // Publication may have happened. Preserve all files and let startup
            // reconciliation decide; never restore a replayable handle or retry here.
            store.database = None;
            store.session.set(None);
            store.dataset_epoch = None;
            store.mode = Mode::Recovery(db::OpenFailure {
                reason: match error.code {
                    "storage_error" | "storage_full" | "database_busy" => {
                        RecoveryReason::StorageError
                    }
                    _ => RecoveryReason::ReplacementInterrupted,
                },
                schema_version: None,
            });
            Err(error)
        }
    }
}

/// Only the current handle (or its last successful discard) in this FirstRun binding.
pub fn discard_legacy_import(store: &mut Store, candidate_id: &str) -> Result<()> {
    first_run(store)?;
    discard(store, candidate_id, Scope::FirstRun, true)
}

/// Dual-mode discard for both kinds; Ready always reloads live Admin authority.
pub fn discard_candidate(
    store: &mut Store,
    candidate_id: &str,
    session_id: Option<&str>,
) -> Result<()> {
    let expected = scope(store, session_id)?;
    discard(store, candidate_id, expected, false)
}

fn discard(
    store: &mut Store,
    candidate_id: &str,
    expected: Scope,
    legacy_only: bool,
) -> Result<()> {
    let id = Uuid::parse_str(candidate_id).map_err(|_| expired())?;
    if store.candidate.is_none() {
        if let Some(previous) = &store.discarded_candidate {
            if previous.id == id
                && previous.binding == store.candidate_binding
                && previous.scope == expected
                && (!legacy_only || previous.legacy)
            {
                return Ok(());
            }
        }
    }
    let candidate = held(store, candidate_id, &expected)?;
    let legacy = matches!(candidate.payload, Payload::Legacy { .. });
    if legacy_only && !legacy {
        return Err(expired());
    }
    cleanup(candidate)?;
    store.candidate = None;
    store.discarded_candidate = Some(DiscardedCandidate {
        id,
        binding: store.candidate_binding,
        scope: expected,
        legacy,
    });
    Ok(())
}

#[cfg(feature = "desktop")]
impl crate::state::AppState {
    #[cfg(windows)]
    pub async fn apply_restore(
        &self,
        candidate_id: String,
        session_id: Option<String>,
        username: Option<String>,
        password: Option<String>,
        confirm_staff_changes: bool,
    ) -> Result<crate::dto::AppStatus> {
        self.blocking(move |store| {
            apply_restore(
                store,
                &candidate_id,
                session_id.as_deref(),
                username.as_deref(),
                password.as_deref(),
                confirm_staff_changes,
            )
        })
        .await
    }

    #[cfg(windows)]
    pub async fn prepare_restore_candidate(
        &self,
        selected_backup: PathBuf,
        session_id: Option<String>,
    ) -> Result<Candidate> {
        self.blocking(move |store| {
            prepare_restore_candidate(store, &selected_backup, session_id.as_deref())
        })
        .await
    }

    #[cfg(windows)]
    pub async fn authorize_restore_owner(
        &self,
        candidate_id: String,
        username: Option<String>,
        password: Option<String>,
    ) -> Result<OwnerAuthorization> {
        self.blocking(move |store| {
            authorize_restore_owner(
                store,
                &candidate_id,
                username.as_deref(),
                password.as_deref(),
            )
        })
        .await
    }

    #[cfg(windows)]
    pub async fn revalidate_ready_restore(
        &self,
        candidate_id: String,
        session_id: String,
    ) -> Result<()> {
        self.blocking(move |store| revalidate_ready_restore(store, &candidate_id, &session_id))
            .await
    }

    pub async fn discard_candidate(
        &self,
        candidate_id: String,
        session_id: Option<String>,
    ) -> Result<()> {
        self.blocking(move |store| discard_candidate(store, &candidate_id, session_id.as_deref()))
            .await
    }

    /// Rust-held source only. This is not a registered Tauri command.
    pub async fn prepare_legacy_import(&self, frozen_snapshot: PathBuf) -> Result<Candidate> {
        self.blocking(move |store| prepare_legacy_import(store, &frozen_snapshot))
            .await
    }

    pub async fn authorize_legacy_owner(
        &self,
        candidate_id: String,
        username: Option<String>,
        password: Option<String>,
    ) -> Result<OwnerAuthorization> {
        self.blocking(move |store| {
            authorize_legacy_owner(
                store,
                &candidate_id,
                username.as_deref(),
                password.as_deref(),
            )
        })
        .await
    }

    #[cfg(windows)]
    pub async fn apply_legacy_import(
        &self,
        candidate_id: String,
        username: Option<String>,
        password: Option<String>,
    ) -> Result<crate::dto::AppStatus> {
        self.blocking(move |store| {
            apply_legacy_import(
                store,
                &candidate_id,
                username.as_deref(),
                password.as_deref(),
            )
        })
        .await
    }

    pub async fn discard_legacy_import(&self, candidate_id: String) -> Result<()> {
        self.blocking(move |store| discard_legacy_import(store, &candidate_id))
            .await
    }
}
