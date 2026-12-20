//! Frozen legacy snapshot -> fresh staging database. Rust callers only; never activates storage.
use crate::{
    db::{self, Identity},
    dto::MAX_SAFE_ID,
    error::{ApiError, Result},
    migrations::{APPLICATION_ID, MIGRATIONS, SCHEMA_VERSION, shift_link_backfill},
    password,
    time::UtcMicros,
};
use rusqlite::{
    Connection, OpenFlags, TransactionBehavior, params, params_from_iter, types::Value,
};
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

const MAX_CENTS: i64 = 999_999_999_999;
const SIDECARS: &[&str] = &["-wal", "-shm", "-journal"];
// Supported checked-in Django migration layout, independently validated by the complete
// capture against backend models/migrations. Hashes describe schema, never business rows.
// Exact sqlite_schema text is deliberately conservative: even equivalent DDL needs review.
const LEGACY_SCHEMA_SHA256: &str =
    "2e08b2ed3790d738bb0e7f66b19e2ca605395c777a6d09f66968c2889064ead3";
const LEGACY_MIGRATIONS_SHA256: &str =
    "c4d3848f8a681897170cad77b5c5f53220d1ce8dd67fdf35082659fda492f1e8";
const TABLES: &[(&str, &str)] = &[
    ("auth_user", "users"),
    ("pos_userprofile", "user_profiles"),
    ("pos_product", "products"),
    ("pos_productvariant", "product_variants"),
    ("pos_sale", "sales"),
    ("pos_saleitem", "sale_items"),
    ("pos_debt", "debts"),
    ("pos_debtpayment", "debt_payments"),
    ("pos_salepayment", "sale_payments"),
    ("pos_registersession", "register_sessions"),
    ("pos_registermovement", "register_movements"),
    ("pos_auditlog", "audit_log"),
    ("pos_appsetting", "settings"),
];

/// All parents must already exist. Both output files and their sidecars must be absent.
/// The caller owns staging lifetime/access control; these paths must never come from JS.
pub struct ImportRequest<'a> {
    pub source_snapshot: &'a Path,
    pub staging_database: &'a Path,
    pub report_path: &'a Path,
}

