//! Local operational diagnostics, independent of the shop database.

use crate::{
    db::Paths,
    dto::{self, PublicEnvelope, RecoveryReason},
    error::{ApiError, Result},
    state::{Gate, Mode, Store},
    time::UtcMicros,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::VecDeque,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
    sync::Mutex,
};

const LOG_NAME: &str = "failures.jsonl";
const DEFAULT_LIMIT: usize = 200;
const RETAINED: usize = 500;
const COMPACT_AFTER: usize = 1000;

// Printing runs outside the Store lock. Serialize it with other writers and readers.
static LOG_IO: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FailureLogEntry {
    at_utc: UtcMicros,
    kind: String,
    code: String,
    detail: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    #[serde(default, deserialize_with = "dto::present")]
    session_id: Option<String>,
    #[serde(default, deserialize_with = "dto::present")]
    limit: Option<u64>,
}

pub fn failure_log_list(store: &Store, body: Value) -> Result<Vec<FailureLogEntry>> {
    let input = dto::decode::<PublicEnvelope<ListInput>>(body)?.input;
    // In Recovery nobody can sign in, so there is no role to ask about.
    let mut cashier = false;
    if !matches!(store.mode, Mode::Recovery(_)) {
        let session = input
            .session_id
            .as_deref()
            .ok_or_else(|| ApiError::new("unauthenticated", "Sign in to continue."))?;
        let generation = store.generation(session)?;
        cashier = !store.authorize(&generation, Gate::Staff)?.is_admin;
    }

    let limit = input
        .limit
        .unwrap_or(DEFAULT_LIMIT as u64)
        .min(RETAINED as u64) as usize;
    if limit == 0 {
        return Ok(Vec::new());
    }
    let _lock = LOG_IO.lock().map_err(|_| ApiError::internal())?;
    let _guard = APPEND_LOCK.lock().map_err(|_| ApiError::internal())?;
    let (_, mut entries) = read_recent(&store.paths.logs.join(LOG_NAME), limit)?;
    if cashier {
        // This detail names what a drawer should have held, which a cashier is not told.
        for entry in &mut entries {
            if entry.code == "closed_expected_mismatch" {
                entry.detail.clear();
            }
        }
    }
    Ok(entries.into_iter().rev().collect())
}

pub(crate) fn record_startup_recovery(
    paths: &Paths,
    reason: RecoveryReason,
    detail: fmt::Arguments<'_>,
) {
    eprintln!("{detail}");
    if let Ok(Value::String(code)) = serde_json::to_value(reason) {
        record(
            paths,
            UtcMicros::now(),
            "startup_recovery",
            &code,
            &detail.to_string(),
        );
    }
}

pub(crate) fn record(paths: &Paths, at_utc: UtcMicros, kind: &str, code: &str, detail: &str) {
    let Ok(_lock) = LOG_IO.lock() else {
        return;
    };
    let entry = FailureLogEntry {
        at_utc,
        kind: kind.into(),
        code: code.into(),
        detail: detail.into(),
    };
    let _ = append(paths, &entry);
}

static APPEND_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn append(paths: &Paths, entry: &FailureLogEntry) -> io::Result<()> {
    let _guard = APPEND_LOCK
        .lock()
        .map_err(|_| io::Error::other("Failure log is unavailable."))?;
    if !paths.root.is_dir() {
        return Ok(());
    }
    // The log writer may create its own directory inside an existing root.
    match fs::create_dir(&paths.logs) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }

    let path = paths.logs.join(LOG_NAME);
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(&path)?;
    let mut line = Vec::new();
    if file.metadata()?.len() > 0 {
        let mut last = [0];
        file.seek(SeekFrom::End(-1))?;
        file.read_exact(&mut last)?;
        // Finish the old line before appending, even if a previous write was cut short.
        if last[0] != b'\n' {
            line.push(b'\n');
        }
    }
    serde_json::to_writer(&mut line, entry)?;
    line.push(b'\n');
    file.write_all(&line)?;
    drop(file);

    let (line_count, entries) = read_recent(&path, RETAINED)?;
    if line_count > COMPACT_AFTER {
        compact(&path, &entries)?;
    }
    Ok(())
}

fn read_recent(path: &Path, limit: usize) -> io::Result<(usize, VecDeque<FailureLogEntry>)> {
    let mut entries = VecDeque::with_capacity(limit);
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((0, entries)),
        Err(error) => return Err(error),
    };
    let mut lines = 0;
    for line in BufReader::new(file).split(b'\n') {
        lines += 1;
        if let Ok(entry) = serde_json::from_slice(&line?) {
            if entries.len() == limit {
                entries.pop_front();
            }
            entries.push_back(entry);
        }
    }
    Ok((lines, entries))
}

fn compact(path: &Path, entries: &VecDeque<FailureLogEntry>) -> io::Result<()> {
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| {
        let mut out = BufWriter::new(file);
        for entry in entries {
            serde_json::to_writer(&mut out, entry)?;
            out.write_all(b"\n")?;
        }
        out.flush()?;
        out.get_ref().sync_all()?;
        drop(out);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
