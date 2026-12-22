//! Snapshot storage core. Call under Store/single-instance exclusion after
//! live Admin authorization; manual selection is Rust-held. No IPC or Store mutation.

#[cfg(windows)]
pub(crate) use windows::{
    DailyDirectory, DailyFile, Fingerprint, SecondaryCopy, fingerprint, validate_second_location,
};
#[cfg(windows)]
pub use windows::{create_manual_snapshot, create_pre_restore_snapshot};

#[cfg(windows)]
mod windows {
    use crate::{
        db::{self, Database, Depth, Identity, Paths},
        dto::BackupResult,
        error::{ApiError, Result},
        migrations::SCHEMA_VERSION,
        time::UtcMicros,
    };
    use rusqlite::{Connection, OpenFlags, TransactionBehavior, backup::StepResult};
    use sha2::{Digest, Sha256};
    use std::{
        fs::{self, File, OpenOptions},
        io::{self, Read, Seek, SeekFrom},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::{Component, Path, PathBuf, Prefix},
    };
    use uuid::Uuid;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        FileDispositionInfo, GetDriveTypeW, GetFileInformationByHandle, SetFileInformationByHandle,
    };

    const SIDECARS: &[&str] = &["-journal", "-wal", "-shm"];

    fn invalid() -> ApiError {
        ApiError::new(
            "invalid_backup",
            "The backup source or destination is invalid.",
        )
    }
    fn busy() -> ApiError {
        ApiError::new("database_busy", "Storage is busy. Retry the same request.")
    }
    fn exists(path: &Path) -> io::Result<bool> {
        match fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }
    fn no_sidecars(path: &Path) -> Result<()> {
        for suffix in SIDECARS {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            if exists(Path::new(&name))? {
                return Err(invalid());
            }
        }
        Ok(())
    }
    fn absent(path: &Path) -> Result<()> {
        no_sidecars(path)?;
        if exists(path)? {
            return Err(invalid());
        }
        Ok(())
    }
    fn text(path: &Path) -> Result<String> {
        let value = path.to_str().ok_or_else(invalid)?;
        Ok(value
            .strip_prefix(r"\\?\")
            .unwrap_or(value)
            .replace('/', "\\")
            .to_lowercase())
    }
    fn same(a: &Path, b: &Path) -> Result<bool> {
        Ok(text(a)? == text(b)?)
    }
    fn safe_path(path: &Path) -> Result<()> {
        if !path.is_absolute()
            || !matches!(path.components().next(), Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return Err(invalid());
        }
        let value = path.to_str().ok_or_else(invalid)?;
        let value = value.strip_prefix(r"\\?\").unwrap_or(value);
        let tail = value.get(3..).ok_or_else(invalid)?;
        if tail.is_empty() {
            return Ok(());
        }
        for part in tail.split(['/', '\\']) {
            let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
            let port = stem
                .strip_prefix("COM")
                .or_else(|| stem.strip_prefix("LPT"));
            if part.is_empty()
                || matches!(part, "." | "..")
                || part.ends_with(['.', ' '])
                || part
                    .chars()
                    .any(|c| c.is_control() || ":*?\"<>|~".contains(c))
                || matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                || port.is_some_and(|p| {
                    p.chars().count() == 1
                        && p.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c))
                })
            {
                return Err(invalid());
            }
        }
        Ok(())
    }
    fn info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
        let mut value = BY_HANDLE_FILE_INFORMATION::default();
        // File owns the handle and value is writable for the call.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut value) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
        if value.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid());
        }
        Ok(value)
    }
    fn file_id(file: &File) -> Result<(u32, u32, u32)> {
        let value = info(file)?;
        if !file.metadata()?.is_file() || value.nNumberOfLinks != 1 {
            return Err(invalid());
        }
        Ok((
            value.dwVolumeSerialNumber,
            value.nFileIndexHigh,
            value.nFileIndexLow,
        ))
    }
    fn pin_ancestry(path: &Path, pins: &mut Vec<File>) -> Result<()> {
        safe_path(path)?;
        let mut part = PathBuf::new();
        for component in path.components() {
            part.push(component);
            if matches!(component, Component::Prefix(_)) {
                continue;
            }
            let file = OpenOptions::new()
                .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&part)?;
            info(&file)?;
            if !file.metadata()?.is_dir() || !same(&part.canonicalize()?, &part)? {
                return Err(invalid());
            }
            pins.push(file);
        }
        Ok(())
    }
    fn regular(path: &Path, share: u32) -> Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(share)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        file_id(&file)?;
        if !same(&path.canonicalize()?, path)? {
            return Err(invalid());
        }
        Ok(file)
    }

    #[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Fingerprint {
        volume: u32,
        index: u64,
        length: u64,
        modified: u64,
    }

    pub(crate) fn fingerprint(path: &Path) -> Result<Fingerprint> {
        no_sidecars(path)?;
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        fingerprint_file(&file)
    }

    fn fingerprint_file(file: &File) -> Result<Fingerprint> {
        let data = info(file)?;
        if !file.metadata()?.is_file() || data.nNumberOfLinks != 1 {
            return Err(invalid());
        }
        Ok(Fingerprint {
            volume: data.dwVolumeSerialNumber,
            index: (u64::from(data.nFileIndexHigh) << 32) | u64::from(data.nFileIndexLow),
            length: (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow),
            modified: (u64::from(data.ftLastWriteTime.dwHighDateTime) << 32)
                | u64::from(data.ftLastWriteTime.dwLowDateTime),
        })
    }

    struct Selection {
        destination: PathBuf,
        _pins: Vec<File>,
        _source_pin: File,
    }
    impl Selection {
        fn open(source: &Database, paths: &Paths, destination: &Path) -> Result<Self> {
            let mut pins = Vec::new();
            let (owned, source_pin) = pin_source(source, paths, &mut pins)?;
            safe_path(destination)?;
            let parent = destination.parent().ok_or_else(invalid)?;
            pin_ancestry(parent, &mut pins)?;
            let canonical = parent
                .canonicalize()?
                .join(destination.file_name().ok_or_else(invalid)?);
            let target = text(&canonical)?;
            let root = text(&owned.root)?;
            if target == root
                || target.starts_with(&(root + "\\"))
                || SIDECARS.iter().any(|suffix| target.ends_with(suffix))
            {
                return Err(invalid());
            }
            let drive = format!("{}\\", &target[..2]);
            let wide: Vec<u16> = std::ffi::OsStr::new(&drive)
                .encode_wide()
                .chain(Some(0))
                .collect();
            // DRIVE_REMOVABLE / DRIVE_FIXED / DRIVE_RAMDISK. No remote drive,
            // fixed-only restriction or comparison with the source volume.
            if !matches!(unsafe { GetDriveTypeW(wide.as_ptr()) }, 2 | 3 | 6) {
                return Err(invalid());
            }
            absent(destination)?;
            Ok(Self {
                destination: destination.to_owned(),
                _pins: pins,
                _source_pin: source_pin,
            })
        }
    }

    fn pin_source(source: &Database, paths: &Paths, pins: &mut Vec<File>) -> Result<(Paths, File)> {
        pin_ancestry(&paths.root, pins)?;
        let owned = Paths::app_local(paths.root.canonicalize()?);
        for (actual, expected) in [
            (&paths.database, &owned.database),
            (&paths.backups, &owned.backups),
            (&paths.staging, &owned.staging),
            (&paths.recovery, &owned.recovery),
            (&paths.logs, &owned.logs),
        ] {
            safe_path(actual)?;
            if !same(actual, expected)? {
                return Err(invalid());
            }
        }
        let filename = source.connection.path().ok_or_else(invalid)?;
        if !same(Path::new(filename), &paths.database)? {
            return Err(invalid());
        }
        // Compatible with the live SQLite RW handle; caller exclusion and the
        // SQLite read transaction provide data stability, not a raw-file copy.
        let source_pin = regular(&paths.database, FILE_SHARE_READ | FILE_SHARE_WRITE)?;
        Ok((owned, source_pin))
    }

    /// Daily snapshot destination capability. Its
    /// directory is derived from a validated identity, never a caller selection.
    pub(crate) struct DailyDirectory {
        path: PathBuf,
        identity: Identity,
        paths: Paths,
        _pins: Vec<File>,
        source_pin: Option<File>,
    }
    pub(crate) struct DailyFile {
        pub created_at: UtcMicros,
        path: PathBuf,
        frozen: File,
    }
    impl DailyDirectory {
        pub(crate) fn open(source: &Database, paths: &Paths) -> Result<Self> {
            source_configuration(source)?;
            let mut pins = Vec::new();
            let (owned, source_pin) = pin_source(source, paths, &mut pins)?;
            let identity = db::validate_light(&source.connection).map_err(|_| invalid())?;
            if identity != source.identity || identity.schema_version != SCHEMA_VERSION {
                return Err(invalid());
            }
            let mut path = owned.root.clone();
            for part in [
                "backups",
                "daily",
                &identity.database_uuid,
                &identity.dataset_epoch,
            ] {
                path.push(part);
                match fs::create_dir(&path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.into()),
                }
                pin_ancestry(&path, &mut pins)?;
            }
            Ok(Self {
                path,
                identity,
                paths: owned,
                _pins: pins,
                source_pin: Some(source_pin),
            })
        }
        pub(crate) fn for_pruning(mut self) -> Self {
            self.source_pin.take();
            self
        }
        pub(crate) fn path(&self) -> &Path {
            &self.path
        }
        pub(crate) fn snapshot(
            &self,
            source: &Database,
            at: UtcMicros,
        ) -> Result<(BackupResult, Fingerprint)> {
            if source.identity != self.identity {
                return Err(invalid());
            }
            let local = at.datetime()?.with_timezone(
                &crate::settings::load(&source.connection)
                    .unwrap_or_default()
                    .clock
                    .zone,
            );
            let name = format!(
                "auto-{}-{}.sqlite3",
                local.format("%Y%m%d-%H%M%S"),
                Uuid::new_v4()
            );
            if !crate::daily_backup::daily_filename(&name) {
                return Err(invalid());
            }
            let destination = self.path.join(name);
            safe_path(&destination)?;
            absent(&destination)?;
            create_snapshot(
                source,
                &self.paths,
                &destination,
                at,
                crate::local_storage::automatic_copy_bytes,
            )
        }
        pub(crate) fn inspect(&self, name: &str) -> Result<DailyFile> {
            self.inspect_with_share(name, FILE_SHARE_READ | FILE_SHARE_DELETE)
        }
        fn inspect_with_share(&self, name: &str, share: u32) -> Result<DailyFile> {
            if !crate::daily_backup::daily_filename(name) {
                return Err(invalid());
            }
            let path = self.path.join(name);
            let mut frozen = regular(&path, share)?;
            no_sidecars(&path)?;
            let connection = Connection::open_with_flags(
                &path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            let timestamp = connection
                .query_row(
                    "SELECT value FROM app_meta WHERE key='backup_created_at_utc'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .map_err(ApiError::from);
            let closed = connection.close().map_err(|(_, e)| ApiError::from(e));
            let timestamp = timestamp?;
            closed?;
            let created_at = UtcMicros::parse(&timestamp).map_err(|_| invalid())?;
            verify_closed(&path, &mut frozen, &self.identity, created_at, Depth::Full)?;
            Ok(DailyFile {
                path,
                frozen,
                created_at,
            })
        }
    }
    pub(crate) fn validate_second_location(folder: &Path, paths: &Paths) -> Result<()> {
        let mut pins = Vec::new();
        pin_second_location(folder, paths, &mut pins)
    }

    fn pin_second_location(folder: &Path, paths: &Paths, pins: &mut Vec<File>) -> Result<()> {
        pin_ancestry(folder, pins)?;
        let target = text(folder)?;
        let root = text(&paths.root)?;
        if target == root || target.starts_with(&(root + "\\")) {
            return Err(invalid());
        }
        let drive = format!("{}\\", &target[..2]);
        let wide: Vec<u16> = std::ffi::OsStr::new(&drive)
            .encode_wide()
            .chain(Some(0))
            .collect();
        if !matches!(unsafe { GetDriveTypeW(wide.as_ptr()) }, 2 | 3 | 6) {
            return Err(invalid());
        }
        Ok(())
    }

    pub(crate) struct SecondaryCopy {
        source: File,
        paths: Paths,
        identity: Identity,
        backup: BackupResult,
        folder: PathBuf,
    }

    impl SecondaryCopy {
        pub(crate) fn new(
            directory: &DailyDirectory,
            backup: &BackupResult,
            folder: PathBuf,
        ) -> Result<Self> {
            Ok(Self {
                source: regular(Path::new(&backup.path), FILE_SHARE_READ | FILE_SHARE_DELETE)?,
                paths: directory.paths.clone(),
                identity: directory.identity.clone(),
                backup: backup.clone(),
                folder,
            })
        }

        pub(crate) fn publish(mut self) -> Result<crate::daily_backup::PruningWarnings> {
            let mut pins = Vec::new();
            pin_second_location(&self.folder, &self.paths, &mut pins)?;
            let mut path = self.folder;
            for part in [
                "Safqa-backups",
                &self.identity.database_uuid,
                &self.identity.dataset_epoch,
            ] {
                path.push(part);
                match fs::create_dir(&path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error.into()),
                }
                pin_ancestry(&path, &mut pins)?;
            }
            // This worker is the only writer here, so any unfinished copy is left over.
            crate::daily_backup::remove_unfinished_copies(&path);
            let name = Path::new(&self.backup.path)
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(invalid)?;
            let destination = path.join(name);
            absent(&destination)?;
            let length = self.source.metadata()?.len();
            // Twice, as for any automatic copy: this folder may be on the database's disk.
            crate::local_storage::require_space(&path, length.saturating_mul(2))?;
            let temporary = path.join(format!(".safqa-copy-{}.pending", Uuid::new_v4()));
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            let output_id = file_id(&output)?;
            if io::copy(&mut self.source, &mut output)? != length {
                return Err(invalid());
            }
            output.sync_all()?;
            drop(output);
            let mut frozen = regular(&temporary, FILE_SHARE_READ | FILE_SHARE_DELETE)?;
            if file_id(&frozen)? != output_id
                || verify_closed(
                    &temporary,
                    &mut frozen,
                    &self.identity,
                    self.backup.created_at,
                    Depth::Full,
                )? != self.backup.sha256
            {
                return Err(invalid());
            }
            crate::maintenance::move_absent(&temporary, &destination)?;
            let published = regular(&destination, FILE_SHARE_READ | FILE_SHARE_DELETE)?;
            if file_id(&published)? != output_id {
                return Err(invalid());
            }
            drop(published);
            drop(frozen);
            let directory = DailyDirectory {
                path,
                identity: self.identity,
                paths: self.paths,
                _pins: pins,
                source_pin: None,
            };
            Ok(crate::daily_backup::prune(
                &directory,
                name,
                crate::daily_backup::retention_entries(&directory),
            ))
        }
    }

    impl DailyFile {
        /// Reacquire DELETE access, compare the still-pinned file ID, then delete
        /// by handle. Never close a verified file and delete a replacement name.
        pub(crate) fn remove(self) -> Result<()> {
            let deleting = OpenOptions::new()
                .access_mode(DELETE | windows_sys::Win32::Foundation::GENERIC_READ)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&self.path)?;
            if file_id(&deleting)? != file_id(&self.frozen)? {
                return Err(invalid());
            }
            let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
            // Both handles own this verified ordinary file. The OS marks only
            // that file for deletion, which completes when our handles close.
            if unsafe {
                SetFileInformationByHandle(
                    deleting.as_raw_handle(),
                    FileDispositionInfo,
                    (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                    std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
                )
            } == 0
            {
                return Err(io::Error::last_os_error().into());
            }
            Ok(())
        }
    }

    fn copy_snapshot(
        source: &Connection,
        copy: &mut Connection,
        identity: &Identity,
        at: UtcMicros,
        high_water: i64,
    ) -> Result<()> {
        {
            let backup = rusqlite::backup::Backup::new(source, copy)?;
            loop {
                match backup.step(128)? {
                    StepResult::Done => break,
                    StepResult::More => {}
                    StepResult::Busy | StepResult::Locked => return Err(busy()),
                    _ => return Err(invalid()),
                }
            }
        }
        db::configure(copy)?;
        if db::validate_light(copy).map_err(|_| invalid())? != *identity {
            return Err(invalid());
        }
        db::verify_backup_contents(source, copy).map_err(|_| invalid())?;
        let transaction = copy.transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::local_storage::carry_order_mark(&transaction, high_water)?;
        transaction.execute("INSERT INTO app_meta(key,value) VALUES('backup_created_at_utc',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [at.wire()?])?;
        if db::validate_light(&transaction).map_err(|_| invalid())? != *identity {
            return Err(invalid());
        }
        transaction.commit()?;
        Ok(())
    }
    fn verify_closed(
        path: &Path,
        file: &mut File,
        identity: &Identity,
        at: UtcMicros,
        depth: Depth,
    ) -> Result<String> {
        no_sidecars(path)?;
        file.seek(SeekFrom::Start(0))?;
        let mut header = [0u8; 20];
        file.read_exact(&mut header)?;
        if &header[..16] != b"SQLite format 3\0" || header[18..20] != [1, 1] {
            return Err(invalid());
        }
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let verified = (|| {
            connection.pragma_update(None, "query_only", true)?;
            if db::validate_at(&connection, depth).map_err(|_| invalid())? != *identity {
                return Err(invalid());
            }
            let timestamp: String = connection.query_row(
                "SELECT value FROM app_meta WHERE key='backup_created_at_utc'",
                [],
                |r| r.get(0),
            )?;
            if timestamp != at.wire()? {
                return Err(invalid());
            }
            Ok(())
        })();
        let closed = connection.close().map_err(|(_, e)| ApiError::from(e));
        verified?;
        closed?;
        no_sidecars(path)?;
        file.seek(SeekFrom::Start(0))?;
        let mut hash = Sha256::new();
        let mut buffer = [0u8; 65536];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
        }
        Ok(format!("{:x}", hash.finalize()))
    }

    /// Borrow an idle validated live connection; caller retains ownership on all
    /// outcomes. Existing transactions are refused, never committed/rolled back.
    /// All newly created files are retained on failure; no cleanup or resume.
    pub fn create_manual_snapshot(
        source: &Database,
        paths: &Paths,
        destination: &Path,
    ) -> Result<BackupResult> {
        if !source.connection.is_autocommit() {
            return Err(busy());
        }
        let selection = Selection::open(source, paths, destination)?;
        create_snapshot(
            source,
            paths,
            &selection.destination,
            UtcMicros::now(),
            crate::local_storage::copy_bytes,
        )
        .map(|(backup, _)| backup)
    }

    /// Create a verified retained copy BEFORE closing the healthy live source.
    /// The caller validates restore authority/candidate under Store exclusion
    /// and MUST block healthy restore on failure. No restore work occurs here.
    pub fn create_pre_restore_snapshot(source: &Database, paths: &Paths) -> Result<BackupResult> {
        if !source.connection.is_autocommit() {
            return Err(busy());
        }
        source_configuration(source)?;
        let mut pins = Vec::new();
        let (owned, _source_pin) = pin_source(source, paths, &mut pins)?;
        let identity = db::validate(&source.connection).map_err(|_| invalid())?;
        if identity != source.identity || identity.schema_version != SCHEMA_VERSION {
            return Err(invalid());
        }
        let root = text(&owned.root)?;
        let drive: Vec<u16> = std::ffi::OsStr::new(&format!("{}\\", &root[..2]))
            .encode_wide()
            .chain(Some(0))
            .collect();
        // App-local live storage must be on a fixed local drive.
        if unsafe { GetDriveTypeW(drive.as_ptr()) } != 3 {
            return Err(invalid());
        }
        let mut directory = owned.root;
        for part in ["backups", "pre-restore"] {
            directory.push(part);
            match fs::create_dir(&directory) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
            pin_ancestry(&directory, &mut pins)?;
        }
        let destination = directory.join(format!("pre-restore-{}.sqlite3", Uuid::new_v4()));
        safe_path(&destination)?;
        absent(&destination)?;
        create_snapshot(
            source,
            paths,
            &destination,
            UtcMicros::now(),
            crate::local_storage::copy_bytes,
        )
        .map(|(backup, _)| backup)
    }

    fn create_snapshot(
        source: &Database,
        paths: &Paths,
        destination: &Path,
        at: UtcMicros,
        room: fn(u64) -> u64,
    ) -> Result<(BackupResult, Fingerprint)> {
        if !source.connection.is_autocommit() {
            return Err(busy());
        }
        source_configuration(source)?;
        let snapshot = source.connection.unchecked_transaction()?;
        crate::local_storage::require_space(
            destination.parent().ok_or_else(invalid)?,
            room(crate::local_storage::database_bytes(&snapshot)?),
        )?;
        let high_water = crate::local_storage::order_mark(paths, &snapshot)?;
        let identity = db::validate_light(&snapshot).map_err(|_| invalid())?;
        if identity != source.identity || identity.schema_version != SCHEMA_VERSION {
            return Err(invalid());
        }
        let temporary = destination
            .parent()
            .ok_or_else(invalid)?
            .join(format!(".safqa-manual-{}.sqlite3.pending", Uuid::new_v4()));
        absent(&temporary)?;
        let owned = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&temporary)?;
        let owned_id = file_id(&owned)?;
        no_sidecars(&temporary)?;
        let mut copy = Connection::open_with_flags(
            &temporary,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let built = copy_snapshot(&snapshot, &mut copy, &identity, at, high_water);
        let closed = copy.close().map_err(|(_, e)| ApiError::from(e));
        built?;
        closed?;
        no_sidecars(&temporary)?;
        owned.sync_all()?;
        drop(owned);
        // Freeze against writes but permit our no-overwrite rename. Compare file
        // IDs across this handle transition and again at the final name.
        let mut frozen = regular(&temporary, FILE_SHARE_READ | FILE_SHARE_DELETE)?;
        if file_id(&frozen)? != owned_id {
            return Err(invalid());
        }
        let hash = verify_closed(&temporary, &mut frozen, &identity, at, Depth::Full)?;
        snapshot.commit()?;
        absent(destination)?;
        crate::maintenance::move_absent(&temporary, destination)?;
        let mut final_file = regular(destination, FILE_SHARE_READ)?;
        if file_id(&final_file)? != owned_id
            || verify_closed(destination, &mut final_file, &identity, at, Depth::Light)? != hash
        {
            return Err(invalid());
        }
        Ok((
            BackupResult {
                path: destination.to_str().ok_or_else(invalid)?.to_owned(),
                sha256: hash,
                schema_version: identity.schema_version,
                created_at: at,
            },
            fingerprint_file(&final_file)?,
        ))
    }

    fn source_configuration(source: &Database) -> Result<()> {
        let pragmas = db::pragmas(&source.connection)?;
        if pragmas.foreign_keys != 1
            || pragmas.synchronous != 3
            || pragmas.busy_timeout != 5000
            || !(pragmas.journal_mode.eq_ignore_ascii_case("delete")
                || pragmas.journal_mode.eq_ignore_ascii_case("wal"))
        {
            return Err(invalid());
        }
        let attached: i64 = source.connection.query_row(
            "SELECT count(*) FROM pragma_database_list WHERE name NOT IN ('main','temp')",
            [],
            |r| r.get(0),
        )?;
        let temporary: i64 =
            source
                .connection
                .query_row("SELECT count(*) FROM sqlite_temp_schema", [], |r| r.get(0))?;
        if attached != 0 || temporary != 0 {
            return Err(invalid());
        }
        Ok(())
    }
}