/// Closed, synced, revalidated staging output; authorization/activation belongs to its caller.
#[derive(Debug)]
pub struct ImportedDatabase {
    pub database_path: PathBuf,
    pub report_path: PathBuf,
    pub identity: Identity,
    pub counts: BTreeMap<String, usize>,
    pub warnings: Vec<ImportFinding>,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ImportFinding {
    pub code: String,
    pub table: String,
    pub id: Option<i64>,
    pub field: String,
}

#[derive(Debug)]
struct Failure(ImportFinding);
type PrivateResult<T> = std::result::Result<T, Failure>;
impl Failure {
    fn at(code: &str, table: &str, id: Option<i64>, field: &str) -> Self {
        Self(ImportFinding {
            code: code.into(),
            table: table.into(),
            id,
            field: field.into(),
        })
    }
    fn code(code: &str) -> Self {
        Self::at(code, "", None, "")
    }
}
impl From<std::io::Error> for Failure {
    fn from(_: std::io::Error) -> Self {
        Self::code("io_failure")
    }
}
impl From<rusqlite::Error> for Failure {
    fn from(_: rusqlite::Error) -> Self {
        Self::code("sqlite_failure")
    }
}
impl From<ApiError> for Failure {
    fn from(_: ApiError) -> Self {
        Self::code("storage_failure")
    }
}
impl From<serde_json::Error> for Failure {
    fn from(_: serde_json::Error) -> Self {
        Self::code("report_failure")
    }
}

#[derive(Default, Serialize)]
struct TableReport {
    source_table: String,
    count: usize,
    ids: Vec<i64>,
    source_sequence: Option<i64>,
    imported_max_id: i64,
    destination_sequence: i64,
    destination_count: usize,
    compared_rows: usize,
}
#[derive(Serialize)]
struct ImportReport {
    format_version: u32,
    mapping_version: &'static str,
    status: &'static str,
    source_sha256_before: Option<String>,
    source_sha256_after: Option<String>,
    source_unchanged: bool,
    inspection_copy_matches: bool,
    database_sha256: Option<String>,
    identity: Option<Identity>,
    tables: BTreeMap<String, TableReport>,
    warnings: Vec<ImportFinding>,
    failure: Option<ImportFinding>,
    added_defaults: BTreeMap<String, i64>,
    max_order_number: i64,
    next_order_number: Option<i64>,
    copy_comparison: bool,
    password_hashes_matching: usize,
    closed_database_verified: bool,
}
impl Default for ImportReport {
    fn default() -> Self {
        Self {
            format_version: 1,
            mapping_version: "legacy-django-to-safqa-v1",
            status: "failed",
            source_sha256_before: None,
            source_sha256_after: None,
            source_unchanged: false,
            inspection_copy_matches: false,
            database_sha256: None,
            identity: None,
            tables: BTreeMap::new(),
            warnings: vec![],
            failure: None,
            added_defaults: BTreeMap::new(),
            max_order_number: 0,
            next_order_number: None,
            copy_comparison: false,
            password_hashes_matching: 0,
            closed_database_verified: false,
        }
    }
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}
fn exists(path: &Path) -> PrivateResult<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}
fn no_sidecars(path: &Path) -> PrivateResult<()> {
    for suffix in SIDECARS {
        if exists(&sidecar(path, suffix))? {
            return Err(Failure::code("unsafe_sidecars"));
        }
    }
    Ok(())
}
fn checked_path(path: &Path, fresh: bool) -> PrivateResult<PathBuf> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(Failure::code("invalid_path"));
    }
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return Err(Failure::code("invalid_path"));
    }
    let mut part = PathBuf::new();
    for component in path.components() {
        part.push(component);
        if matches!(component, Component::Prefix(_)) {
            continue;
        }
        if fresh && part == path {
            if exists(path)? {
                return Err(Failure::code("destination_exists"));
            }
        } else {
            let m = fs::symlink_metadata(&part)?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if m.file_attributes() & 0x400 != 0 {
                    return Err(Failure::code("invalid_path"));
                }
            }
            if m.file_type().is_symlink() || !(m.is_dir() || m.is_file()) {
                return Err(Failure::code("invalid_path"));
            }
        }
    }
    let parent = path
        .parent()
        .ok_or_else(|| Failure::code("invalid_path"))?
        .canonicalize()?;
    Ok(parent.join(
        path.file_name()
            .ok_or_else(|| Failure::code("invalid_path"))?,
    ))
}
fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}
fn preflight(request: &ImportRequest<'_>) -> PrivateResult<(PathBuf, PathBuf, PathBuf)> {
    let source = checked_path(request.source_snapshot, false)?;
    let database = checked_path(request.staging_database, true)?;
    let report = checked_path(request.report_path, true)?;
    if path_key(&database) == path_key(&report)
        || SIDECARS.iter().any(|s| {
            path_key(&sidecar(&database, s)) == path_key(&report)
                || path_key(&sidecar(&report, s)) == path_key(&database)
        })
    {
        return Err(Failure::code("path_alias"));
    }
    // This core never writes the normal live names or project tree, even when absent.
    let project = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(|path| path.canonicalize().ok());
    for output in [&database, &report] {
        if SIDECARS
            .iter()
            .any(|suffix| path_key(output) == path_key(&sidecar(&source, suffix)))
        {
            return Err(Failure::code("path_alias"));
        }
        if project.as_ref().is_some_and(|project| {
            path_key(output).starts_with(&(path_key(project) + std::path::MAIN_SEPARATOR_STR))
        }) {
            return Err(Failure::code("invalid_path"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let live = PathBuf::from(local).join("com.safqa.pos");
            let live = live.canonicalize().unwrap_or(live);
            if path_key(output) == path_key(&live.join("safqa.db")) {
                return Err(Failure::code("invalid_path"));
            }
        }
    }
    no_sidecars(&source)?;
    no_sidecars(&database)?;
    no_sidecars(&report)?;
    Ok((source, database, report))
}

struct Inspection {
    directory: PathBuf,
    database: PathBuf,
}
impl Drop for Inspection {
    fn drop(&mut self) {
        // Read-only DELETE-mode inspection cannot produce sidecars.
        let _ = fs::remove_file(&self.database);
        let _ = fs::remove_dir(&self.directory);
    }
}
fn frozen_file(path: &Path) -> PrivateResult<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    } // FILE_SHARE_READ: exclude writers/renames while capturing.
    let mut file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Failure::code("unsafe_source"));
    }
    let mut header = [0u8; 100];
    file.read_exact(&mut header)?;
    if &header[..16] != b"SQLite format 3\0" || header[18] != 1 || header[19] != 1 {
        return Err(Failure::code("unsafe_source"));
    }
    file.seek(SeekFrom::Start(0))?;
    no_sidecars(path)?;
    Ok(file)
}
fn inspection(file: &mut File) -> PrivateResult<Inspection> {
    let directory = std::env::temp_dir().join(format!("safqa-import-inspect-{}", Uuid::new_v4()));
    fs::create_dir(&directory)?;
    let copy = Inspection {
        database: directory.join("snapshot.sqlite3"),
        directory,
    };
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&copy.database)?;
    std::io::copy(file, &mut output)?;
    output.sync_all()?;
    Ok(copy)
}
fn readonly(path: &Path) -> PrivateResult<Connection> {
    let path = path
        .to_str()
        .ok_or_else(|| Failure::code("invalid_path"))?
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    let mut uri = String::from("file:///");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/:-._~".contains(&byte) {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri.push_str("?mode=ro");
    let connection = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(Duration::from_millis(5000))?;
    connection.pragma_update(None, "query_only", true)?;
    if connection.pragma_query_value(None, "query_only", |r| r.get::<_, i64>(0))? != 1 {
        return Err(Failure::code("read_guard_failed"));
    }
    Ok(connection)
}

fn validate_source(connection: &Connection) -> PrivateResult<()> {
    let schema = connection.prepare("SELECT type,name,tbl_name,sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY type,name")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if db::sha256(&serde_json::to_vec(&schema)?) != LEGACY_SCHEMA_SHA256 {
        return Err(Failure::code("unsupported_legacy_schema"));
    }
    let migrations = connection
        .prepare("SELECT app,name FROM django_migrations ORDER BY app,name")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if db::sha256(&serde_json::to_vec(&migrations)?) != LEGACY_MIGRATIONS_SHA256 {
        return Err(Failure::code("unsupported_legacy_migrations"));
    }
    let mut statement = connection.prepare("PRAGMA foreign_key_check")?;
    let mut rows = statement.query([])?;
    if let Some(row) = rows.next()? {
        let table: String = row.get(0)?;
        let id: Option<i64> = row.get(1)?;
        let fk: i64 = row.get(3)?;
        let field: String = connection.query_row(
            &format!(
                "SELECT \"from\" FROM pragma_foreign_key_list('{}') WHERE id=?1",
                table.replace('\'', "''")
            ),
            [fk],
            |r| r.get(0),
        )?;
        return Err(Failure::at("broken_foreign_key", &table, id, &field));
    }
    Ok(())
}

