use safqa::{
    auth,
    db::{self, Paths},
    development,
    dto::{self, Login, Reference, SaleCreate},
    error::{ApiError, Result},
    operation_commands, sales_commands,
    state::Store,
};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
    ptr,
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_READ_DATA, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        GetFileInformationByHandle,
    },
    System::Console::{
        ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT,
        ENABLE_VIRTUAL_TERMINAL_INPUT, GetConsoleMode, GetConsoleWindow, ReadConsoleW,
        SetConsoleMode, WriteConsoleW,
    },
};

#[path = "checkout_fault.rs"]
mod checkout_fault;

pub(super) fn exec_sql(dev_dir: &Path, paths: &Paths) -> Result<Value> {
    let guarded = PinnedDatabase::open(paths, true)?;
    let action = checkout_fault::Action::read(io::stdin().lock())?;
    development::database_path(dev_dir, &paths.database)?;
    preflight(paths)?;
    let armed = action.apply(&paths.root, &guarded.file)?;
    Ok(json!({"armed": armed}))
}

pub(super) enum Command {
    SaleCreate,
    OperationLookup,
}

impl Command {
    pub(super) fn parse(name: &str) -> Result<Self> {
        match name {
            "sale_create" => Ok(Self::SaleCreate),
            "operation_lookup" => Ok(Self::OperationLookup),
            _ => Err(super::invalid()),
        }
    }

    pub(super) fn run(self, dev_dir: &Path, paths: Paths, input_file: &Path) -> Result<Value> {
        let guarded = PinnedDatabase::open(&paths, false)?;

        let input_error = || ApiError::validation("input", "Invalid command input.");
        if !fs::metadata(input_file)?.is_file() {
            return Err(input_error());
        }
        let input: Value =
            serde_json::from_slice(&fs::read(input_file)?).map_err(|_| input_error())?;
        match self {
            Self::SaleCreate => {
                dto::decode::<SaleCreate>(input.clone())?;
            }
            Self::OperationLookup => {
                dto::decode::<Reference>(input.clone())?;
            }
        }

        let login = prompt()?;
        development::database_path(dev_dir, &paths.database)?;
        preflight(&paths)?;
        single_link_info(&guarded.file)?;
        let mut store = Store::startup(paths);
        let session_id = auth::login(&mut store, &login)?.session_id;
        drop(login);
        let body = json!({"request": {"session_id": session_id, "input": input}});
        let result = match self {
            Self::SaleCreate => {
                if checkout_fault::is_armed(&store.paths.root, &guarded.file)? {
                    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
                    checkout_fault::install(&database.connection)?;
                }
                serde_json::to_value(sales_commands::sale_create(&store, body, &mut None)?)
            }
            Self::OperationLookup => {
                serde_json::to_value(operation_commands::operation_lookup(&store, body)?)
            }
        };
        result.map_err(|_| ApiError::internal())
    }
}

struct PinnedDatabase {
    _directory: File,
    file: File,
}

impl PinnedDatabase {
    fn open(paths: &Paths, exclusive: bool) -> Result<Self> {
        let directory = pin(&paths.root, FILE_FLAG_BACKUP_SEMANTICS, SHARED)?;
        preflight(paths)?;
        let file = pin_database_with_share(&paths.database, if exclusive { 0 } else { SHARED })?;
        Ok(Self {
            _directory: directory,
            file,
        })
    }
}

fn preflight(paths: &Paths) -> Result<()> {
    // Startup normally tries to reconcile replacement evidence. This route requires a closed DB.
    if db::replacement_pending(paths)? {
        return Err(ApiError::new(
            "recovery_required",
            "Storage recovery is required.",
        ));
    }
    development::require_closed_data_file(&paths.database)
}

fn invalid_path() -> ApiError {
    ApiError::validation(
        "path",
        "Use an explicitly prepared disposable development directory.",
    )
}

const SHARED: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE;

pub(super) fn pin_route_database(
    paths: &Paths,
    can_reconcile: bool,
) -> Result<(File, Option<File>)> {
    let directory = pin(&paths.root, FILE_FLAG_BACKUP_SEMANTICS, SHARED)?;
    let file = if paths.database.try_exists()? {
        // Startup reconciliation may need to retire or roll back the live file.
        let share = if can_reconcile && db::replacement_pending(paths)? {
            SHARED | FILE_SHARE_DELETE
        } else {
            SHARED
        };
        Some(pin_database_with_share(&paths.database, share)?)
    } else {
        None
    };
    Ok((directory, file))
}

pub(super) fn pin_database(path: &Path) -> Result<File> {
    pin_database_with_share(path, SHARED)
}

