//! Windows storage core for fresh activation and healthy/corrupt dataset replacement.
//! Rust callers must own single-instance exclusion, the Store lock, directory ACLs,
//! and final candidate authorization/binding revalidation. These are not IPC APIs.
//! No Store/session changes, cleanup or authorization/startup wiring.

#[cfg(windows)]
pub use windows::{
    Activated, CorruptRestore, CorruptRestoreOutcome, FreshActivation, HealthyRestore,
    PreparedImage, Reconciled, RestoreOutcome, RestorePreparationError, RetiredCorruptRestore,
    RetiredRestore, StorageReconciled, close_aborted_fresh, prepare_corrupt_restore, prepare_fresh,
    prepare_healthy_restore, publish_corrupt_restore, publish_fresh, publish_healthy_restore,
    reconcile_fresh, reconcile_storage, retire_corrupt_restore, retire_healthy_restore,
};

#[cfg(windows)]
pub(crate) use windows::{move_absent, unfinished_operation};

#[cfg(windows)]
mod windows {
    use crate::{
        backup,
        db::{self, Database, Identity, OpenFailure, Paths},
        dto::RecoveryReason,
        error::{ApiError, Result},
        failure_log::record_startup_recovery,
        migrations::SCHEMA_VERSION,
    };
    use rusqlite::{Connection, OpenFlags, TransactionBehavior};
    use serde::{Deserialize, Serialize};
    use std::{
        collections::BTreeSet,
        fs::{self, File, OpenOptions},
        io::{self, Read, Seek, SeekFrom, Write},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::{Component, Path, PathBuf, Prefix},
    };
    use uuid::Uuid;
    use windows_sys::Win32::Foundation::GENERIC_READ;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY,
        FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FileDispositionInfo,
        GetDriveTypeW, GetFileInformationByHandle, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        SetFileInformationByHandle,
    };

    const IMAGE: &str = "activation.sqlite3";
    const SIDECARS: &[&str] = &["-wal", "-shm", "-journal"];
    const PREPARING_PREFIX: &str = ".preparing-";
    const DOCUMENTS: &[&str] = &[
        "manifest.json",
        "published.json",
        "complete.json",
        "aborted.json",
        "retired.json",
        "reverting.json",
    ];

    pub struct PreparedImage<'a> {
        pub path: &'a Path,
        pub identity: &'a Identity,
        pub sha256: &'a str,
    }

    /// Process-local storage state only; never serializable or an authorization token.
    pub struct FreshActivation {
        owned: Owned,
        manifest: Manifest,
        source: PathBuf,
        source_sha256: String,
        _source_lock: File,
    }
    impl FreshActivation {
        pub fn operation_id(&self) -> Uuid {
            self.manifest.operation_id
        }
    }

    pub struct Activated {
        pub operation_id: Uuid,
        pub database: Database,
    }

    pub enum Reconciled {
        /// No recovery evidence; does not establish whether an existing live DB is healthy.
        NoEvidence,
        /// Retained evidence prevents automatic FirstRun/reinitialization. No publication.
        Aborted { operation_id: Uuid },
        /// Validated live DB. Completed evidence remains on disk, even after ordinary writes.
        Complete(Activated),
    }

    #[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
    #[serde(deny_unknown_fields)]
    struct RecordedIdentity {
        schema_version: u32,
        database_uuid: String,
        dataset_epoch: String,
        created_at_utc: String,
        origin: String,
    }
    impl RecordedIdentity {
        fn same_dataset(&self, other: &Self) -> bool {
            self.database_uuid == other.database_uuid
                && self.dataset_epoch == other.dataset_epoch
                && self.created_at_utc == other.created_at_utc
                && self.origin == other.origin
        }

        fn matches_database(&self, identity: &Identity, exact: bool) -> bool {
            let actual = Self::from(identity);
            if exact {
                self == &actual
            } else {
                self.schema_version <= actual.schema_version && self.same_dataset(&actual)
            }
        }
    }
    impl From<&Identity> for RecordedIdentity {
        fn from(identity: &Identity) -> Self {
            Self {
                schema_version: identity.schema_version,
                database_uuid: identity.database_uuid.clone(),
                dataset_epoch: identity.dataset_epoch.clone(),
                created_at_utc: identity.created_at_utc.clone(),
                origin: identity.origin.clone(),
            }
        }
    }

    #[derive(Serialize, Deserialize, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    enum Kind {
        FreshActivation,
        HealthyRestore,
        CorruptRestore,
    }
    #[derive(Serialize, Deserialize, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    enum Phase {
        Prepared,
        Published,
        Complete,
        Aborted,
        Retired,
        Reverting,
    }
    #[derive(Serialize, Deserialize, PartialEq, Eq)]
    #[serde(deny_unknown_fields)]
    struct Manifest {
        format_version: u32,
        operation: Kind,
        operation_id: Uuid,
        phase: Phase,
        candidate_path: PathBuf,
        candidate_sha256: String,
        new_identity: RecordedIdentity,
        old_identity: Option<RecordedIdentity>,
        rollback_path: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        old_sha256: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pre_restore: Option<PreRestore>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        corrupt_set: Option<CorruptSet>,
    }
    #[derive(Serialize, Deserialize, PartialEq, Eq)]
    #[serde(deny_unknown_fields)]
    struct PreRestore {
        path: PathBuf,
        sha256: String,
        created_at_utc: String,
    }
    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Receipt {
        format_version: u32,
        operation_id: Uuid,
        manifest_sha256: String,
        phase: Phase,
    }

    // Byte evidence only: neither an old Identity nor a SQLite backup is asserted.
    #[derive(Serialize, Deserialize, PartialEq, Eq)]
    #[serde(deny_unknown_fields)]
    struct CorruptSet {
        members: Vec<OldMember>,
        prior_history: Option<HistoryBinding>,
    }
    #[derive(Serialize, Deserialize, PartialEq, Eq)]
    #[serde(deny_unknown_fields)]
    struct OldMember {
        name: String,
        source_path: PathBuf,
        evidence_path: PathBuf,
        original_path: PathBuf,
        sha256: String,
        size: u64,
    }
    #[derive(Serialize, Deserialize, PartialEq, Eq)]
    #[serde(deny_unknown_fields)]
    struct HistoryBinding {
        operation_id: Uuid,
        manifest_sha256: String,
    }

    struct Owned {
        paths: Paths,
        volume: u32,
        // Deny-delete handles pin all existing ancestors against directory swaps.
        pins: Vec<File>,
    }
    struct Evidence {
        manifest: Manifest,
        manifest_sha256: String,
        published: bool,
        complete: bool,
        aborted: bool,
        retired: bool,
        reverting: bool,
    }

    fn recovery() -> ApiError {
        ApiError::new("recovery_required", "Storage recovery is required.")
    }
    fn expired() -> ApiError {
        ApiError::new("candidate_expired", "Prepare the import again.")
    }
    fn exists(path: &Path) -> io::Result<bool> {
        match fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }
    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }
    fn hash_shape(value: &str) -> bool {
        value.len() == 64
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }
    fn uuid_shape(value: &str) -> bool {
        Uuid::parse_str(value).is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == value)
    }

    fn safe_path(path: &Path) -> Result<()> {
        if !path.is_absolute()
            || !matches!(path.components().next(), Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return Err(recovery());
        }
        let text = path.to_str().ok_or_else(recovery)?;
        let text = text.strip_prefix(r"\\?\").unwrap_or(text);
        for part in text.get(3..).ok_or_else(recovery)?.split(['/', '\\']) {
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
                return Err(recovery());
            }
        }
        Ok(())
    }
    fn path_text(path: &Path) -> Result<String> {
        let text = path.to_str().ok_or_else(recovery)?;
        Ok(text
            .strip_prefix(r"\\?\")
            .unwrap_or(text)
            .replace('/', "\\")
            .to_lowercase())
    }
    fn same_path(a: &Path, b: &Path) -> Result<bool> {
        Ok(path_text(a)? == path_text(b)?)
    }
    fn info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
        let mut value = BY_HANDLE_FILE_INFORMATION::default();
        // File owns a valid live handle; value is writable for the duration of this call.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut value) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
        if value.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(recovery());
        }
        Ok(value)
    }
    fn pin_directory(path: &Path) -> Result<File> {
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        info(&file)?;
        if !file.metadata()?.is_dir() || !same_path(&path.canonicalize()?, path)? {
            return Err(recovery());
        }
        Ok(file)
    }
    fn pin_ancestry(path: &Path, pins: &mut Vec<File>) -> Result<()> {
        safe_path(path)?;
        let mut part = PathBuf::new();
        for component in path.components() {
            part.push(component);
            if !matches!(component, Component::Prefix(_)) {
                pins.push(pin_directory(&part)?);
            }
        }
        Ok(())
    }
    fn locked_file(path: &Path, volume: u32) -> Result<File> {
        safe_path(path)?;
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        checked_file(path, volume, file)
    }
    fn checked_file(path: &Path, volume: u32, file: File) -> Result<File> {
        let information = info(&file)?;
        if !file.metadata()?.is_file()
            || information.nNumberOfLinks != 1
            || information.dwVolumeSerialNumber != volume
            || !same_path(&path.canonicalize()?, path)?
        {
            return Err(recovery());
        }
        Ok(file)
    }
    fn move_locked_file(path: &Path, volume: u32) -> Result<File> {
        safe_path(path)?;
        // DELETE access detects already-held deny-delete readers as well as writers.
        // Sharing READ only excludes both later writers/deleters and deny-delete readers.
        let file = OpenOptions::new()
            .access_mode(GENERIC_READ | DELETE)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        checked_file(path, volume, file)
    }
    fn no_sidecars(path: &Path) -> Result<()> {
        for suffix in SIDECARS {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            if exists(Path::new(&name))? {
                return Err(recovery());
            }
        }
        Ok(())
    }
    fn absent_live(paths: &Paths) -> Result<()> {
        no_sidecars(&paths.database)?;
        if exists(&paths.database)? {
            return Err(ApiError::new(
                "setup_already_completed",
                "Shop setup has already completed.",
            ));
        }
        Ok(())
    }
    impl Owned {
        fn open(paths: &Paths, create: bool) -> Result<Self> {
            let mut pins = Vec::new();
            pin_ancestry(&paths.root, &mut pins)?;
            let root = paths.root.canonicalize()?;
            let owned = Paths::app_local(root);
            for (actual, expected) in [
                (&paths.database, &owned.database),
                (&paths.staging, &owned.staging),
                (&paths.recovery, &owned.recovery),
                (&paths.backups, &owned.backups),
                (&paths.logs, &owned.logs),
            ] {
                safe_path(actual)?;
                if !same_path(actual, expected)? {
                    return Err(recovery());
                }
            }
            let drive = PathBuf::from(format!("{}\\", &path_text(&owned.root)?[..2]));
            // DRIVE_FIXED = 3. Mapped/network/removable roots are outside this engine.
            if unsafe { GetDriveTypeW(wide(&drive).as_ptr()) } != 3 {
                return Err(recovery());
            }
            let volume = info(pins.last().ok_or_else(recovery)?)?.dwVolumeSerialNumber;
            for dir in [&owned.staging, &owned.recovery] {
                if create && !exists(dir)? {
                    fs::create_dir(dir)?;
                }
                if exists(dir)? {
                    let pin = pin_directory(dir)?;
                    if info(&pin)?.dwVolumeSerialNumber != volume {
                        return Err(recovery());
                    }
                    pins.push(pin);
                }
            }
            Ok(Self {
                paths: owned,
                volume,
                pins,
            })
        }
        fn operation_directory(&self, id: Uuid) -> PathBuf {
            self.paths.recovery.join(id.to_string())
        }
        fn image_directory(&self, id: Uuid) -> PathBuf {
            self.paths.staging.join(format!("fresh-activation-{id}"))
        }
        fn restore_directory(&self, id: Uuid) -> PathBuf {
            self.paths.staging.join(format!("healthy-restore-{id}"))
        }
        fn corrupt_directory(&self, id: Uuid) -> PathBuf {
            self.paths.staging.join(format!("corrupt-restore-{id}"))
        }
        fn candidate_directory(&self, manifest: &Manifest) -> PathBuf {
            match manifest.operation {
                Kind::FreshActivation => self.image_directory(manifest.operation_id),
                Kind::HealthyRestore => self.restore_directory(manifest.operation_id),
                Kind::CorruptRestore => self.corrupt_directory(manifest.operation_id),
            }
        }
    }

    fn readonly_identity(path: &Path, volume: u32, hash: Option<&str>) -> Result<Identity> {
        no_sidecars(path)?;
        let mut lock = locked_file(path, volume)?;
        let mut header = [0u8; 20];
        lock.read_exact(&mut header)?;
        if &header[..16] != b"SQLite format 3\0" || header[18..20] != [1, 1] {
            return Err(recovery());
        }
        if hash.is_some_and(|expected| db::file_sha256(path).ok().as_deref() != Some(expected)) {
            return Err(recovery());
        }
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.pragma_update(None, "query_only", true)?;
        if connection.pragma_query_value(None, "query_only", |r| r.get::<_, i64>(0))? != 1 {
            return Err(recovery());
        }
        let identity = db::validate(&connection).map_err(|_| recovery())?;
        connection
            .close()
            .map_err(|(_, error)| ApiError::from(error))?;
        no_sidecars(path)?;
        Ok(identity)
    }
    fn sync(path: &Path) -> Result<()> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?
            .sync_all()?;
        Ok(())
    }
    pub(crate) fn move_absent(source: &Path, destination: &Path) -> Result<()> {
        // No REPLACE_EXISTING and no COPY_ALLOWED: destination collision fails atomically,
        // and cross-volume copy/delete is forbidden. No SQLite handle is held here.
        let source = wide(source);
        let destination = wide(destination);
        if unsafe {
            MoveFileExW(
                source.as_ptr(),
                destination.as_ptr(),
                MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        Ok(())
    }
    fn write_document<T: Serialize>(directory: &Path, name: &str, value: &T) -> Result<()> {
        let pending = directory.join(format!("{name}.pending"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pending)?;
        serde_json::to_writer_pretty(&mut file, value).map_err(|_| recovery())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        drop(file);
        move_absent(&pending, &directory.join(name))?;
        sync(&directory.join(name))?;
        Ok(())
    }
    fn create_preparation(owned: &Owned, id: Uuid) -> Result<PathBuf> {
        let scratch = owned.paths.recovery.join(format!("{PREPARING_PREFIX}{id}"));
        fs::create_dir(&scratch)?;
        Ok(scratch)
    }

    fn publish_manifest(owned: &mut Owned, scratch: &Path, manifest: &Manifest) -> Result<()> {
        let pin = pin_directory(scratch)?;
        write_document(scratch, "manifest.json", manifest)?;
        drop(pin);
        let directory = owned.operation_directory(manifest.operation_id);
        move_absent(scratch, &directory)?;
        owned.pins.push(pin_directory(&directory)?);
        Ok(())
    }

    fn archive_preparation(owned: &mut Owned, directory: &Path, id: Uuid) -> Result<()> {
        if !exists(&owned.paths.staging)? {
            fs::create_dir(&owned.paths.staging)?;
            owned.pins.push(pin_directory(&owned.paths.staging)?);
        }
        move_absent(
            directory,
            &owned
                .paths
                .staging
                .join(format!("abandoned-preparation-{id}")),
        )
    }

    fn clear_pending_documents(
        directory: &Path,
        volume: u32,
        entries: &mut BTreeSet<String>,
    ) -> Result<()> {
        let mut pending = Vec::new();
        for &name in DOCUMENTS {
            let temporary = format!("{name}.pending");
            if entries.contains(&temporary) {
                if entries.contains(name) {
                    return Err(recovery());
                }
                pending.push(temporary);
            }
        }
        for temporary in pending {
            let file = move_locked_file(&directory.join(&temporary), volume)?;
            let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
            // Delete only the checked file, with the operation directory still pinned.
            if unsafe {
                SetFileInformationByHandle(
                    file.as_raw_handle(),
                    FileDispositionInfo,
                    (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                    std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error().into());
            }
            drop(file);
            entries.remove(&temporary);
        }
        Ok(())
    }

    fn verify_unpublished_directory(directory: &Path, entries: &BTreeSet<String>) -> Result<()> {
        // Before scratch directories were used, fresh and healthy preparations at most
        // began writing a manifest. Corrupt preparation also copied evidence, but
        // retire could only move live files into originals after reading the manifest.
        if entries.iter().any(|name| {
            !matches!(
                name.as_str(),
                "manifest.json.pending" | "evidence" | "originals"
            )
        }) {
            return Err(recovery());
        }
        if entries.contains("evidence") {
            pin_directory(&directory.join("evidence"))?;
        }
        if entries.contains("originals") {
            let originals = directory.join("originals");
            let _pin = pin_directory(&originals)?;
            if !names(&originals)?.is_empty() {
                return Err(recovery());
            }
        }
        Ok(())
    }

    fn names(directory: &Path) -> Result<BTreeSet<String>> {
        fs::read_dir(directory)?
            .map(|entry| entry?.file_name().into_string().map_err(|_| recovery()))
            .collect()
    }
    fn read_document<T: for<'de> Deserialize<'de>>(
        path: &Path,
        volume: u32,
    ) -> Result<(T, String)> {
        let file = locked_file(path, volume)?;
        let mut bytes = Vec::new();
        file.take(16_385).read_to_end(&mut bytes)?;
        if bytes.len() > 16_384 {
            return Err(recovery());
        }
        let value = serde_json::from_slice(&bytes).map_err(|_| recovery())?;
        Ok((value, db::sha256(&bytes)))
    }
    // Fresh setup reconciliation accepts exactly one fresh activation operation.
    fn load(owned: &mut Owned) -> Result<Option<Evidence>> {
        let mut records = load_records(owned)?;
        if records.is_empty() {
            return Ok(None);
        }
        if records.len() != 1 || records[0].manifest.operation != Kind::FreshActivation {
            return Err(recovery());
        }
        Ok(records.pop())
    }
    fn identity_shape(identity: &RecordedIdentity) -> bool {
        (1..=SCHEMA_VERSION).contains(&identity.schema_version)
            && uuid_shape(&identity.database_uuid)
            && uuid_shape(&identity.dataset_epoch)
            && crate::time::UtcMicros::parse(&identity.created_at_utc).is_ok()
            && matches!(identity.origin.as_str(), "fresh" | "legacy_import")
    }
    fn load_records(owned: &mut Owned) -> Result<Vec<Evidence>> {
        if !exists(&owned.paths.recovery)? {
            return Ok(Vec::new());
        }
        let mut records = Vec::new();
        for name in names(&owned.paths.recovery)? {
            if let Some(id) = name
                .strip_prefix(PREPARING_PREFIX)
                .filter(|id| uuid_shape(id))
            {
                let id = Uuid::parse_str(id).map_err(|_| recovery())?;
                let scratch = owned.paths.recovery.join(name);
                pin_directory(&scratch)?;
                archive_preparation(owned, &scratch, id)?;
                continue;
            }
            if !uuid_shape(&name) {
                return Err(recovery());
            }
            let id = Uuid::parse_str(&name).map_err(|_| recovery())?;
            let directory = owned.operation_directory(id);
            let pin = pin_directory(&directory)?;
            let mut entries = names(&directory)?;
            if !entries.contains("manifest.json") {
                verify_unpublished_directory(&directory, &entries)?;
                clear_pending_documents(&directory, owned.volume, &mut entries)?;
                drop(pin);
                archive_preparation(owned, &directory, id)?;
                continue;
            }
            owned.pins.push(pin);
            clear_pending_documents(&directory, owned.volume, &mut entries)?;
            let (manifest, hash): (Manifest, _) =
                read_document(&directory.join("manifest.json"), owned.volume)?;
            let healthy = manifest.operation == Kind::HealthyRestore;
            let corrupt = manifest.operation == Kind::CorruptRestore;
            if manifest.format_version
                != if corrupt {
                    3
                } else if healthy {
                    2
                } else {
                    1
                }
                || manifest.operation_id != id
                || manifest.phase != Phase::Prepared
                || !hash_shape(&manifest.candidate_sha256)
                || !identity_shape(&manifest.new_identity)
            {
                return Err(recovery());
            }
            if !corrupt && manifest.corrupt_set.is_some() {
                return Err(recovery());
            }
            if healthy {
                let old = manifest.old_identity.as_ref().ok_or_else(recovery)?;
                if !identity_shape(old)
                    || old.dataset_epoch == manifest.new_identity.dataset_epoch
                    || !manifest.old_sha256.as_deref().is_some_and(hash_shape)
                    || manifest.rollback_path.as_ref() != Some(&directory.join("rollback.sqlite3"))
                    || manifest.pre_restore.is_none()
                {
                    return Err(recovery());
                }
            } else if manifest.old_identity.is_some()
                || manifest.rollback_path.is_some()
                || manifest.old_sha256.is_some()
                || manifest.pre_restore.is_some()
            {
                return Err(recovery());
            }
            if entries.iter().any(|name| {
                !matches!(
                    name.as_str(),
                    "manifest.json" | "published.json" | "complete.json" | "aborted.json"
                ) && !((healthy || corrupt)
                    && matches!(
                        name.as_str(),
                        "retired.json"
                            | "reverting.json"
                            | "rollback.sqlite3"
                            | "failed-new.sqlite3"
                    ))
                    && !(corrupt && matches!(name.as_str(), "evidence" | "originals"))
            }) {
                return Err(recovery());
            }
            for (name, phase) in [
                ("published.json", Phase::Published),
                ("complete.json", Phase::Complete),
                ("aborted.json", Phase::Aborted),
                ("retired.json", Phase::Retired),
                ("reverting.json", Phase::Reverting),
            ] {
                if entries.contains(name) {
                    let (receipt, _): (Receipt, _) =
                        read_document(&directory.join(name), owned.volume)?;
                    if receipt.format_version != manifest.format_version
                        || receipt.operation_id != id
                        || receipt.manifest_sha256 != hash
                        || receipt.phase != phase
                    {
                        return Err(recovery());
                    }
                }
            }
            let evidence = Evidence {
                manifest,
                manifest_sha256: hash,
                published: entries.contains("published.json"),
                complete: entries.contains("complete.json"),
                aborted: entries.contains("aborted.json"),
                retired: entries.contains("retired.json"),
                reverting: entries.contains("reverting.json"),
            };
            if (evidence.complete
                && (!evidence.published || evidence.aborted || evidence.reverting))
                || (evidence.aborted && evidence.published && !evidence.reverting)
                || (!(healthy || corrupt) && (evidence.retired || evidence.reverting))
            {
                return Err(recovery());
            }
            // Once fresh activation is complete, its old absolute candidate path is
            // historical. Only inspect the staging directory under the current root.
            let completed_fresh =
                evidence.complete && evidence.manifest.operation == Kind::FreshActivation;
            let candidate_dir = owned.candidate_directory(&evidence.manifest);
            if !completed_fresh && evidence.manifest.candidate_path != candidate_dir.join(IMAGE) {
                return Err(ApiError::new(
                    "recovery_required",
                    "The recovery manifest candidate path does not match the shop's staging path.",
                ));
            }
            if !completed_fresh || exists(&candidate_dir)? {
                owned.pins.push(pin_directory(&candidate_dir)?);
                if names(&candidate_dir)?
                    .iter()
                    .any(|name| completed_fresh || name != IMAGE)
                {
                    return Err(ApiError::new(
                        "recovery_required",
                        "Unexpected files in the recovery operation's staging directory.",
                    ));
                }
            }
            if healthy {
                verify_pre_restore(owned, &evidence.manifest)?;
            }
            if corrupt {
                verify_corrupt_set(owned, &evidence.manifest)?;
            }
            records.push(evidence);
        }
        Ok(records)
    }
    fn receipt(owned: &Owned, evidence: &Evidence, name: &str, phase: Phase) -> Result<()> {
        write_document(
            &owned.operation_directory(evidence.manifest.operation_id),
            name,
            &Receipt {
                format_version: evidence.manifest.format_version,
                operation_id: evidence.manifest.operation_id,
                manifest_sha256: evidence.manifest_sha256.clone(),
                phase,
            },
        )
    }
    fn image_matches(
        owned: &Owned,
        manifest: &Manifest,
        path: &Path,
        exact_hash: bool,
    ) -> Result<()> {
        let identity = readonly_identity(
            path,
            owned.volume,
            exact_hash.then_some(manifest.candidate_sha256.as_str()),
        )?;
        if !manifest
            .new_identity
            .matches_database(&identity, exact_hash)
        {
            return Err(recovery());
        }
        Ok(())
    }

    fn derive(
        owned: &mut Owned,
        image: PreparedImage<'_>,
        kind: Kind,
    ) -> Result<(Uuid, PathBuf, Identity, String, PathBuf, File)> {
        safe_path(image.path).map_err(|_| expired())?;
        let parent = image.path.parent().ok_or_else(expired)?;
        pin_ancestry(parent, &mut owned.pins).map_err(|_| expired())?;
        let source = image.path.canonicalize().map_err(|_| expired())?;
        if !source.starts_with(&owned.paths.staging)
            || !same_path(&source, image.path)?
            || !hash_shape(image.sha256)
        {
            return Err(expired());
        }
        let mut source_lock = locked_file(&source, owned.volume).map_err(|_| expired())?;
        let identity =
            readonly_identity(&source, owned.volume, Some(image.sha256)).map_err(|_| expired())?;
        if identity != *image.identity {
            return Err(expired());
        }
        crate::local_storage::require_space(
            &owned.paths.root,
            source_lock
                .metadata()?
                .len()
                .saturating_mul(2)
                .saturating_add(65536),
        )?;
        let id = Uuid::new_v4();
        let directory = match kind {
            Kind::FreshActivation => owned.image_directory(id),
            Kind::HealthyRestore => owned.restore_directory(id),
            Kind::CorruptRestore => owned.corrupt_directory(id),
        };
        fs::create_dir(&directory)?;
        owned.pins.push(pin_directory(&directory)?);
        let destination = directory.join(IMAGE);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination)?;
        source_lock.seek(SeekFrom::Start(0))?;
        io::copy(&mut source_lock, &mut file)?;
        file.sync_all()?;
        drop(file);
        if db::file_sha256(&destination)? != image.sha256 {
            return Err(expired());
        }
        // Reuse the existing open/configure/validation path, confined to the derived image.
        let derived_paths = Paths {
            database: destination.clone(),
            ..owned.paths.clone()
        };
        let mut derived = db::open_existing(&derived_paths).map_err(|_| recovery())?;
        let upgraded = Identity {
            schema_version: SCHEMA_VERSION,
            ..identity
        };
        if derived.identity != upgraded {
            return Err(expired());
        }
        let new_epoch = Uuid::new_v4().to_string();
        let transaction = derived
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if transaction.execute(
            "UPDATE app_meta SET value=?1 WHERE key='dataset_epoch'",
            [&new_epoch],
        )? != 1
        {
            return Err(recovery());
        }
        transaction.execute("DELETE FROM app_meta WHERE key='last_daily_backup'", [])?;
        let high_water = crate::local_storage::order_mark(&owned.paths, &transaction)?;
        crate::local_storage::carry_order_mark(&transaction, high_water)?;
        if high_water != 0 {
            crate::local_storage::reserve_order_mark(&owned.paths, high_water)?;
        }
        let expected = Identity {
            dataset_epoch: new_epoch,
            ..upgraded
        };
        if db::validate(&transaction).map_err(|_| recovery())? != expected {
            return Err(recovery());
        }
        transaction.commit()?;
        derived
            .connection
            .close()
            .map_err(|(_, error)| ApiError::from(error))?;
        no_sidecars(&destination)?;
        sync(&destination)?;
        let hash = db::file_sha256(&destination)?;
        if readonly_identity(&destination, owned.volume, Some(&hash))? != expected
            || db::file_sha256(&source)? != image.sha256
        {
            return Err(recovery());
        }
        Ok((id, destination, expected, hash, source, source_lock))
    }

    /// FirstRun only, caller authorized/revalidated under the Store lock. No live SQLite open.
    /// Preserves input bytes; returned handle must be consumed within this authorized operation.
    pub fn prepare_fresh(paths: &Paths, image: PreparedImage<'_>) -> Result<FreshActivation> {
        let mut owned = Owned::open(paths, true)?;
        absent_live(&owned.paths)?;
        if load(&mut owned)?.is_some() {
            return Err(recovery());
        }
        let source_sha256 = image.sha256.to_owned();
        let (id, destination, expected, hash, source, source_lock) =
            derive(&mut owned, image, Kind::FreshActivation)?;
        let manifest = Manifest {
            format_version: 1,
            operation: Kind::FreshActivation,
            operation_id: id,
            phase: Phase::Prepared,
            candidate_path: destination,
            candidate_sha256: hash,
            new_identity: RecordedIdentity::from(&expected),
            old_identity: None,
            rollback_path: None,
            old_sha256: None,
            pre_restore: None,
            corrupt_set: None,
        };
        absent_live(&owned.paths)?;
        let scratch = create_preparation(&owned, id)?;
        publish_manifest(&mut owned, &scratch, &manifest)?;
        Ok(FreshActivation {
            owned,
            manifest,
            source,
            source_sha256,
            _source_lock: source_lock,
        })
    }

    fn has_rollback_journal(owned: &Owned) -> Result<bool> {
        let journal = owned.paths.root.join("safqa.db-journal");
        if !exists(&journal)? {
            return Ok(false);
        }
        for name in ["safqa.db-wal", "safqa.db-shm"] {
            absent_file(&owned.paths.root.join(name))?;
        }
        // Check both paths first. Release the read locks so SQLite can repair the
        // live file and remove the journal, then validate the recorded identity.
        let _database = locked_file(&owned.paths.database, owned.volume)?;
        let _journal = locked_file(&journal, owned.volume)?;
        Ok(true)
    }

    fn finish(owned: &Owned, evidence: &Evidence) -> Result<Activated> {
        let exact = !evidence.complete;
        if exact || !has_rollback_journal(owned)? {
            image_matches(owned, &evidence.manifest, &owned.paths.database, exact)?;
        }
        // All validation file/SQLite handles above are closed before configure/reopen.
        let database = db::open_for_reconciliation(&owned.paths).map_err(|_| recovery())?;
        if !evidence
            .manifest
            .new_identity
            .matches_database(&database.identity, exact)
        {
            return Err(recovery());
        }
        if !evidence.complete {
            if db::file_sha256(&owned.paths.database)? != evidence.manifest.candidate_sha256 {
                return Err(recovery());
            }
            sync(&owned.paths.database)?;
            if !evidence.published {
                receipt(owned, evidence, "published.json", Phase::Published)?;
            }
            receipt(owned, evidence, "complete.json", Phase::Complete)?;
        }
        Ok(Activated {
            operation_id: evidence.manifest.operation_id,
            database,
        })
    }

    /// Consume in the same authorized, Store-locked FirstRun operation. Never use on restart.
    pub fn publish_fresh(paths: &Paths, prepared: FreshActivation) -> Result<Activated> {
        let mut current = Owned::open(paths, false)?;
        if current.paths.root != prepared.owned.paths.root {
            return Err(recovery());
        }
        absent_live(&current.paths)?;
        let mut evidence = load(&mut current)?.ok_or_else(recovery)?;
        if evidence.manifest != prepared.manifest
            || evidence.published
            || evidence.complete
            || evidence.aborted
            || db::file_sha256(&prepared.source)? != prepared.source_sha256
        {
            return Err(recovery());
        }
        image_matches(
            &current,
            &evidence.manifest,
            &evidence.manifest.candidate_path,
            true,
        )?;
        absent_live(&current.paths)?;
        move_absent(&evidence.manifest.candidate_path, &current.paths.database)?;
        // Any later failure retains manifest/live data and cannot be reported as success.
        sync(&current.paths.database)?;
        receipt(&current, &evidence, "published.json", Phase::Published)?;
        evidence.published = true;
        finish(&current, &evidence)
    }

    /// Startup classification under single-instance/Store exclusion; never resumes a candidate.
    /// Unsupported, ambiguous, malformed or incomplete evidence is preserved as recovery_required.
    pub fn reconcile_fresh(paths: &Paths) -> Result<Reconciled> {
        reconcile_fresh_inner(paths).map_err(|error| {
            eprintln!("Safqa storage: reconcile fresh activation failed: {error}");
            recovery()
        })
    }

    fn reconcile_fresh_inner(paths: &Paths) -> Result<Reconciled> {
        let mut owned = Owned::open(paths, false)?;
        let Some(evidence) = load(&mut owned)? else {
            return Ok(Reconciled::NoEvidence);
        };
        if evidence.complete {
            return finish(&owned, &evidence).map(Reconciled::Complete);
        }
        no_sidecars(&owned.paths.database)?;
        let live = exists(&owned.paths.database)?;
        let image = exists(&evidence.manifest.candidate_path)?;
        if !live {
            if evidence.published || !image {
                return Err(recovery());
            }
            image_matches(
                &owned,
                &evidence.manifest,
                &evidence.manifest.candidate_path,
                true,
            )?;
            if !evidence.aborted {
                receipt(&owned, &evidence, "aborted.json", Phase::Aborted)?;
            }
            return Ok(Reconciled::Aborted {
                operation_id: evidence.manifest.operation_id,
            });
        }
        if image || evidence.aborted {
            return Err(recovery());
        }
        finish(&owned, &evidence).map(Reconciled::Complete)
    }
    /// A new-shop setup that was cut off before publication has no shop data in it.
    /// Move its leftovers (never delete them) into `aborted-setups/<id>/` so the next
    /// start is a plain first run. Call only after `reconcile_fresh` reported `Aborted`
    /// for this id. Any error leaves the evidence in place and the app stays in Recovery.
    pub fn close_aborted_fresh(paths: &Paths, operation_id: Uuid) -> Result<()> {
        let owned = Owned::open(paths, false)?;
        absent_live(&owned.paths)?;
        // If anything else sits in recovery/, the next start would still see evidence.
        if names(&owned.paths.recovery)? != BTreeSet::from([operation_id.to_string()]) {
            return Err(recovery());
        }
        let aborted = owned.paths.root.join("aborted-setups");
        if !exists(&aborted)? {
            fs::create_dir(&aborted)?;
        }
        // Fails if this operation was already moved there: stay safe, never merge.
        let keep = aborted.join(operation_id.to_string());
        fs::create_dir(&keep)?;
        // recovery/ moves first: once it is empty the next start is a plain first run,
        // even if the program stops before the staging copy below is moved.
        move_absent(
            &owned.operation_directory(operation_id),
            &keep.join("recovery"),
        )?;
        let image = owned.image_directory(operation_id);
        if exists(&image)? {
            let staging = keep.join("staging");
            fs::create_dir(&staging)?;
            move_absent(
                &image,
                &staging.join(format!("fresh-activation-{operation_id}")),
            )?;
        }
        Ok(())
    }

    /// No authorization survives in these tokens. The caller retains Store/single-instance
    /// exclusion continuously, including between the three synchronous storage phases.
    pub struct HealthyRestore {
        prepared: FreshActivation,
    }
    pub struct RetiredRestore {
        prepared: FreshActivation,
    }
    impl HealthyRestore {
        pub fn operation_id(&self) -> Uuid {
            self.prepared.operation_id()
        }
    }
    impl RetiredRestore {
        pub fn operation_id(&self) -> Uuid {
            self.prepared.operation_id()
        }
    }
    /// Some means ownership of the original connection is returned (including close failure).
    /// None means checked explicit close succeeded; caller must not retain a stale Store DB.
    pub struct RestorePreparationError {
        pub error: ApiError,
        pub database: Option<Database>,
    }
    pub enum RestoreOutcome {
        Replaced(Activated),
        /// Replacement failed. This is the validated OLD dataset, never restore success.
        RolledBack {
            operation_id: Uuid,
            database: Database,
            error: ApiError,
        },
    }
    pub enum StorageReconciled {
        NoEvidence,
        /// Old bytes are preserved/restored, but no old Database was opened or validated.
        RecoveryAborted {
            operation_id: Uuid,
        },
        FreshAborted {
            operation_id: Uuid,
        },
        Replaced(Activated),
        Original {
            operation_id: Uuid,
            database: Database,
        },
    }

    fn verify_pre_restore(owned: &mut Owned, manifest: &Manifest) -> Result<()> {
        let binding = manifest.pre_restore.as_ref().ok_or_else(recovery)?;
        let parent = owned.paths.backups.join("pre-restore");
        let name = binding
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(recovery)?;
        let id = name
            .strip_prefix("pre-restore-")
            .and_then(|s| s.strip_suffix(".sqlite3"))
            .ok_or_else(recovery)?;
        if !uuid_shape(id)
            || binding.path != parent.join(name)
            || !hash_shape(&binding.sha256)
            || crate::time::UtcMicros::parse(&binding.created_at_utc).is_err()
        {
            return Err(recovery());
        }
        pin_ancestry(&parent, &mut owned.pins)?;
        let identity = readonly_identity(&binding.path, owned.volume, Some(&binding.sha256))?;
        if Some(RecordedIdentity::from(&identity)) != manifest.old_identity {
            return Err(recovery());
        }
        let _lock = locked_file(&binding.path, owned.volume)?;
        let connection =
            Connection::open_with_flags(&binding.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.pragma_update(None, "query_only", true)?;
        let timestamp: String = connection.query_row(
            "SELECT value FROM app_meta WHERE key='backup_created_at_utc'",
            [],
            |r| r.get(0),
        )?;
        connection.close().map_err(|(_, e)| ApiError::from(e))?;
        if timestamp != binding.created_at_utc {
            return Err(recovery());
        }
        Ok(())
    }
    fn old_matches(owned: &Owned, manifest: &Manifest, path: &Path, exact: bool) -> Result<()> {
        let identity = readonly_identity(
            path,
            owned.volume,
            if exact {
                Some(manifest.old_sha256.as_deref().ok_or_else(recovery)?)
            } else {
                None
            },
        )?;
        let recorded = manifest.old_identity.as_ref().ok_or_else(recovery)?;
        if !recorded.matches_database(&identity, exact) {
            return Err(recovery());
        }
        Ok(())
    }
    fn failed_new(owned: &Owned, manifest: &Manifest) -> PathBuf {
        owned
            .operation_directory(manifest.operation_id)
            .join("failed-new.sqlite3")
    }
    fn absent_file(path: &Path) -> Result<()> {
        no_sidecars(path)?;
        if exists(path)? {
            return Err(recovery());
        }
        Ok(())
    }
    fn retained_candidate(owned: &Owned, manifest: &Manifest) -> Result<()> {
        let candidate = exists(&manifest.candidate_path)?;
        let failed = failed_new(owned, manifest);
        if candidate == exists(&failed)? {
            return Err(recovery());
        }
        no_sidecars(&manifest.candidate_path)?;
        no_sidecars(&failed)?;
        image_matches(
            owned,
            manifest,
            if candidate {
                &manifest.candidate_path
            } else {
                &failed
            },
            true,
        )
    }

    struct History {
        records: Vec<Evidence>,
        pending: Option<usize>,
        current: Option<usize>,
    }
    // Terminal completions form one identity chain, not a timestamp-ordered history database.
    // Aborts do not advance that chain. Exactly one unfinished operation may follow its tip.
    fn history(owned: &mut Owned) -> Result<History> {
        let records = load_records(owned)?;
        let has_corrupt = records
            .iter()
            .any(|e| e.manifest.operation == Kind::CorruptRestore);
        let mut epochs = BTreeSet::new();
        let mut pending = None;
        let mut completed = Vec::new();
        for (i, e) in records.iter().enumerate() {
            if !epochs.insert(&e.manifest.new_identity.dataset_epoch) {
                return Err(recovery());
            }
            if e.complete {
                completed.push(i);
            } else if !e.aborted && pending.replace(i).is_some() {
                return Err(recovery());
            }
            if e.manifest.operation == Kind::FreshActivation {
                if (e.aborted || !e.complete) && records.len() != 1 && !has_corrupt {
                    return Err(recovery());
                }
                if e.aborted && has_corrupt {
                    image_matches(owned, &e.manifest, &e.manifest.candidate_path, true)?;
                }
            } else if e.manifest.operation == Kind::CorruptRestore {
                if e.complete {
                    absent_file(&e.manifest.candidate_path)?;
                    absent_file(&failed_new(owned, &e.manifest))?;
                    corrupt_originals(owned, &e.manifest)?;
                } else if e.aborted {
                    let set = e.manifest.corrupt_set.as_ref().ok_or_else(recovery)?;
                    for m in &set.members {
                        if exists(&m.original_path)? {
                            return Err(recovery());
                        }
                    }
                    retained_candidate(owned, &e.manifest)?;
                }
            } else if e.complete {
                absent_file(&e.manifest.candidate_path)?;
                absent_file(&failed_new(owned, &e.manifest))?;
                old_matches(
                    owned,
                    &e.manifest,
                    e.manifest.rollback_path.as_ref().ok_or_else(recovery)?,
                    true,
                )?;
            } else if e.aborted {
                absent_file(e.manifest.rollback_path.as_ref().ok_or_else(recovery)?)?;
                retained_candidate(owned, &e.manifest)?;
            }
        }
        if has_corrupt {
            return corrupt_history(records, pending);
        }
        let mut chain = Vec::new();
        if !completed.is_empty() {
            let roots: Vec<_> = completed
                .iter()
                .copied()
                .filter(|&i| {
                    !completed.iter().any(|&j| {
                        records[i]
                            .manifest
                            .old_identity
                            .as_ref()
                            .is_some_and(|old| old.same_dataset(&records[j].manifest.new_identity))
                    })
                })
                .collect();
            if roots.len() != 1 {
                return Err(recovery());
            }
            chain.push(roots[0]);
            loop {
                let tip = *chain.last().ok_or_else(recovery)?;
                let next: Vec<_> = completed
                    .iter()
                    .copied()
                    .filter(|&i| {
                        records[i]
                            .manifest
                            .old_identity
                            .as_ref()
                            .is_some_and(|old| {
                                old.same_dataset(&records[tip].manifest.new_identity)
                            })
                    })
                    .collect();
                match next.as_slice() {
                    [] => break,
                    [i] if !chain.contains(i) => chain.push(*i),
                    _ => return Err(recovery()),
                }
            }
            if chain.len() != completed.len() {
                return Err(recovery());
            }
        }
        let tip = chain.last().copied();
        let anchor = chain
            .first()
            .and_then(|&i| records[i].manifest.old_identity.as_ref());
        let mut current = tip;
        let mut baseline = tip.map(|i| &records[i].manifest.new_identity);
        for (i, e) in records.iter().enumerate().filter(|(_, e)| !e.complete) {
            if e.manifest.operation == Kind::FreshActivation {
                current = Some(i);
                continue;
            }
            let old = e.manifest.old_identity.as_ref().ok_or_else(recovery)?;
            if let Some(tip) = tip {
                let at_tip = old.same_dataset(&records[tip].manifest.new_identity);
                if Some(i) == pending && !at_tip {
                    return Err(recovery());
                }
                if !anchor.is_some_and(|anchor| anchor.same_dataset(old))
                    && !chain
                        .iter()
                        .any(|&j| records[j].manifest.new_identity.same_dataset(old))
                {
                    return Err(recovery());
                }
                if e.aborted && at_tip {
                    current = Some(i);
                }
            } else {
                if baseline.is_some_and(|identity| !identity.same_dataset(old)) {
                    return Err(recovery());
                }
                baseline = Some(old);
                current = Some(i);
            }
        }
        // No completion may reuse an initial epoch, including disconnected/cyclic attempts.
        if anchor.is_some_and(|identity| epochs.contains(&identity.dataset_epoch))
            || (tip.is_none()
                && baseline.is_some_and(|identity| epochs.contains(&identity.dataset_epoch)))
        {
            return Err(recovery());
        }
        if pending.is_some() {
            current = pending;
        }
        Ok(History {
            records,
            pending,
            current,
        })
    }
    // Recovery lineage records prior *operations*, never an inferred corrupt identity.
    // Complete operations and corrupt/fresh aborts form one retained, unbranched chain.
    fn corrupt_history(records: Vec<Evidence>, pending: Option<usize>) -> Result<History> {
        let nodes: Vec<usize> = records
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                (e.complete || (e.aborted && e.manifest.operation != Kind::HealthyRestore))
                    .then_some(i)
            })
            .collect();
        let identity_parent = |old: &RecordedIdentity| -> Result<Option<usize>> {
            let matches: Vec<_> = records
                .iter()
                .enumerate()
                .filter_map(|(i, e)| {
                    (e.complete && e.manifest.new_identity.same_dataset(old)).then_some(i)
                })
                .collect();
            match matches.as_slice() {
                [] => Ok(None),
                [i] => Ok(Some(*i)),
                _ => Err(recovery()),
            }
        };
        let predecessor = |i: usize| -> Result<Option<usize>> {
            let e = &records[i];
            match e.manifest.operation {
                Kind::FreshActivation => Ok(None),
                Kind::HealthyRestore => {
                    identity_parent(e.manifest.old_identity.as_ref().ok_or_else(recovery)?)
                }
                Kind::CorruptRestore => {
                    let set = e.manifest.corrupt_set.as_ref().ok_or_else(recovery)?;
                    let Some(prior) = &set.prior_history else {
                        return Ok(None);
                    };
                    let j = records
                        .iter()
                        .position(|p| {
                            p.manifest.operation_id == prior.operation_id
                                && p.manifest_sha256 == prior.manifest_sha256
                        })
                        .ok_or_else(recovery)?;
                    if i == j || !(records[j].complete || records[j].aborted) {
                        return Err(recovery());
                    }
                    if records[j].aborted && records[j].manifest.operation == Kind::HealthyRestore {
                        identity_parent(
                            records[j]
                                .manifest
                                .old_identity
                                .as_ref()
                                .ok_or_else(recovery)?,
                        )
                    } else {
                        Ok(Some(j))
                    }
                }
            }
        };
        let mut chain = Vec::new();
        if !nodes.is_empty() {
            let mut roots = Vec::new();
            for &i in &nodes {
                if predecessor(i)?.is_none() {
                    roots.push(i);
                }
            }
            if roots.len() != 1 {
                return Err(recovery());
            }
            chain.push(roots[0]);
            loop {
                let tip = *chain.last().ok_or_else(recovery)?;
                let mut next = Vec::new();
                for &i in &nodes {
                    if predecessor(i)? == Some(tip) {
                        next.push(i);
                    }
                }
                match next.as_slice() {
                    [] => break,
                    [i] if !chain.contains(i) => chain.push(*i),
                    _ => return Err(recovery()),
                }
            }
            if chain.len() != nodes.len() {
                return Err(recovery());
            }
        }
        let tip = chain.last().copied();
        let mut current = tip;
        // Healthy aborted attempts can refer to any known healthy identity; only attempts
        // at today's completed tip affect current classification. No corrupt identity is used.
        let anchor = if let Some(&i) = chain.first() {
            if records[i].manifest.operation == Kind::CorruptRestore {
                records[i]
                    .manifest
                    .corrupt_set
                    .as_ref()
                    .and_then(|set| set.prior_history.as_ref())
                    .and_then(|p| {
                        records
                            .iter()
                            .find(|e| e.manifest.operation_id == p.operation_id)
                    })
                    .and_then(|e| e.manifest.old_identity.as_ref())
            } else {
                records[i].manifest.old_identity.as_ref()
            }
        } else {
            records
                .iter()
                .find(|e| e.manifest.operation == Kind::HealthyRestore)
                .and_then(|e| e.manifest.old_identity.as_ref())
        };
        for (i, e) in records.iter().enumerate() {
            if e.manifest.operation != Kind::HealthyRestore {
                continue;
            }
            let old = e.manifest.old_identity.as_ref().ok_or_else(recovery)?;
            if identity_parent(old)?.is_none() {
                if !anchor.is_some_and(|anchor| anchor.same_dataset(old)) {
                    return Err(recovery());
                }
            }
            if e.aborted
                && tip.is_none_or(|j| {
                    records[j].complete && records[j].manifest.new_identity.same_dataset(old)
                })
            {
                current = Some(i);
            }
        }
        if anchor.is_some_and(|a| {
            records
                .iter()
                .any(|e| e.manifest.new_identity.dataset_epoch == a.dataset_epoch)
        }) {
            return Err(recovery());
        }
        if let Some(i) = pending {
            if records[i].manifest.operation == Kind::FreshActivation || predecessor(i)? != tip {
                return Err(recovery());
            }
            current = Some(i);
        }
        // A recovery without a predecessor is only an initial operation. Otherwise every
        // known old operation must be represented, even when all old live names are absent.
        for (i, e) in records
            .iter()
            .enumerate()
            .filter(|(_, e)| e.manifest.operation == Kind::CorruptRestore)
        {
            let set = e.manifest.corrupt_set.as_ref().ok_or_else(recovery)?;
            if set.prior_history.is_none() && records.len() != 1 && chain.first() != Some(&i) {
                return Err(recovery());
            }
        }
        Ok(History {
            records,
            pending,
            current,
        })
    }

    fn terminal_identity(e: &Evidence) -> Result<&RecordedIdentity> {
        if e.complete {
            Ok(&e.manifest.new_identity)
        } else {
            e.manifest.old_identity.as_ref().ok_or_else(recovery)
        }
    }

    /// Whether the validated recovery history holds an operation that never finished.
    /// Completed and aborted records do not count.
    pub(crate) fn unfinished_operation(paths: &Paths) -> Result<bool> {
        let mut owned = Owned::open(paths, false)?;
        Ok(history(&mut owned)?.pending.is_some())
    }

    /// Healthy only. Before-close failures return the owned original Database.
    /// After-close failures return None; no file move occurs in this function.
    pub fn prepare_healthy_restore(
        paths: &Paths,
        database: Database,
        image: PreparedImage<'_>,
    ) -> std::result::Result<HealthyRestore, RestorePreparationError> {
        let before_close = (|| {
            if !database.connection.is_autocommit() {
                return Err(ApiError::new(
                    "database_busy",
                    "Storage is busy. Retry the same request.",
                ));
            }
            let mut owned = Owned::open(paths, true)?;
            let history = history(&mut owned)?;
            if history.pending.is_some() {
                return Err(recovery());
            }
            if let Some(i) = history.current {
                if !terminal_identity(&history.records[i])?
                    .matches_database(&database.identity, false)
                {
                    return Err(recovery());
                }
            }
            // Derivation only touches a unique owned staging file, never the selected image.
            let source_bytes = crate::local_storage::database_bytes(&database.connection)?;
            let staged_bytes = fs::metadata(image.path).map_or(0, |metadata| metadata.len());
            crate::local_storage::require_space(
                &owned.paths.root,
                source_bytes
                    .saturating_add(staged_bytes.saturating_mul(2))
                    .saturating_add(131072),
            )?;
            let high_water = crate::local_storage::order_mark(&owned.paths, &database.connection)?;
            crate::local_storage::reserve_order_mark(&owned.paths, high_water)?;
            let source_sha256 = image.sha256.to_owned();
            let (id, destination, expected, hash, source, source_lock) =
                derive(&mut owned, image, Kind::HealthyRestore)?;
            // The accepted API enforces actual connection filename/configuration/identity and
            // captures committed WAL through SQLite. Any failure blocks close and every move.
            let snapshot = backup::create_pre_restore_snapshot(&database, &owned.paths)?;
            // Only after the verified snapshot may SQLite checkpoint/recover and switch
            // the actual healthy connection to DELETE before its checked explicit close.
            db::configure(&database.connection)?;
            if db::validate(&database.connection).map_err(|_| recovery())? != database.identity {
                return Err(recovery());
            }
            let manifest = Manifest {
                format_version: 2,
                operation: Kind::HealthyRestore,
                operation_id: id,
                phase: Phase::Prepared,
                candidate_path: destination,
                candidate_sha256: hash,
                new_identity: RecordedIdentity::from(&expected),
                old_identity: Some(RecordedIdentity::from(&database.identity)),
                rollback_path: Some(owned.operation_directory(id).join("rollback.sqlite3")),
                old_sha256: None,
                pre_restore: Some(PreRestore {
                    path: PathBuf::from(snapshot.path),
                    sha256: snapshot.sha256,
                    created_at_utc: snapshot.created_at.wire()?,
                }),
                corrupt_set: None,
            };
            Ok((owned, manifest, source, source_sha256, source_lock))
        })();
        let (mut owned, mut manifest, source, source_sha256, source_lock) = match before_close {
            Ok(value) => value,
            Err(error) => {
                return Err(RestorePreparationError {
                    error,
                    database: Some(database),
                });
            }
        };
        let Database {
            connection,
            identity,
        } = database;
        // WAL recovery/checkpoint is SQLite's job. No sidecar is manually removed.
        if let Err((connection, error)) = connection.close() {
            return Err(RestorePreparationError {
                error: error.into(),
                database: Some(Database {
                    connection,
                    identity,
                }),
            });
        }
        let after_close = (|| {
            no_sidecars(&owned.paths.database)?;
            sync(&owned.paths.database)?;
            let old_hash = db::file_sha256(&owned.paths.database)?;
            let actual = readonly_identity(&owned.paths.database, owned.volume, Some(&old_hash))?;
            if actual != identity {
                return Err(recovery());
            }
            manifest.old_sha256 = Some(old_hash);
            verify_pre_restore(&mut owned, &manifest)?;
            absent_file(manifest.rollback_path.as_ref().ok_or_else(recovery)?)?;
            absent_file(&failed_new(&owned, &manifest))?;
            let scratch = create_preparation(&owned, manifest.operation_id)?;
            publish_manifest(&mut owned, &scratch, &manifest)?;
            Ok(HealthyRestore {
                prepared: FreshActivation {
                    owned,
                    manifest,
                    source,
                    source_sha256,
                    _source_lock: source_lock,
                },
            })
        })();
        after_close.map_err(|error| RestorePreparationError {
            error,
            database: None,
        })
    }
    fn current_restore(owned: &mut Owned, token: &FreshActivation) -> Result<Evidence> {
        if owned.paths.root != token.owned.paths.root
            || db::file_sha256(&token.source)? != token.source_sha256
        {
            return Err(recovery());
        }
        let mut history = history(owned)?;
        let i = history.pending.ok_or_else(recovery)?;
        if history.records[i].manifest != token.manifest {
            return Err(recovery());
        }
        Ok(history.records.swap_remove(i))
    }
    /// Closes no connection: prepare already closed it. A retired token represents the
    /// useful production boundary where the retained old file exists and live is absent.
    pub fn retire_healthy_restore(
        paths: &Paths,
        prepared: HealthyRestore,
    ) -> Result<RetiredRestore> {
        let mut owned = Owned::open(paths, false)?;
        let evidence = current_restore(&mut owned, &prepared.prepared)?;
        if evidence.retired || evidence.published || evidence.reverting {
            return Err(recovery());
        }
        image_matches(
            &owned,
            &evidence.manifest,
            &evidence.manifest.candidate_path,
            true,
        )?;
        old_matches(&owned, &evidence.manifest, &owned.paths.database, true)?;
        let rollback = evidence
            .manifest
            .rollback_path
            .as_ref()
            .ok_or_else(recovery)?;
        absent_file(rollback)?;
        absent_file(&failed_new(&owned, &evidence.manifest))?;
        move_absent(&owned.paths.database, rollback)?;
        sync(rollback)?;
        old_matches(&owned, &evidence.manifest, rollback, true)?;
        receipt(&owned, &evidence, "retired.json", Phase::Retired)?;
        Ok(RetiredRestore {
            prepared: prepared.prepared,
        })
    }
    fn original(owned: &Owned, evidence: &Evidence, exact: bool) -> Result<Database> {
        if exact || !has_rollback_journal(owned)? {
            old_matches(owned, &evidence.manifest, &owned.paths.database, exact)?;
        }
        let database = db::open_for_reconciliation(&owned.paths).map_err(|_| recovery())?;
        let recorded = evidence
            .manifest
            .old_identity
            .as_ref()
            .ok_or_else(recovery)?;
        if !recorded.matches_database(&database.identity, exact) {
            return Err(recovery());
        }
        Ok(database)
    }
    fn restore_original(owned: &Owned, evidence: &Evidence) -> Result<Database> {
        let manifest = &evidence.manifest;
        if evidence.complete || evidence.aborted {
            return Err(recovery());
        }
        let rollback = manifest.rollback_path.as_ref().ok_or_else(recovery)?;
        old_matches(owned, manifest, rollback, true)?;
        no_sidecars(&owned.paths.database)?;
        if exists(&owned.paths.database)? {
            // A mismatching or corrupt occupant is never moved or replaced.
            image_matches(owned, manifest, &owned.paths.database, true)?;
            absent_file(&manifest.candidate_path)?;
            absent_file(&failed_new(owned, manifest))?;
        } else {
            retained_candidate(owned, manifest)?;
        }
        if !evidence.reverting {
            receipt(owned, evidence, "reverting.json", Phase::Reverting)?;
        }
        if exists(&owned.paths.database)? {
            move_absent(&owned.paths.database, &failed_new(owned, manifest))?;
            sync(&failed_new(owned, manifest))?;
            image_matches(owned, manifest, &failed_new(owned, manifest), true)?;
        }
        absent_file(&owned.paths.database)?;
        move_absent(rollback, &owned.paths.database)?;
        sync(&owned.paths.database)?;
        let database = original(owned, evidence, true)?;
        receipt(owned, evidence, "aborted.json", Phase::Aborted)?;
        Ok(database)
    }
    /// On a failed replacement, Replaced is impossible unless validation and completion
    /// succeed. RolledBack explicitly returns OLD data and the original safe failure.
    pub fn publish_healthy_restore(
        paths: &Paths,
        retired: RetiredRestore,
    ) -> Result<RestoreOutcome> {
        let mut owned = Owned::open(paths, false)?;
        let evidence = current_restore(&mut owned, &retired.prepared)?;
        if !evidence.retired || evidence.published || evidence.reverting {
            return Err(recovery());
        }
        absent_file(&owned.paths.database)?;
        absent_file(&failed_new(&owned, &evidence.manifest))?;
        old_matches(
            &owned,
            &evidence.manifest,
            evidence
                .manifest
                .rollback_path
                .as_ref()
                .ok_or_else(recovery)?,
            true,
        )?;
        image_matches(
            &owned,
            &evidence.manifest,
            &evidence.manifest.candidate_path,
            true,
        )?;
        let published = (|| {
            move_absent(&evidence.manifest.candidate_path, &owned.paths.database)?;
            sync(&owned.paths.database)?;
            finish(&owned, &evidence)
        })();
        match published {
            Ok(activated) => Ok(RestoreOutcome::Replaced(activated)),
            Err(error) => {
                // Reload immutable receipts: uncertain document publication is Recovery,
                // not license to undo a potentially completed operation.
                let current = current_restore(&mut owned, &retired.prepared)?;
                let database = restore_original(&owned, &current)?;
                Ok(RestoreOutcome::RolledBack {
                    operation_id: current.manifest.operation_id,
                    database,
                    error,
                })
            }
        }
    }
    /// Filesystem-only recovery. Caller has authorized the guarded backup and owns Recovery,
    /// Store/single-instance exclusion and directory ACLs continuously. No old Database exists.
    pub struct CorruptRestore {
        prepared: FreshActivation,
        old_locks: Vec<Option<File>>,
        _copies: Vec<File>,
    }
    pub struct RetiredCorruptRestore {
        prepared: FreshActivation,
        _preserved: Vec<File>,
    }
    impl CorruptRestore {
        pub fn operation_id(&self) -> Uuid {
            self.prepared.operation_id()
        }
    }
    impl RetiredCorruptRestore {
        pub fn operation_id(&self) -> Uuid {
            self.prepared.operation_id()
        }
    }
    pub enum CorruptRestoreOutcome {
        Replaced(Activated),
        /// Byte restoration only. Never install Ready, authenticate, or reopen the old set.
        RecoveryAborted {
            operation_id: Uuid,
            error: ApiError,
        },
    }

    const OLD_NAMES: &[&str] = &[
        "safqa.db",
        "safqa.db-journal",
        "safqa.db-wal",
        "safqa.db-shm",
    ];
    fn live_inventory(owned: &Owned) -> Result<BTreeSet<String>> {
        let mut out = BTreeSet::new();
        for name in OLD_NAMES {
            if exists(&owned.paths.root.join(name))? {
                out.insert((*name).to_owned());
            }
        }
        Ok(out)
    }
    fn member_lock(owned: &Owned, member: &OldMember, path: &Path) -> Result<File> {
        // Only filesystem metadata and raw bytes. In particular never readonly_identity.
        let file = locked_file(path, owned.volume)?;
        if file.metadata()?.len() != member.size || db::file_sha256(path)? != member.sha256 {
            return Err(recovery());
        }
        Ok(file)
    }
    fn set_names(set: &CorruptSet) -> BTreeSet<String> {
        set.members.iter().map(|m| m.name.clone()).collect()
    }
    fn verify_corrupt_set(owned: &mut Owned, manifest: &Manifest) -> Result<Vec<File>> {
        let set = manifest.corrupt_set.as_ref().ok_or_else(recovery)?;
        let directory = owned.operation_directory(manifest.operation_id);
        if manifest.old_identity.is_some()
            || manifest.old_sha256.is_some()
            || manifest.pre_restore.is_some()
            || manifest.rollback_path.is_some()
            || set.members.len() > OLD_NAMES.len()
            || (set.members.is_empty() && set.prior_history.is_none())
            || set
                .prior_history
                .as_ref()
                .is_some_and(|p| !hash_shape(&p.manifest_sha256))
            || names(&directory)?.iter().any(|n| {
                !matches!(
                    n.as_str(),
                    "manifest.json"
                        | "published.json"
                        | "complete.json"
                        | "aborted.json"
                        | "retired.json"
                        | "reverting.json"
                        | "failed-new.sqlite3"
                        | "evidence"
                        | "originals"
                )
            })
        {
            return Err(recovery());
        }
        let copies = directory.join("evidence");
        let originals = directory.join("originals");
        for dir in [&copies, &originals] {
            owned.pins.push(pin_directory(dir)?);
        }
        let expected = set_names(set);
        if expected.len() != set.members.len()
            || names(&copies)? != expected
            || !names(&originals)?.is_subset(&expected)
        {
            return Err(recovery());
        }
        let mut locks = Vec::new();
        let mut last = None;
        for member in &set.members {
            let index = OLD_NAMES
                .iter()
                .position(|&n| n == member.name)
                .ok_or_else(recovery)?;
            if last.is_some_and(|i| i >= index)
                || !hash_shape(&member.sha256)
                || member.source_path != owned.paths.root.join(&member.name)
                || member.evidence_path != copies.join(&member.name)
                || member.original_path != originals.join(&member.name)
            {
                return Err(recovery());
            }
            last = Some(index);
            locks.push(member_lock(owned, member, &member.evidence_path)?);
        }
        Ok(locks)
    }
    fn corrupt_originals(owned: &Owned, manifest: &Manifest) -> Result<Vec<File>> {
        let set = manifest.corrupt_set.as_ref().ok_or_else(recovery)?;
        let mut locks = Vec::new();
        for member in &set.members {
            locks.push(member_lock(owned, member, &member.original_path)?);
        }
        Ok(locks)
    }
    fn corrupt_live(owned: &Owned, manifest: &Manifest) -> Result<Vec<Option<File>>> {
        let set = manifest.corrupt_set.as_ref().ok_or_else(recovery)?;
        let mut locks = Vec::new();
        if live_inventory(owned)? != set_names(set) {
            return Err(recovery());
        }
        for member in &set.members {
            if exists(&member.original_path)? {
                return Err(recovery());
            }
            locks.push(Some(member_lock(owned, member, &member.source_path)?));
        }
        if live_inventory(owned)? != set_names(set) {
            return Err(recovery());
        }
        Ok(locks)
    }
    fn held_corrupt_live(owned: &Owned, manifest: &Manifest, locks: &[Option<File>]) -> Result<()> {
        let set = manifest.corrupt_set.as_ref().ok_or_else(recovery)?;
        if live_inventory(owned)? != set_names(set) || locks.len() != set.members.len() {
            return Err(recovery());
        }
        for (m, file) in set.members.iter().zip(locks) {
            let file = file.as_ref().ok_or_else(recovery)?;
            info(file)?;
            if file.metadata()?.len() != m.size
                || db::file_sha256(&m.source_path)? != m.sha256
                || exists(&m.original_path)?
            {
                return Err(recovery());
            }
        }
        Ok(())
    }
    pub fn prepare_corrupt_restore(
        paths: &Paths,
        image: PreparedImage<'_>,
    ) -> Result<CorruptRestore> {
        let mut owned = Owned::open(paths, false)?;
        let h = history(&mut owned)?;
        if h.pending.is_some() {
            return Err(recovery());
        }
        let prior_history = h.current.map(|i| HistoryBinding {
            operation_id: h.records[i].manifest.operation_id,
            manifest_sha256: h.records[i].manifest_sha256.clone(),
        });
        let inventory = live_inventory(&owned)?;
        // Empty FirstRun must use the fresh route. Retained, recognized history can prove
        // Recovery even if every old live name has already disappeared externally.
        if inventory.is_empty() && prior_history.is_none() {
            return Err(recovery());
        }
        let mut old_locks = Vec::new();
        for name in OLD_NAMES.iter().filter(|n| inventory.contains(**n)) {
            old_locks.push(Some(move_locked_file(
                &owned.paths.root.join(name),
                owned.volume,
            )?));
        }
        let evidence_bytes = old_locks.iter().flatten().try_fold(0_u64, |total, file| {
            file.metadata()
                .map(|metadata| total.saturating_add(metadata.len()))
        })?;
        crate::local_storage::require_space(
            &owned.paths.root,
            evidence_bytes
                .saturating_add(
                    fs::metadata(image.path)
                        .map_or(0, |metadata| metadata.len())
                        .saturating_mul(2),
                )
                .saturating_add(65536),
        )?;
        if live_inventory(&owned)? != inventory {
            return Err(recovery());
        }
        if !exists(&owned.paths.recovery)? {
            fs::create_dir(&owned.paths.recovery)?;
            owned.pins.push(pin_directory(&owned.paths.recovery)?);
        }
        let source_sha256 = image.sha256.to_owned();
        let (id, candidate_path, identity, candidate_sha256, source, source_lock) =
            derive(&mut owned, image, Kind::CorruptRestore)?;
        let directory = owned.operation_directory(id);
        let scratch = create_preparation(&owned, id)?;
        let mut scratch_pins = vec![pin_directory(&scratch)?];
        for name in ["evidence", "originals"] {
            let dir = scratch.join(name);
            fs::create_dir(&dir)?;
            scratch_pins.push(pin_directory(&dir)?);
        }
        let mut members = Vec::new();
        for (name, lock) in OLD_NAMES
            .iter()
            .filter(|n| inventory.contains(**n))
            .zip(old_locks.iter_mut())
        {
            let lock = lock.as_mut().ok_or_else(recovery)?;
            let source_path = owned.paths.root.join(name);
            let size = lock.metadata()?.len();
            let sha256 = db::file_sha256(&source_path)?;
            let scratch_copy = scratch.join("evidence").join(name);
            let mut copy = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&scratch_copy)?;
            lock.seek(SeekFrom::Start(0))?;
            if io::copy(&mut *lock, &mut copy)? != size {
                return Err(recovery());
            }
            copy.sync_all()?;
            drop(copy);
            let member = OldMember {
                name: (*name).to_owned(),
                source_path,
                evidence_path: directory.join("evidence").join(name),
                original_path: directory.join("originals").join(name),
                sha256,
                size,
            };
            if lock.metadata()?.len() != size
                || db::file_sha256(&member.source_path)? != member.sha256
            {
                return Err(recovery());
            }
            member_lock(&owned, &member, &scratch_copy)?;
            members.push(member);
        }
        if live_inventory(&owned)? != inventory {
            return Err(recovery());
        }
        let manifest = Manifest {
            format_version: 3,
            operation: Kind::CorruptRestore,
            operation_id: id,
            phase: Phase::Prepared,
            candidate_path,
            candidate_sha256,
            new_identity: RecordedIdentity::from(&identity),
            old_identity: None,
            rollback_path: None,
            old_sha256: None,
            pre_restore: None,
            corrupt_set: Some(CorruptSet {
                members,
                prior_history,
            }),
        };
        // The evidence copies are verified and closed before the directory is published.
        drop(scratch_pins);
        publish_manifest(&mut owned, &scratch, &manifest)?;
        let copies = verify_corrupt_set(&mut owned, &manifest)?;
        let prepared = FreshActivation {
            owned,
            manifest,
            source,
            source_sha256,
            _source_lock: source_lock,
        };
        // Re-read actual immutable history, receipts and full inventory before returning.
        let mut current = Owned::open(paths, false)?;
        let evidence = current_restore(&mut current, &prepared)?;
        held_corrupt_live(&current, &evidence.manifest, &old_locks)?;
        Ok(CorruptRestore {
            prepared,
            old_locks,
            _copies: copies,
        })
    }

    pub fn retire_corrupt_restore(
        paths: &Paths,
        mut prepared: CorruptRestore,
    ) -> Result<RetiredCorruptRestore> {
        let mut owned = Owned::open(paths, false)?;
        let evidence = current_restore(&mut owned, &prepared.prepared)?;
        if evidence.retired || evidence.published || evidence.reverting {
            return Err(recovery());
        }
        image_matches(
            &owned,
            &evidence.manifest,
            &evidence.manifest.candidate_path,
            true,
        )?;
        absent_file(&failed_new(&owned, &evidence.manifest))?;
        // Probe/hold every member before moving any. Existing token locks exclude writes
        // and deletion. A single lock is released only for its same-volume absent rename;
        // the caller's continuous exclusion/ACLs also cover these short rename intervals.
        held_corrupt_live(&owned, &evidence.manifest, &prepared.old_locks)?;
        let set = evidence
            .manifest
            .corrupt_set
            .as_ref()
            .ok_or_else(recovery)?;
        let mut remaining = set_names(set);
        let mut preserved = prepared._copies;
        for (i, member) in set.members.iter().enumerate() {
            if live_inventory(&owned)? != remaining {
                return Err(recovery());
            }
            drop(prepared.old_locks[i].take());
            move_absent(&member.source_path, &member.original_path)?;
            sync(&member.original_path)?;
            preserved.push(member_lock(&owned, member, &member.original_path)?);
            remaining.remove(&member.name);
            if live_inventory(&owned)? != remaining {
                return Err(recovery());
            }
        }
        absent_file(&owned.paths.database)?;
        receipt(&owned, &evidence, "retired.json", Phase::Retired)?;
        Ok(RetiredCorruptRestore {
            prepared: prepared.prepared,
            _preserved: preserved,
        })
    }

    // Restore the entire positively identified old set, never SQLite-open it. Preflight
    // every present source/original before the first move, refusing any foreign occupant.
    fn restore_corrupt(owned: &Owned, evidence: &Evidence) -> Result<()> {
        let manifest = &evidence.manifest;
        if evidence.complete {
            return Err(recovery());
        }
        let set = manifest.corrupt_set.as_ref().ok_or_else(recovery)?;
        let failed = failed_new(owned, manifest);
        if !exists(&manifest.candidate_path)? && !exists(&failed)? {
            // The only movable live new is the exact published image with all old originals.
            let originals = corrupt_originals(owned, manifest)?;
            if live_inventory(owned)? != BTreeSet::from(["safqa.db".to_owned()]) {
                return Err(recovery());
            }
            image_matches(owned, manifest, &owned.paths.database, true)?;
            absent_file(&failed)?;
            if !evidence.reverting {
                receipt(owned, evidence, "reverting.json", Phase::Reverting)?;
            }
            move_absent(&owned.paths.database, &failed)?;
            sync(&failed)?;
            image_matches(owned, manifest, &failed, true)?;
            drop(originals);
        }
        retained_candidate(owned, manifest)?;
        let mut expected_live = BTreeSet::new();
        let mut locks = Vec::new();
        for m in &set.members {
            let source = exists(&m.source_path)?;
            if source == exists(&m.original_path)? {
                return Err(recovery());
            }
            if source {
                expected_live.insert(m.name.clone());
            }
            locks.push(Some(member_lock(
                owned,
                m,
                if source {
                    &m.source_path
                } else {
                    &m.original_path
                },
            )?));
        }
        if live_inventory(owned)? != expected_live {
            return Err(recovery());
        }
        if !evidence.reverting
            && !exists(
                &owned
                    .operation_directory(manifest.operation_id)
                    .join("reverting.json"),
            )?
        {
            receipt(owned, evidence, "reverting.json", Phase::Reverting)?;
        }
        for (i, m) in set.members.iter().enumerate() {
            if !expected_live.contains(&m.name) {
                if live_inventory(owned)? != expected_live {
                    return Err(recovery());
                }
                drop(locks[i].take());
                move_absent(&m.original_path, &m.source_path)?;
                sync(&m.source_path)?;
                locks[i] = Some(member_lock(owned, m, &m.source_path)?);
                expected_live.insert(m.name.clone());
            }
        }
        if live_inventory(owned)? != set_names(set) {
            return Err(recovery());
        }
        if !evidence.aborted {
            receipt(owned, evidence, "aborted.json", Phase::Aborted)?;
        }
        Ok(())
    }
    pub fn publish_corrupt_restore(
        paths: &Paths,
        retired: RetiredCorruptRestore,
    ) -> Result<CorruptRestoreOutcome> {
        let mut owned = Owned::open(paths, false)?;
        let evidence = current_restore(&mut owned, &retired.prepared)?;
        if !evidence.retired || evidence.published || evidence.reverting {
            return Err(recovery());
        }
        absent_file(&owned.paths.database)?;
        absent_file(&failed_new(&owned, &evidence.manifest))?;
        corrupt_originals(&owned, &evidence.manifest)?;
        image_matches(
            &owned,
            &evidence.manifest,
            &evidence.manifest.candidate_path,
            true,
        )?;
        let published = (|| {
            move_absent(&evidence.manifest.candidate_path, &owned.paths.database)?;
            sync(&owned.paths.database)?;
            finish(&owned, &evidence)
        })();
        match published {
            Ok(a) => Ok(CorruptRestoreOutcome::Replaced(a)),
            Err(error) => {
                let current = current_restore(&mut owned, &retired.prepared)?;
                // Release retained-original deny-write locks before flushing restored names.
                drop(retired);
                restore_corrupt(&owned, &current)?;
                Ok(CorruptRestoreOutcome::RecoveryAborted {
                    operation_id: current.manifest.operation_id,
                    error,
                })
            }
        }
    }
    fn reconcile_corrupt(owned: &Owned, evidence: &Evidence) -> Result<StorageReconciled> {
        if evidence.complete {
            return finish(owned, evidence).map(StorageReconciled::Replaced);
        }
        if evidence.aborted {
            corrupt_live(owned, &evidence.manifest)?;
            return Ok(StorageReconciled::RecoveryAborted {
                operation_id: evidence.manifest.operation_id,
            });
        }
        let manifest = &evidence.manifest;
        if !evidence.reverting
            && !exists(&manifest.candidate_path)?
            && !exists(&failed_new(owned, manifest))?
        {
            // Full preserved old originals + exact new bytes prove publication; no automatic
            // publication is ever attempted when the candidate is still in staging.
            let _originals = corrupt_originals(owned, manifest)?;
            return finish(owned, evidence).map(StorageReconciled::Replaced);
        }
        restore_corrupt(owned, evidence)?;
        Ok(StorageReconciled::RecoveryAborted {
            operation_id: manifest.operation_id,
        })
    }

    fn upgrade_reconciled(
        database: Database,
        paths: &Paths,
    ) -> std::result::Result<Database, OpenFailure> {
        if database.identity.schema_version == SCHEMA_VERSION {
            return Ok(database);
        }
        // The recovery operation is terminal now. Its recorded file hash can be left intact.
        drop(database);
        db::open_existing(paths).inspect_err(|error| {
            record_startup_recovery(
                paths,
                error.reason,
                format_args!("Safqa startup: upgrade reconciled database failed: {error:?}"),
            );
        })
    }

    fn inspect_rejected_live(owned: &Owned) -> OpenFailure {
        let inspect = || {
            let _guards = live_inventory(owned)
                .ok()?
                .iter()
                .map(|name| locked_file(&owned.paths.root.join(name), owned.volume))
                .collect::<Result<Vec<_>>>()
                .ok()?;
            // SQLite only opens a copy of the main file and its sidecars here.
            db::inspect(&owned.paths.database).err()
        };
        inspect().unwrap_or_else(|| OpenFailure::new(RecoveryReason::StorageError))
    }

    /// Evidence-based startup classifier. Never resumes a candidate or authorizes a restore.
    /// RecoveryAborted carries no Database and must remain Recovery in the Store.
    pub fn reconcile_storage(paths: &Paths) -> std::result::Result<StorageReconciled, OpenFailure> {
        let mut owned = Owned::open(paths, false).map_err(|error| {
            record_startup_recovery(
                paths,
                RecoveryReason::StorageError,
                format_args!("Safqa startup: open recovery directories failed: {error}"),
            );
            OpenFailure::new(RecoveryReason::StorageError)
        })?;
        let mut history = history(&mut owned).map_err(|error| {
            let failure = inspect_rejected_live(&owned);
            record_startup_recovery(
                paths,
                failure.reason,
                format_args!("Safqa startup: validate recovery history failed: {error}"),
            );
            failure
        })?;
        let Some(i) = history.current else {
            return Ok(StorageReconciled::NoEvidence);
        };
        let evidence = history.records.swap_remove(i);
        let outcome = (|| {
            if evidence.manifest.operation == Kind::FreshActivation {
                return match reconcile_fresh_inner(paths)? {
                    Reconciled::NoEvidence => Ok(StorageReconciled::NoEvidence),
                    Reconciled::Aborted { operation_id } => {
                        Ok(StorageReconciled::FreshAborted { operation_id })
                    }
                    Reconciled::Complete(value) => Ok(StorageReconciled::Replaced(value)),
                };
            }
            if evidence.manifest.operation == Kind::CorruptRestore {
                return reconcile_corrupt(&owned, &evidence);
            }
            let operation_id = evidence.manifest.operation_id;
            let manifest = &evidence.manifest;
            let rollback = manifest.rollback_path.as_ref().ok_or_else(recovery)?;
            if evidence.complete {
                return finish(&owned, &evidence).map(StorageReconciled::Replaced);
            }
            if evidence.aborted {
                return original(&owned, &evidence, false).map(|database| {
                    StorageReconciled::Original {
                        operation_id,
                        database,
                    }
                });
            }
            no_sidecars(&owned.paths.database)?;
            let live = exists(&owned.paths.database)?;
            if live && !exists(rollback)? {
                // Old live was never retired, or rollback already restored it before a stop.
                old_matches(&owned, manifest, &owned.paths.database, true)?;
                retained_candidate(&owned, manifest)?;
                if evidence.published && !evidence.reverting {
                    return Err(recovery());
                }
                let database = original(&owned, &evidence, true)?;
                receipt(&owned, &evidence, "aborted.json", Phase::Aborted)?;
                return Ok(StorageReconciled::Original {
                    operation_id,
                    database,
                });
            }
            old_matches(&owned, manifest, rollback, true)?;
            if !live || evidence.reverting {
                let database = restore_original(&owned, &evidence)?;
                return Ok(StorageReconciled::Original {
                    operation_id,
                    database,
                });
            }
            // Exact new bytes plus the verified retained old copy are required to finish.
            absent_file(&manifest.candidate_path)?;
            absent_file(&failed_new(&owned, manifest))?;
            finish(&owned, &evidence).map(StorageReconciled::Replaced)
        })()
        .map_err(|error| {
            let failure = if evidence.complete || evidence.aborted {
                inspect_rejected_live(&owned)
            } else {
                OpenFailure::new(RecoveryReason::ReplacementInterrupted)
            };
            if evidence.manifest.operation == Kind::FreshActivation {
                let recovery = recovery();
                record_startup_recovery(
                    paths,
                    failure.reason,
                    format_args!(
                        "Safqa storage: reconcile fresh activation failed: {error}\nSafqa startup: reconcile storage operation failed: {recovery}"
                    ),
                );
            } else {
                record_startup_recovery(
                    paths,
                    failure.reason,
                    format_args!("Safqa startup: reconcile storage operation failed: {error}"),
                );
            }
            failure
        })?;
        drop(owned);
        match outcome {
            StorageReconciled::Replaced(mut activated) => {
                activated.database = upgrade_reconciled(activated.database, paths)?;
                Ok(StorageReconciled::Replaced(activated))
            }
            StorageReconciled::Original {
                operation_id,
                database,
            } => Ok(StorageReconciled::Original {
                operation_id,
                database: upgrade_reconciled(database, paths)?,
            }),
            other => Ok(other),
        }
    }
}
