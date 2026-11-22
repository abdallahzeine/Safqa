use super::{invalid_path, single_link_info};
use rusqlite::Connection;
use safqa::error::{ApiError, Result};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_READ_DATA, FileDispositionInfo, SetFileInformationByHandle,
};

const MAX_SQL_BYTES: usize = 4096;

#[rustfmt::skip]
const CREATE_SELECTOR: &[&str] = &[
    "CREATE", "TRIGGER", "dev_abort_second_sale_item",
    "BEFORE", "INSERT", "ON", "sale_items",
    "WHEN", "EXISTS", "(", "SELECT", "1", "FROM", "sale_items", "WHERE", "sale_id", "=", "NEW", ".", "sale_id", ")",
    "BEGIN",
    "SELECT", "RAISE", "(", "ABORT", ",", "'disposable rollback check'", ")", ";",
    "END", ";",
];
const DROP_SELECTOR: &[&str] = &["DROP", "TRIGGER", "dev_abort_second_sale_item", ";"];

const TEMP_TRIGGER: &str = "CREATE TEMP TRIGGER dev_abort_second_sale_item
BEFORE INSERT ON main.sale_items
WHEN EXISTS (SELECT 1 FROM main.sale_items WHERE sale_id = NEW.sale_id)
BEGIN
  SELECT RAISE(ABORT, 'disposable rollback check');
END;";

pub(super) enum Action {
    Arm,
    Disarm,
}

impl Action {
    pub(super) fn read(input: impl Read) -> Result<Self> {
        let mut bytes = Vec::new();
        input
            .take((MAX_SQL_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        let invalid = || ApiError::validation("input", "Invalid checkout fault statement.");
        if bytes.len() > MAX_SQL_BYTES {
            return Err(invalid());
        }
        let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
        if matches_selector(text, CREATE_SELECTOR) {
            Ok(Self::Arm)
        } else if matches_selector(text, DROP_SELECTOR) {
            Ok(Self::Disarm)
        } else {
            Err(invalid())
        }
    }

    pub(super) fn apply(self, root: &Path, database: &File) -> Result<bool> {
        let path = marker_path(root, database)?;
        match self {
            Self::Arm => {
                if open_marker(&path, 0)?.is_none() {
                    OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .share_mode(0)
                        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                        .open(path)?;
                }
                Ok(true)
            }
            Self::Disarm => {
                if let Some(file) = open_marker(&path, DELETE)? {
                    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
                    // Retire the checked directory entry by its exclusive handle.
                    if unsafe {
                        SetFileInformationByHandle(
                            file.as_raw_handle(),
                            FileDispositionInfo,
                            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                            std::mem::size_of_val(&disposition) as u32,
                        )
                    } == 0
                    {
                        return Err(io::Error::last_os_error().into());
                    }
                }
                Ok(false)
            }
        }
    }
}

fn matches_selector(mut text: &str, tokens: &[&str]) -> bool {
    let mut previous_word = false;
    for token in tokens {
        let trimmed = text.trim_ascii_start();
        let word = token.as_bytes()[0].is_ascii_alphanumeric();
        if word && previous_word && trimmed.len() == text.len() {
            return false;
        }
        let Some(rest) = trimmed.strip_prefix(token) else {
            return false;
        };
        text = rest;
        previous_word = word;
    }
    text.trim_ascii().is_empty()
}

fn marker_path(root: &Path, database: &File) -> Result<PathBuf> {
    let info = single_link_info(database)?;
    let creation = info.ftCreationTime;
    Ok(root.join(format!(
        ".safqa-checkout-fault-{:08x}-{:08x}{:08x}-{:08x}{:08x}",
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        creation.dwHighDateTime,
        creation.dwLowDateTime,
    )))
}

fn open_marker(path: &Path, access: u32) -> Result<Option<File>> {
    let file = match OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | FILE_READ_DATA | access)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let info = single_link_info(&file)?;
    if info.nFileSizeHigh != 0 || info.nFileSizeLow != 0 {
        return Err(invalid_path());
    }
    Ok(Some(file))
}

pub(super) fn is_armed(root: &Path, database: &File) -> Result<bool> {
    Ok(open_marker(&marker_path(root, database)?, 0)?.is_some())
}

pub(super) fn install(connection: &Connection) -> Result<()> {
    connection.execute_batch(TEMP_TRIGGER)?;
    Ok(())
}
