//! Internal new-shop preparation and Windows activation. No public commands.
//! Blocking callers hold the Store lock throughout setup, including password work.
#![cfg(windows)]

use crate::{
    auth::normalized_username,
    db::{self, Identity, Paths},
    dto::{Language, RecoveryReason, SetupCreate, SetupCreated},
    error::{ApiError, Result},
    maintenance,
    migrations::{APPLICATION_ID, MIGRATIONS, SCHEMA_VERSION},
    password, recovery,
    state::{Mode, Store},
    time::UtcMicros,
};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Component, Path, PathBuf, Prefix},
};
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
    FILE_SHARE_WRITE, GetDriveTypeW, GetFileInformationByHandle,
};

const SIDECARS: &[&str] = &["-journal", "-wal", "-shm"];

/// Rust-held preparation evidence, not authorization. Never serialize to IPC.
/// Future activation must revalidate current paths/bytes/identity under the Store lock.
pub struct PreparedSetup {
    path: PathBuf,
    identity: Identity,
    sha256: String,
}

impl PreparedSetup {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn identity(&self) -> &Identity {
        &self.identity
    }
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

fn unsafe_storage() -> ApiError {
    ApiError::new("recovery_required", "Storage recovery is required.")
}

fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn no_sidecars(path: &Path) -> Result<()> {
    for suffix in SIDECARS {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        if exists(Path::new(&name))? {
            return Err(unsafe_storage());
        }
    }
    Ok(())
}

// Same conservative Windows path policy as the accepted activation engine.
fn safe_path(path: &Path) -> Result<()> {
    if !path.is_absolute()
        || !matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    {
        return Err(unsafe_storage());
    }
    let text = path.to_str().ok_or_else(unsafe_storage)?;
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    for part in text.get(3..).ok_or_else(unsafe_storage)?.split(['/', '\\']) {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        if part.is_empty()
            || part == "."
            || part == ".."
            || part.ends_with(['.', ' '])
            || part
                .chars()
                .any(|c| c.is_control() || ":*?\"<>|~".contains(c))
            || matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit())
        {
            return Err(unsafe_storage());
        }
    }
    Ok(())
}

fn same_path(a: &Path, b: &Path) -> Result<bool> {
    let text = |path: &Path| -> Result<String> {
        let text = path.to_str().ok_or_else(unsafe_storage)?;
        Ok(text
            .strip_prefix(r"\\?\")
            .unwrap_or(text)
            .replace('/', "\\")
            .to_lowercase())
    };
    Ok(text(a)? == text(b)?)
}

fn information(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The File owns a valid handle and info is writable for this call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(unsafe_storage());
    }
    Ok(info)
}

fn pin_directory(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        // Attribute-only handles do not participate in Windows share-access
        // accounting. Directory-read access makes the deny-delete pin effective.
        .access_mode(FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    information(&file)?;
    if !file.metadata()?.is_dir() || !same_path(&path.canonicalize()?, path)? {
        return Err(unsafe_storage());
    }
    Ok(file)
}

struct Storage {
    paths: Paths,
    volume: u32,
    // Deny-delete handles keep existing ancestry and owned directories in place.
    pins: Vec<File>,
    missing: Vec<PathBuf>,
}

impl Storage {
    fn open(paths: &Paths) -> Result<Self> {
        Self::preflight(paths, false)
    }

    // Validate and pin existing ancestry without creating anything. Only the
    // integrated FirstRun caller may plan a missing root; standalone builds may not.
    fn preflight(paths: &Paths, allow_missing: bool) -> Result<Self> {
        safe_path(&paths.root)?;
        let expected = Paths::app_local(paths.root.clone());
        for (actual, expected) in [
            (&paths.database, &expected.database),
            (&paths.staging, &expected.staging),
            (&paths.recovery, &expected.recovery),
            (&paths.backups, &expected.backups),
            (&paths.logs, &expected.logs),
        ] {
            safe_path(actual)?;
            if !same_path(actual, expected)? {
                return Err(unsafe_storage());
            }
        }
        let mut drive = paths.root.components().take(2).collect::<PathBuf>();
        // DRIVE_FIXED = 3; UNC/device/mapped/removable roots are not owned storage.
        use std::os::windows::ffi::OsStrExt;
        let drive_wide = drive
            .as_mut_os_string()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        if unsafe { GetDriveTypeW(drive_wide.as_ptr()) } != 3 {
            return Err(unsafe_storage());
        }
        let mut pins = Vec::new();
        let mut missing = Vec::new();
        let mut part = PathBuf::new();
        for component in paths.root.components() {
            part.push(component);
            if matches!(component, Component::Prefix(_)) {
                continue;
            }
            if allow_missing && (!missing.is_empty() || !exists(&part)?) {
                missing.push(part.clone());
            } else {
                pins.push(pin_directory(&part)?);
            }
        }
        let volume = information(pins.last().ok_or_else(unsafe_storage)?)?.dwVolumeSerialNumber;
        for pin in &pins {
            if information(pin)?.dwVolumeSerialNumber != volume {
                return Err(unsafe_storage());
            }
        }
        let paths = if missing.is_empty() {
            Paths::app_local(paths.root.canonicalize()?)
        } else {
            paths.clone()
        };
        for directory in [&paths.staging, &paths.recovery, &paths.backups, &paths.logs] {
            if exists(directory)? {
                let pin = pin_directory(directory)?;
                if information(&pin)?.dwVolumeSerialNumber != volume {
                    return Err(unsafe_storage());
                }
                pins.push(pin);
            }
        }
        let storage = Self {
            paths,
            volume,
            pins,
            missing,
        };
        storage.absent_live()?;
        Ok(storage)
    }

    fn establish_root(&mut self) -> Result<()> {
        // Every name was validated before hashing/maintenance. Its existing
        // parent is pinned; a racing entry refuses rather than being reused.
        for directory in std::mem::take(&mut self.missing) {
            fs::create_dir(&directory)?;
            self.pin(&directory)?;
        }
        self.paths = Paths::app_local(self.paths.root.canonicalize()?);
        self.absent_live()
    }

    fn absent_live(&self) -> Result<()> {
        if exists(&self.paths.database)? {
            return Err(ApiError::new(
                "setup_already_completed",
                "Shop setup has already completed.",
            ));
        }
        no_sidecars(&self.paths.database)?;
        if db::replacement_pending(&self.paths)? {
            return Err(unsafe_storage());
        }
        Ok(())
    }

    fn pin(&mut self, path: &Path) -> Result<()> {
        let pin = pin_directory(path)?;
        if information(&pin)?.dwVolumeSerialNumber != self.volume {
            return Err(unsafe_storage());
        }
        self.pins.push(pin);
        Ok(())
    }

    fn check_file(&self, file: &File, path: &Path) -> Result<()> {
        let info = information(file)?;
        if !file.metadata()?.is_file()
            || info.nNumberOfLinks != 1
            || info.dwVolumeSerialNumber != self.volume
            || !same_path(&path.canonicalize()?, path)?
        {
            return Err(unsafe_storage());
        }
        Ok(())
    }
}

struct Input<'a> {
    username: String,
    shop_name: &'a str,
    language: &'static str,
    currency: String,
}