// Normalize only exact decimal/scientific syntax, inspecting every coefficient digit
// before rust_decimal sees it. Decimal's finite capacity must never hide a remote
// nonzero sub-cent digit. The bounded canonical coefficient then fits without rounding.
fn exact_decimal(text: &str) -> PrivateResult<Decimal> {
    let invalid = || Failure::code("invalid_money");
    let text = text.trim();
    let (negative, text) = if let Some(v) = text.strip_prefix('-') {
        (true, v)
    } else {
        (false, text.strip_prefix('+').unwrap_or(text))
    };
    let mut pieces = text.split(['e', 'E']);
    let mantissa = pieces.next().ok_or_else(invalid)?;
    let exponent = match pieces.next() {
        Some(value) => {
            let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid());
            }
            value.parse::<i64>().map_err(|_| invalid())?
        }
        None => 0,
    };
    if pieces.next().is_some() {
        return Err(invalid());
    }
    let mut digits = String::new();
    let mut fractional = 0i64;
    let mut dot = false;
    for byte in mantissa.bytes() {
        match byte {
            b'0'..=b'9' => {
                digits.push(byte as char);
                if dot {
                    fractional += 1;
                }
            }
            b'.' if !dot => dot = true,
            _ => return Err(invalid()),
        }
    }
    if digits.is_empty() {
        return Err(invalid());
    }
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() {
        return Ok(Decimal::ZERO);
    }
    let coefficient = significant.trim_end_matches('0');
    let trailing = i64::try_from(significant.len() - coefficient.len()).map_err(|_| invalid())?;
    let shift = exponent
        .checked_sub(fractional)
        .and_then(|v| v.checked_add(trailing))
        .and_then(|v| v.checked_add(2))
        .ok_or_else(invalid)?;
    if shift < 0 || shift > 12 || coefficient.len() as i64 + shift > 12 {
        return Err(invalid());
    }
    // Exact normalization has at most twelve digits and a small, representable scale.
    Decimal::from_scientific(&format!(
        "{}{coefficient}e{}",
        if negative { "-" } else { "" },
        shift - 2
    ))
    .map_err(|_| invalid())
}
fn legacy_money(text: &str, integer: bool, minimum: i64) -> PrivateResult<i64> {
    let invalid = || Failure::code("invalid_money");
    let cents = if integer {
        text.parse::<i64>()
            .map_err(|_| invalid())?
            .checked_mul(100)
            .ok_or_else(invalid)?
    } else {
        let amount = exact_decimal(text)?;
        let cents = amount.checked_mul(Decimal::from(100)).ok_or_else(invalid)?;
        if !cents.fract().is_zero() {
            return Err(invalid());
        }
        cents.to_i64().ok_or_else(invalid)?
    };
    if !(minimum..=MAX_CENTS).contains(&cents) {
        return Err(invalid());
    }
    Ok(cents)
}
fn legacy_time(value: &str) -> PrivateResult<i64> {
    let invalid = || Failure::code("invalid_timestamp");
    let b = value.as_bytes();
    if b.len() < 19
        || &b[..4] == b"0000"
        || !b[..19].iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => matches!(*c, b' ' | b'T'),
            13 | 16 => *c == b':',
            _ => c.is_ascii_digit(),
        })
    {
        return Err(invalid());
    }
    let mut suffix = &value[19..];
    if let Some(fraction) = suffix.strip_prefix('.') {
        let count = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=6).contains(&count) {
            return Err(invalid());
        }
        suffix = &fraction[count..];
    }
    if !suffix.is_empty()
        && suffix != "Z"
        && !(suffix.len() == 6
            && matches!(suffix.as_bytes()[0], b'+' | b'-')
            && suffix.as_bytes()[3] == b':')
    {
        return Err(invalid());
    }
    let mut wire = value.to_owned();
    wire.replace_range(10..11, "T");
    if suffix.is_empty() {
        wire.push('Z');
    }
    UtcMicros::parse(&wire)
        .map(UtcMicros::value)
        .map_err(|_| invalid())
}

