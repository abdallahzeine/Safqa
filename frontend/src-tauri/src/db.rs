use crate::{
    dto::{MAX_SAFE_ID, RecoveryReason},
    error::{ApiError, Result},
    migrations::{APPLICATION_ID, MIGRATIONS, SCHEMA_VERSION},
    time::UtcMicros,
};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct Paths {
    pub root: PathBuf,
    pub database: PathBuf,
    pub backups: PathBuf,
    pub staging: PathBuf,
    pub recovery: PathBuf,
    pub logs: PathBuf,
}
impl Paths {
    pub fn app_local(root: PathBuf) -> Self {
        let database = root.join("safqa.db");
        Self::with_database(root, database)
    }
    fn with_database(root: PathBuf, database: PathBuf) -> Self {
        Self {
            backups: root.join("backups"),
            staging: root.join("staging"),
            recovery: root.join("recovery"),
            logs: root.join("logs"),
            root,
            database,
        }
    }
    #[cfg(feature = "maintenance-cli")]
    pub fn disposable(database: PathBuf) -> Result<Self> {
        let root = database.parent().ok_or_else(ApiError::internal)?.to_owned();
        Ok(Self::with_database(root, database))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Identity {
    pub schema_version: u32,
    pub database_uuid: String,
    pub dataset_epoch: String,
    pub created_at_utc: String,
    pub origin: String,
}

#[derive(Debug)]
pub struct OpenFailure {
    pub reason: RecoveryReason,
    pub schema_version: Option<u32>,
}
impl OpenFailure {
    pub(crate) fn new(reason: RecoveryReason) -> Self {
        Self {
            reason,
            schema_version: None,
        }
    }
}
impl From<rusqlite::Error> for OpenFailure {
    fn from(error: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode;
        Self::new(match error.sqlite_error_code() {
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => {
                RecoveryReason::CorruptDatabase
            }
            _ => RecoveryReason::StorageError,
        })
    }
}
impl From<ApiError> for OpenFailure {
    fn from(_: ApiError) -> Self {
        Self::new(RecoveryReason::MigrationFailed)
    }
}
impl From<io::Error> for OpenFailure {
    fn from(_: io::Error) -> Self {
        Self::new(RecoveryReason::StorageError)
    }
}

pub struct Database {
    pub connection: Connection,
    pub identity: Identity,
}

#[derive(Debug, Serialize)]
pub struct Pragmas {
    pub foreign_keys: i64,
    pub journal_mode: String,
    pub synchronous: i64,
    pub busy_timeout: i64,
}

pub fn pragmas(connection: &Connection) -> rusqlite::Result<Pragmas> {
    Ok(Pragmas {
        foreign_keys: connection.pragma_query_value(None, "foreign_keys", |r| r.get(0))?,
        journal_mode: connection.pragma_query_value(None, "journal_mode", |r| r.get(0))?,
        synchronous: connection.pragma_query_value(None, "synchronous", |r| r.get(0))?,
        busy_timeout: connection.pragma_query_value(None, "busy_timeout", |r| r.get(0))?,
    })
}

pub(crate) fn configure(connection: &Connection) -> Result<()> {
    connection.busy_timeout(Duration::from_millis(5000))?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    connection.pragma_update(None, "journal_mode", "DELETE")?;
    connection.pragma_update(None, "synchronous", "EXTRA")?;
    let values = pragmas(connection)?;
    if values.foreign_keys != 1
        || !values.journal_mode.eq_ignore_ascii_case("delete")
        || values.synchronous != 3
        || values.busy_timeout != 5000
    {
        return Err(ApiError::new(
            "storage_error",
            "Required storage durability is unavailable.",
        ));
    }
    Ok(())
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn file_sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn sync_file(path: &Path) -> io::Result<()> {
    // Windows FlushFileBuffers requires a handle opened with write access.
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?
        .sync_all()
}

fn migration_error(version: u32) -> OpenFailure {
    OpenFailure {
        reason: RecoveryReason::MigrationFailed,
        schema_version: Some(version),
    }
}
fn corrupt(version: u32) -> OpenFailure {
    OpenFailure {
        reason: RecoveryReason::CorruptDatabase,
        schema_version: Some(version),
    }
}

fn schema(connection: &Connection) -> rusqlite::Result<Vec<(String, String, String, String)>> {
    connection.prepare("SELECT type,name,tbl_name,sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY type,name")?
        .query_map([], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?.collect()
}

fn validate_inventory() -> std::result::Result<(), OpenFailure> {
    if MIGRATIONS.len() != SCHEMA_VERSION as usize {
        return Err(migration_error(SCHEMA_VERSION));
    }
    for (index, migration) in MIGRATIONS.iter().enumerate() {
        if migration.version as usize != index + 1
            || sha256(migration.sql.as_bytes()) != migration.sha256
        {
            return Err(migration_error(SCHEMA_VERSION));
        }
    }
    Ok(())
}

fn expected_schema(
    version: u32,
) -> std::result::Result<Vec<(String, String, String, String)>, OpenFailure> {
    let expected = Connection::open_in_memory()?;
    for migration in MIGRATIONS.iter().filter(|m| m.version <= version) {
        if sha256(migration.sql.as_bytes()) != migration.sha256 {
            return Err(migration_error(version));
        }
        expected.execute_batch(migration.sql)?;
    }
    Ok(schema(&expected)?)
}

const ID_TABLES: &[(&str, u32)] = &[
    ("users", 1),
    ("user_profiles", 1),
    ("products", 1),
    ("product_variants", 1),
    ("sales", 1),
    ("sale_items", 1),
    ("sale_returns", 4),
    ("customers", 5),
    ("debts", 1),
    ("debt_payments", 1),
    ("sale_payments", 1),
    ("register_sessions", 1),
    ("register_movements", 1),
    ("audit_log", 1),
    ("settings", 1),
];

/// How much of the file a check reads. `Full` also runs `integrity_check` and
/// `foreign_key_check`, which read every page. `Light` runs everything else: application id,
/// schema version and text, applied migrations, identity.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Depth {
    Full,
    Light,
}

/// The full check of a file: every page, then the light checks.
pub fn validate(connection: &Connection) -> std::result::Result<Identity, OpenFailure> {
    validate_at(connection, Depth::Full)
}

/// The light checks alone, for a file that a full check has already proven in this same run.
pub(crate) fn validate_light(
    connection: &Connection,
) -> std::result::Result<Identity, OpenFailure> {
    validate_at(connection, Depth::Light)
}

pub(crate) fn validate_at(
    connection: &Connection,
    depth: Depth,
) -> std::result::Result<Identity, OpenFailure> {
    let started = Instant::now();
    let mut pragmas = Duration::ZERO;
    let result = validate_checked(connection, depth, &mut pragmas);
    record_check(connection, depth, started.elapsed(), pragmas);
    result
}

fn validate_checked(
    connection: &Connection,
    depth: Depth,
    pragmas: &mut Duration,
) -> std::result::Result<Identity, OpenFailure> {
    validate_inventory()?;
    if connection.is_autocommit() {
        let transaction =
            rusqlite::Transaction::new_unchecked(connection, TransactionBehavior::Deferred)?;
        let identity = validate_snapshot(&transaction, depth, pragmas)?;
        transaction.commit()?;
        Ok(identity)
    } else {
        validate_snapshot(connection, depth, pragmas)
    }
}

/// One whole-database check, as the test support below reports it.
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct CheckRun {
    pub file: PathBuf,
    pub full: bool,
    /// The whole check.
    pub took: Duration,
    /// The part of it that was `integrity_check` and `foreign_key_check`. Zero for a light check.
    pub pragmas: Duration,
}

thread_local! {
    static CHECK_LOG: RefCell<Option<Vec<CheckRun>>> = const { RefCell::new(None) };
}

fn record_check(connection: &Connection, depth: Depth, took: Duration, pragmas: Duration) {
    CHECK_LOG.with(|log| {
        if let Some(runs) = log.borrow_mut().as_mut() {
            runs.push(CheckRun {
                file: connection.path().map(PathBuf::from).unwrap_or_default(),
                full: depth == Depth::Full,
                took,
                pragmas,
            });
        }
    });
}

/// Test support: from now on this thread keeps a list of the checks it runs.
#[doc(hidden)]
pub fn watch_checks() {
    CHECK_LOG.with(|log| *log.borrow_mut() = Some(Vec::new()));
}

/// Test support: the checks this thread ran since `watch_checks` or the last call, in order.
#[doc(hidden)]
pub fn take_checks() -> Vec<CheckRun> {
    CHECK_LOG.with(|log| log.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default())
}

fn validate_snapshot(
    connection: &Connection,
    depth: Depth,
    pragmas: &mut Duration,
) -> std::result::Result<Identity, OpenFailure> {
    let raw_version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let version = u32::try_from(raw_version)
        .map_err(|_| OpenFailure::new(RecoveryReason::CorruptDatabase))?;
    validate_version(connection, version, depth, pragmas).map_err(|mut failure| {
        failure.schema_version = Some(version);
        failure
    })
}

fn validate_version(
    connection: &Connection,
    version: u32,
    depth: Depth,
    pragmas: &mut Duration,
) -> std::result::Result<Identity, OpenFailure> {
    let app_id: i64 = connection.pragma_query_value(None, "application_id", |r| r.get(0))?;
    if app_id != APPLICATION_ID {
        return Err(corrupt(version));
    }
    if version > SCHEMA_VERSION {
        return Err(OpenFailure {
            reason: RecoveryReason::NewerSchema,
            schema_version: Some(version),
        });
    }
    if version == 0 {
        return Err(migration_error(version));
    }
    if depth == Depth::Full {
        let started = Instant::now();
        let mut integrity = connection.prepare("PRAGMA integrity_check")?;
        let messages = integrity
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        *pragmas += started.elapsed();
        if messages != ["ok"] {
            return Err(corrupt(version));
        }
    }
    if schema(connection)? != expected_schema(version)? {
        return Err(migration_error(version));
    }
    if depth == Depth::Full {
        let started = Instant::now();
        let violation = connection
            .prepare("PRAGMA foreign_key_check")?
            .query([])?
            .next()?
            .is_some();
        *pragmas += started.elapsed();
        if violation {
            return Err(corrupt(version));
        }
    }
    let applied = connection
        .prepare("SELECT version,name,sha256,applied_at FROM schema_migrations ORDER BY version")?
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if applied.len() != version as usize {
        return Err(migration_error(version));
    }
    for (row, migration) in applied.iter().zip(MIGRATIONS) {
        if row.0 != i64::from(migration.version)
            || row.1 != migration.name
            || row.2 != migration.sha256
            || UtcMicros::new(row.3).is_err()
        {
            return Err(migration_error(version));
        }
    }
    for (table, since) in ID_TABLES {
        if version < *since {
            continue;
        }
        // Identifiers come only from the embedded schema inventory.
        let invalid: bool = connection.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id < 1 OR id > ?1)"),
            [MAX_SAFE_ID],
            |r| r.get(0),
        )?;
        if invalid {
            return Err(corrupt(version));
        }
    }
    let invalid: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_sequence WHERE seq < 0 OR seq > ?1) OR EXISTS(SELECT 1 FROM sales WHERE order_number > ?1) OR EXISTS(SELECT 1 FROM audit_log WHERE entity_id > ?1)",[MAX_SAFE_ID],|r|r.get(0))?;
    if invalid {
        return Err(corrupt(version));
    }
    let meta = connection
        .prepare("SELECT key,value FROM app_meta ORDER BY key")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    let get = |key: &str| meta.get(key).cloned().ok_or_else(|| corrupt(version));
    let database_uuid = get("database_uuid")?;
    let dataset_epoch = get("dataset_epoch")?;
    for value in [&database_uuid, &dataset_epoch] {
        if !Uuid::parse_str(value)
            .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == *value)
        {
            return Err(corrupt(version));
        }
    }
    let created_at_utc = get("created_at_utc")?;
    if UtcMicros::parse(&created_at_utc)
        .and_then(UtcMicros::wire)
        .ok()
        .as_deref()
        != Some(&created_at_utc)
    {
        return Err(corrupt(version));
    }
    let origin = get("origin")?;
    match origin.as_str() {
        "fresh" => {}
        "legacy_import" => {
            let hash = get("source_sha256")?;
            if !valid_hash(&hash)
                || UtcMicros::parse(&get("import_completed_at_utc")?).is_err()
                || !safe_filename(&get("import_report_name")?)
            {
                return Err(corrupt(version));
            }
        }
        _ => return Err(corrupt(version)),
    }
    if meta
        .get("backup_created_at_utc")
        .is_some_and(|v| UtcMicros::parse(v).is_err())
    {
        return Err(corrupt(version));
    }
    #[cfg(windows)]
    if meta
        .get("order_high_water")
        .is_some_and(|value| crate::local_storage::valid_order_mark(value).is_none())
    {
        return Err(corrupt(version));
    }
    if let Some(value) = meta.get("last_daily_backup") {
        let marker: DailyMarker = serde_json::from_str(value).map_err(|_| corrupt(version))?;
        if chrono::NaiveDate::parse_from_str(&marker.shop_day, "%Y-%m-%d").is_err()
            || marker.dataset_epoch != dataset_epoch
            || !valid_hash(&marker.sha256)
            || !safe_daily_path(&marker.relative_path, &database_uuid, &dataset_epoch)
        {
            return Err(corrupt(version));
        }
    }
    Ok(Identity {
        schema_version: version,
        database_uuid,
        dataset_epoch,
        created_at_utc,
        origin,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DailyMarker {
    shop_day: String,
    dataset_epoch: String,
    relative_path: String,
    sha256: String,
    #[cfg(windows)]
    #[serde(default, rename = "fingerprint")]
    _fingerprint: Option<crate::backup::Fingerprint>,
    #[serde(default, rename = "created_at")]
    _created_at: Option<UtcMicros>,
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn safe_filename(value: &str) -> bool {
    !value.is_empty() && !value.contains(['/', '\\', ':']) && value != "." && value != ".."
}
fn safe_daily_path(value: &str, database: &str, epoch: &str) -> bool {
    let path = Path::new(value);
    if path
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return false;
    }
    let parts = path
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    parts.len() == 5
        && parts[0] == "backups"
        && parts[1] == "daily"
        && parts[2] == database
        && parts[3] == epoch
        && safe_filename(&parts[4])
        && parts[4].starts_with("auto-")
        && parts[4].ends_with(".sqlite3")
}

const SIDECAR_SUFFIXES: &[&str] = &["-journal", "-wal", "-shm"];

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn exists_no_follow(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn copy_open_file(source: &mut File, destination: &Path) -> io::Result<()> {
    if !source.metadata()?.is_file() {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    io::copy(source, &mut output)?;
    Ok(())
}

struct InspectionCopy {
    directory: PathBuf,
    database: PathBuf,
}

impl InspectionCopy {
    fn capture(path: &Path) -> io::Result<Self> {
        // Never ask SQLite to read the source: even mode=ro can create/update WAL sidecars.
        let mut source = File::open(path)?;
        let directory = std::env::temp_dir().join(format!("safqa-inspect-{}", Uuid::new_v4()));
        fs::create_dir(&directory)?;
        let copy = Self {
            database: directory.join("safqa.db"),
            directory,
        };
        copy_open_file(&mut source, &copy.database)?;
        for suffix in SIDECAR_SUFFIXES {
            match File::open(sidecar_path(path, suffix)) {
                Ok(mut source) => {
                    copy_open_file(&mut source, &sidecar_path(&copy.database, suffix))?
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(copy)
    }
}

impl Drop for InspectionCopy {
    fn drop(&mut self) {
        // Only our known temporary files; never traverse/delete source or recovery evidence.
        for suffix in SIDECAR_SUFFIXES {
            let _ = fs::remove_file(sidecar_path(&self.database, suffix));
        }
        let _ = fs::remove_file(&self.database);
        let _ = fs::remove_dir(&self.directory);
    }
}

/// Inspect a disposable copy; the source database and its complete sidecar set stay read-only.
pub fn inspect(path: &Path) -> std::result::Result<Identity, OpenFailure> {
    let copy = InspectionCopy::capture(path)?;
    // Recovery/checkpoint work, if necessary, is confined to the copy.
    let connection = Connection::open_with_flags(
        &copy.database,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(Duration::from_millis(5000))?;
    connection.pragma_update(None, "query_only", true)?;
    validate(&connection)
}

pub fn open_existing(paths: &Paths) -> std::result::Result<Database, OpenFailure> {
    open_existing_impl(paths, true)
}

#[cfg(windows)]
pub(crate) fn open_for_reconciliation(paths: &Paths) -> std::result::Result<Database, OpenFailure> {
    // Recovery may still need the exact on-disk bytes to finish writing its receipts.
    open_existing_impl(paths, false)
}

fn open_existing_impl(paths: &Paths, upgrade: bool) -> std::result::Result<Database, OpenFailure> {
    // Reject invalid/newer/mismatched databases before any persistent PRAGMA or upgrade.
    let inspected = inspect(&paths.database)?;
    let mut connection = Connection::open_with_flags(
        &paths.database,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let identity = validate_light(&connection)?;
    if identity != inspected {
        return Err(corrupt(identity.schema_version));
    }
    let upgrade = upgrade && identity.schema_version < SCHEMA_VERSION;
    if upgrade {
        // A verified, synced snapshot must exist before the first upgrade write. Failing
        // to make one is a storage problem: no migration has started.
        verified_upgrade_backup(&connection, paths).map_err(|_| OpenFailure {
            reason: RecoveryReason::StorageError,
            schema_version: Some(identity.schema_version),
        })?;
    }
    configure(&connection).map_err(|_| OpenFailure {
        reason: RecoveryReason::StorageError,
        schema_version: Some(identity.schema_version),
    })?;
    #[cfg(windows)]
    crate::search::register_sql_functions(&connection).map_err(|_| OpenFailure {
        reason: RecoveryReason::StorageError,
        schema_version: Some(identity.schema_version),
    })?;
    if upgrade {
        migrate(&mut connection, &identity)?;
    }
    // A migration rewrote the file, so nothing before it proves the file as it is now.
    let identity = if upgrade {
        validate(&connection)?
    } else {
        validate_light(&connection)?
    };
    Ok(Database {
        connection,
        identity,
    })
}

fn migrate(connection: &mut Connection, previous: &Identity) -> Result<()> {
    validate_inventory().map_err(|_| ApiError::internal())?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for migration in MIGRATIONS
        .iter()
        .filter(|m| m.version > previous.schema_version)
    {
        if sha256(migration.sql.as_bytes()) != migration.sha256 {
            return Err(ApiError::internal());
        }
        transaction.execute_batch(migration.sql)?;
        transaction.execute(
            "INSERT INTO schema_migrations(version,name,sha256,applied_at) VALUES(?1,?2,?3,?4)",
            params![
                migration.version,
                migration.name,
                migration.sha256,
                UtcMicros::now().value()
            ],
        )?;
    }
    transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
    transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    let identity = validate(&transaction).map_err(|_| ApiError::internal())?;
    if identity.database_uuid != previous.database_uuid
        || identity.dataset_epoch != previous.dataset_epoch
        || identity.created_at_utc != previous.created_at_utc
        || identity.origin != previous.origin
    {
        return Err(ApiError::internal());
    }
    transaction.commit()?;
    Ok(())
}

fn verified_upgrade_backup(source: &Connection, paths: &Paths) -> Result<()> {
    let source_snapshot = source.unchecked_transaction()?;
    let source_identity = validate(&source_snapshot)
        .map_err(|_| ApiError::new("invalid_backup", "Upgrade source validation failed."))?;
    let directory = paths.backups.join("pre-upgrade");
    fs::create_dir_all(&directory)?;
    #[cfg(windows)]
    crate::local_storage::require_space(
        &directory,
        crate::local_storage::database_bytes(&source_snapshot)?.saturating_add(65536),
    )?;
    let path = directory.join(format!("pre-upgrade-{}.sqlite3", Uuid::new_v4()));
    // Built under temporary names, so a final name only ever holds a verified copy.
    let pending = path.with_extension("sqlite3.pending");
    let hash = path.with_extension("sha256");
    let pending_hash = path.with_extension("sha256.pending");
    let published = write_upgrade_backup(
        &source_snapshot,
        &source_identity,
        &pending,
        &pending_hash,
        paths,
    )
    .and_then(|()| {
        move_absent(&pending_hash, &hash)?;
        // The copy itself goes last: once it has its name, the backup is complete.
        move_absent(&pending, &path).inspect_err(|_| {
            let _ = fs::remove_file(&hash);
        })
    });
    if published.is_err() {
        let _ = fs::remove_file(&pending_hash);
        for suffix in SIDECAR_SUFFIXES {
            let _ = fs::remove_file(sidecar_path(&pending, suffix));
        }
        let _ = fs::remove_file(&pending);
    }
    published?;
    source_snapshot.commit()?;
    Ok(())
}

// A move that never replaces an existing file.
#[cfg(windows)]
use crate::maintenance::move_absent;
#[cfg(not(windows))]
fn move_absent(source: &Path, destination: &Path) -> Result<()> {
    fs::hard_link(source, destination)?;
    fs::remove_file(source)?;
    Ok(())
}

fn write_upgrade_backup(
    source_snapshot: &Connection,
    source_identity: &Identity,
    path: &Path,
    hash_path: &Path,
    _paths: &Paths,
) -> Result<()> {
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.sync_all()?;
    drop(file);
    let mut destination = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    rusqlite::backup::Backup::new(source_snapshot, &mut destination)?.run_to_completion(
        128,
        Duration::from_millis(10),
        None,
    )?;
    if validate(&destination)
        .map_err(|_| ApiError::new("invalid_backup", "Upgrade backup validation failed."))?
        != *source_identity
    {
        return Err(ApiError::new(
            "invalid_backup",
            "Upgrade backup identity differs.",
        ));
    }
    verify_backup_contents(source_snapshot, &destination)?;
    configure(&destination)?;
    let transaction = destination.transaction_with_behavior(TransactionBehavior::Immediate)?;
    #[cfg(windows)]
    crate::local_storage::carry_order_mark(
        &transaction,
        crate::local_storage::order_mark(_paths, source_snapshot)?,
    )?;
    transaction.execute("INSERT INTO app_meta(key,value) VALUES('backup_created_at_utc',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[UtcMicros::now().wire()?])?;
    validate(&transaction)
        .map_err(|_| ApiError::new("invalid_backup", "Upgrade backup validation failed."))?;
    transaction.commit()?;
    destination.close().map_err(|(_, e)| ApiError::from(e))?;
    sync_file(path)?;
    if inspect(path)
        .map_err(|_| ApiError::new("invalid_backup", "Upgrade backup validation failed."))?
        != *source_identity
    {
        return Err(ApiError::new(
            "invalid_backup",
            "Upgrade backup identity differs.",
        ));
    }
    // Keep hash evidence next to the immutable pre-upgrade snapshot.
    let mut evidence = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(hash_path)?;
    evidence.write_all(file_sha256(path)?.as_bytes())?;
    evidence.sync_all()?;
    drop(evidence);
    let expected_hash = fs::read_to_string(hash_path)?;
    if file_sha256(path)? != expected_hash {
        return Err(ApiError::new(
            "invalid_backup",
            "Upgrade backup hash differs.",
        ));
    }
    Ok(())
}

pub(crate) fn verify_backup_contents(source: &Connection, destination: &Connection) -> Result<()> {
    // Include sqlite_sequence so empty-table high-water marks are verified too.
    let tables = source
        .prepare("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for table in tables {
        let query = format!("SELECT * FROM \"{}\"", table.replace('"', "\"\""));
        let column_count = source.prepare(&query)?.column_count();
        let order = (1..=column_count)
            .map(|index| index.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let query = format!("{query} ORDER BY {order}");
        let mut original = source.prepare(&query)?;
        let mut copied = destination.prepare(&query)?;
        let mut original_rows = original.query([])?;
        let mut copied_rows = copied.query([])?;
        loop {
            match (original_rows.next()?, copied_rows.next()?) {
                (None, None) => break,
                (Some(original), Some(copied)) => {
                    for index in 0..column_count {
                        if original.get::<_, rusqlite::types::Value>(index)?
                            != copied.get::<_, rusqlite::types::Value>(index)?
                        {
                            return Err(ApiError::new(
                                "invalid_backup",
                                "Upgrade backup data differs.",
                            ));
                        }
                    }
                }
                _ => {
                    return Err(ApiError::new(
                        "invalid_backup",
                        "Upgrade backup data differs.",
                    ));
                }
            }
        }
    }
    Ok(())
}

// Caller is the feature-gated maintenance CLI, with a checked disposable path.
#[cfg(feature = "maintenance-cli")]
pub fn initialize_disposable(path: &Path) -> Result<Identity> {
    validate_inventory().map_err(|_| ApiError::internal())?;
    for suffix in SIDECAR_SUFFIXES {
        if exists_no_follow(&sidecar_path(path, suffix))? {
            return Err(ApiError::new(
                "storage_error",
                "Storage recovery evidence already exists.",
            ));
        }
    }
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.sync_all()?;
    drop(file);
    let mut connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    configure(&connection)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for migration in MIGRATIONS {
        if sha256(migration.sql.as_bytes()) != migration.sha256 {
            return Err(ApiError::internal());
        }
        transaction.execute_batch(migration.sql)?;
        transaction.execute(
            "INSERT INTO schema_migrations(version,name,sha256,applied_at) VALUES(?1,?2,?3,?4)",
            params![
                migration.version,
                migration.name,
                migration.sha256,
                UtcMicros::now().value()
            ],
        )?;
    }
    for (key, value) in [
        ("database_uuid", Uuid::new_v4().to_string()),
        ("dataset_epoch", Uuid::new_v4().to_string()),
        ("created_at_utc", UtcMicros::now().wire()?),
        ("origin", "fresh".into()),
    ] {
        transaction.execute(
            "INSERT INTO app_meta(key,value) VALUES(?1,?2)",
            params![key, value],
        )?;
    }
    transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
    transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    let identity = validate(&transaction).map_err(|_| ApiError::internal())?;
    transaction.commit()?;
    connection.close().map_err(|(_, e)| ApiError::from(e))?;
    sync_file(path)?;
    Ok(identity)
}

pub fn replacement_pending(paths: &Paths) -> Result<bool> {
    match fs::symlink_metadata(&paths.database) {
        Ok(metadata) if !metadata.file_type().is_file() => return Ok(true),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            for suffix in SIDECAR_SUFFIXES {
                if exists_no_follow(&sidecar_path(&paths.database, suffix))? {
                    return Ok(true);
                }
            }
        }
        Err(error) => return Err(error.into()),
    }
    match fs::symlink_metadata(&paths.recovery) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
        Ok(metadata) if !metadata.file_type().is_dir() => Ok(true),
        // A phase label alone never proves which file set is safe. The later maintenance
        // owner must verify hashes/identity before retiring even complete/aborted evidence.
        Ok(_) => fs::read_dir(&paths.recovery)?
            .next()
            .transpose()
            .map(|entry| entry.is_some())
            .map_err(Into::into),
    }
}

#[cfg(feature = "maintenance-cli")]
pub fn inspection_json(database: &Database) -> Result<serde_json::Value> {
    let identity = validate(&database.connection)
        .map_err(|_| ApiError::new("recovery_required", "Storage recovery is required."))?;
    if identity != database.identity {
        return Err(ApiError::new(
            "recovery_required",
            "Storage recovery is required.",
        ));
    }
    let tables = database
        .connection
        .prepare("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let indexes = database
        .connection
        .prepare("SELECT name FROM sqlite_schema WHERE type='index' ORDER BY name")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(
        serde_json::json!({"identity":database.identity,"pragmas":pragmas(&database.connection)?,"tables":tables,"indexes":indexes,"integrity":"ok","foreign_key_violations":0,"migration_hashes":MIGRATIONS.iter().map(|m|serde_json::json!({"version":m.version,"name":m.name,"sha256":m.sha256})).collect::<Vec<_>>() }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_connection() -> Connection {
        let connection = Connection::open_in_memory().expect("in-memory db");
        for migration in MIGRATIONS {
            connection.execute_batch(migration.sql).expect("migration");
            connection
                .execute(
                    "INSERT INTO schema_migrations(version,name,sha256,applied_at) VALUES(?1,?2,?3,?4)",
                    params![
                        migration.version,
                        migration.name,
                        migration.sha256,
                        UtcMicros::now().value()
                    ],
                )
                .expect("record migration");
        }
        for (key, value) in [
            ("database_uuid", Uuid::new_v4().to_string()),
            ("dataset_epoch", Uuid::new_v4().to_string()),
            ("created_at_utc", UtcMicros::now().wire().expect("wire time")),
            ("origin", "fresh".into()),
        ] {
            connection
                .execute("INSERT INTO app_meta(key,value) VALUES(?1,?2)", params![key, value])
                .expect("app_meta");
        }
        connection
            .pragma_update(None, "application_id", APPLICATION_ID)
            .expect("application_id");
        connection
            .pragma_update(None, "user_version", SCHEMA_VERSION)
            .expect("user_version");
        connection
    }

    #[test]
    fn validate_light_rejects_out_of_range_ids_in_customers_and_sale_returns() {
        for (table, bad_id) in [
            ("customers", 0i64),
            ("customers", MAX_SAFE_ID + 1),
            ("sale_returns", 0i64),
            ("sale_returns", MAX_SAFE_ID + 1),
        ] {
            let connection = fresh_connection();
            connection
                .pragma_update(None, "ignore_check_constraints", "ON")
                .expect("disable check constraints");
            match table {
                "customers" => {
                    connection
                        .execute(
                            "INSERT INTO customers(id, name) VALUES(?1, 'Bad')",
                            [bad_id],
                        )
                        .expect("insert bad customer id");
                }
                "sale_returns" => {
                    connection
                        .execute_batch(
                            "INSERT INTO users(id, username, password_hash, is_staff, is_active, is_superuser, date_joined)
                             VALUES(1, 'owner', 'hash', 1, 1, 1, 1000);
                             INSERT INTO sales(id, order_number, occurred_at, total_cents, status, method,
                                 amount_paid_cents, remaining_cents, created_by, is_cancelled)
                             VALUES(1, 1, 1000, 0, 'paid', 'cash', 0, 0, 1, 0);",
                        )
                        .expect("seed user and sale");
                    connection
                        .execute(
                            "INSERT INTO sale_returns(id, sale_id, is_cancel, value_cents, debt_reduced_cents,
                                 cash_cents, card_cents, other_cents, drawer_cash_cents, reason, actor_id,
                                 occurred_at, client_reference)
                             VALUES(?1, 1, 0, 0, 0, 0, 0, 0, 0, 'Bad', 1, 1000, 'bad-return-ref')",
                            [bad_id],
                        )
                        .expect("insert bad sale_return id");
                }
                _ => unreachable!(),
            }
            connection
                .pragma_update(None, "ignore_check_constraints", "OFF")
                .expect("enable check constraints");

            let Err(failure) = validate_light(&connection) else {
                panic!("{table} id {bad_id} must fail validate_light");
            };
            assert_eq!(failure.reason, RecoveryReason::CorruptDatabase);
        }
    }
}
