use crate::{
    db::Paths,
    dto::MAX_SAFE_ID,
    error::{ApiError, Result},
};
use rusqlite::{Connection, OptionalExtension};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::Path,
};
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, GetDiskFreeSpaceExW,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

#[cfg(test)]
thread_local! {
    /// Unit tests pretend the disk has only this much room, for their own thread.
    pub(crate) static TEST_FREE_BYTES: std::cell::Cell<Option<u64>> =
        const { std::cell::Cell::new(None) };
}

/// Room for a copy of a database of this size.
pub(crate) fn copy_bytes(database_bytes: u64) -> u64 {
    database_bytes.saturating_add(65536)
}

/// An automatic copy also leaves room for one more whole database, so automatic copies can never
/// take the space the live one needs.
pub(crate) fn automatic_copy_bytes(database_bytes: u64) -> u64 {
    copy_bytes(database_bytes).saturating_add(database_bytes)
}

pub(crate) fn require_space(directory: &Path, bytes: u64) -> Result<()> {
    let mut available = 0;
    if unsafe {
        GetDiskFreeSpaceExW(
            wide(directory).as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    #[cfg(test)]
    if let Some(free) = TEST_FREE_BYTES.get() {
        available = free;
    }
    if available < bytes {
        return Err(ApiError::new(
            "storage_full",
            "There is not enough free disk space for this copy.",
        ));
    }
    Ok(())
}

pub(crate) fn database_bytes(connection: &Connection) -> Result<u64> {
    let pages: i64 = connection.pragma_query_value(None, "page_count", |row| row.get(0))?;
    let size: i64 = connection.pragma_query_value(None, "page_size", |row| row.get(0))?;
    u64::try_from(pages.saturating_mul(size)).map_err(|_| ApiError::internal())
}

pub(crate) fn read(path: &Path, limit: u64) -> Result<Option<String>> {
    use std::os::windows::fs::MetadataExt;

    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || metadata.len() > limit
    {
        return Err(ApiError::new(
            "storage_error",
            "Local storage information is invalid.",
        ));
    }
    let mut value = String::new();
    file.take(limit + 1).read_to_string(&mut value)?;
    if value.len() as u64 > limit {
        return Err(ApiError::new(
            "storage_error",
            "Local storage information is invalid.",
        ));
    }
    Ok(Some(value))
}

pub(crate) fn write(path: &Path, contents: &str) -> Result<()> {
    let temporary = path.with_extension(format!("{}.pending", Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = (|| {
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        if unsafe {
            MoveFileExW(
                wide(&temporary).as_ptr(),
                wide(path).as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

const ORDER_KEY: &str = "order_high_water";

pub(crate) fn valid_order_mark(value: &str) -> Option<i64> {
    value
        .parse::<i64>()
        .ok()
        .filter(|number| (0..=MAX_SAFE_ID).contains(number))
}

fn invalid_order_mark() -> ApiError {
    ApiError::new("storage_error", "The saved order number is invalid.")
}

fn local_order_mark(paths: &Paths) -> Result<i64> {
    Ok(read(&paths.root.join("order-high-water"), 32)?
        .map(|value| valid_order_mark(&value).ok_or_else(invalid_order_mark))
        .transpose()?
        .unwrap_or(0))
}

pub(crate) fn order_mark(paths: &Paths, connection: &Connection) -> Result<i64> {
    let local = local_order_mark(paths)?;
    let carried: Option<String> = connection
        .query_row(
            "SELECT value FROM app_meta WHERE key=?1",
            [ORDER_KEY],
            |row| row.get(0),
        )
        .optional()?;
    let carried = carried
        .map(|value| valid_order_mark(&value).ok_or_else(invalid_order_mark))
        .transpose()?
        .unwrap_or(0);
    let sales: i64 = connection.query_row(
        "SELECT COALESCE(MAX(order_number),0) FROM sales",
        [],
        |row| row.get(0),
    )?;
    Ok(local.max(carried).max(sales))
}

/// Raise this PC's mark to the open shop's highest order number. A shop that existed before the
/// mark was kept outside the database gets it here, before a later restore could roll it back.
pub(crate) fn raise_order_mark(paths: &Paths, connection: &Connection) -> Result<()> {
    let mark = order_mark(paths, connection)?;
    if mark > local_order_mark(paths)? {
        reserve_order_mark(paths, mark)?;
    }
    Ok(())
}

pub(crate) fn reserve_order_mark(paths: &Paths, number: i64) -> Result<()> {
    write(&paths.root.join("order-high-water"), &number.to_string())
}

pub(crate) fn carry_order_mark(connection: &Connection, number: i64) -> Result<()> {
    connection.execute(
        "INSERT INTO app_meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        (ORDER_KEY, number.to_string()),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::require_space;

    #[test]
    fn space_is_checked_on_the_destination_volume_without_allocating_a_copy() {
        let folder = tempfile::tempdir().unwrap();
        assert!(require_space(folder.path(), 1).is_ok());
        assert_eq!(
            require_space(folder.path(), u64::MAX).unwrap_err().code,
            "storage_full"
        );
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }
}