fn pin_database_with_share(path: &Path, share: u32) -> Result<File> {
    let file = pin(path, 0, share)?;
    single_link_info(&file)?;
    Ok(file)
}

fn pin(path: &Path, flags: u32, share: u32) -> Result<File> {
    // Metadata-only access bypasses Windows sharing checks. FILE_READ_DATA
    // (FILE_LIST_DIRECTORY on the root) makes the specified share mode apply.
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | FILE_READ_DATA)
        .share_mode(share)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | flags)
        .open(path)?;
    if file_info(&file)?.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(invalid_path());
    }
    Ok(file)
}

fn file_info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The File owns a live handle and info is writable for the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(info)
}

fn single_link_info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
    let info = file_info(file)?;
    if info.nNumberOfLinks != 1
        || info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0
    {
        return Err(invalid_path());
    }
    Ok(info)
}

fn console_error() -> ApiError {
    ApiError::new(
        "console_unavailable",
        "A usable Windows console is required for credential entry.",
    )
}

struct ConsoleMode<'a> {
    input: &'a File,
    original: u32,
    restore_needed: bool,
}

impl<'a> ConsoleMode<'a> {
    fn hide_input(input: &'a File) -> Result<Self> {
        let mut original = 0;
        // CONIN$ is owned by input and remains live for the guard's lifetime.
        if unsafe { GetConsoleMode(input.as_raw_handle(), &mut original) } == 0 {
            return Err(console_error());
        }
        let raw = original
            & !(ENABLE_LINE_INPUT
                | ENABLE_ECHO_INPUT
                | ENABLE_PROCESSED_INPUT
                | ENABLE_VIRTUAL_TERMINAL_INPUT);
        if unsafe { SetConsoleMode(input.as_raw_handle(), raw) } == 0 {
            return Err(console_error());
        }
        Ok(Self {
            input,
            original,
            restore_needed: true,
        })
    }

    fn restore(&mut self) -> Result<()> {
        if self.restore_needed {
            if unsafe { SetConsoleMode(self.input.as_raw_handle(), self.original) } == 0 {
                return Err(console_error());
            }
            self.restore_needed = false;
        }
        Ok(())
    }
}

impl Drop for ConsoleMode<'_> {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

fn prompt() -> Result<Login> {
    // CREATE_NO_WINDOW can expose console handles with no interactive endpoint.
    // A pseudoconsole still has a message-only window handle.
    if unsafe { GetConsoleWindow() }.is_null() {
        return Err(console_error());
    }
    let open_console = |name: &str| {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(name)
            .map_err(|_| console_error())
    };
    let input = open_console("CONIN$")?;
    let output = open_console("CONOUT$")?;
    let mut mode = ConsoleMode::hide_input(&input)?;
    let credentials = (|| {
        let username = hidden_line(&input, &output, "Username: ")?;
        let password = hidden_line(&input, &output, "Password: ")?;
        Ok(Login { username, password })
    })();
    mode.restore()?;
    credentials
}

fn hidden_line(input: &File, output: &File, label: &str) -> Result<String> {
    console_write(output.as_raw_handle(), label)?;
    let mut line = Vec::new();
    loop {
        let mut unit = 0u16;
        let mut read = 0;
        // Read one UTF-16 unit without echo, console history or consuming the next line.
        if unsafe {
            ReadConsoleW(
                input.as_raw_handle(),
                (&mut unit as *mut u16).cast(),
                1,
                &mut read,
                ptr::null(),
            )
        } == 0
            || read != 1
        {
            return Err(console_error());
        }
        match unit {
            3 | 26 | 27 => return Err(console_error()), // Ctrl+C, Ctrl+Z, Escape
            10 | 13 => break,
            8 => {
                if line
                    .pop()
                    .is_some_and(|last| (0xDC00..=0xDFFF).contains(&last))
                    && line
                        .last()
                        .is_some_and(|first| (0xD800..=0xDBFF).contains(first))
                {
                    line.pop();
                }
            }
            _ => line.push(unit),
        }
    }
    console_write(output.as_raw_handle(), "\r\n")?;
    String::from_utf16(&line).map_err(|_| console_error())
}

fn console_write(output: HANDLE, text: &str) -> Result<()> {
    let text: Vec<u16> = text.encode_utf16().collect();
    let len = text.len() as u32;
    let mut written = 0;
    // Only fixed prompt text is sent to the console screen buffer.
    if unsafe { WriteConsoleW(output, text.as_ptr(), len, &mut written, ptr::null()) } == 0
        || written != len
    {
        return Err(console_error());
    }
    Ok(())
}
