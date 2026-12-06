//! Internal Windows restore staging only. Selection and Paths stay in Rust.
//! Caller owns eligibility, Store/single-instance exclusion and directory ACLs.

#[cfg(windows)]
pub(crate) use windows::daily_copy_sources;
#[cfg(windows)]
pub use windows::{PreparedRestore, build_staging};

#[cfg(windows)]
mod windows {
    use crate::{
        daily_backup::daily_filename,
        db::{self, Identity, Paths},
        dto::{DailyCopy, RecoveryReason},
        error::{ApiError, Result},
        migrations::SCHEMA_VERSION,
        time::UtcMicros,
    };
    use rusqlite::{Connection, OpenFlags, OptionalExtension};
    use std::{
        fs::{self, File, OpenOptions},
        io::{self, Read, Seek, SeekFrom},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::{Component, Path, PathBuf, Prefix},
    };
    use uuid::Uuid;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetDriveTypeW, GetFileInformationByHandle,
    };

    const SIDECARS: &[&str] = &["-journal", "-wal", "-shm"];

    /// Closed reusable evidence, not authorization or a registered candidate.
    /// No guards survive return; the next caller must pin/revalidate these bytes.
    pub struct PreparedRestore {
        path: PathBuf,
        identity: Identity,
        sha256: String,
        backup_created_at: Option<UtcMicros>,
    }
    impl PreparedRestore {
        pub fn path(&self) -> &Path {
            &self.path
        }
        pub fn identity(&self) -> &Identity {
            &self.identity
        }
        pub fn sha256(&self) -> &str {
            &self.sha256
        }
        pub fn backup_created_at(&self) -> Option<&UtcMicros> {
            self.backup_created_at.as_ref()
        }
    }

    fn invalid() -> ApiError {
        ApiError::new(
            "invalid_backup",
            "The selected backup or staging storage is invalid.",
        )
    }
    fn unsupported() -> ApiError {
        ApiError::new("unsupported_schema", "The backup format is not supported.")
    }
    fn validation_error(failure: db::OpenFailure) -> ApiError {
        if matches!(failure.reason, RecoveryReason::NewerSchema)
            || failure
                .schema_version
                .is_some_and(|v| !(1..=SCHEMA_VERSION).contains(&v))
        {
            unsupported()
        } else {
            invalid()
        }
    }
    fn exists(path: &Path) -> io::Result<bool> {
        match fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }
    fn sidecar(path: &Path, suffix: &str) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    }
    fn no_sidecars(path: &Path) -> Result<()> {
        for suffix in SIDECARS {
            if exists(&sidecar(path, suffix))? {
                return Err(invalid());
            }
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
        let tail = value
            .strip_prefix(r"\\?\")
            .unwrap_or(value)
            .get(3..)
            .ok_or_else(invalid)?;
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
                        && p.chars()
                            .all(|c| c.is_ascii_digit() || "\u{b9}\u{b2}\u{b3}".contains(c))
                })
            {
                return Err(invalid());
            }
        }
        Ok(())
    }
    fn drive_type(path: &Path) -> Result<u32> {
        safe_path(path)?;
        let value = text(path)?;
        let drive = format!("{}\\", &value[..2]);
        let wide: Vec<u16> = std::ffi::OsStr::new(&drive)
            .encode_wide()
            .chain(Some(0))
            .collect();
        // A validated absolute drive prefix supplies a terminated UTF-16 root.
        Ok(unsafe { GetDriveTypeW(wide.as_ptr()) })
    }
    fn info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
        let mut value = BY_HANDLE_FILE_INFORMATION::default();
        // File owns the handle; the output structure is writable for this call.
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
    fn pin_directory(path: &Path, pins: &mut Vec<File>) -> Result<()> {
        let file = OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        info(&file)?;
        if !file.metadata()?.is_dir() || !same(&path.canonicalize()?, path)? {
            return Err(invalid());
        }
        pins.push(file);
        Ok(())
    }
    fn pin_ancestry(path: &Path, pins: &mut Vec<File>) -> Result<()> {
        if !matches!(drive_type(path)?, 2 | 3 | 6) {
            return Err(invalid());
        }
        let mut part = PathBuf::new();
        for component in path.components() {
            part.push(component);
            if !matches!(component, Component::Prefix(_)) {
                pin_directory(&part, pins)?;
            }
        }
        Ok(())
    }
    fn regular(path: &Path) -> Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        file_id(&file)?;
        if !same(&path.canonicalize()?, path)? {
            return Err(invalid());
        }
        Ok(file)
    }
    fn bind_paths(paths: &Paths, pins: &mut Vec<File>) -> Result<Paths> {
        if drive_type(&paths.root)? != 3 {
            return Err(invalid());
        }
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
        if exists(&owned.staging)? {
            pin_directory(&owned.staging, pins)?;
        }
        Ok(owned)
    }

    fn closed_header(file: &mut File) -> Result<()> {
        file.seek(SeekFrom::Start(0))?;
        let mut header = [0u8; 100];
        file.read_exact(&mut header).map_err(|_| invalid())?;
        let raw_page_size = u16::from_be_bytes([header[16], header[17]]);
        let page_size = if raw_page_size == 1 {
            65536u64
        } else {
            u64::from(raw_page_size)
        };
        let pages = u32::from_be_bytes(header[28..32].try_into().map_err(|_| invalid())?);
        // Refuse WAL format and incomplete/stale size evidence rather than trying
        // recovery or treating a potentially live main file as a complete backup.
        if &header[..16] != b"SQLite format 3\0"
            || header[18..20] != [1, 1]
            || !(512..=65536).contains(&page_size)
            || !page_size.is_power_of_two()
            || pages == 0
            || header[24..28] != header[92..96]
            || file.metadata()?.len() != u64::from(pages) * page_size
        {
            return Err(invalid());
        }
        file.seek(SeekFrom::Start(0))?;
        Ok(())
    }
    fn inspect_backup(connection: &Connection) -> Result<(Identity, Option<UtcMicros>)> {
        let identity = db::validate(connection).map_err(validation_error)?;
        let timestamp: Option<String> = connection
            .query_row(
                "SELECT value FROM app_meta WHERE key='backup_created_at_utc'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok((
            identity,
            timestamp
                .as_deref()
                .map(UtcMicros::parse)
                .transpose()
                .map_err(|_| invalid())?,
        ))
    }

    pub(crate) struct DailyCopySource {
        pub copy: DailyCopy,
        pub path: PathBuf,
    }

    pub(crate) fn daily_copy_sources(
        paths: &Paths,
        name: Option<&str>,
    ) -> Result<Vec<DailyCopySource>> {
        if name.is_some_and(|name| !daily_filename(name)) {
            return Err(ApiError::validation(
                "daily_copy",
                "Choose a daily copy name.",
            ));
        }
        if !exists(&paths.root)? {
            return Ok(Vec::new());
        }
        let mut pins = Vec::new();
        pin_ancestry(&paths.root, &mut pins)?;
        let backups = paths.root.join("backups");
        let daily = backups.join("daily");
        for directory in [&backups, &daily] {
            if !exists(directory)? {
                return Ok(Vec::new());
            }
            pin_directory(directory, &mut pins)?;
        }

        let mut copies = Vec::new();
        for database in uuid_directories(fs::read_dir(daily)?) {
            let mut database_pins = Vec::new();
            if pin_directory(&database, &mut database_pins).is_err() {
                continue;
            }
            let Ok(epochs) = fs::read_dir(database) else {
                continue;
            };
            for epoch in uuid_directories(epochs) {
                if let Ok(found) = daily_copies_in_epoch(&epoch, name) {
                    copies.extend(found);
                }
            }
        }
        copies.sort_unstable_by(|a, b| {
            b.copy
                .created_at
                .cmp(&a.copy.created_at)
                .then_with(|| a.path.cmp(&b.path))
        });
        Ok(copies)
    }

    fn uuid_directories(entries: fs::ReadDir) -> impl Iterator<Item = PathBuf> {
        entries.flatten().filter_map(|entry| {
            Uuid::parse_str(entry.file_name().to_str()?).ok()?;
            Some(entry.path())
        })
    }

    fn daily_copies_in_epoch(epoch: &Path, name: Option<&str>) -> Result<Vec<DailyCopySource>> {
        let mut pins = Vec::new();
        pin_directory(epoch, &mut pins)?;
        Ok(fs::read_dir(epoch)?
            .flatten()
            .filter_map(|entry| {
                let filename = entry.file_name();
                let filename = filename.to_str()?;
                if name.is_some_and(|name| filename != name) || !daily_filename(filename) {
                    return None;
                }
                let path = entry.path();
                let created_at = daily_copy_date(&path).ok()?;
                let copy = DailyCopy {
                    name: filename.to_owned(),
                    created_at,
                };
                Some(DailyCopySource { copy, path })
            })
            .collect())
    }

    fn daily_copy_date(path: &Path) -> Result<UtcMicros> {
        let mut frozen = regular(path)?;
        no_sidecars(path)?;
        closed_header(&mut frozen)?;
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let inspected = inspect_backup(&connection);
        let closed = connection
            .close()
            .map_err(|(_, error)| ApiError::from(error));
        let (_, created_at) = inspected?;
        closed?;
        no_sidecars(path)?;
        created_at.ok_or_else(invalid)
    }

    /// Prepare a new closed staging image from a Rust-held native selection.
    /// Supports frozen, complete DELETE files without any SQLite sidecars only.
    /// Never touches Store/live storage or deletes failed/previous evidence.
    pub fn build_staging(paths: &Paths, selected_backup: &Path) -> Result<PreparedRestore> {
        let mut pins = Vec::new();
        let owned = bind_paths(paths, &mut pins)?;
        safe_path(selected_backup)?;
        if same(selected_backup, &owned.database)?
            || SIDECARS
                .iter()
                .any(|suffix| text(selected_backup).is_ok_and(|p| p.ends_with(suffix)))
        {
            return Err(invalid());
        }
        pin_ancestry(selected_backup.parent().ok_or_else(invalid)?, &mut pins)?;
        // Unlike SQLite mode=ro alone, this OS handle excludes existing and new
        // data writers/deleters for the complete source validation/copy interval.
        let mut frozen = regular(selected_backup)?;
        let original_id = file_id(&frozen)?;
        let original_metadata = frozen.metadata()?;
        crate::local_storage::require_space(
            &owned.root,
            original_metadata.len().saturating_add(65536),
        )?;
        no_sidecars(selected_backup)?;
        closed_header(&mut frozen)?;
        let original_hash = db::file_sha256(selected_backup)?;
        let source = Connection::open_with_flags(
            selected_backup,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        // No source PRAGMA writes, configuration, checkpoint or SQLite recovery.
        let prepared = (|| {
            let (identity, backup_created_at) = inspect_backup(&source)?;
            no_sidecars(selected_backup)?;
            match fs::create_dir(&owned.staging) {
                Ok(()) => pin_directory(&owned.staging, &mut pins)?,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    pin_directory(&owned.staging, &mut pins)?;
                }
                Err(e) => return Err(e.into()),
            }
            let directory = owned.staging.join(format!("restore-{}", Uuid::new_v4()));
            fs::create_dir(&directory)?;
            pin_directory(&directory, &mut pins)?;
            let path = directory.join("restore.sqlite3");
            no_sidecars(&path)?;
            let mut output = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&path)?;
            let output_id = file_id(&output)?;
            if output_id == original_id || output_id.0 != info(&pins[0])?.dwVolumeSerialNumber {
                return Err(invalid());
            }
            frozen.seek(SeekFrom::Start(0))?;
            if io::copy(&mut frozen, &mut output)? != original_metadata.len() {
                return Err(invalid());
            }
            output.sync_all()?;
            let copy = Connection::open_with_flags(
                &path,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            let checked = (|| {
                db::configure(&copy)?;
                if inspect_backup(&copy)? != (identity.clone(), backup_created_at) {
                    return Err(invalid());
                }
                db::verify_backup_contents(&source, &copy).map_err(|_| invalid())
            })();
            let closed = copy.close().map_err(|(_, e)| ApiError::from(e));
            checked?;
            closed?;
            no_sidecars(&path)?;
            output.sync_all()?;
            drop(output);
            let mut final_file = regular(&path)?;
            if file_id(&final_file)? != output_id {
                return Err(invalid());
            }
            closed_header(&mut final_file)?;
            let reopened = Connection::open_with_flags(
                &path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            let inspected = inspect_backup(&reopened);
            let closed = reopened.close().map_err(|(_, e)| ApiError::from(e));
            let inspected = inspected?;
            closed?;
            if inspected != (identity.clone(), backup_created_at) {
                return Err(invalid());
            }
            no_sidecars(&path)?;
            no_sidecars(selected_backup)?;
            closed_header(&mut frozen)?;
            let after = frozen.metadata()?;
            let sha256 = db::file_sha256(&path)?;
            if file_id(&frozen)? != original_id
                || after.len() != original_metadata.len()
                || after.modified()? != original_metadata.modified()?
                || db::file_sha256(selected_backup)? != original_hash
                || sha256 != original_hash
                || inspect_backup(&source)? != (identity.clone(), backup_created_at)
            {
                return Err(invalid());
            }
            Ok(PreparedRestore {
                path,
                identity,
                sha256,
                backup_created_at,
            })
        })();
        let closed = source.close().map_err(|(_, e)| ApiError::from(e));
        let prepared = prepared?;
        closed?;
        no_sidecars(selected_backup)?;
        Ok(prepared)
    }
}