struct Column {
    name: String,
    source: String,
    kind: String,
    required: bool,
    synthetic: bool,
}
struct CopiedTable {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
}
fn columns(
    source: &Connection,
    target: &Connection,
    from: &str,
    to: &str,
) -> PrivateResult<Vec<Column>> {
    let source_columns = source
        .prepare(&format!("PRAGMA table_info({from})"))?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let columns = target
        .prepare(&format!("PRAGMA table_info({to})"))?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
                r.get::<_, bool>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|(name, _, _, _)| {
            // The old shop has no such columns: the shift links come after the copy (see `run`).
            !matches!(
                (to, name.as_str()),
                ("debts", "customer_id" | "hand_added_shift_id")
                    | ("debt_payments", "reversed_at" | "shift_id" | "reversed_shift_id")
                    | ("sales", "shift_id")
            )
        })
        .map(|(name, kind, required, pk)| {
            let mapped = match name.as_str() {
                "password_hash" => "password",
                "details_json" => "details",
                n => n.strip_suffix("_cents").unwrap_or(n),
            };
            let mapped = if source_columns.iter().any(|c| c == mapped) {
                mapped.to_owned()
            } else if source_columns.contains(&format!("{mapped}_id")) {
                format!("{mapped}_id")
            } else {
                mapped.to_owned()
            };
            let synthetic = !source_columns.contains(&mapped);
            if synthetic
                && !matches!(
                    (to, name.as_str()),
                    ("sales", "cash_received_cents")
                        | ("debt_payments", "client_reference")
                        | ("sale_payments", "debt_payment_id")
                        | ("register_sessions", "opening_difference_cents")
                )
            {
                return Err(Failure::at("unmapped_column", from, None, &mapped));
            }
            Ok(Column {
                name,
                source: mapped,
                kind,
                required: required || pk,
                synthetic,
            })
        })
        .collect::<PrivateResult<Vec<_>>>()?;
    if source_columns
        .iter()
        .any(|c| !columns.iter().any(|m| !m.synthetic && m.source == *c))
    {
        return Err(Failure::at("unmapped_column", from, None, ""));
    }
    Ok(columns)
}
fn convert(
    row: &rusqlite::Row<'_>,
    index: usize,
    column: &Column,
    table: &str,
    id: i64,
) -> PrivateResult<Value> {
    let storage: String = row.get(index * 2)?;
    let text: Option<String> = row.get(index * 2 + 1)?;
    let invalid = || Failure::at("invalid_field", table, Some(id), &column.source);
    if storage == "null" {
        return if column.required {
            Err(invalid())
        } else {
            Ok(Value::Null)
        };
    }
    let text = text.ok_or_else(invalid)?;
    if column.name.ends_with("_cents") {
        if !matches!(storage.as_str(), "integer" | "real" | "text") {
            return Err(invalid());
        }
        let minimum = match column.name.as_str() {
            "expected_total_cents" | "difference_cents" => -MAX_CENTS,
            "price_cents" | "amount_cents" => 1,
            _ => 0,
        };
        return legacy_money(&text, storage == "integer", minimum)
            .map(Value::Integer)
            .map_err(|_| Failure::at("invalid_money", table, Some(id), &column.source));
    }
    if column.name.ends_with("_at") || matches!(column.name.as_str(), "date_joined" | "last_login")
    {
        if storage != "text" {
            return Err(invalid());
        }
        return legacy_time(&text)
            .map(Value::Integer)
            .map_err(|_| Failure::at("invalid_timestamp", table, Some(id), &column.source));
    }
    match column.kind.as_str() {
        "TEXT" if storage == "text" => Ok(Value::Text(text)),
        "INTEGER" if storage == "integer" => {
            let value = text.parse::<i64>().map_err(|_| invalid())?;
            if column.name == "id" && !(1..=MAX_SAFE_ID).contains(&value) {
                return Err(invalid());
            }
            Ok(Value::Integer(value))
        }
        _ => Err(invalid()),
    }
}
fn copy_table(
    source: &Connection,
    target: &Connection,
    from: &str,
    to: &str,
    report: &mut ImportReport,
) -> PrivateResult<CopiedTable> {
    let columns = columns(source, target, from, to)?;
    let expressions = columns
        .iter()
        .map(|c| {
            let field = if c.synthetic {
                "NULL".into()
            } else {
                format!("\"{}\"", c.source)
            };
            format!("typeof({field}), CAST({field} AS TEXT)")
        })
        .collect::<Vec<_>>()
        .join(",");
    let mut statement = source.prepare(&format!("SELECT {expressions} FROM {from} ORDER BY id"))?;
    let mut rows = statement.query([])?;
    let names = columns
        .iter()
        .map(|c| c.name.as_str())
        .collect::<Vec<_>>()
        .join(",");
    let slots = (1..=columns.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let mut insert = target.prepare(&format!("INSERT INTO {to}({names}) VALUES({slots})"))?;
    let mut copied = CopiedTable {
        columns,
        rows: vec![],
    };
    let mut inventory = TableReport {
        source_table: from.into(),
        ..Default::default()
    };
    while let Some(row) = rows.next()? {
        let id = row
            .get::<_, String>(1)?
            .parse::<i64>()
            .map_err(|_| Failure::at("invalid_id", from, None, "id"))?;
        let values = copied
            .columns
            .iter()
            .enumerate()
            .map(|(i, c)| convert(row, i, c, from, id))
            .collect::<PrivateResult<Vec<_>>>()?;
        insert.execute(params_from_iter(&values)).map_err(|e| {
            let message = e.to_string();
            let identifiers = message
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .collect::<Vec<_>>();
            let field = copied
                .columns
                .iter()
                .find(|c| identifiers.contains(&c.name.as_str()))
                .map_or("", |c| c.source.as_str());
            Failure::at("insert_constraint", from, Some(id), field)
        })?;
        inventory.ids.push(id);
        copied.rows.push(values);
    }
    inventory.count = inventory.ids.len();
    inventory.imported_max_id = inventory.ids.last().copied().unwrap_or(0);
    let sequences = source
        .prepare("SELECT seq FROM sqlite_sequence WHERE name=?1")?
        .query_map([from], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if sequences.len() > 1
        || sequences
            .first()
            .is_some_and(|s| !(0..=MAX_SAFE_ID).contains(s))
    {
        return Err(Failure::at(
            "invalid_sequence",
            from,
            None,
            "sqlite_sequence",
        ));
    }
    inventory.source_sequence = sequences.first().copied();
    inventory.destination_sequence = inventory
        .source_sequence
        .unwrap_or(0)
        .max(inventory.imported_max_id);
    target.execute("DELETE FROM sqlite_sequence WHERE name=?1", [to])?;
    target.execute(
        "INSERT INTO sqlite_sequence(name,seq) VALUES(?1,?2)",
        params![to, inventory.destination_sequence],
    )?;
    report.tables.insert(to.into(), inventory);
    Ok(copied)
}

fn link_sale_debt_payments(
    target: &Connection,
    sales: &mut CopiedTable,
    report: &mut ImportReport,
) -> PrivateResult<()> {
    // The legacy sale and debt payment tables have no direct foreign key between them.
    // A debt owns the sale link. Match the converted cents and UTC microseconds and
    // require exactly one payment on each side of the match.
    let links = target.prepare(
        "WITH collections AS (
            SELECT d.sale_id, p.amount_cents, p.occurred_at, COUNT(*) AS candidates, MIN(p.id) AS id
            FROM debt_payments p JOIN debts d ON d.id=p.debt_id
            WHERE d.sale_id IS NOT NULL
            GROUP BY d.sale_id, p.amount_cents, p.occurred_at
        )
        SELECT s.id, CASE WHEN c.candidates=1 AND COUNT(*) OVER (
            PARTITION BY s.sale_id, s.amount_cents, s.occurred_at
        )=1 THEN c.id END
        FROM sale_payments s JOIN collections c
            ON c.sale_id=s.sale_id AND c.amount_cents=s.amount_cents AND c.occurred_at=s.occurred_at",
    )?
    .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)))?
    .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    let id_index = sales
        .columns
        .iter()
        .position(|column| column.name == "id")
        .ok_or_else(|| Failure::code("unmapped_column"))?;
    let debt_payment_index = sales
        .columns
        .iter()
        .position(|column| column.name == "debt_payment_id")
        .ok_or_else(|| Failure::code("unmapped_column"))?;
    let mut update = target.prepare("UPDATE sale_payments SET debt_payment_id=?1 WHERE id=?2")?;
    for row in &mut sales.rows {
        let Value::Integer(id) = row[id_index] else {
            return Err(Failure::code("invalid_id"));
        };
        match links.get(&id) {
            Some(&Some(payment_id)) => {
                if update.execute(params![payment_id, id])? != 1 {
                    return Err(Failure::at(
                        "copy_difference",
                        "sale_payments",
                        Some(id),
                        "debt_payment_id",
                    ));
                }
                row[debt_payment_index] = Value::Integer(payment_id);
            }
            Some(None) => warning(
                report,
                "ambiguous_sale_debt_payment",
                "pos_salepayment",
                id,
                "debt_payment_id",
            ),
            None => {}
        }
    }
    Ok(())
}

