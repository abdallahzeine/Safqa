//! Printers: the one place that talks to them.
//!
//! The rest of the app only knows `PrinterPort`: list the printers, send one image. The
//! real Windows printer, the stand-in for systems with no printing yet, and the fake that
//! tests use all sit behind it.

use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    dto::PrinterInfo,
    error::{ApiError, Result},
    render::Image,
};

pub const JOB_WATCH_LIMIT: Duration = Duration::from_secs(20);
pub const PRINT_LIMIT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrintLimits {
    pub watch: Duration,
    pub overall: Duration,
}

impl Default for PrintLimits {
    fn default() -> Self {
        Self {
            watch: JOB_WATCH_LIMIT,
            overall: PRINT_LIMIT,
        }
    }
}

#[derive(Clone)]
pub struct PrintRun {
    pub watch: Duration,
    cancelled: Arc<AtomicBool>,
}

impl PrintRun {
    pub fn new(watch: Duration) -> Self {
        Self {
            watch,
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

pub trait PrinterPort: Send + Sync {
    /// Every printer the PC knows, the Windows default one marked.
    fn list(&self) -> Result<Vec<PrinterInfo>>;
    /// Print the image on a strip of paper, with no dialog. `None` is the Windows default.
    fn print(&self, printer: Option<&str>, image: &Image, run: &PrintRun) -> Result<()>;
}

pub fn printer_missing() -> ApiError {
    ApiError::new("printer_missing", "The printer was not found.")
}

pub fn print_failed() -> ApiError {
    ApiError::new("print_failed", "The printer could not print.")
}

pub fn printer_offline() -> ApiError {
    ApiError::new("printer_offline", "The printer is off or not connected.")
}

pub fn printer_paper_out() -> ApiError {
    ApiError::new(
        "printer_paper_out",
        "The printer is out of paper or the paper is stuck.",
    )
}

pub fn printer_timeout() -> ApiError {
    ApiError::new(
        "printer_timeout",
        "The printer did not print in time, so the print was cancelled.",
    )
}

mod flags {
    pub const PRINTER_PAUSED: u32 = 0x0000_0001;
    pub const PRINTER_ERROR: u32 = 0x0000_0002;
    pub const PRINTER_PAPER_JAM: u32 = 0x0000_0008;
    pub const PRINTER_PAPER_OUT: u32 = 0x0000_0010;
    pub const PRINTER_PAPER_PROBLEM: u32 = 0x0000_0040;
    pub const PRINTER_OFFLINE: u32 = 0x0000_0080;
    pub const PRINTER_NOT_AVAILABLE: u32 = 0x0000_1000;
    pub const PRINTER_USER_INTERVENTION: u32 = 0x0010_0000;
    pub const PRINTER_DOOR_OPEN: u32 = 0x0040_0000;
    pub const PRINTER_USE_OFFLINE: u32 = 0x0000_0400;

    pub const JOB_ERROR: u32 = 0x0000_0002;
    pub const JOB_DELETING: u32 = 0x0000_0004;
    pub const JOB_OFFLINE: u32 = 0x0000_0020;
    pub const JOB_PAPEROUT: u32 = 0x0000_0040;
    pub const JOB_PRINTED: u32 = 0x0000_0080;
    pub const JOB_DELETED: u32 = 0x0000_0100;
    pub const JOB_BLOCKED: u32 = 0x0000_0200;
    pub const JOB_USER_INTERVENTION: u32 = 0x0000_0400;
    pub const JOB_COMPLETE: u32 = 0x0000_1000;
}

pub fn check_printer(status: u32, attributes: u32) -> Result<()> {
    use flags::*;
    if status & (PRINTER_PAPER_OUT | PRINTER_PAPER_JAM | PRINTER_PAPER_PROBLEM | PRINTER_DOOR_OPEN)
        != 0
    {
        Err(printer_paper_out())
    } else if status & (PRINTER_OFFLINE | PRINTER_PAUSED | PRINTER_NOT_AVAILABLE) != 0
        || attributes & PRINTER_USE_OFFLINE != 0
    {
        Err(printer_offline())
    } else if status & (PRINTER_ERROR | PRINTER_USER_INTERVENTION) != 0 {
        Err(print_failed())
    } else {
        Ok(())
    }
}

pub enum Watch {
    Printed,
    Waiting,
    Delete(ApiError),
}

pub fn job_state(status: Option<u32>, waited: Duration, limit: Duration) -> Watch {
    use flags::*;
    let Some(status) = status else {
        return Watch::Printed;
    };
    if status & (JOB_PRINTED | JOB_COMPLETE) != 0 {
        Watch::Printed
    } else if status & JOB_PAPEROUT != 0 {
        Watch::Delete(printer_paper_out())
    } else if status & JOB_OFFLINE != 0 {
        Watch::Delete(printer_offline())
    } else if status
        & (JOB_ERROR | JOB_BLOCKED | JOB_USER_INTERVENTION | JOB_DELETED | JOB_DELETING)
        != 0
    {
        Watch::Delete(print_failed())
    } else if waited >= limit {
        Watch::Delete(printer_timeout())
    } else {
        Watch::Waiting
    }
}

const WATCH_POLL: Duration = Duration::from_millis(100);

pub fn watch_job(
    run: &PrintRun,
    mut status: impl FnMut() -> Option<u32>,
    mut delete: impl FnMut(),
) -> Result<()> {
    let started = Instant::now();
    loop {
        if run.cancelled() {
            delete();
            return Err(printer_timeout());
        }
        let current = status();
        if run.cancelled() {
            delete();
            return Err(printer_timeout());
        }
        match job_state(current, started.elapsed(), run.watch) {
            Watch::Printed => return Ok(()),
            Watch::Delete(error) => {
                delete();
                return Err(error);
            }
            Watch::Waiting => thread::sleep(WATCH_POLL),
        }
    }
}

/// The printer the real app uses on this system.
pub fn system_printer() -> Arc<dyn PrinterPort> {
    #[cfg(windows)]
    {
        Arc::new(WinPrinter)
    }
    #[cfg(not(windows))]
    {
        Arc::new(NoPrinter)
    }
}

/// Systems without native printing yet (Linux will add CUPS here).
#[cfg(not(windows))]
pub struct NoPrinter;

#[cfg(not(windows))]
impl PrinterPort for NoPrinter {
    fn list(&self) -> Result<Vec<PrinterInfo>> {
        Ok(Vec::new())
    }

    fn print(&self, _printer: Option<&str>, _image: &Image, _run: &PrintRun) -> Result<()> {
        Err(ApiError::new(
            "print_unsupported",
            "Printing is not available on this system yet.",
        ))
    }
}

/// A Windows printer, driven through GDI. No dialog ever opens.
#[cfg(windows)]
pub struct WinPrinter;

#[cfg(windows)]
impl PrinterPort for WinPrinter {
    fn list(&self) -> Result<Vec<PrinterInfo>> {
        gdi::list()
    }

    fn print(&self, printer: Option<&str>, image: &Image, run: &PrintRun) -> Result<()> {
        gdi::print(printer, image, run)
    }
}

#[cfg(windows)]
mod gdi {
    use std::{
        mem::size_of,
        ptr::{null, null_mut},
        slice,
    };

    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, GetLastError},
        Graphics::{
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDCW, DEVMODEW, DIB_RGB_COLORS,
                DM_IN_BUFFER, DM_OUT_BUFFER, DM_PAPERLENGTH, DM_PAPERSIZE, DM_PAPERWIDTH, DeleteDC,
                GetDeviceCaps, HDC, HORZRES, RGBQUAD, SRCCOPY, StretchDIBits, VERTRES,
            },
            Printing::{
                ClosePrinter, DocumentPropertiesW, EnumPrintersW, GetDefaultPrinterW, GetJobW,
                GetPrinterW, JOB_CONTROL_DELETE, JOB_INFO_1W, OpenPrinterW,
                PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL, PRINTER_HANDLE, PRINTER_INFO_2W,
                PRINTER_INFO_4W, SetJobW,
            },
        },
        Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage},
    };

    use super::{
        PrintRun, check_printer, print_failed, printer_missing, printer_timeout, watch_job,
    };
    use crate::{
        dto::PrinterInfo,
        error::{ApiError, Result},
        render::Image,
    };

    // The answer of DocumentPropertiesW when it worked.
    const IDOK: i32 = 1;
    // "The paper size is the width and length I give": a custom size.
    const DMPAPER_USER: i16 = 256;
    // Our images are drawn for a 203 dpi head: 8 pixels are 1 mm.
    const PIXELS_PER_MM: i64 = 8;
    // Room below the content for the driver's own margins, in tenths of a millimetre.
    const LENGTH_SLACK: i64 = 100;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    // Text up to the first zero unit of a buffer.
    fn until_zero(units: &[u16]) -> String {
        let end = units
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end])
    }

    // The name of the Windows default printer, when there is one.
    fn default_printer() -> Option<String> {
        let mut length = 0u32;
        // SAFETY: with no buffer the call only reports how many units it needs.
        unsafe { GetDefaultPrinterW(null_mut(), &mut length) };
        if length == 0 {
            return None;
        }
        let mut name = vec![0u16; length as usize];
        // SAFETY: `name` holds `length` units, as announced.
        let ok = unsafe { GetDefaultPrinterW(name.as_mut_ptr(), &mut length) };
        (ok != 0).then(|| until_zero(&name))
    }

    pub fn list() -> Result<Vec<PrinterInfo>> {
        let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
        let (mut needed, mut count) = (0u32, 0u32);
        // SAFETY: with no buffer the call only reports how many bytes it needs.
        unsafe { EnumPrintersW(flags, null(), 4, null_mut(), 0, &mut needed, &mut count) };
        if needed == 0 {
            return Ok(Vec::new());
        }
        // Whole 8-byte units keep the records aligned.
        let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
        let bytes = (buffer.len() * 8) as u32;
        // SAFETY: the buffer holds `bytes` bytes.
        let ok = unsafe {
            EnumPrintersW(
                flags,
                null(),
                4,
                buffer.as_mut_ptr().cast(),
                bytes,
                &mut needed,
                &mut count,
            )
        };
        if ok == 0 {
            return Err(print_failed());
        }
        // SAFETY: on success the buffer starts with `count` PRINTER_INFO_4W records, and each
        // name points to a zero-ended string inside the same buffer.
        let records = unsafe {
            slice::from_raw_parts(buffer.as_ptr().cast::<PRINTER_INFO_4W>(), count as usize)
        };
        let default = default_printer();
        let mut printers: Vec<PrinterInfo> = records
            .iter()
            .filter(|record| !record.pPrinterName.is_null())
            .map(|record| {
                let mut length = 0;
                // SAFETY: see above; the string ends with a zero unit.
                while unsafe { *record.pPrinterName.add(length) } != 0 {
                    length += 1;
                }
                let units = unsafe { slice::from_raw_parts(record.pPrinterName, length) };
                let name = String::from_utf16_lossy(units);
                PrinterInfo {
                    is_default: default.as_deref() == Some(name.as_str()),
                    name,
                }
            })
            .collect();
        printers.sort_by_key(|printer| printer.name.to_lowercase());
        printers.dedup_by(|a, b| a.name == b.name);
        Ok(printers)
    }

    // The printer to use: the named one, or the Windows default. Unknown or none is missing.
    fn resolve(printer: Option<&str>) -> Result<String> {
        let printers = list()?;
        let found = match printer.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => {
                let name = name.to_lowercase();
                printers
                    .into_iter()
                    .find(|printer| printer.name.to_lowercase() == name)
            }
            None => printers.into_iter().find(|printer| printer.is_default),
        };
        found
            .map(|printer| printer.name)
            .ok_or_else(printer_missing)
    }

    struct OpenedPrinter(PRINTER_HANDLE);

    impl Drop for OpenedPrinter {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful OpenPrinterW and is closed once.
            unsafe { ClosePrinter(self.0) };
        }
    }

    struct DeviceContext(HDC);

    impl Drop for DeviceContext {
        fn drop(&mut self) {
            // SAFETY: the context came from a successful CreateDCW and is deleted once.
            unsafe { DeleteDC(self.0) };
        }
    }

    fn open_printer(name: &[u16]) -> Result<OpenedPrinter> {
        let mut handle = PRINTER_HANDLE { Value: null_mut() };
        // SAFETY: `name` is zero-ended and `handle` is ours to fill.
        if unsafe { OpenPrinterW(name.as_ptr(), &mut handle, null()) } == 0 {
            return Err(print_failed());
        }
        Ok(OpenedPrinter(handle))
    }

    fn fetch(
        mut call: impl FnMut(*mut u8, u32, &mut u32) -> i32,
    ) -> std::result::Result<Vec<u64>, u32> {
        let mut needed = 0u32;
        call(null_mut(), 0, &mut needed);
        for _ in 0..3 {
            if needed == 0 {
                return Err(unsafe { GetLastError() });
            }
            let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
            let bytes = u32::try_from(buffer.len() * 8).map_err(|_| ERROR_INVALID_PARAMETER)?;
            if call(buffer.as_mut_ptr().cast(), bytes, &mut needed) != 0 {
                return Ok(buffer);
            }
            let error = unsafe { GetLastError() };
            if error != ERROR_INSUFFICIENT_BUFFER || needed <= bytes {
                return Err(error);
            }
        }
        Err(ERROR_INSUFFICIENT_BUFFER)
    }

    fn printer_flags(queue: &OpenedPrinter) -> Option<(u32, u32)> {
        let buffer =
            fetch(|buffer, size, needed| unsafe { GetPrinterW(queue.0, 2, buffer, size, needed) })
                .ok()?;
        if buffer.len() * 8 < size_of::<PRINTER_INFO_2W>() {
            return None;
        }
        // SAFETY: `buffer` is 8-byte aligned and holds at least a full PRINTER_INFO_2W.
        let info = unsafe { &*buffer.as_ptr().cast::<PRINTER_INFO_2W>() };
        Some((info.Status, info.Attributes))
    }

    fn job_status(queue: &OpenedPrinter, job: u32) -> Option<u32> {
        match fetch(|buffer, size, needed| unsafe {
            GetJobW(queue.0, job, 1, buffer, size, needed)
        }) {
            Ok(buffer) if buffer.len() * 8 >= size_of::<JOB_INFO_1W>() => {
                // SAFETY: `buffer` is 8-byte aligned and holds at least a full JOB_INFO_1W.
                Some(unsafe { (*buffer.as_ptr().cast::<JOB_INFO_1W>()).Status })
            }
            Ok(_) => Some(0),
            Err(ERROR_INVALID_PARAMETER) => None,
            Err(_) => Some(0),
        }
    }

    fn delete_job(queue: &OpenedPrinter, job: u32) {
        unsafe { SetJobW(queue.0, job, 0, null(), JOB_CONTROL_DELETE) };
    }

    // The driver's own settings for the printer, with the paper made to fit the image.
    // The buffer is a whole number of 8-byte units, so it is aligned for DEVMODEW.
    fn devmode(printer: &OpenedPrinter, name: &[u16], image: &Image) -> Result<Vec<u64>> {
        // SAFETY: with no buffers the call only reports the size of a DEVMODE.
        let size = unsafe {
            DocumentPropertiesW(null_mut(), printer.0, name.as_ptr(), null_mut(), null(), 0)
        };
        if size < size_of::<DEVMODEW>() as i32 {
            return Err(print_failed());
        }
        let mut defaults = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the buffer holds at least `size` bytes.
        let got = unsafe {
            DocumentPropertiesW(
                null_mut(),
                printer.0,
                name.as_ptr(),
                defaults.as_mut_ptr().cast(),
                null(),
                DM_OUT_BUFFER,
            )
        };
        if got != IDOK {
            return Err(print_failed());
        }

        // The roll is as wide as its paper (80 or 58 mm); the strip is as long as the image.
        let width_mm = if image.width > 480 { 80 } else { 58 };
        let length = (image.height as i64 * 10 / PIXELS_PER_MM + LENGTH_SLACK).min(i16::MAX as i64);
        // SAFETY: the driver filled a whole DEVMODEW at the start of the aligned buffer.
        unsafe {
            let settings = &mut *defaults.as_mut_ptr().cast::<DEVMODEW>();
            settings.dmFields |= DM_PAPERSIZE | DM_PAPERLENGTH | DM_PAPERWIDTH;
            settings.Anonymous1.Anonymous1.dmPaperSize = DMPAPER_USER;
            settings.Anonymous1.Anonymous1.dmPaperWidth = width_mm * 10;
            settings.Anonymous1.Anonymous1.dmPaperLength = length as i16;
        }

        // Let the driver check what it was asked for, and fix what it cannot do.
        let mut checked = vec![0u64; defaults.len()];
        // SAFETY: both buffers hold `size` bytes or more.
        let got = unsafe {
            DocumentPropertiesW(
                null_mut(),
                printer.0,
                name.as_ptr(),
                checked.as_mut_ptr().cast(),
                defaults.as_ptr().cast(),
                DM_IN_BUFFER | DM_OUT_BUFFER,
            )
        };
        if got != IDOK {
            return Err(print_failed());
        }
        Ok(checked)
    }

    // In a debug build only: the file a "print to file" printer writes, with no dialog.
    #[cfg(debug_assertions)]
    fn output_file() -> Option<Vec<u16>> {
        use std::os::windows::ffi::OsStrExt;
        let path = std::env::var_os("SAFQA_PRINT_FILE").filter(|path| !path.is_empty())?;
        Some(path.encode_wide().chain(Some(0)).collect())
    }

    #[cfg(not(debug_assertions))]
    fn output_file() -> Option<Vec<u16>> {
        None
    }

    // One bit per pixel, 1 is black. A DIB row must end on a 4-byte boundary.
    #[repr(C)]
    struct MonoBitmap {
        header: BITMAPINFOHEADER,
        palette: [RGBQUAD; 2],
    }

    fn mono_bitmap(width: u32, rows: u32) -> MonoBitmap {
        let color = |level: u8| RGBQUAD {
            rgbBlue: level,
            rgbGreen: level,
            rgbRed: level,
            rgbReserved: 0,
        };
        MonoBitmap {
            header: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                // A negative height is a top-down bitmap: the first row is the top.
                biHeight: -(rows as i32),
                biPlanes: 1,
                biBitCount: 1,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 2,
                biClrImportant: 2,
            },
            palette: [color(255), color(0)],
        }
    }

    // The image rows, each padded to a 4-byte boundary, and the size of one padded row.
    fn dib_rows(image: &Image) -> (Vec<u8>, usize) {
        let row = image.width.div_ceil(8) as usize;
        let stride = image.width.div_ceil(32) as usize * 4;
        let mut bits = vec![0u8; stride * image.height as usize];
        for (from, to) in image.bits.chunks(row).zip(bits.chunks_mut(stride)) {
            to[..row].copy_from_slice(from);
        }
        (bits, stride)
    }

    // How many rows go on the page that starts at row `top`: at most `limit`. A driver that
    // cuts the paper at a fixed length would cut through a line of text, so when it can, the
    // page ends on a blank row near the limit.
    fn page_rows(image: &Image, top: usize, limit: usize) -> usize {
        let remaining = image.height as usize - top;
        if remaining <= limit {
            return remaining;
        }
        let row = image.width.div_ceil(8) as usize;
        let blank = |y: usize| {
            image.bits[y * row..(y + 1) * row]
                .iter()
                .all(|&byte| byte == 0)
        };
        (limit - limit / 4..=limit)
            .rev()
            .find(|&rows| rows > 0 && blank(top + rows - 1))
            .unwrap_or(limit)
    }

    pub fn print(printer: Option<&str>, image: &Image, run: &PrintRun) -> Result<()> {
        let row = image.width.div_ceil(8) as usize;
        if image.width == 0
            || image.height == 0
            || image.width > i32::MAX as u32
            || image.height > i32::MAX as u32
            || image.bits.len() != row * image.height as usize
        {
            return Err(print_failed());
        }
        let name = wide(&resolve(printer)?);
        if run.cancelled() {
            return Err(printer_timeout());
        }
        let queue = open_printer(&name)?;
        if run.cancelled() {
            return Err(printer_timeout());
        }
        if let Some((status, attributes)) = printer_flags(&queue) {
            check_printer(status, attributes)?;
        }
        if run.cancelled() {
            return Err(printer_timeout());
        }
        let settings = devmode(&queue, &name, image)?;
        if run.cancelled() {
            return Err(printer_timeout());
        }

        let driver = wide("WINSPOOL");
        // SAFETY: both names are zero-ended and the settings are a whole DEVMODEW from the driver.
        let dc = unsafe {
            CreateDCW(
                driver.as_ptr(),
                name.as_ptr(),
                null(),
                settings.as_ptr().cast(),
            )
        };
        if dc.is_null() {
            return Err(print_failed());
        }
        let dc = DeviceContext(dc);
        if run.cancelled() {
            return Err(printer_timeout());
        }

        // SAFETY: plain questions to a device context we own.
        let (page_width, page_height) = unsafe {
            (
                GetDeviceCaps(dc.0, HORZRES as i32),
                GetDeviceCaps(dc.0, VERTRES as i32),
            )
        };
        if page_width <= 0 || page_height <= 0 {
            return Err(print_failed());
        }
        // The image fills the printable width. If the page is shorter than that, it goes on
        // as many pages as it takes, cut between rows, so nothing is lost.
        let (page_width, page_height) = (page_width as i64, page_height as i64);
        let width = image.width as i64;
        let rows_per_page = (page_height * width / page_width).max(1);
        let (bits, stride) = dib_rows(image);

        let document = wide("Safqa");
        let output = output_file();
        let info = DOCINFOW {
            cbSize: size_of::<DOCINFOW>() as i32,
            lpszDocName: document.as_ptr(),
            lpszOutput: output.as_ref().map_or(null(), |path| path.as_ptr()),
            lpszDatatype: null(),
            fwType: 0,
        };
        if run.cancelled() {
            return Err(printer_timeout());
        }
        // SAFETY: `info` and the strings it points to outlive the call.
        let job = unsafe { StartDocW(dc.0, &info) };
        if job <= 0 {
            return Err(print_failed());
        }
        let job = job as u32;
        let abandon = |error: ApiError| {
            // SAFETY: a document was started on this context.
            unsafe { AbortDoc(dc.0) };
            delete_job(&queue, job);
            error
        };

        let mut top = 0usize;
        while top < image.height as usize {
            if run.cancelled() {
                return Err(abandon(printer_timeout()));
            }
            let rows = page_rows(image, top, rows_per_page as usize) as i64;
            let drawn = (rows * page_width + width - 1) / width;
            let bitmap = mono_bitmap(image.width, rows as u32);
            let first = top * stride;
            let last = first + rows as usize * stride;
            // SAFETY: a document was started on this context.
            if unsafe { StartPage(dc.0) } <= 0 {
                return Err(abandon(print_failed()));
            }
            if run.cancelled() {
                return Err(abandon(printer_timeout()));
            }
            // SAFETY: the rows `first..last` are inside `bits`, and the bitmap describes them.
            let copied = unsafe {
                StretchDIBits(
                    dc.0,
                    0,
                    0,
                    page_width as i32,
                    drawn.min(page_height) as i32,
                    0,
                    0,
                    image.width as i32,
                    rows as i32,
                    bits[first..last].as_ptr().cast(),
                    (&bitmap as *const MonoBitmap).cast::<BITMAPINFO>(),
                    DIB_RGB_COLORS,
                    SRCCOPY,
                )
            };
            if copied <= 0 {
                return Err(abandon(print_failed()));
            }
            if run.cancelled() {
                return Err(abandon(printer_timeout()));
            }
            // SAFETY: a page was started on this context.
            if unsafe { EndPage(dc.0) } <= 0 {
                return Err(abandon(print_failed()));
            }
            top += rows as usize;
        }
        if run.cancelled() {
            return Err(abandon(printer_timeout()));
        }
        // SAFETY: a document was started on this context.
        if unsafe { EndDoc(dc.0) } <= 0 {
            return Err(abandon(print_failed()));
        }
        watch_job(run, || job_status(&queue, job), || delete_job(&queue, job))
    }
}