pub(crate) fn validated_username(username: &str) -> Result<String> {
    let username = normalized_username(username);
    if !(1..=150).contains(&username.chars().count())
        || !username
            .chars()
            .all(|character| character == ' ' || username_character(character))
    {
        return Err(ApiError::validation(
            "username",
            "Use 1 to 150 letters, numbers, spaces or @ . + - _.",
        ));
    }
    Ok(username)
}

fn validated(input: &SetupCreate) -> Result<Input<'_>> {
    let username = validated_username(&input.username)?;
    let shop_name = input.shop_name.trim();
    if !(1..=255).contains(&shop_name.chars().count()) {
        return Err(ApiError::validation(
            "shop_name",
            "Shop name must contain 1 to 255 characters.",
        ));
    }
    let currency = input.currency.trim().to_uppercase();
    if !(1..=12).contains(&currency.chars().count()) || currency.chars().any(char::is_control) {
        return Err(ApiError::validation(
            "currency",
            "Currency must contain 1 to 12 uppercase display characters.",
        ));
    }
    Ok(Input {
        username,
        shop_name,
        language: match input.language {
            Language::Ar => "ar",
            Language::En => "en",
        },
        currency,
    })
}

fn settings<'a>(input: &'a Input<'_>) -> [(&'static str, &'a str); 7] {
    [
        ("language", input.language),
        ("currency", &input.currency),
        ("shop_name", input.shop_name),
        ("receipt_header", input.shop_name),
        (
            "receipt_footer",
            if input.language == "en" {
                "Thank you"
            } else {
                "شكراً لكم"
            },
        ),
        ("paper_width", "80"),
        ("auto_print", "0"),
    ]
}

/// The owner's password hash and the recovery code's hash, both made before any storage.
struct Hashes<'a> {
    password: &'a str,
    code: &'a str,
}

fn bootstrap(
    db: &Connection,
    input: &Input<'_>,
    hashes: &Hashes<'_>,
    now: UtcMicros,
) -> Result<Identity> {
    let hash = hashes.password;
    if MIGRATIONS.len() != SCHEMA_VERSION as usize {
        return Err(ApiError::internal());
    }
    for (index, migration) in MIGRATIONS.iter().enumerate() {
        if migration.version as usize != index + 1
            || db::sha256(migration.sql.as_bytes()) != migration.sha256
        {
            return Err(ApiError::internal());
        }
        db.execute_batch(migration.sql)?;
        db.execute(
            "INSERT INTO schema_migrations(version,name,sha256,applied_at) VALUES(?1,?2,?3,?4)",
            params![
                migration.version,
                migration.name,
                migration.sha256,
                now.value()
            ],
        )?;
    }
    for (key, value) in [
        ("database_uuid", Uuid::new_v4().to_string()),
        ("dataset_epoch", Uuid::new_v4().to_string()),
        ("created_at_utc", now.wire()?),
        ("origin", "fresh".into()),
    ] {
        db.execute(
            "INSERT INTO app_meta(key,value) VALUES(?1,?2)",
            params![key, value],
        )?;
    }
    for (key, value) in settings(input) {
        db.execute(
            "INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3)",
            params![key, value, now.value()],
        )?;
    }
    db.execute("INSERT INTO users(username,password_hash,is_staff,is_active,is_superuser,date_joined,last_login) VALUES(?1,?2,0,1,0,?3,NULL)", params![input.username,hash,now.value()])?;
    let owner = db.last_insert_rowid();
    db.execute(
        "INSERT INTO user_profiles(user_id,role,must_change_password) VALUES(?1,'admin',0)",
        [owner],
    )?;
    let details =
        serde_json::json!({"username":input.username,"role":"admin","bootstrap":true}).to_string();
    db.execute("INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) VALUES(NULL,'create','user',?1,?2,?3)", params![owner,now.value(),details])?;
    recovery::store_code(db, owner, hashes.code, now.value())?;
    db.pragma_update(None, "application_id", APPLICATION_ID)?;
    db.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    validate_bootstrap(db, input, hashes, now)?;
    db::validate(db).map_err(|_| ApiError::internal())
}

