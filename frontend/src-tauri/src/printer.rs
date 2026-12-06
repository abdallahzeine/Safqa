//! Printers: the one place that talks to them.
//!
//! The rest of the app only knows `PrinterPort`: list the printers, send one image. The
//! real Windows printer, the stand-in for systems with no printing yet, and the fake that
//! tests use all sit behind it.

use std::sync::{Arc, Mutex};

use crate::{
    dto::PrinterInfo,
    error::{ApiError, Result},
    render::Image,
};

pub trait PrinterPort: Send + Sync {
    /// Every printer the PC knows, the Windows default one marked.
    fn list(&self) -> Result<Vec<PrinterInfo>>;
    /// Print the image on a strip of paper, with no dialog. `None` is the Windows default.
    fn print(&self, printer: Option<&str>, image: &Image) -> Result<()>;
}

pub fn printer_missing() -> ApiError {
    ApiError::new("printer_missing", "The printer was not found.")
}

pub fn print_failed() -> ApiError {
    ApiError::new("print_failed", "The printer could not print.")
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

    fn print(&self, _printer: Option<&str>, _image: &Image) -> Result<()> {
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

    fn print(&self, printer: Option<&str>, image: &Image) -> Result<()> {
        gdi::print(printer, image)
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
        Graphics::{
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDCW, DEVMODEW, DIB_RGB_COLORS,
                DM_IN_BUFFER, DM_OUT_BUFFER, DM_PAPERLENGTH, DM_PAPERSIZE, DM_PAPERWIDTH, DeleteDC,
                GetDeviceCaps, HDC, HORZRES, RGBQUAD, SRCCOPY, StretchDIBits, VERTRES,
            },
            Printing::{
                ClosePrinter, DocumentPropertiesW, EnumPrintersW, GetDefaultPrinterW, OpenPrinterW,
                PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL, PRINTER_HANDLE, PRINTER_INFO_4W,
            },
        },
        Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage},
    };

    use super::{print_failed, printer_missing};
    use crate::{dto::PrinterInfo, error::Result, render::Image};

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

    // The driver's own settings for the printer, with the paper made to fit the image.
    // The buffer is a whole number of 8-byte units, so it is aligned for DEVMODEW.
    fn devmode(name: &[u16], image: &Image) -> Result<Vec<u64>> {
        let mut handle = PRINTER_HANDLE { Value: null_mut() };
        // SAFETY: `name` is zero-ended and `handle` is ours to fill.
        if unsafe { OpenPrinterW(name.as_ptr(), &mut handle, null()) } == 0 {
            return Err(print_failed());
        }
        let printer = OpenedPrinter(handle);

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

    pub fn print(printer: Option<&str>, image: &Image) -> Result<()> {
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
        let settings = devmode(&name, image)?;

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
        // SAFETY: `info` and the strings it points to outlive the call.
        if unsafe { StartDocW(dc.0, &info) } <= 0 {
            return Err(print_failed());
        }

        let mut top = 0usize;
        while top < image.height as usize {
            let rows = page_rows(image, top, rows_per_page as usize) as i64;
            let drawn = (rows * page_width + width - 1) / width;
            let bitmap = mono_bitmap(image.width, rows as u32);
            let first = top * stride;
            let last = first + rows as usize * stride;
            // SAFETY: the rows `first..last` are inside `bits`, and the bitmap describes them.
            let done = unsafe {
                if StartPage(dc.0) <= 0 {
                    false
                } else {
                    let copied = StretchDIBits(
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
                    );
                    copied > 0 && EndPage(dc.0) > 0
                }
            };
            if !done {
                // SAFETY: a document was started on this context.
                unsafe { AbortDoc(dc.0) };
                return Err(print_failed());
            }
            top += rows as usize;
        }
        // SAFETY: a document was started on this context.
        if unsafe { EndDoc(dc.0) } <= 0 {
            return Err(print_failed());
        }
        Ok(())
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
}

/// The printer for tests: it writes nothing anywhere, it only remembers what it was given.
#[doc(hidden)]
#[derive(Default)]
pub struct FakePrinter {
    jobs: Mutex<Vec<FakeJob>>,
    failure: Mutex<Option<FakeFailure>>,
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
        *self.failure.lock().expect("fake printer failure") = failure;
    }
}

impl PrinterPort for FakePrinter {
    fn list(&self) -> Result<Vec<PrinterInfo>> {
        Ok(Vec::new())
    }

    fn print(&self, printer: Option<&str>, image: &Image) -> Result<()> {
        match *self.failure.lock().expect("fake printer failure") {
            Some(FakeFailure::Missing) => return Err(printer_missing()),
            Some(FakeFailure::Failed) => return Err(print_failed()),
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
