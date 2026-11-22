//! Disposable development paths, compiled only with maintenance-cli.
use crate::error::{ApiError, Result};
use std::{
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
};

const MARKER: &str = ".safqa-disposable";
const MARKER_BYTES: &[u8] = b"Safqa disposable development directory\n";

fn invalid() -> ApiError {
    ApiError::validation(
        "path",
        "Use an explicitly prepared disposable development directory.",
    )
}

fn regular_metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(invalid());
        }
    }
    if metadata.file_type().is_symlink() || !(metadata.is_file() || metadata.is_dir()) {
        return Err(invalid());
    }
    Ok(Some(metadata))
}

fn plain_components(path: &Path) -> Result<()> {
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(invalid());
    }
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return Err(invalid());
    }
    let mut part = PathBuf::new();
    for component in path.components() {
        part.push(component);
        if !matches!(component, Component::Prefix(_)) {
            regular_metadata(&part)?;
        }
    }
    Ok(())
}

fn same_path(left: &Path, right: &Path) -> bool {
    left.to_string_lossy()
        .eq_ignore_ascii_case(&right.to_string_lossy())
}

fn development_location(path: &Path) -> Result<()> {
    plain_components(path)?;
    if !path
        .file_name()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.starts_with("safqa-dev-"))
    {
        return Err(invalid());
    }
    let parent = path.parent().ok_or_else(invalid)?.canonicalize()?;
    let mut bases = vec![std::env::temp_dir()];
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        bases.push(PathBuf::from(local).join("Safqa-development"));
    }
    if !bases
        .iter()
        .filter_map(|base| base.canonicalize().ok())
        .any(|base| same_path(&base, &parent))
    {
        return Err(invalid());
    }
    Ok(())
}

// Check before traversing: SQLite and recovery checks must never follow a junction.
fn plain_tree(path: &Path) -> Result<()> {
    let metadata = regular_metadata(path)?.ok_or_else(invalid)?;
    if metadata.is_dir() {
        for entry in fs::read_dir(path)? {
            plain_tree(&entry?.path())?;
        }
    }
    Ok(())
}

pub fn prepare_dir(path: &Path) -> Result<()> {
    development_location(path)?;
    match regular_metadata(path)? {
        Some(metadata) if metadata.is_dir() => {
            if fs::read_dir(path)?.next().transpose()?.is_some() {
                return Err(invalid());
            }
        }
        Some(_) => return Err(invalid()),
        None => fs::create_dir(path)?,
    }
    let mut marker = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path.join(MARKER))?;
    marker.write_all(MARKER_BYTES)?;
    marker.sync_all()?;
    Ok(())
}

pub fn database_path(dev_dir: &Path, database: &Path) -> Result<PathBuf> {
    named_path(dev_dir, database, "safqa.db")
}

fn named_path(dev_dir: &Path, path: &Path, name: &str) -> Result<PathBuf> {
    development_location(dev_dir)?;
    plain_tree(dev_dir)?;
    if fs::read(dev_dir.join(MARKER))? != MARKER_BYTES {
        return Err(invalid());
    }
    plain_components(path)?;
    if path.file_name().and_then(|name| name.to_str()) != Some(name) {
        return Err(invalid());
    }
    let root = dev_dir.canonicalize()?;
    let parent = path.parent().ok_or_else(invalid)?.canonicalize()?;
    if !same_path(&root, &parent) {
        return Err(invalid());
    }
    Ok(parent.join(name))
}

pub fn legacy_snapshot_path(dev_dir: &Path, source: &Path) -> Result<PathBuf> {
    let path = named_path(dev_dir, source, "legacy-snapshot.sqlite3")?;
    require_closed_data_file(&path)?;
    Ok(path)
}

pub fn import_report_path(dev_dir: &Path) -> Result<PathBuf> {
    named_path(
        dev_dir,
        &dev_dir.join("import-report.json"),
        "import-report.json",
    )
}

pub fn raw_baseline_path(dev_dir: &Path) -> Result<PathBuf> {
    named_path(
        dev_dir,
        &dev_dir.join("rust-baseline.json"),
        "rust-baseline.json",
    )
}

pub fn require_no_data_sidecars(path: &Path) -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        if regular_metadata(Path::new(&name))?.is_some() {
            return Err(invalid());
        }
    }
    Ok(())
}

pub fn require_closed_data_file(path: &Path) -> Result<()> {
    if !regular_metadata(path)?.is_some_and(|metadata| metadata.is_file()) {
        return Err(invalid());
    }
    require_no_data_sidecars(path)
}

pub fn require_fresh_data_artifact(path: &Path) -> Result<()> {
    if regular_metadata(path)?.is_some() {
        return Err(invalid());
    }
    require_no_data_sidecars(path)
}