fn validate_bootstrap(
    db: &Connection,
    input: &Input<'_>,
    hashes: &Hashes<'_>,
    now: UtcMicros,
) -> Result<()> {
    let hash = hashes.password;
    let valid: bool = db.query_row(
        "SELECT (SELECT count(*) FROM recovery_codes)=1 AND EXISTS(SELECT 1 FROM recovery_codes r          JOIN users u ON u.id=r.user_id WHERE r.id=1 AND u.username=?1 COLLATE BINARY          AND r.code_hash=?2 AND r.created_at=?3 AND r.failed_attempts=0 AND r.retry_at IS NULL)",
        params![input.username, hashes.code, now.value()],
        |row| row.get(0),
    )?;
    if !valid {
        return Err(ApiError::internal());
    }
    let valid: bool = db.query_row("SELECT (SELECT count(*) FROM users)=1 AND (SELECT count(*) FROM user_profiles)=1 AND (SELECT count(*) FROM settings)=7 AND (SELECT count(*) FROM audit_log)=1 AND (SELECT count(*) FROM app_meta)=4 AND EXISTS(SELECT 1 FROM users u JOIN user_profiles p ON p.user_id=u.id JOIN audit_log a ON a.entity_id=u.id WHERE u.username=?1 COLLATE BINARY AND u.password_hash=?2 AND u.first_name='' AND u.last_name='' AND u.email='' AND u.is_staff=0 AND u.is_active=1 AND u.is_superuser=0 AND u.date_joined=?3 AND u.last_login IS NULL AND p.role='admin' AND p.must_change_password=0 AND a.user_id IS NULL AND a.action='create' AND a.entity_type='user' AND a.occurred_at=?3 AND a.details_json=?4)", params![input.username,hash,now.value(),serde_json::json!({"username":input.username,"role":"admin","bootstrap":true}).to_string()], |row| row.get(0))?;
    if !valid {
        return Err(ApiError::internal());
    }
    for (key, value) in settings(input) {
        let valid: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1 AND value=?2 AND updated_at=?3)",
            params![key, value, now.value()],
            |row| row.get(0),
        )?;
        if !valid {
            return Err(ApiError::internal());
        }
    }
    for table in [
        "products",
        "product_variants",
        "sales",
        "sale_items",
        "customers",
        "debts",
        "debt_payments",
        "sale_payments",
        "register_sessions",
        "register_movements",
        "operation_receipts",
        "password_attempts",
    ] {
        let count: i64 = db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })?;
        if count != 0 {
            return Err(ApiError::internal());
        }
    }
    Ok(())
}

/// Build an independent closed image; never create/rename live names or alter Store.
/// Caller holds the Store lock, enforces FirstRun and schedules this blocking work.
/// Failures retain only isolated owned staging evidence, with no success handle.
pub fn build_staging(paths: &Paths, input: &SetupCreate) -> Result<PreparedSetup> {
    let clean = validated(input)?;
    let hash = password::hash_password(&input.password)?;
    let code_hash = recovery::hash_code(&recovery::new_code())?;
    let mut storage = Storage::open(paths)?;
    let hashes = Hashes {
        password: &hash,
        code: &code_hash,
    };
    build_validated(&mut storage, &clean, &hashes)
}

// Shared builder body: validation and the single password hash precede storage
// creation in both callers. Neither this helper nor its metadata authorizes setup.
fn build_validated(
    storage: &mut Storage,
    clean: &Input<'_>,
    hashes: &Hashes<'_>,
) -> Result<PreparedSetup> {
    let staging = storage.paths.staging.clone();
    if !exists(&staging)? {
        fs::create_dir(&staging)?;
        storage.pin(&staging)?;
    }
    let directory = staging.join(format!("new-shop-{}", Uuid::new_v4()));
    fs::create_dir(&directory)?;
    storage.pin(&directory)?;
    let path = directory.join("setup.sqlite3");
    no_sidecars(&path)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&path)?;
    storage.check_file(&file, &path)?;
    let mut connection = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    // Explicit close on success AND ordinary transaction/validation failure.
    let built: Result<(Identity, UtcMicros)> = (|| {
        db::configure(&connection)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = UtcMicros::now();
        let identity = bootstrap(&transaction, clean, hashes, now)?;
        storage.absent_live()?;
        transaction.commit()?;
        Ok((identity, now))
    })();
    let closed = connection
        .close()
        .map_err(|(_, error)| ApiError::from(error));
    let (identity, now) = built?;
    closed?;
    no_sidecars(&path)?;
    storage.check_file(&file, &path)?;
    file.sync_all()?;
    drop(file);
    // Freeze the closed bytes while final full validation and hashing run.
    let frozen = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&path)?;
    storage.check_file(&frozen, &path)?;
    let connection = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let checked = (|| {
        db::configure(&connection)?;
        connection.pragma_update(None, "query_only", true)?;
        let current = db::validate(&connection).map_err(|_| ApiError::internal())?;
        if current != identity {
            return Err(ApiError::internal());
        }
        validate_bootstrap(&connection, clean, hashes, now)
    })();
    let closed = connection
        .close()
        .map_err(|(_, error)| ApiError::from(error));
    checked?;
    closed?;
    no_sidecars(&path)?;
    storage.absent_live()?;
    let sha256 = db::file_sha256(&path)?;
    Ok(PreparedSetup {
        path,
        identity,
        sha256,
    })
}

fn empty_store(store: &Store) -> Result<()> {
    if store.database.is_some() || store.session.get().is_some() || store.dataset_epoch.is_some() {
        return Err(unsafe_storage());
    }
    if store.candidate.is_some() {
        return Err(ApiError::validation(
            "input",
            "Discard the prepared import before creating a new shop.",
        ));
    }
    Ok(())
}

fn first_run(store: &Store) -> Result<()> {
    match store.mode {
        Mode::FirstRun => empty_store(store),
        Mode::Ready => Err(ApiError::new(
            "setup_already_completed",
            "Shop setup has already completed.",
        )),
        Mode::Maintenance => Err(ApiError::new(
            "maintenance_in_progress",
            "Storage maintenance is in progress.",
        )),
        Mode::Recovery(_) => Err(unsafe_storage()),
    }
}

