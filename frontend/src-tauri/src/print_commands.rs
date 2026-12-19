//! Print commands: list the printers, and send a document to one.
//!
//! Printing never changes shop data: it reads the document and the printer settings in one
//! snapshot, then draws and prints with the Store already released.
#![cfg(windows)]

use std::{
    sync::{
        Arc,
        mpsc::{self, RecvTimeoutError},
    },
    thread,
};

use rusqlite::{OptionalExtension, Transaction};
use serde_json::Value;

use crate::{
    db::Paths,
    document_read,
    documents::Doc,
    dto::{self, AuthEnvelope, DocumentGet, Empty, Language, Printed, PrinterInfo},
    error::Result,
    failure_log,
    printer::{PrintLimits, PrintRun, PrinterPort, print_failed, printer_timeout},
    render::{self, Paper},
    settings,
    state::{Gate, Store},
    time::UtcMicros,
};

/// Everything needed to put one document on paper. `send` draws and prints it without the
/// Store, so a slow printer never holds up the till.
pub struct PrintJob {
    paths: Paths,
    port: Arc<dyn PrinterPort>,
    printer: Option<String>,
    doc: Doc,
    paper: Paper,
    rtl: bool,
    limits: PrintLimits,
}

impl PrintJob {
    pub fn send(self) -> Result<Printed> {
        let image = render::render_doc(&self.doc, self.paper, self.rtl);
        let run = PrintRun::new(self.limits.watch);
        let (sender, receiver) = mpsc::channel();
        let worker = {
            let (port, printer, run) = (Arc::clone(&self.port), self.printer.clone(), run.clone());
            thread::Builder::new()
                .name("safqa-print".into())
                .spawn(move || {
                    let _ = sender.send(port.print(printer.as_deref(), &image, &run));
                })
        };
        let outcome = match worker {
            Ok(_) => match receiver.recv_timeout(self.limits.overall) {
                Ok(outcome) => outcome,
                Err(RecvTimeoutError::Timeout) => {
                    run.cancel();
                    Err(printer_timeout())
                }
                Err(RecvTimeoutError::Disconnected) => Err(print_failed()),
            },
            Err(_) => Err(print_failed()),
        };
        outcome.inspect_err(|error| {
            failure_log::record(&self.paths, UtcMicros::now(), "print_failed", error.code, error.message);
        })?;
        Ok(Printed { printed: true })
    }
}

/// The printers on this PC. Only the owner picks the shop's printer.
pub fn printers_list(store: &Store, body: Value) -> Result<Vec<PrinterInfo>> {
    let request = dto::decode::<AuthEnvelope<Empty>>(body)?.request;
    let generation = store.generation(&request.session_id)?;
    store.authorize(&generation, Gate::Admin)?;
    store.printer.list()
}

/// Build the document exactly as `document_get` does (same input, same gate), and read the
/// printer, the paper and the shop's reading direction with it.
pub fn print_prepare(store: &Store, body: Value) -> Result<PrintJob> {
    let request = dto::decode::<AuthEnvelope<DocumentGet>>(body)?.request;
    let (doc, (printer, paper, language)) = document_read::document_with(
        store,
        &request.session_id,
        &request.input,
        UtcMicros::now(),
        |transaction, language| {
            let printer = setting(transaction, "printer_name")?.filter(|name| !name.is_empty());
            let paper = match settings::paper_width(transaction)? {
                "58" => Paper::Mm58,
                _ => Paper::Mm80,
            };
            Ok((printer, paper, language))
        },
    )?;
    Ok(PrintJob {
        paths: store.paths.clone(),
        port: Arc::clone(&store.printer),
        printer,
        doc,
        paper,
        rtl: matches!(language, Language::Ar),
        limits: store.print_limits,
    })
}

// A saved setting, or `None` when it is missing or no longer valid (the caller's default wins).
fn setting(transaction: &Transaction<'_>, key: &str) -> Result<Option<String>> {
    let value: Option<String> = transaction
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(value.and_then(|value| settings::validated_value(key, &value).ok()))
}