fn compare(
    target: &Connection,
    copied: &BTreeMap<String, CopiedTable>,
    report: &mut ImportReport,
) -> PrivateResult<()> {
    for (table, expected) in copied {
        let mut statement = target.prepare(&format!("SELECT * FROM {table} ORDER BY id"))?;
        let actual = statement
            .query_map([], |row| {
                (0..expected.columns.len())
                    .map(|i| row.get::<_, Value>(i))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if actual != expected.rows {
            return Err(Failure::at("copy_difference", table, None, ""));
        }
        report
            .tables
            .get_mut(table)
            .expect("mapped inventory")
            .compared_rows = actual.len();
        if table == "users" {
            report.password_hashes_matching = actual.len();
        }
        let sequence: i64 = target.query_row(
            "SELECT seq FROM sqlite_sequence WHERE name=?1",
            [table],
            |r| r.get(0),
        )?;
        if sequence != report.tables[table].destination_sequence {
            return Err(Failure::at(
                "sequence_difference",
                table,
                None,
                "sqlite_sequence",
            ));
        }
    }
    report.copy_comparison = true;
    Ok(())
}

fn warning(report: &mut ImportReport, code: &str, table: &str, id: i64, field: &str) {
    report
        .warnings
        .push(Failure::at(code, table, Some(id), field).0);
}
fn id_warnings(
    db: &Connection,
    report: &mut ImportReport,
    sql: &str,
    code: &str,
    table: &str,
    field: &str,
) -> PrivateResult<()> {
    let ids = db
        .prepare(sql)?
        .query_map([], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        warning(report, code, table, id, field);
    }
    Ok(())
}
fn history(db: &Connection, report: &mut ImportReport) -> PrivateResult<()> {
    for (sql, code, table, field) in [
        (
            "SELECT p.id FROM products p WHERE is_active=1 AND NOT EXISTS(SELECT 1 FROM product_variants v WHERE v.product_id=p.id AND v.is_active=1)",
            "active_product_without_sellable_variant",
            "pos_product",
            "",
        ),
        (
            "SELECT id FROM sale_items WHERE variant_id IS NULL",
            "historical_null_variant",
            "pos_saleitem",
            "variant_id",
        ),
        (
            "SELECT d.id FROM debts d JOIN sales s ON s.id=d.sale_id WHERE s.is_cancelled=1 AND d.status!='cancelled'",
            "historical_cancelled_sale_debt_status",
            "pos_debt",
            "status",
        ),
        (
            "SELECT i.id FROM sale_items i JOIN products p ON p.id=i.product_id LEFT JOIN product_variants v ON v.id=i.variant_id WHERE i.product_name!=p.name OR (i.variant_id IS NOT NULL AND i.variant_name!=v.name)",
            "historical_receipt_snapshot_difference",
            "pos_saleitem",
            "",
        ),
        (
            "SELECT id FROM debts WHERE trim(customer_name)=''",
            "blank_customer_query_gap",
            "pos_debt",
            "customer_name",
        ),
        (
            "SELECT id FROM sales WHERE total_cents!=amount_paid_cents+remaining_cents",
            "historical_sale_balance_disagreement",
            "pos_sale",
            "amount_paid",
        ),
        (
            "SELECT id FROM sales WHERE (status='paid' AND remaining_cents!=0) OR (status='debt' AND amount_paid_cents!=0)",
            "historical_status_balance_disagreement",
            "pos_sale",
            "status",
        ),
        (
            "SELECT id FROM debts WHERE (status='paid' AND remaining_balance_cents!=0) OR (status='open' AND remaining_balance_cents=0)",
            "historical_status_balance_disagreement",
            "pos_debt",
            "status",
        ),
    ] {
        id_warnings(db, report, sql, code, table, field)?;
    }
    for (parent, payments, link, original, remaining, source) in [
        (
            "sales",
            "sale_payments",
            "sale_id",
            "total_cents",
            "remaining_cents",
            "pos_sale",
        ),
        (
            "debts",
            "debt_payments",
            "debt_id",
            "original_amount_cents",
            "remaining_balance_cents",
            "pos_debt",
        ),
    ] {
        let mut totals = BTreeMap::<i64, i128>::new();
        let mut statement = db.prepare(&format!("SELECT {link},amount_cents FROM {payments}"))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            *totals.entry(row.get(0)?).or_default() += i128::from(row.get::<_, i64>(1)?);
        }
        let mut statement = db.prepare(&format!(
            "SELECT id,{original},{remaining} FROM {parent} ORDER BY id"
        ))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            if i128::from(row.get::<_, i64>(1)?) - i128::from(row.get::<_, i64>(2)?)
                != *totals.get(&id).unwrap_or(&0)
            {
                warning(
                    report,
                    "historical_payment_balance_disagreement",
                    source,
                    id,
                    "",
                );
            }
        }
    }
    let mut statement =
        db.prepare("SELECT id,customer_name,trim(lower(customer_name)) FROM debts ORDER BY id")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        let sqlite_name: String = row.get(2)?;
        if name.trim().to_lowercase() != sqlite_name {
            warning(
                report,
                "customer_lower_asymmetry",
                "pos_debt",
                row.get(0)?,
                "customer_name",
            );
        }
    }
    let mut expected = BTreeMap::<i64, i128>::new();
    let mut statement = db.prepare(
        "SELECT session_id,kind,amount_cents FROM register_movements WHERE method='cash'",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(1)?;
        let amount = i128::from(row.get::<_, i64>(2)?);
        *expected.entry(row.get(0)?).or_default() +=
            if kind == "cash_out" { -amount } else { amount };
    }
    let mut statement = db.prepare(
        "SELECT id,opening_float_cents,expected_total_cents FROM register_sessions ORDER BY id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let saved: Option<i64> = row.get(2)?;
        let calculated =
            i128::from(row.get::<_, i64>(1)?) + expected.get(&id).copied().unwrap_or(0);
        if saved.is_some_and(|v| i128::from(v) != calculated) {
            warning(
                report,
                "historical_saved_register_summary_difference",
                "pos_registersession",
                id,
                "expected_total",
            );
        }
    }
    for (entity, table) in [
        ("sale", "sales"),
        ("debt", "debts"),
        ("product", "products"),
        ("variant", "product_variants"),
        ("user", "users"),
    ] {
        id_warnings(
            db,
            report,
            &format!(
                "SELECT id FROM audit_log a WHERE entity_type='{entity}' AND entity_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM {table} e WHERE e.id=a.entity_id)"
            ),
            "historical_audit_entity_absent",
            "pos_auditlog",
            "entity_id",
        )?;
    }
    let mut statement = db.prepare("SELECT id,password_hash FROM users ORDER BY id")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let hash: String = row.get(1)?;
        if hash.is_empty() || hash.starts_with('!') {
            warning(report, "unusable_password", "auth_user", id, "password");
        } else if !password::supported_usable_hash(&hash) {
            // Preserve unknown credentials for an admin reset; support does not authorize.
            warning(
                report,
                "unsupported_password_encoding",
                "auth_user",
                id,
                "password",
            );
        }
    }
    let mut statement = db.prepare("SELECT id,key,value FROM settings ORDER BY id")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let key: String = row.get(1)?;
        let value: String = row.get(2)?;
        let length = value.chars().count();
        let invalid = match key.as_str() {
            "language" => !matches!(value.as_str(), "ar" | "en"),
            "auto_print" => !matches!(value.as_str(), "0" | "1"),
            "currency" => !(1..=12).contains(&length) || value != value.trim().to_uppercase(),
            "shop_name" => value.trim().is_empty() || length > 255,
            "receipt_header" | "receipt_footer" => length > 2000,
            "paper_width" => false,
            _ => {
                warning(
                    report,
                    "unrecognized_setting_preserved",
                    "pos_appsetting",
                    id,
                    "value",
                );
                false
            }
        };
        if invalid {
            warning(
                report,
                "invalid_setting_preserved",
                "pos_appsetting",
                id,
                "value",
            );
        }
    }
    Ok(())
}