fn activation_boundary(store: &Store, binding: Uuid, storage: &Storage) -> Result<()> {
    if !matches!(store.mode, Mode::Maintenance) || store.candidate_binding != binding {
        return Err(unsafe_storage());
    }
    empty_store(store)?;
    storage.absent_live()
}

fn failed_setup(store: &mut Store, error: &ApiError) {
    store.database = None;
    store.session.set(None);
    store.dataset_epoch = None;
    store.candidate = None;
    store.discarded_candidate = None;
    store.candidate_binding = Uuid::new_v4();
    store.mode = Mode::Recovery(db::OpenFailure {
        reason: match error.code {
            "storage_error" | "storage_full" | "database_busy" => RecoveryReason::StorageError,
            _ => RecoveryReason::ReplacementInterrupted,
        },
        schema_version: None,
    });
}

/// Internal Windows setup. Caller owns the Store lock, single-instance exclusion
/// and app-local ACLs. Ready is storage availability; normal login follows.
pub fn setup_create(store: &mut Store, input: &SetupCreate) -> Result<SetupCreated> {
    first_run(store)?;
    let clean = validated(input)?;
    let binding = store.candidate_binding;
    let mut storage = Storage::preflight(&store.paths, true)?;
    let hash = password::hash_password(&input.password)?;
    let recovery_code = recovery::new_code();
    let code_hash = recovery::hash_code(&recovery_code)?;
    first_run(store)?;
    storage.absent_live()?;

    // No filesystem creation or Store mutation above this boundary. The same
    // lock and deny-delete ancestry pins remain held through publication.
    store.mode = Mode::Maintenance;
    let built = (|| {
        storage.establish_root()?;
        let hashes = Hashes {
            password: &hash,
            code: &code_hash,
        };
        build_validated(&mut storage, &clean, &hashes)
    })();
    drop(hash);
    let image = match built {
        Ok(image) => image,
        Err(error) => {
            // The builder never publishes or creates recovery evidence. A fresh
            // noncreating path/evidence check can justify returning to FirstRun,
            // even with isolated failed staging bytes. Uncertainty stays Recovery.
            if activation_boundary(store, binding, &storage).is_ok()
                && Storage::preflight(&store.paths, true).is_ok()
            {
                store.mode = Mode::FirstRun;
            } else {
                failed_setup(store, &error);
            }
            return Err(error);
        }
    };
    let attempt = (|| {
        activation_boundary(store, binding, &storage)?;
        let prepared = maintenance::prepare_fresh(
            &store.paths,
            maintenance::PreparedImage {
                path: image.path(),
                identity: image.identity(),
                sha256: image.sha256(),
            },
        )?;
        // Recovery evidence now belongs to the engine. Its publication rechecks
        // the pinned source, identity, paths, live names and manifest itself.
        if !matches!(store.mode, Mode::Maintenance) || store.candidate_binding != binding {
            return Err(unsafe_storage());
        }
        empty_store(store)?;
        maintenance::publish_fresh(&store.paths, prepared)
    })();
    match attempt {
        Ok(activated) => {
            store.install_fresh(activated.database);
            Ok(SetupCreated {
                status: store.status()?,
                recovery_code,
            })
        }
        Err(error) => {
            // A move may have happened. Never retry publication, restore a token,
            // delete evidence or infer success here; recovery_retry reconciles.
            failed_setup(store, &error);
            Err(error)
        }
    }
}

#[cfg(feature = "desktop")]
impl crate::state::AppState {
    /// Owned credentials enter the existing blocking worker and Store mutex.
    /// This method is not a registered Tauri command.
    pub async fn setup_create(&self, input: SetupCreate) -> Result<SetupCreated> {
        self.blocking(move |store| setup_create(store, &input))
            .await
    }
}

