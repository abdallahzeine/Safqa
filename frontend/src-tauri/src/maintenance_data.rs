//! Private, staging-only developer artifacts. Registered only with maintenance-cli.
use crate::{
    db::{self, Paths},
    development,
    error::{ApiError, Result},
    import::{self, ImportRequest},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params_from_iter, types::ValueRef};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const FINANCIAL_TABLES: [&str; 9] = [
    "sales",
    "sale_items",
    "debts",
    "debt_payments",
    "sale_payments",
    "register_sessions",
    "register_movements",
    "audit_log",
    "operation_receipts",
];

fn invalid_dump() -> ApiError {
    ApiError::new("dump_invalid", "Raw database dump could not be completed.")
}

fn no_replacement(paths: &Paths) -> Result<()> {
    if db::replacement_pending(paths)? {
        return Err(ApiError::new(
            "recovery_required",
            "Storage recovery is required.",
        ));
    }
    Ok(())
}

pub fn import(dev_dir: &Path, paths: &Paths, source: &Path) -> Result<Value> {
    let database = development::database_path(dev_dir, &paths.database)?;
    let source = development::legacy_snapshot_path(dev_dir, source)?;
    let report = development::import_report_path(dev_dir)?;
    no_replacement(paths)?;
    development::require_fresh_data_artifact(&database)?;
    development::require_fresh_data_artifact(&report)?;
    let imported = import::import_legacy(ImportRequest {
        source_snapshot: &source,
        staging_database: &database,
        report_path: &report,
    })?;
    Ok(json!({
        "imported": true, "staging_only": true, "activated": false,
        "database": "safqa.db", "report": "import-report.json",
        "schema_version": imported.identity.schema_version,
        "counts": imported.counts, "warning_count": imported.warnings.len(),
        "database_sha256": imported.sha256, "report_sha256": db::file_sha256(&report)?
    }))
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn blob_text(bytes: &[u8]) -> Result<String> {
    let length = base64::encoded_len(bytes.len(), true).ok_or_else(invalid_dump)?;
    let mut encoded = vec![0; length];
    let written = STANDARD
        .encode_slice(bytes, &mut encoded)
        .map_err(|_| invalid_dump())?;
    encoded.truncate(written);
    String::from_utf8(encoded).map_err(|_| invalid_dump())
}

fn raw_table(
    connection: &Connection,
    table: &str,
    sequence_names: &[&str],
) -> Result<(Value, Vec<Value>)> {
    let info = connection
        .prepare(&format!("PRAGMA table_info({})", quote(table)))?
        .query_map([], |r| {
            Ok(
                json!({"cid": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?,
                "type": r.get::<_, String>(2)?, "notnull": r.get::<_, i64>(3)?,
                "dflt_value": r.get::<_, Option<String>>(4)?, "pk": r.get::<_, i64>(5)?}),
            )
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let columns = info
        .iter()
        .map(|c| c["name"].as_str().ok_or_else(invalid_dump))
        .collect::<Result<Vec<_>>>()?;
    let mut keys = info
        .iter()
        .filter(|c| c["pk"].as_i64().unwrap_or(0) > 0)
        .collect::<Vec<_>>();
    keys.sort_by_key(|c| c["pk"].as_i64());
    let order = if table == "sqlite_sequence" {
        "\"name\" COLLATE BINARY, rowid".to_owned()
    } else if keys.is_empty() {
        "rowid".to_owned()
    } else {
        keys.iter()
            .map(|c| format!("{} COLLATE BINARY", quote(c["name"].as_str().unwrap())))
            .collect::<Vec<_>>()
            .join(",")
    };
    let expressions = columns
        .iter()
        .flat_map(|c| {
            let q = quote(c);
            [
                format!("typeof({q})"),
                format!("CASE WHEN typeof({q})='blob' THEN {q} ELSE CAST({q} AS TEXT) END"),
            ]
        })
        .collect::<Vec<_>>()
        .join(",");
    let mut sql = format!("SELECT {expressions} FROM {}", quote(table));
    if !sequence_names.is_empty() {
        let placeholders = vec!["?"; sequence_names.len()].join(",");
        sql.push_str(&format!(
            " WHERE \"name\" COLLATE BINARY IN ({placeholders})"
        ));
    }
    sql.push_str(&format!(" ORDER BY {order}"));
    let mut statement = connection.prepare(&sql)?;
    let mut cursor = statement.query(params_from_iter(sequence_names.iter().copied()))?;
    let mut rows = Vec::new();
    while let Some(row) = cursor.next()? {
        let mut cells = BTreeMap::new();
        for (i, column) in columns.iter().enumerate() {
            let storage: String = row.get(2 * i)?;
            let cell = if storage == "blob" {
                match row.get_ref(2 * i + 1)? {
                    ValueRef::Blob(bytes) => {
                        json!({"storage_class": storage, "text": blob_text(bytes)?, "encoding": "base64"})
                    }
                    _ => return Err(invalid_dump()),
                }
            } else {
                json!({"storage_class": storage, "text": row.get::<_, Option<String>>(2 * i + 1)?})
            };
            cells.insert(*column, cell);
        }
        rows.push(cells);
    }
    Ok((json!({"columns": columns, "rows": rows}), info))
}

fn baseline(connection: &Connection, identity: db::Identity, source_hash: &str) -> Result<Value> {
    let schema = connection
        .prepare("SELECT type,name,tbl_name,rootpage,sql FROM sqlite_schema ORDER BY type COLLATE BINARY,name COLLATE BINARY")?
        .query_map([], |r| Ok(json!({"type":r.get::<_, String>(0)?,"name":r.get::<_, String>(1)?,
            "tbl_name":r.get::<_, String>(2)?,"rootpage":r.get::<_, i64>(3)?,"sql":r.get::<_, Option<String>>(4)?})))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut tables = BTreeMap::new();
    let mut column_info = BTreeMap::new();
    for entry in schema.iter().filter(|entry| entry["type"] == "table") {
        let name = entry["name"].as_str().ok_or_else(invalid_dump)?;
        let (table, info) = raw_table(connection, name, &[])?;
        tables.insert(name, table);
        column_info.insert(name, info);
    }
    Ok(json!({
        "format":"safqa-rust-baseline", "format_version":1, "mapping_version":1,
        "coverage":"RAW COPY ONLY", "identity":identity,
        "source":{"database":"safqa.db", "sha256":source_hash,
            "application_id":connection.pragma_query_value(None,"application_id",|r| r.get::<_, i64>(0))?,
            "user_version":connection.pragma_query_value(None,"user_version",|r| r.get::<_, i64>(0))?},
        "schema":schema, "raw":{"tables":tables,"column_info":column_info}
    }))
}

fn guard_source(database: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // Hold FILE_SHARE_READ only: exclude writers and replacement.
    }
    let mut source = options.open(database)?;
    let mut header = [0u8; 100];
    source.read_exact(&mut header).map_err(|_| invalid_dump())?;
    if &header[..16] != b"SQLite format 3\0" || header[18] != 1 || header[19] != 1 {
        return Err(invalid_dump());
    }
    Ok(source)
}

fn read_snapshot(
    database: &Path,
    export: impl FnOnce(&Connection, db::Identity, &str) -> Result<Value>,
) -> Result<(Value, String)> {
    let before = db::file_sha256(database)?;
    let mut connection = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let result = (|| -> Result<Value> {
        connection.pragma_update(None, "query_only", true)?;
        if !connection.is_readonly(rusqlite::MAIN_DB)?
            || connection.pragma_query_value(None, "query_only", |r| r.get::<_, i64>(0))? != 1
        {
            return Err(invalid_dump());
        }
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Deferred)?;
        // The first SELECT fixes the read snapshot before validation and every export query.
        let _: i64 =
            transaction.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
        let identity = db::validate(&transaction).map_err(|_| invalid_dump())?;
        let artifact = export(&transaction, identity, &before)?;
        transaction.commit()?;
        Ok(artifact)
    })();
    connection
        .close()
        .map_err(|(_, error)| ApiError::from(error))?;
    development::require_closed_data_file(database)?;
    if db::file_sha256(database)? != before {
        return Err(invalid_dump());
    }
    Ok((result?, before))
}

fn financial_baseline(connection: &Connection) -> Result<Value> {
    let mut tables = BTreeMap::new();
    for table in FINANCIAL_TABLES {
        tables.insert(table, raw_table(connection, table, &[])?.0);
    }
    tables.insert(
        "sqlite_sequence",
        raw_table(connection, "sqlite_sequence", &FINANCIAL_TABLES)?.0,
    );
    Ok(json!({"format": "safqa-financial-dump", "format_version": 1, "tables": tables}))
}

pub fn dump_financial(dev_dir: &Path, paths: &Paths) -> Result<Value> {
    let database = development::database_path(dev_dir, &paths.database)?;
    no_replacement(paths)?;
    development::require_closed_data_file(&database)?;
    let _source = guard_source(&database)?;
    let (artifact, _) =
        read_snapshot(&database, |connection, _, _| financial_baseline(connection))?;
    Ok(artifact)
}

pub fn dump(dev_dir: &Path, paths: &Paths) -> Result<Value> {
    let database = development::database_path(dev_dir, &paths.database)?;
    let output = development::raw_baseline_path(dev_dir)?;
    no_replacement(paths)?;
    development::require_closed_data_file(&database)?;
    development::require_fresh_data_artifact(&output)?;
    let _source = guard_source(&database)?;
    let (artifact, before) = read_snapshot(&database, baseline)?;
    let mut bytes = serde_json::to_vec_pretty(&artifact).map_err(|_| invalid_dump())?;
    bytes.push(b'\n');
    development::require_fresh_data_artifact(&output)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&output)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    let saved = fs::read(&output)?;
    let verified: Value = serde_json::from_slice(&saved).map_err(|_| invalid_dump())?;
    if saved != bytes || verified != artifact || db::file_sha256(&database)? != before {
        return Err(invalid_dump());
    }
    development::require_closed_data_file(&database)?;
    development::require_no_data_sidecars(&output)?;
    let counts = artifact["raw"]["tables"]
        .as_object()
        .ok_or_else(invalid_dump)?
        .iter()
        .map(|(name, table)| (name.clone(), table["rows"].as_array().map_or(0, Vec::len)))
        .collect::<BTreeMap<_, _>>();
    Ok(
        json!({"dumped":true,"coverage":"RAW COPY ONLY","artifact":"rust-baseline.json",
        "format_version":1,"mapping_version":1,"schema_version":artifact["identity"]["schema_version"],
        "counts":counts,"source_unchanged":true,"read_only":true,"query_only":true,
        "source_sha256":before,"artifact_sha256":db::sha256(&saved)}),
    )
}