fn initialize(transaction: &Connection) -> PrivateResult<()> {
    if MIGRATIONS.len() != SCHEMA_VERSION as usize {
        return Err(Failure::code("migration_inventory"));
    }
    for (index, migration) in MIGRATIONS.iter().enumerate() {
        if migration.version as usize != index + 1
            || db::sha256(migration.sql.as_bytes()) != migration.sha256
        {
            return Err(Failure::code("migration_inventory"));
        }
        transaction.execute_batch(migration.sql)?;
        transaction.execute(
            "INSERT INTO schema_migrations(version,name,sha256,applied_at) VALUES(?1,?2,?3,?4)",
            params![
                migration.version,
                migration.name,
                migration.sha256,
                UtcMicros::now().value()
            ],
        )?;
    }
    transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
    transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}
fn defaults(db: &Connection, report: &mut ImportReport) -> PrivateResult<()> {
    for (key, value) in [
        ("language", "ar"),
        ("currency", "SYP"),
        ("shop_name", "صفقة"),
        ("receipt_header", "صفقة"),
        ("receipt_footer", "شكراً لكم"),
        ("paper_width", "80"),
        ("auto_print", "0"),
    ] {
        if db.execute("INSERT INTO settings(key,value,updated_at) SELECT ?1,?2,?3 WHERE NOT EXISTS(SELECT 1 FROM settings WHERE key=?1)", params![key,value,UtcMicros::now().value()])? == 1 {
            report.added_defaults.insert(key.into(), db.last_insert_rowid());
        }
    }
    Ok(())
}