/// What a `FakePrinter` was given: the printer asked for and the image (size and dots).
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeJob {
    pub printer: Option<String>,
    pub width: u32,
    pub height: u32,
    pub bits: Vec<u8>,
}

/// How a `FakePrinter` can be told to fail.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeFailure {
    Missing,
    Failed,
    Offline,
    PaperOut,
    Hang,
}

/// The printer for tests: it writes nothing anywhere, it only remembers what it was given.
#[doc(hidden)]
#[derive(Default)]
pub struct FakePrinter {
    jobs: Mutex<Vec<FakeJob>>,
    failure: Mutex<Option<FakeFailure>>,
    released: Mutex<bool>,
    wake: Condvar,
    stuck: AtomicUsize,
}

#[doc(hidden)]
impl FakePrinter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every image it was given, oldest first.
    pub fn jobs(&self) -> Vec<FakeJob> {
        self.jobs.lock().expect("fake printer jobs").clone()
    }

    /// From now on every `print` fails this way; `None` makes it work again.
    pub fn fail_with(&self, failure: Option<FakeFailure>) {
        if failure == Some(FakeFailure::Hang) {
            *self.released.lock().expect("fake printer release") = false;
        }
        *self.failure.lock().expect("fake printer failure") = failure;
    }

    pub fn release_hang(&self) {
        *self.released.lock().expect("fake printer release") = true;
        self.wake.notify_all();
    }

    pub fn stuck_calls(&self) -> usize {
        self.stuck.load(Ordering::SeqCst)
    }

    fn hang(&self) {
        self.stuck.fetch_add(1, Ordering::SeqCst);
        let deadline = Instant::now() + FAKE_HANG_LIMIT;
        let mut released = self.released.lock().expect("fake printer release");
        while !*released {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            released = self
                .wake
                .wait_timeout(released, left)
                .expect("fake printer release")
                .0;
        }
        drop(released);
        self.stuck.fetch_sub(1, Ordering::SeqCst);
    }
}

