//! Internal Windows selection -> closed legacy SQLite image, not a validated import.
//! Caller owns selection authority, FirstRun/Store exclusion and directory lifetime.

#[cfg(windows)]
pub use windows::{PreparedLegacySnapshot, capture};

#[cfg(windows)]
mod windows {
    use crate::{
        db::{self, Paths},
        error::{ApiError, Result},
    };
    use rusqlite::{Connection, OpenFlags, backup::StepResult};
    use std::{
        fs::{self, File, OpenOptions},
        io::{self, Read, Seek, SeekFrom},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::{Component, Path, PathBuf, Prefix},
        time::Duration,
    };
    use uuid::Uuid;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetDriveTypeW, GetFileInformationByHandle,
    };

    const SIDECARS: &[&str] = &["-journal", "-wal", "-shm"];
    type FileId = (u32, u32, u32);

    /// No file/directory guards survive return. The next owner must freeze and
    /// revalidate path/hash before import, and retain/clean this evidence explicitly.
    /// This image has legacy schema; it is neither a candidate nor authorization.
    pub struct PreparedLegacySnapshot {
        path: PathBuf,
        sha256: String,
        source_filename: String,
    }
    impl PreparedLegacySnapshot {
        pub fn path(&self) -> &Path {
            &self.path
        }
        pub fn sha256(&self) -> &str {
            &self.sha256
        }
        pub fn source_filename(&self) -> &str {
            &self.source_filename
        }
    }

    fn invalid() -> ApiError {
        ApiError::new(
            "import_invalid",
            "The selected legacy database or staging storage is invalid.",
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
    fn sidecar(path: &Path, suffix: &str) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        name.into()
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
    fn within(path: &Path, root: &Path) -> Result<bool> {
        let path = text(path)?;
        let root = text(root)?;
        Ok(path == root || path.starts_with(&(root + "\\")))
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
                        && p.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c))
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
        Ok(unsafe { GetDriveTypeW(wide.as_ptr()) })
    }
    fn info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
        let mut value = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut value) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
        if value.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid());
        }
        Ok(value)
    }
    fn file_id(file: &File) -> Result<FileId> {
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
        safe_path(path)?;
        let mut part = PathBuf::new();
        for component in path.components() {
            part.push(component);
            if !matches!(component, Component::Prefix(_)) {
                pin_directory(&part, pins)?;
            }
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
    fn header(file: &mut File) -> Result<[u8; 100]> {
        file.seek(SeekFrom::Start(0))?;
        let mut bytes = [0; 100];
        file.read_exact(&mut bytes).map_err(|_| invalid())?;
        if &bytes[..16] != b"SQLite format 3\0" {
            return Err(invalid());
        }
        Ok(bytes)
    }

    struct Source {
        main: File,
        wal: bool,
        sidecars: Vec<(PathBuf, File)>,
    }
    impl Source {
        fn open(path: &Path, owned: &Paths, pins: &mut Vec<File>) -> Result<Self> {
            safe_path(path)?;
            if !matches!(drive_type(path)?, 2 | 3)
                || within(path, &owned.root)?
                || SIDECARS
                    .iter()
                    .any(|s| text(path).is_ok_and(|p| p.ends_with(s)))
            {
                return Err(invalid());
            }
            // Never SQLite-open project/reference originals or normal live storage.
            let project = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .and_then(Path::parent)
                .ok_or_else(invalid)?;
            if within(path, project)? {
                return Err(invalid());
            }
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                if within(path, &PathBuf::from(local).join("com.safqa.pos"))? {
                    return Err(invalid());
                }
            }
            pin_ancestry(path.parent().ok_or_else(invalid)?, pins)?;
            let mut main = regular(path, FILE_SHARE_READ | FILE_SHARE_WRITE)?;
            let bytes = header(&mut main)?;
            let wal = match bytes[18..20] {
                [1, 1] => false,
                [2, 2] => true,
                _ => return Err(invalid()),
            };
            let mut sidecars = Vec::new();
            if wal {
                // Existing complete evidence only. Pins deny unlink/replacement,
                // allow the writer, and avoid SQLite creating a missing WAL/SHM.
                if exists(&sidecar(path, "-journal"))? {
                    return Err(invalid());
                }
                for (suffix, minimum) in [("-wal", 32), ("-shm", 32768)] {
                    let name = sidecar(path, suffix);
                    let file = regular(&name, FILE_SHARE_READ | FILE_SHARE_WRITE)?;
                    if file.metadata()?.len() < minimum {
                        return Err(invalid());
                    }
                    sidecars.push((name, file));
                }
            } else {
                // Deliberately bounded: DELETE inputs must have no active writer.
                // Keep the first identity pin across this transition.
                let mut frozen = regular(path, FILE_SHARE_READ)?;
                if file_id(&main)? != file_id(&frozen)? || header(&mut frozen)?[18..20] != [1, 1] {
                    return Err(invalid());
                }
                main = frozen;
                no_sidecars(path)?;
            }
            Ok(Self {
                main,
                wal,
                sidecars,
            })
        }
        fn unchanged_identity(&self, path: &Path) -> Result<()> {
            if file_id(&self.main)? != file_id(&regular(path, FILE_SHARE_READ | FILE_SHARE_WRITE)?)?
            {
                return Err(invalid());
            }
            if self.wal {
                if exists(&sidecar(path, "-journal"))? {
                    return Err(invalid());
                }
                for (name, file) in &self.sidecars {
                    if file_id(file)?
                        != file_id(&regular(name, FILE_SHARE_READ | FILE_SHARE_WRITE)?)?
                    {
                        return Err(invalid());
                    }
                }
            } else {
                no_sidecars(path)?;
            }
            Ok(())
        }
    }

    fn readonly(path: &Path) -> Result<Connection> {
        let value = path.to_str().ok_or_else(invalid)?;
        let value = value
            .strip_prefix(r"\\?\")
            .unwrap_or(value)
            .replace('\\', "/");
        let mut uri = String::from("file:///");
        for byte in value.bytes() {
            if byte.is_ascii_alphanumeric() || b"/:-._~".contains(&byte) {
                uri.push(byte as char);
            } else {
                uri.push_str(&format!("%{byte:02X}"));
            }
        }
        // Pinned bundled Windows VFS supports readonly_shm: existing mappings
        // are read-only, and an unusable read mark safely refuses capture.
        uri.push_str("?mode=ro&readonly_shm=1");
        let connection = Connection::open_with_flags(
            uri,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::from_millis(1000))?;
        connection.pragma_update(None, "query_only", true)?;
        connection.pragma_update(None, "trusted_schema", false)?;
        if !connection.is_readonly(rusqlite::MAIN_DB)?
            || connection.pragma_query_value(None, "query_only", |r| r.get::<_, i64>(0))? != 1
        {
            return Err(invalid());
        }
        Ok(connection)
    }
    fn integrity(connection: &Connection) -> Result<()> {
        let messages = connection
            .prepare("PRAGMA integrity_check")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if messages != ["ok"] {
            return Err(invalid());
        }
        Ok(())
    }
    fn schema(
        connection: &Connection,
    ) -> rusqlite::Result<Vec<(String, String, String, i64, Option<String>)>> {
        connection
            .prepare(
                "SELECT type,name,tbl_name,rootpage,sql FROM sqlite_schema ORDER BY type,name",
            )?
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect()
    }
    fn metadata(connection: &Connection) -> rusqlite::Result<(i64, i64)> {
        Ok((
            connection.pragma_query_value(None, "application_id", |r| r.get(0))?,
            connection.pragma_query_value(None, "user_version", |r| r.get(0))?,
        ))
    }

    /// Source selection stays in Rust. Root exists; every attempt creates fresh
    /// staging evidence. Never cleans failures or earlier attempts. WAL writers
    /// may commit while one established deferred read snapshot is held.
    pub fn capture(paths: &Paths, selected_source: &Path) -> Result<PreparedLegacySnapshot> {
        let mut pins = Vec::new();
        let owned = bind_paths(paths, &mut pins)?;
        let held = Source::open(selected_source, &owned, &mut pins)?;
        let source_filename = selected_source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(invalid)?
            .to_owned();
        let mut source = readonly(selected_source)?;
        let prepared = (|| {
            let snapshot = source.transaction()?;
            // BEGIN DEFERRED alone does not establish a snapshot. Read main
            // schema BEFORE reserving output; the same transaction spans backup
            // and comparison, including all committed WAL frames at this point.
            let expected_schema = schema(&snapshot)?;
            let expected_metadata = metadata(&snapshot)?;
            let mode: String = snapshot.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
            if !mode.eq_ignore_ascii_case(if held.wal { "wal" } else { "delete" }) {
                return Err(invalid());
            }
            held.unchanged_identity(selected_source)?;
            match fs::create_dir(&owned.staging) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
            pin_directory(&owned.staging, &mut pins)?;
            let directory = owned
                .staging
                .join(format!("legacy-snapshot-{}", Uuid::new_v4()));
            fs::create_dir(&directory)?;
            pin_directory(&directory, &mut pins)?;
            let path = directory.join("legacy.sqlite3");
            no_sidecars(&path)?;
            let output = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&path)?;
            let output_id = file_id(&output)?;
            let mut copy = Connection::open_with_flags(
                &path,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            let built = (|| {
                copy.busy_timeout(Duration::from_millis(1000))?;
                {
                    let backup = rusqlite::backup::Backup::new(&snapshot, &mut copy)?;
                    loop {
                        match backup.step(128)? {
                            StepResult::Done => break,
                            StepResult::More => {}
                            StepResult::Busy | StepResult::Locked => return Err(busy()),
                            _ => return Err(invalid()),
                        }
                    }
                }
                // Only the copy receives persistent PRAGMAs. No schema/defaults,
                // Safqa identity, migration or timestamp is added.
                db::configure(&copy)?;
                integrity(&copy)?;
                db::verify_backup_contents(&snapshot, &copy).map_err(|_| invalid())?;
                if schema(&copy)? != expected_schema || metadata(&copy)? != expected_metadata {
                    return Err(invalid());
                }
                Ok(())
            })();
            let closed = copy.close().map_err(|(_, e)| ApiError::from(e));
            built?;
            closed?;
            no_sidecars(&path)?;
            output.sync_all()?;
            drop(output);
            let mut frozen = regular(&path, FILE_SHARE_READ)?;
            if file_id(&frozen)? != output_id || header(&mut frozen)?[18..20] != [1, 1] {
                return Err(invalid());
            }
            let verify = readonly(&path)?;
            let verified = (|| {
                integrity(&verify)?;
                db::verify_backup_contents(&snapshot, &verify).map_err(|_| invalid())?;
                if schema(&verify)? != expected_schema || metadata(&verify)? != expected_metadata {
                    return Err(invalid());
                }
                Ok(())
            })();
            let closed = verify.close().map_err(|(_, e)| ApiError::from(e));
            verified?;
            closed?;
            no_sidecars(&path)?;
            let sha256 = db::file_sha256(&path)?;
            held.unchanged_identity(selected_source)?;
            snapshot.commit()?;
            Ok(PreparedLegacySnapshot {
                path,
                sha256,
                source_filename,
            })
        })();
        let closed = source.close().map_err(|(_, e)| ApiError::from(e));
        let prepared = prepared?;
        closed?;
        held.unchanged_identity(selected_source)?;
        Ok(prepared)
    }
}