fn run(
    source_path: &Path,
    destination: &Path,
    report_path: &Path,
    report: &mut ImportReport,
) -> PrivateResult<Identity> {
    let mut locked_source = frozen_file(source_path)?;
    report.source_sha256_before = Some(db::file_sha256(source_path)?);
    let inspection = inspection(&mut locked_source)?;
    if Some(db::file_sha256(&inspection.database)?) != report.source_sha256_before {
        return Err(Failure::code("source_changed"));
    }
    report.inspection_copy_matches = true;
    let mut source = readonly(&inspection.database)?;
    let snapshot = source.transaction()?;
    validate_source(&snapshot)?;
    let mut target = Connection::open_with_flags(
        destination,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    target.busy_timeout(Duration::from_millis(5000))?;
    target.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA journal_mode=DELETE; PRAGMA synchronous=EXTRA;",
    )?;
    let durability = db::pragmas(&target)?;
    if durability.foreign_keys != 1
        || durability.journal_mode != "delete"
        || durability.synchronous != 3
        || durability.busy_timeout != 5000
    {
        return Err(Failure::code("durability_unavailable"));
    }
    let transaction = target.transaction_with_behavior(TransactionBehavior::Immediate)?;
    initialize(&transaction)?;
    let mut copied = BTreeMap::new();
    for (from, to) in TABLES {
        copied.insert(
            (*to).into(),
            copy_table(&snapshot, &transaction, from, to, report)?,
        );
    }
    let missing = transaction.prepare("SELECT u.id FROM users u LEFT JOIN user_profiles p ON p.user_id=u.id WHERE p.id IS NULL ORDER BY u.id")?
        .query_map([], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if let Some(id) = missing.first() {
        return Err(Failure::at(
            "missing_profile",
            "auth_user",
            Some(*id),
            "user_id",
        ));
    }
    link_sale_debt_payments(
        &transaction,
        copied
            .get_mut("sale_payments")
            .expect("mapped sale payments"),
        report,
    )?;
    transaction.execute(
        "UPDATE customers AS c SET name=(SELECT trim(MIN(d.customer_name)) FROM debts d WHERE d.customer_id=c.id)
         WHERE legacy_key IS NOT NULL",
        [],
    )?;
    history(&transaction, report)?;
    compare(&transaction, &copied, report)?;
    // The old shop knew no shift links. Link every copied row to the shift whose hours held it, so an
    // imported shift's Sales Report still shows its sales.
    transaction.execute_batch(shift_link_backfill())?;
    defaults(&transaction, report)?;
    for (table, inventory) in &mut report.tables {
        inventory.destination_count =
            transaction.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })? as usize;
        inventory.destination_sequence = transaction.query_row(
            "SELECT seq FROM sqlite_sequence WHERE name=?1",
            [table],
            |r| r.get(0),
        )?;
        let max_id: i64 = transaction.query_row(
            &format!("SELECT COALESCE(MAX(id),0) FROM {table}"),
            [],
            |r| r.get(0),
        )?;
        if inventory.destination_sequence != inventory.source_sequence.unwrap_or(0).max(max_id) {
            return Err(Failure::at(
                "sequence_difference",
                table,
                None,
                "sqlite_sequence",
            ));
        }
    }
    report.max_order_number =
        transaction.query_row("SELECT COALESCE(MAX(order_number),0) FROM sales", [], |r| {
            r.get(0)
        })?;
    report.next_order_number = report
        .max_order_number
        .checked_add(1)
        .filter(|n| *n <= MAX_SAFE_ID);
    if transaction.query_row("SELECT COUNT(*) FROM operation_receipts", [], |r| {
        r.get::<_, i64>(0)
    })? != 0
    {
        return Err(Failure::code("unexpected_receipts"));
    }
    // Metadata is written only after mapping, copy comparison and field/FK constraints.
    for (key, value) in [
        ("database_uuid", Uuid::new_v4().to_string()),
        ("dataset_epoch", Uuid::new_v4().to_string()),
        ("created_at_utc", UtcMicros::now().wire()?),
        ("origin", "legacy_import".into()),
        (
            "source_sha256",
            report
                .source_sha256_before
                .clone()
                .ok_or_else(|| Failure::code("source_changed"))?,
        ),
        ("import_completed_at_utc", UtcMicros::now().wire()?),
        (
            "import_report_name",
            report_path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(|| Failure::code("invalid_path"))?
                .into(),
        ),
    ] {
        transaction.execute(
            "INSERT INTO app_meta(key,value) VALUES(?1,?2)",
            params![key, value],
        )?;
    }
    let identity =
        db::validate(&transaction).map_err(|_| Failure::code("destination_validation"))?;
    let integrity = snapshot
        .prepare("PRAGMA integrity_check")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if integrity != ["ok"] {
        return Err(Failure::code("source_integrity"));
    }
    snapshot.commit()?;
    source.close().map_err(|_| Failure::code("close_failure"))?;
    no_sidecars(source_path)?;
    report.source_sha256_after = Some(db::file_sha256(source_path)?);
    report.source_unchanged = report.source_sha256_before == report.source_sha256_after;
    if !report.source_unchanged {
        return Err(Failure::code("source_changed"));
    }
    transaction.commit()?;
    target.close().map_err(|_| Failure::code("close_failure"))?;
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(destination)?
        .sync_all()?;
    no_sidecars(destination)?;
    let verify = readonly(destination)?;
    if db::validate(&verify).map_err(|_| Failure::code("destination_validation"))? != identity {
        return Err(Failure::code("identity_difference"));
    }
    // Recheck every imported row after close. Missing defaults are the only additions.
    for (table, expected) in &copied {
        for values in &expected.rows {
            let actual = verify.query_row(
                &format!("SELECT * FROM {table} WHERE id=?1"),
                [&values[0]],
                |row| {
                    (0..expected.columns.len())
                        .map(|i| row.get::<_, Value>(i))
                        .collect::<rusqlite::Result<Vec<_>>>()
                },
            )?;
            if &actual != values {
                return Err(Failure::at("closed_copy_difference", table, None, ""));
            }
        }
        let count: i64 =
            verify.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
        let extra = if table == "settings" {
            report.added_defaults.len()
        } else {
            0
        };
        if count != (expected.rows.len() + extra) as i64 {
            return Err(Failure::at("closed_copy_difference", table, None, ""));
        }
        let sequence: i64 = verify.query_row(
            "SELECT seq FROM sqlite_sequence WHERE name=?1",
            [table],
            |r| r.get(0),
        )?;
        if sequence != report.tables[table].destination_sequence {
            return Err(Failure::at(
                "sequence_difference",
                table,
                None,
                "sqlite_sequence",
            ));
        }
    }
    verify.close().map_err(|_| Failure::code("close_failure"))?;
    report.closed_database_verified = true;
    report.database_sha256 = Some(db::file_sha256(destination)?);
    report.identity = Some(identity.clone());
    Ok(identity)
}