fn username_character(character: char) -> bool {
    if "@.+-_".contains(character) {
        return true;
    }
    let code = character as u32;
    USERNAME_ALNUM
        .binary_search_by(|&(first, last)| {
            if last < code {
                std::cmp::Ordering::Less
            } else if first > code {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

// Generated Unicode 15.0 L*/N* ranges (Python 3.12 unicodedata), not Alphabetic.
// Django's Unicode \w is these categories plus underscore. No normalization.
#[rustfmt::skip]
const USERNAME_ALNUM: &[(u32,u32)] = &[
    (0x30,0x39), (0x41,0x5A), (0x61,0x7A), (0xAA,0xAA), (0xB2,0xB3),
    (0xB5,0xB5), (0xB9,0xBA), (0xBC,0xBE), (0xC0,0xD6), (0xD8,0xF6),
    (0xF8,0x2C1), (0x2C6,0x2D1), (0x2E0,0x2E4), (0x2EC,0x2EC), (0x2EE,0x2EE),
    (0x370,0x374), (0x376,0x377), (0x37A,0x37D), (0x37F,0x37F), (0x386,0x386),
    (0x388,0x38A), (0x38C,0x38C), (0x38E,0x3A1), (0x3A3,0x3F5), (0x3F7,0x481),
    (0x48A,0x52F), (0x531,0x556), (0x559,0x559), (0x560,0x588), (0x5D0,0x5EA),
    (0x5EF,0x5F2), (0x620,0x64A), (0x660,0x669), (0x66E,0x66F), (0x671,0x6D3),
    (0x6D5,0x6D5), (0x6E5,0x6E6), (0x6EE,0x6FC), (0x6FF,0x6FF), (0x710,0x710),
    (0x712,0x72F), (0x74D,0x7A5), (0x7B1,0x7B1), (0x7C0,0x7EA), (0x7F4,0x7F5),
    (0x7FA,0x7FA), (0x800,0x815), (0x81A,0x81A), (0x824,0x824), (0x828,0x828),
    (0x840,0x858), (0x860,0x86A), (0x870,0x887), (0x889,0x88E), (0x8A0,0x8C9),
    (0x904,0x939), (0x93D,0x93D), (0x950,0x950), (0x958,0x961), (0x966,0x96F),
    (0x971,0x980), (0x985,0x98C), (0x98F,0x990), (0x993,0x9A8), (0x9AA,0x9B0),
    (0x9B2,0x9B2), (0x9B6,0x9B9), (0x9BD,0x9BD), (0x9CE,0x9CE), (0x9DC,0x9DD),
    (0x9DF,0x9E1), (0x9E6,0x9F1), (0x9F4,0x9F9), (0x9FC,0x9FC), (0xA05,0xA0A),
    (0xA0F,0xA10), (0xA13,0xA28), (0xA2A,0xA30), (0xA32,0xA33), (0xA35,0xA36),
    (0xA38,0xA39), (0xA59,0xA5C), (0xA5E,0xA5E), (0xA66,0xA6F), (0xA72,0xA74),
    (0xA85,0xA8D), (0xA8F,0xA91), (0xA93,0xAA8), (0xAAA,0xAB0), (0xAB2,0xAB3),
    (0xAB5,0xAB9), (0xABD,0xABD), (0xAD0,0xAD0), (0xAE0,0xAE1), (0xAE6,0xAEF),
    (0xAF9,0xAF9), (0xB05,0xB0C), (0xB0F,0xB10), (0xB13,0xB28), (0xB2A,0xB30),
    (0xB32,0xB33), (0xB35,0xB39), (0xB3D,0xB3D), (0xB5C,0xB5D), (0xB5F,0xB61),
    (0xB66,0xB6F), (0xB71,0xB77), (0xB83,0xB83), (0xB85,0xB8A), (0xB8E,0xB90),
    (0xB92,0xB95), (0xB99,0xB9A), (0xB9C,0xB9C), (0xB9E,0xB9F), (0xBA3,0xBA4),
    (0xBA8,0xBAA), (0xBAE,0xBB9), (0xBD0,0xBD0), (0xBE6,0xBF2), (0xC05,0xC0C),
    (0xC0E,0xC10), (0xC12,0xC28), (0xC2A,0xC39), (0xC3D,0xC3D), (0xC58,0xC5A),
    (0xC5D,0xC5D), (0xC60,0xC61), (0xC66,0xC6F), (0xC78,0xC7E), (0xC80,0xC80),
    (0xC85,0xC8C), (0xC8E,0xC90), (0xC92,0xCA8), (0xCAA,0xCB3), (0xCB5,0xCB9),
    (0xCBD,0xCBD), (0xCDD,0xCDE), (0xCE0,0xCE1), (0xCE6,0xCEF), (0xCF1,0xCF2),
    (0xD04,0xD0C), (0xD0E,0xD10), (0xD12,0xD3A), (0xD3D,0xD3D), (0xD4E,0xD4E),
    (0xD54,0xD56), (0xD58,0xD61), (0xD66,0xD78), (0xD7A,0xD7F), (0xD85,0xD96),
    (0xD9A,0xDB1), (0xDB3,0xDBB), (0xDBD,0xDBD), (0xDC0,0xDC6), (0xDE6,0xDEF),
    (0xE01,0xE30), (0xE32,0xE33), (0xE40,0xE46), (0xE50,0xE59), (0xE81,0xE82),
    (0xE84,0xE84), (0xE86,0xE8A), (0xE8C,0xEA3), (0xEA5,0xEA5), (0xEA7,0xEB0),
    (0xEB2,0xEB3), (0xEBD,0xEBD), (0xEC0,0xEC4), (0xEC6,0xEC6), (0xED0,0xED9),
    (0xEDC,0xEDF), (0xF00,0xF00), (0xF20,0xF33), (0xF40,0xF47), (0xF49,0xF6C),
    (0xF88,0xF8C), (0x1000,0x102A), (0x103F,0x1049), (0x1050,0x1055), (0x105A,0x105D),
    (0x1061,0x1061), (0x1065,0x1066), (0x106E,0x1070), (0x1075,0x1081), (0x108E,0x108E),
    (0x1090,0x1099), (0x10A0,0x10C5), (0x10C7,0x10C7), (0x10CD,0x10CD), (0x10D0,0x10FA),
    (0x10FC,0x1248), (0x124A,0x124D), (0x1250,0x1256), (0x1258,0x1258), (0x125A,0x125D),
    (0x1260,0x1288), (0x128A,0x128D), (0x1290,0x12B0), (0x12B2,0x12B5), (0x12B8,0x12BE),
    (0x12C0,0x12C0), (0x12C2,0x12C5), (0x12C8,0x12D6), (0x12D8,0x1310), (0x1312,0x1315),
    (0x1318,0x135A), (0x1369,0x137C), (0x1380,0x138F), (0x13A0,0x13F5), (0x13F8,0x13FD),
    (0x1401,0x166C), (0x166F,0x167F), (0x1681,0x169A), (0x16A0,0x16EA), (0x16EE,0x16F8),
    (0x1700,0x1711), (0x171F,0x1731), (0x1740,0x1751), (0x1760,0x176C), (0x176E,0x1770),
    (0x1780,0x17B3), (0x17D7,0x17D7), (0x17DC,0x17DC), (0x17E0,0x17E9), (0x17F0,0x17F9),
    (0x1810,0x1819), (0x1820,0x1878), (0x1880,0x1884), (0x1887,0x18A8), (0x18AA,0x18AA),
    (0x18B0,0x18F5), (0x1900,0x191E), (0x1946,0x196D), (0x1970,0x1974), (0x1980,0x19AB),
    (0x19B0,0x19C9), (0x19D0,0x19DA), (0x1A00,0x1A16), (0x1A20,0x1A54), (0x1A80,0x1A89),
    (0x1A90,0x1A99), (0x1AA7,0x1AA7), (0x1B05,0x1B33), (0x1B45,0x1B4C), (0x1B50,0x1B59),
    (0x1B83,0x1BA0), (0x1BAE,0x1BE5), (0x1C00,0x1C23), (0x1C40,0x1C49), (0x1C4D,0x1C7D),
    (0x1C80,0x1C88), (0x1C90,0x1CBA), (0x1CBD,0x1CBF), (0x1CE9,0x1CEC), (0x1CEE,0x1CF3),
    (0x1CF5,0x1CF6), (0x1CFA,0x1CFA), (0x1D00,0x1DBF), (0x1E00,0x1F15), (0x1F18,0x1F1D),
    (0x1F20,0x1F45), (0x1F48,0x1F4D), (0x1F50,0x1F57), (0x1F59,0x1F59), (0x1F5B,0x1F5B),
    (0x1F5D,0x1F5D), (0x1F5F,0x1F7D), (0x1F80,0x1FB4), (0x1FB6,0x1FBC), (0x1FBE,0x1FBE),
    (0x1FC2,0x1FC4), (0x1FC6,0x1FCC), (0x1FD0,0x1FD3), (0x1FD6,0x1FDB), (0x1FE0,0x1FEC),
    (0x1FF2,0x1FF4), (0x1FF6,0x1FFC), (0x2070,0x2071), (0x2074,0x2079), (0x207F,0x2089),
    (0x2090,0x209C), (0x2102,0x2102), (0x2107,0x2107), (0x210A,0x2113), (0x2115,0x2115),
    (0x2119,0x211D), (0x2124,0x2124), (0x2126,0x2126), (0x2128,0x2128), (0x212A,0x212D),
    (0x212F,0x2139), (0x213C,0x213F), (0x2145,0x2149), (0x214E,0x214E), (0x2150,0x2189),
    (0x2460,0x249B), (0x24EA,0x24FF), (0x2776,0x2793), (0x2C00,0x2CE4), (0x2CEB,0x2CEE),
    (0x2CF2,0x2CF3), (0x2CFD,0x2CFD), (0x2D00,0x2D25), (0x2D27,0x2D27), (0x2D2D,0x2D2D),
    (0x2D30,0x2D67), (0x2D6F,0x2D6F), (0x2D80,0x2D96), (0x2DA0,0x2DA6), (0x2DA8,0x2DAE),
    (0x2DB0,0x2DB6), (0x2DB8,0x2DBE), (0x2DC0,0x2DC6), (0x2DC8,0x2DCE), (0x2DD0,0x2DD6),
    (0x2DD8,0x2DDE), (0x2E2F,0x2E2F), (0x3005,0x3007), (0x3021,0x3029), (0x3031,0x3035),
    (0x3038,0x303C), (0x3041,0x3096), (0x309D,0x309F), (0x30A1,0x30FA), (0x30FC,0x30FF),
    (0x3105,0x312F), (0x3131,0x318E), (0x3192,0x3195), (0x31A0,0x31BF), (0x31F0,0x31FF),
    (0x3220,0x3229), (0x3248,0x324F), (0x3251,0x325F), (0x3280,0x3289), (0x32B1,0x32BF),
    (0x3400,0x4DBF), (0x4E00,0xA48C), (0xA4D0,0xA4FD), (0xA500,0xA60C), (0xA610,0xA62B),
    (0xA640,0xA66E), (0xA67F,0xA69D), (0xA6A0,0xA6EF), (0xA717,0xA71F), (0xA722,0xA788),
    (0xA78B,0xA7CA), (0xA7D0,0xA7D1), (0xA7D3,0xA7D3), (0xA7D5,0xA7D9), (0xA7F2,0xA801),
    (0xA803,0xA805), (0xA807,0xA80A), (0xA80C,0xA822), (0xA830,0xA835), (0xA840,0xA873),
    (0xA882,0xA8B3), (0xA8D0,0xA8D9), (0xA8F2,0xA8F7), (0xA8FB,0xA8FB), (0xA8FD,0xA8FE),
    (0xA900,0xA925), (0xA930,0xA946), (0xA960,0xA97C), (0xA984,0xA9B2), (0xA9CF,0xA9D9),
    (0xA9E0,0xA9E4), (0xA9E6,0xA9FE), (0xAA00,0xAA28), (0xAA40,0xAA42), (0xAA44,0xAA4B),
    (0xAA50,0xAA59), (0xAA60,0xAA76), (0xAA7A,0xAA7A), (0xAA7E,0xAAAF), (0xAAB1,0xAAB1),
    (0xAAB5,0xAAB6), (0xAAB9,0xAABD), (0xAAC0,0xAAC0), (0xAAC2,0xAAC2), (0xAADB,0xAADD),
    (0xAAE0,0xAAEA), (0xAAF2,0xAAF4), (0xAB01,0xAB06), (0xAB09,0xAB0E), (0xAB11,0xAB16),
    (0xAB20,0xAB26), (0xAB28,0xAB2E), (0xAB30,0xAB5A), (0xAB5C,0xAB69), (0xAB70,0xABE2),
    (0xABF0,0xABF9), (0xAC00,0xD7A3), (0xD7B0,0xD7C6), (0xD7CB,0xD7FB), (0xF900,0xFA6D),
    (0xFA70,0xFAD9), (0xFB00,0xFB06), (0xFB13,0xFB17), (0xFB1D,0xFB1D), (0xFB1F,0xFB28),
    (0xFB2A,0xFB36), (0xFB38,0xFB3C), (0xFB3E,0xFB3E), (0xFB40,0xFB41), (0xFB43,0xFB44),
    (0xFB46,0xFBB1), (0xFBD3,0xFD3D), (0xFD50,0xFD8F), (0xFD92,0xFDC7), (0xFDF0,0xFDFB),
    (0xFE70,0xFE74), (0xFE76,0xFEFC), (0xFF10,0xFF19), (0xFF21,0xFF3A), (0xFF41,0xFF5A),
    (0xFF66,0xFFBE), (0xFFC2,0xFFC7), (0xFFCA,0xFFCF), (0xFFD2,0xFFD7), (0xFFDA,0xFFDC),
    (0x10000,0x1000B), (0x1000D,0x10026), (0x10028,0x1003A), (0x1003C,0x1003D), (0x1003F,0x1004D),
    (0x10050,0x1005D), (0x10080,0x100FA), (0x10107,0x10133), (0x10140,0x10178), (0x1018A,0x1018B),
    (0x10280,0x1029C), (0x102A0,0x102D0), (0x102E1,0x102FB), (0x10300,0x10323), (0x1032D,0x1034A),
    (0x10350,0x10375), (0x10380,0x1039D), (0x103A0,0x103C3), (0x103C8,0x103CF), (0x103D1,0x103D5),
    (0x10400,0x1049D), (0x104A0,0x104A9), (0x104B0,0x104D3), (0x104D8,0x104FB), (0x10500,0x10527),
    (0x10530,0x10563), (0x10570,0x1057A), (0x1057C,0x1058A), (0x1058C,0x10592), (0x10594,0x10595),
    (0x10597,0x105A1), (0x105A3,0x105B1), (0x105B3,0x105B9), (0x105BB,0x105BC), (0x10600,0x10736),
    (0x10740,0x10755), (0x10760,0x10767), (0x10780,0x10785), (0x10787,0x107B0), (0x107B2,0x107BA),
    (0x10800,0x10805), (0x10808,0x10808), (0x1080A,0x10835), (0x10837,0x10838), (0x1083C,0x1083C),
    (0x1083F,0x10855), (0x10858,0x10876), (0x10879,0x1089E), (0x108A7,0x108AF), (0x108E0,0x108F2),
    (0x108F4,0x108F5), (0x108FB,0x1091B), (0x10920,0x10939), (0x10980,0x109B7), (0x109BC,0x109CF),
    (0x109D2,0x10A00), (0x10A10,0x10A13), (0x10A15,0x10A17), (0x10A19,0x10A35), (0x10A40,0x10A48),
    (0x10A60,0x10A7E), (0x10A80,0x10A9F), (0x10AC0,0x10AC7), (0x10AC9,0x10AE4), (0x10AEB,0x10AEF),
    (0x10B00,0x10B35), (0x10B40,0x10B55), (0x10B58,0x10B72), (0x10B78,0x10B91), (0x10BA9,0x10BAF),
    (0x10C00,0x10C48), (0x10C80,0x10CB2), (0x10CC0,0x10CF2), (0x10CFA,0x10D23), (0x10D30,0x10D39),
    (0x10E60,0x10E7E), (0x10E80,0x10EA9), (0x10EB0,0x10EB1), (0x10F00,0x10F27), (0x10F30,0x10F45),
    (0x10F51,0x10F54), (0x10F70,0x10F81), (0x10FB0,0x10FCB), (0x10FE0,0x10FF6), (0x11003,0x11037),
    (0x11052,0x1106F), (0x11071,0x11072), (0x11075,0x11075), (0x11083,0x110AF), (0x110D0,0x110E8),
    (0x110F0,0x110F9), (0x11103,0x11126), (0x11136,0x1113F), (0x11144,0x11144), (0x11147,0x11147),
    (0x11150,0x11172), (0x11176,0x11176), (0x11183,0x111B2), (0x111C1,0x111C4), (0x111D0,0x111DA),
    (0x111DC,0x111DC), (0x111E1,0x111F4), (0x11200,0x11211), (0x11213,0x1122B), (0x1123F,0x11240),
    (0x11280,0x11286), (0x11288,0x11288), (0x1128A,0x1128D), (0x1128F,0x1129D), (0x1129F,0x112A8),
    (0x112B0,0x112DE), (0x112F0,0x112F9), (0x11305,0x1130C), (0x1130F,0x11310), (0x11313,0x11328),
    (0x1132A,0x11330), (0x11332,0x11333), (0x11335,0x11339), (0x1133D,0x1133D), (0x11350,0x11350),
    (0x1135D,0x11361), (0x11400,0x11434), (0x11447,0x1144A), (0x11450,0x11459), (0x1145F,0x11461),
    (0x11480,0x114AF), (0x114C4,0x114C5), (0x114C7,0x114C7), (0x114D0,0x114D9), (0x11580,0x115AE),
    (0x115D8,0x115DB), (0x11600,0x1162F), (0x11644,0x11644), (0x11650,0x11659), (0x11680,0x116AA),
    (0x116B8,0x116B8), (0x116C0,0x116C9), (0x11700,0x1171A), (0x11730,0x1173B), (0x11740,0x11746),
    (0x11800,0x1182B), (0x118A0,0x118F2), (0x118FF,0x11906), (0x11909,0x11909), (0x1190C,0x11913),
    (0x11915,0x11916), (0x11918,0x1192F), (0x1193F,0x1193F), (0x11941,0x11941), (0x11950,0x11959),
    (0x119A0,0x119A7), (0x119AA,0x119D0), (0x119E1,0x119E1), (0x119E3,0x119E3), (0x11A00,0x11A00),
    (0x11A0B,0x11A32), (0x11A3A,0x11A3A), (0x11A50,0x11A50), (0x11A5C,0x11A89), (0x11A9D,0x11A9D),
    (0x11AB0,0x11AF8), (0x11C00,0x11C08), (0x11C0A,0x11C2E), (0x11C40,0x11C40), (0x11C50,0x11C6C),
    (0x11C72,0x11C8F), (0x11D00,0x11D06), (0x11D08,0x11D09), (0x11D0B,0x11D30), (0x11D46,0x11D46),
    (0x11D50,0x11D59), (0x11D60,0x11D65), (0x11D67,0x11D68), (0x11D6A,0x11D89), (0x11D98,0x11D98),
    (0x11DA0,0x11DA9), (0x11EE0,0x11EF2), (0x11F02,0x11F02), (0x11F04,0x11F10), (0x11F12,0x11F33),
    (0x11F50,0x11F59), (0x11FB0,0x11FB0), (0x11FC0,0x11FD4), (0x12000,0x12399), (0x12400,0x1246E),
    (0x12480,0x12543), (0x12F90,0x12FF0), (0x13000,0x1342F), (0x13441,0x13446), (0x14400,0x14646),
    (0x16800,0x16A38), (0x16A40,0x16A5E), (0x16A60,0x16A69), (0x16A70,0x16ABE), (0x16AC0,0x16AC9),
    (0x16AD0,0x16AED), (0x16B00,0x16B2F), (0x16B40,0x16B43), (0x16B50,0x16B59), (0x16B5B,0x16B61),
    (0x16B63,0x16B77), (0x16B7D,0x16B8F), (0x16E40,0x16E96), (0x16F00,0x16F4A), (0x16F50,0x16F50),
    (0x16F93,0x16F9F), (0x16FE0,0x16FE1), (0x16FE3,0x16FE3), (0x17000,0x187F7), (0x18800,0x18CD5),
    (0x18D00,0x18D08), (0x1AFF0,0x1AFF3), (0x1AFF5,0x1AFFB), (0x1AFFD,0x1AFFE), (0x1B000,0x1B122),
    (0x1B132,0x1B132), (0x1B150,0x1B152), (0x1B155,0x1B155), (0x1B164,0x1B167), (0x1B170,0x1B2FB),
    (0x1BC00,0x1BC6A), (0x1BC70,0x1BC7C), (0x1BC80,0x1BC88), (0x1BC90,0x1BC99), (0x1D2C0,0x1D2D3),
    (0x1D2E0,0x1D2F3), (0x1D360,0x1D378), (0x1D400,0x1D454), (0x1D456,0x1D49C), (0x1D49E,0x1D49F),
    (0x1D4A2,0x1D4A2), (0x1D4A5,0x1D4A6), (0x1D4A9,0x1D4AC), (0x1D4AE,0x1D4B9), (0x1D4BB,0x1D4BB),
    (0x1D4BD,0x1D4C3), (0x1D4C5,0x1D505), (0x1D507,0x1D50A), (0x1D50D,0x1D514), (0x1D516,0x1D51C),
    (0x1D51E,0x1D539), (0x1D53B,0x1D53E), (0x1D540,0x1D544), (0x1D546,0x1D546), (0x1D54A,0x1D550),
    (0x1D552,0x1D6A5), (0x1D6A8,0x1D6C0), (0x1D6C2,0x1D6DA), (0x1D6DC,0x1D6FA), (0x1D6FC,0x1D714),
    (0x1D716,0x1D734), (0x1D736,0x1D74E), (0x1D750,0x1D76E), (0x1D770,0x1D788), (0x1D78A,0x1D7A8),
    (0x1D7AA,0x1D7C2), (0x1D7C4,0x1D7CB), (0x1D7CE,0x1D7FF), (0x1DF00,0x1DF1E), (0x1DF25,0x1DF2A),
    (0x1E030,0x1E06D), (0x1E100,0x1E12C), (0x1E137,0x1E13D), (0x1E140,0x1E149), (0x1E14E,0x1E14E),
    (0x1E290,0x1E2AD), (0x1E2C0,0x1E2EB), (0x1E2F0,0x1E2F9), (0x1E4D0,0x1E4EB), (0x1E4F0,0x1E4F9),
    (0x1E7E0,0x1E7E6), (0x1E7E8,0x1E7EB), (0x1E7ED,0x1E7EE), (0x1E7F0,0x1E7FE), (0x1E800,0x1E8C4),
    (0x1E8C7,0x1E8CF), (0x1E900,0x1E943), (0x1E94B,0x1E94B), (0x1E950,0x1E959), (0x1EC71,0x1ECAB),
    (0x1ECAD,0x1ECAF), (0x1ECB1,0x1ECB4), (0x1ED01,0x1ED2D), (0x1ED2F,0x1ED3D), (0x1EE00,0x1EE03),
    (0x1EE05,0x1EE1F), (0x1EE21,0x1EE22), (0x1EE24,0x1EE24), (0x1EE27,0x1EE27), (0x1EE29,0x1EE32),
    (0x1EE34,0x1EE37), (0x1EE39,0x1EE39), (0x1EE3B,0x1EE3B), (0x1EE42,0x1EE42), (0x1EE47,0x1EE47),
    (0x1EE49,0x1EE49), (0x1EE4B,0x1EE4B), (0x1EE4D,0x1EE4F), (0x1EE51,0x1EE52), (0x1EE54,0x1EE54),
    (0x1EE57,0x1EE57), (0x1EE59,0x1EE59), (0x1EE5B,0x1EE5B), (0x1EE5D,0x1EE5D), (0x1EE5F,0x1EE5F),
    (0x1EE61,0x1EE62), (0x1EE64,0x1EE64), (0x1EE67,0x1EE6A), (0x1EE6C,0x1EE72), (0x1EE74,0x1EE77),
    (0x1EE79,0x1EE7C), (0x1EE7E,0x1EE7E), (0x1EE80,0x1EE89), (0x1EE8B,0x1EE9B), (0x1EEA1,0x1EEA3),
    (0x1EEA5,0x1EEA9), (0x1EEAB,0x1EEBB), (0x1F100,0x1F10C), (0x1FBF0,0x1FBF9), (0x20000,0x2A6DF),
    (0x2A700,0x2B739), (0x2B740,0x2B81D), (0x2B820,0x2CEA1), (0x2CEB0,0x2EBE0), (0x2F800,0x2FA1D),
    (0x30000,0x3134A), (0x31350,0x323AF),
];