const FAKE_HANG_LIMIT: Duration = Duration::from_secs(60);

impl PrinterPort for FakePrinter {
    fn list(&self) -> Result<Vec<PrinterInfo>> {
        Ok(Vec::new())
    }

    fn print(&self, printer: Option<&str>, image: &Image, run: &PrintRun) -> Result<()> {
        let failure = *self.failure.lock().expect("fake printer failure");
        match failure {
            Some(FakeFailure::Missing) => return Err(printer_missing()),
            Some(FakeFailure::Failed) => return Err(print_failed()),
            Some(FakeFailure::Offline) => return Err(printer_offline()),
            Some(FakeFailure::PaperOut) => return Err(printer_paper_out()),
            Some(FakeFailure::Hang) => {
                self.hang();
                if run.cancelled() {
                    return Err(printer_timeout());
                }
            }
            None => {}
        }
        self.jobs.lock().expect("fake printer jobs").push(FakeJob {
            printer: printer.map(str::to_owned),
            width: image.width,
            height: image.height,
            bits: image.bits.clone(),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        thread,
        time::{Duration, Instant},
    };

    use super::flags::*;
    use super::*;

    const LIMIT: Duration = Duration::from_secs(20);
    const JOB_PAUSED: u32 = 0x0000_0001;
    const JOB_SPOOLING: u32 = 0x0000_0008;
    const JOB_PRINTING: u32 = 0x0000_0010;

    fn printer_code(status: u32, attributes: u32) -> Option<&'static str> {
        check_printer(status, attributes)
            .err()
            .map(|error| error.code)
    }

    fn job_code(status: Option<u32>, waited: Duration) -> &'static str {
        match job_state(status, waited, LIMIT) {
            Watch::Printed => "printed",
            Watch::Waiting => "waiting",
            Watch::Delete(error) => error.code,
        }
    }