/// On failure returns a redacted error; a reserved private report records only safe locations.
/// Existing files are never replaced. Failed attempts remove only their own staging main file.
pub fn import_legacy(request: ImportRequest<'_>) -> Result<ImportedDatabase> {
    let safe_error = || ApiError::new("import_invalid", "Legacy import could not be completed.");
    let (source, database, report_path) = preflight(&request).map_err(|_| safe_error())?;
    let mut report_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&report_path)?;
    let database_file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&database)
    {
        Ok(file) => file,
        Err(error) => {
            let _ = fs::remove_file(&report_path);
            return Err(error.into());
        }
    };
    drop(database_file);
    let mut report = ImportReport::default();
    let result = run(&source, &database, &report_path, &mut report);
    if let Err(failure) = &result {
        report.failure = Some(failure.0.clone());
        // run's connection/transaction guards have rolled back and closed before removal.
        let _ = fs::remove_file(&database);
        if let Ok(hash) = db::file_sha256(&source) {
            report.source_sha256_after = Some(hash);
            report.source_unchanged = report.source_sha256_before.is_some()
                && report.source_sha256_before == report.source_sha256_after;
        }
    } else {
        report.status = "complete";
    }
    let publish = (|| -> PrivateResult<()> {
        serde_json::to_writer_pretty(&mut report_file, &report)?;
        report_file.write_all(b"\n")?;
        report_file.sync_all()?;
        Ok(())
    })();
    if publish.is_err() {
        let _ = fs::remove_file(&database);
        return Err(safe_error());
    }
    let identity = result.map_err(|_| safe_error())?;
    Ok(ImportedDatabase {
        database_path: database,
        report_path,
        identity,
        counts: report
            .tables
            .iter()
            .map(|(k, v)| (k.clone(), v.destination_count))
            .collect(),
        warnings: report.warnings,
        sha256: report.database_sha256.ok_or_else(safe_error)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // The old app's columns, table by table. Money has no `_cents`, links end in `_id`, and it
    // never stored the cash a customer handed over.
    const OLD_TABLES: &[(&str, &str)] = &[
        (
            "auth_user",
            "id, password, last_login, is_superuser, username, first_name, last_name, email, is_staff, is_active, date_joined",
        ),
        ("pos_userprofile", "id, role, must_change_password, user_id"),
        (
            "pos_product",
            "id, name, category, price, is_active, created_at, updated_at",
        ),
        (
            "pos_productvariant",
            "id, name, price, is_active, sort_order, product_id",
        ),
        (
            "pos_sale",
            "id, order_number, occurred_at, total, status, method, amount_paid, remaining, is_cancelled, client_reference, notes, created_by_id",
        ),
        (
            "pos_saleitem",
            "id, product_name, variant_name, unit_price, quantity, line_total, product_id, sale_id, variant_id",
        ),
        (
            "pos_debt",
            "id, customer_name, original_amount, remaining_balance, status, notes, created_at, updated_at, created_by_id, sale_id",
        ),
        (
            "pos_debtpayment",
            "id, amount, method, occurred_at, debt_id, recorded_by_id",
        ),
        (
            "pos_salepayment",
            "id, amount, method, occurred_at, sale_id, recorded_by_id",
        ),
        (
            "pos_registersession",
            "id, status, opened_at, closed_at, opening_float, closing_count, expected_total, difference, opening_note, closing_note, opened_by_id, closed_by_id",
        ),
        (
            "pos_registermovement",
            "id, kind, amount, reason, method, occurred_at, created_by_id, session_id, sale_id, sale_payment_id, debt_payment_id",
        ),
        (
            "pos_auditlog",
            "id, action, entity_type, entity_id, occurred_at, details, user_id",
        ),
        ("pos_appsetting", "id, key, value, updated_at"),
    ];

    // Guards the import against a new migration: a column the old shop never had must be
    // listed as one to leave empty, or every import is refused.
    #[test]
    fn columns_the_old_shop_never_had_are_left_empty_instead_of_refusing_the_import() {
        let source = Connection::open_in_memory().unwrap();
        for (table, names) in OLD_TABLES {
            source
                .execute_batch(&format!("CREATE TABLE {table} ({names})"))
                .unwrap();
        }
        let target = Connection::open_in_memory().unwrap();
        initialize(&target).expect("the new database");

        let mut left_empty = Vec::new();
        for (from, to) in TABLES {
            let mapped = columns(&source, &target, from, to)
                .unwrap_or_else(|failure| panic!("{:?}", failure.0));
            left_empty.extend(
                mapped
                    .iter()
                    .filter(|column| column.synthetic)
                    .map(|column| format!("{to}.{}", column.name)),
            );
        }

        assert_eq!(
            left_empty,
            [
                "sales.cash_received_cents",
                "debt_payments.client_reference",
                "sale_payments.debt_payment_id",
                "register_sessions.opening_difference_cents",
            ]
        );
    }
}