    fn wait_until_stuck(printer: &FakePrinter) {
        let started = Instant::now();
        while printer.stuck_calls() == 0 {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "the call never got stuck"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn image() -> Image {
        Image {
            width: 8,
            height: 1,
            bits: vec![0xff],
        }
    }

    #[test]
    fn an_offline_printer_gives_printer_offline() {
        assert_eq!(printer_code(PRINTER_OFFLINE, 0), Some("printer_offline"));
    }

    #[test]
    fn a_paused_or_unavailable_printer_or_one_set_to_use_printer_offline_gives_printer_offline() {
        assert_eq!(printer_code(PRINTER_PAUSED, 0), Some("printer_offline"));
        assert_eq!(
            printer_code(PRINTER_NOT_AVAILABLE, 0),
            Some("printer_offline")
        );
        assert_eq!(
            printer_code(0, PRINTER_USE_OFFLINE),
            Some("printer_offline")
        );
    }

    #[test]
    fn paper_out_jam_problem_and_an_open_door_give_printer_paper_out() {
        for status in [
            PRINTER_PAPER_OUT,
            PRINTER_PAPER_JAM,
            PRINTER_PAPER_PROBLEM,
            PRINTER_DOOR_OPEN,
        ] {
            assert_eq!(
                printer_code(status, 0),
                Some("printer_paper_out"),
                "{status:#x}"
            );
        }
    }

    #[test]
    fn a_printer_with_no_flags_goes_ahead() {
        assert_eq!(printer_code(0, 0), None);
    }

    #[test]
    fn an_error_or_user_intervention_with_no_paper_or_offline_flag_gives_print_failed() {
        assert_eq!(printer_code(PRINTER_ERROR, 0), Some("print_failed"));
        assert_eq!(
            printer_code(PRINTER_USER_INTERVENTION, 0),
            Some("print_failed")
        );
        assert_eq!(
            printer_code(PRINTER_ERROR | PRINTER_USER_INTERVENTION, 0),
            Some("print_failed")
        );
    }

    #[test]
    fn paper_out_is_reported_before_offline_and_before_error() {
        assert_eq!(
            printer_code(PRINTER_PAPER_OUT | PRINTER_OFFLINE, 0),
            Some("printer_paper_out")
        );
        assert_eq!(
            printer_code(
                PRINTER_PAPER_OUT | PRINTER_ERROR | PRINTER_USER_INTERVENTION,
                0
            ),
            Some("printer_paper_out")
        );
        assert_eq!(
            printer_code(PRINTER_OFFLINE | PRINTER_ERROR, 0),
            Some("printer_offline")
        );
    }

    #[test]
    fn a_printer_that_is_busy_printing_warming_up_or_low_on_toner_goes_ahead() {
        for status in [
            0x200, 0x400, 0x2000, 0x4000, 0x8000, 0x1_0000, 0x2_0000, 0x800,
        ] {
            assert_eq!(printer_code(status, 0), None, "{status:#x}");
        }
        assert_eq!(printer_code(0, 0x1), None);
    }

    #[test]
    fn a_print_marked_printed_or_complete_or_gone_from_the_queue_is_a_success() {
        assert_eq!(job_code(Some(JOB_PRINTED), Duration::ZERO), "printed");
        assert_eq!(job_code(Some(JOB_COMPLETE), Duration::ZERO), "printed");
        assert_eq!(
            job_code(Some(JOB_PRINTED | JOB_COMPLETE), Duration::ZERO),
            "printed"
        );
        assert_eq!(job_code(None, Duration::ZERO), "printed");
        assert_eq!(job_code(None, LIMIT * 5), "printed");
        assert_eq!(
            job_code(Some(JOB_PRINTED | JOB_DELETING), Duration::ZERO),
            "printed"
        );
    }

    #[test]
    fn a_print_marked_paper_out_is_deleted_with_printer_paper_out() {
        assert_eq!(
            job_code(Some(JOB_PAPEROUT), Duration::ZERO),
            "printer_paper_out"
        );
        assert_eq!(
            job_code(Some(JOB_PAPEROUT | JOB_ERROR | JOB_OFFLINE), Duration::ZERO),
            "printer_paper_out"
        );
    }

    #[test]
    fn a_print_marked_offline_is_deleted_with_printer_offline() {
        assert_eq!(
            job_code(Some(JOB_OFFLINE), Duration::ZERO),
            "printer_offline"
        );
        assert_eq!(
            job_code(Some(JOB_OFFLINE | JOB_SPOOLING), Duration::ZERO),
            "printer_offline"
        );
    }

    #[test]
    fn a_print_marked_error_blocked_user_intervention_or_deleted_is_deleted_with_print_failed() {
        for status in [
            JOB_ERROR,
            JOB_BLOCKED,
            JOB_USER_INTERVENTION,
            JOB_DELETED,
            JOB_DELETING,
        ] {
            assert_eq!(
                job_code(Some(status), Duration::ZERO),
                "print_failed",
                "{status:#x}"
            );
        }
    }

    #[test]
    fn a_print_still_spooling_or_printing_after_twenty_seconds_is_deleted_with_printer_timeout() {
        for status in [JOB_SPOOLING, JOB_PRINTING, JOB_SPOOLING | JOB_PRINTING] {
            assert_eq!(
                job_code(Some(status), LIMIT),
                "printer_timeout",
                "{status:#x}"
            );
            assert_eq!(
                job_code(Some(status), LIMIT + Duration::from_secs(1)),
                "printer_timeout",
                "{status:#x}"
            );
        }
    }

    #[test]
    fn a_print_still_waiting_before_the_limit_keeps_waiting() {
        for status in [0, JOB_SPOOLING, JOB_PRINTING, JOB_PAUSED] {
            assert_eq!(
                job_code(Some(status), LIMIT - Duration::from_millis(1)),
                "waiting",
                "{status:#x}"
            );
        }
        assert_eq!(job_code(Some(0), LIMIT), "printer_timeout");
    }

    #[test]
    fn the_default_limits_are_twenty_seconds_for_the_queue_and_thirty_for_the_whole_print() {
        assert_eq!(JOB_WATCH_LIMIT, Duration::from_secs(20));
        assert_eq!(PRINT_LIMIT, Duration::from_secs(30));
        let limits = PrintLimits::default();
        assert_eq!(
            (limits.watch, limits.overall),
            (LIMIT, Duration::from_secs(30))
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_flag_values_are_the_ones_windows_uses() {
        use windows_sys::Win32::Graphics::Printing as win;

        assert_eq!(PRINTER_PAUSED, win::PRINTER_STATUS_PAUSED);
        assert_eq!(PRINTER_ERROR, win::PRINTER_STATUS_ERROR);
        assert_eq!(PRINTER_PAPER_JAM, win::PRINTER_STATUS_PAPER_JAM);
        assert_eq!(PRINTER_PAPER_OUT, win::PRINTER_STATUS_PAPER_OUT);
        assert_eq!(PRINTER_PAPER_PROBLEM, win::PRINTER_STATUS_PAPER_PROBLEM);
        assert_eq!(PRINTER_OFFLINE, win::PRINTER_STATUS_OFFLINE);
        assert_eq!(PRINTER_NOT_AVAILABLE, win::PRINTER_STATUS_NOT_AVAILABLE);
        assert_eq!(
            PRINTER_USER_INTERVENTION,
            win::PRINTER_STATUS_USER_INTERVENTION
        );
        assert_eq!(PRINTER_DOOR_OPEN, win::PRINTER_STATUS_DOOR_OPEN);
        assert_eq!(PRINTER_USE_OFFLINE, win::PRINTER_ATTRIBUTE_WORK_OFFLINE);
        assert_eq!(JOB_PAUSED, win::JOB_STATUS_PAUSED);
        assert_eq!(JOB_ERROR, win::JOB_STATUS_ERROR);
        assert_eq!(JOB_DELETING, win::JOB_STATUS_DELETING);
        assert_eq!(JOB_SPOOLING, win::JOB_STATUS_SPOOLING);
        assert_eq!(JOB_PRINTING, win::JOB_STATUS_PRINTING);
        assert_eq!(JOB_OFFLINE, win::JOB_STATUS_OFFLINE);
        assert_eq!(JOB_PAPEROUT, win::JOB_STATUS_PAPEROUT);
        assert_eq!(JOB_PRINTED, win::JOB_STATUS_PRINTED);
        assert_eq!(JOB_DELETED, win::JOB_STATUS_DELETED);
        assert_eq!(JOB_BLOCKED, win::JOB_STATUS_BLOCKED_DEVQ);
        assert_eq!(JOB_USER_INTERVENTION, win::JOB_STATUS_USER_INTERVENTION);
        assert_eq!(JOB_COMPLETE, win::JOB_STATUS_COMPLETE);
    }

    fn watched(statuses: &[Option<u32>], watch: Duration) -> (Result<()>, usize, usize) {
        let run = PrintRun::new(watch);
        let asked = Cell::new(0);
        let deleted = Cell::new(0);
        let result = watch_job(
            &run,
            || {
                let at = asked.get().min(statuses.len() - 1);
                asked.set(asked.get() + 1);
                statuses[at]
            },
            || deleted.set(deleted.get() + 1),
        );
        (result, asked.get(), deleted.get())
    }

    #[test]
    fn watching_a_print_that_leaves_the_queue_succeeds_and_deletes_nothing() {
        let (result, asked, deleted) = watched(
            &[Some(JOB_SPOOLING), Some(JOB_PRINTING), None],
            Duration::from_secs(5),
        );
        assert!(result.is_ok());
        assert_eq!((asked, deleted), (3, 0));
    }

    #[test]
    fn watching_a_print_marked_printed_succeeds_and_deletes_nothing() {
        let (result, _, deleted) = watched(
            &[Some(JOB_PRINTING), Some(JOB_PRINTED)],
            Duration::from_secs(5),
        );
        assert!(result.is_ok());
        assert_eq!(deleted, 0);
    }

    #[test]
    fn watching_a_print_that_goes_paper_out_deletes_it_and_gives_printer_paper_out() {
        let (result, _, deleted) = watched(
            &[Some(JOB_SPOOLING), Some(JOB_PAPEROUT)],
            Duration::from_secs(5),
        );
        assert_eq!(result.unwrap_err().code, "printer_paper_out");
        assert_eq!(deleted, 1);
    }

    #[test]
    fn watching_a_print_that_goes_offline_deletes_it_and_gives_printer_offline() {
        let (result, _, deleted) = watched(&[Some(JOB_OFFLINE)], Duration::from_secs(5));
        assert_eq!(result.unwrap_err().code, "printer_offline");
        assert_eq!(deleted, 1);
    }

    #[test]
    fn watching_a_print_that_errors_deletes_it_and_gives_print_failed() {
        for status in [JOB_ERROR, JOB_BLOCKED, JOB_USER_INTERVENTION] {
            let (result, _, deleted) = watched(&[Some(status)], Duration::from_secs(5));
            assert_eq!(result.unwrap_err().code, "print_failed", "{status:#x}");
            assert_eq!(deleted, 1, "{status:#x}");
        }
    }

    #[test]
    fn watching_a_print_that_stays_in_the_queue_deletes_it_at_the_limit_with_printer_timeout() {
        let started = Instant::now();
        let (result, _, deleted) = watched(&[Some(JOB_PRINTING)], Duration::from_millis(300));
        assert_eq!(result.unwrap_err().code, "printer_timeout");
        assert_eq!(deleted, 1);
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn watching_a_cancelled_print_deletes_it_and_stops() {
        let run = PrintRun::new(Duration::from_secs(60));
        let deleted = Cell::new(0);
        let asked = Cell::new(0);
        run.cancel();
        let result = watch_job(
            &run,
            || {
                asked.set(asked.get() + 1);
                Some(JOB_PRINTING)
            },
            || deleted.set(deleted.get() + 1),
        );
        assert_eq!(result.unwrap_err().code, "printer_timeout");
        assert_eq!(deleted.get(), 1);
        assert_eq!(asked.get(), 0);
    }

    #[test]
    fn watching_a_print_cancelled_while_checking_status_deletes_it_and_stops() {
        let run = PrintRun::new(Duration::from_secs(60));
        let deleted = Cell::new(0);
        let asked = Cell::new(0);
        let result = watch_job(
            &run,
            || {
                asked.set(asked.get() + 1);
                run.cancel();
                Some(JOB_PRINTING)
            },
            || deleted.set(deleted.get() + 1),
        );
        assert_eq!(result.unwrap_err().code, "printer_timeout");
        assert_eq!(deleted.get(), 1);
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn a_hung_fake_printer_comes_back_when_released_and_prints_nothing_if_it_was_cancelled() {
        let printer = Arc::new(FakePrinter::new());
        printer.fail_with(Some(FakeFailure::Hang));
        let run = PrintRun::new(JOB_WATCH_LIMIT);
        let call = {
            let (printer, run) = (Arc::clone(&printer), run.clone());
            thread::spawn(move || printer.print(None, &image(), &run))
        };
        wait_until_stuck(&printer);
        assert!(!call.is_finished());

        run.cancel();
        printer.release_hang();
        let result = call.join().expect("the call");

        assert!(result.is_err());
        assert!(printer.jobs().is_empty());
        assert_eq!(printer.stuck_calls(), 0);
    }

    #[test]
    fn a_hung_fake_printer_that_is_released_without_a_cancel_prints() {
        let printer = Arc::new(FakePrinter::new());
        printer.fail_with(Some(FakeFailure::Hang));
        let call = {
            let printer = Arc::clone(&printer);
            thread::spawn(move || printer.print(None, &image(), &PrintRun::new(JOB_WATCH_LIMIT)))
        };
        wait_until_stuck(&printer);
        printer.release_hang();
        assert!(call.join().expect("the call").is_ok());
        assert_eq!(printer.jobs().len(), 1);
    }

    #[test]
    fn a_hung_fake_printer_does_not_stop_a_later_call_on_a_working_one() {
        let printer = Arc::new(FakePrinter::new());
        printer.fail_with(Some(FakeFailure::Hang));
        let stuck = {
            let printer = Arc::clone(&printer);
            thread::spawn(move || printer.print(None, &image(), &PrintRun::new(JOB_WATCH_LIMIT)))
        };
        wait_until_stuck(&printer);
        printer.fail_with(None);
        printer
            .print(None, &image(), &PrintRun::new(JOB_WATCH_LIMIT))
            .expect("the second print");
        assert_eq!(printer.jobs().len(), 1);
        printer.release_hang();
        assert!(stuck.join().expect("the stuck call").is_ok());
    }

    #[test]
    fn the_fake_printer_fails_offline_and_paper_out_with_their_own_codes_and_no_job() {
        let printer = FakePrinter::new();
        let run = PrintRun::new(JOB_WATCH_LIMIT);
        printer.fail_with(Some(FakeFailure::Offline));
        assert_eq!(
            printer.print(None, &image(), &run).unwrap_err().code,
            "printer_offline"
        );
        printer.fail_with(Some(FakeFailure::PaperOut));
        assert_eq!(
            printer.print(None, &image(), &run).unwrap_err().code,
            "printer_paper_out"
        );
        assert!(printer.jobs().is_empty());
    }
}
