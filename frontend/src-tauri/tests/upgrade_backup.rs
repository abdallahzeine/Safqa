//! The safety copy made before a database upgrade.

mod common;

use common::Shop;
use rusqlite::Connection;
use safqa::{db, migrations::SCHEMA_VERSION};
use serde_json::json;
use std::fs;

/// A stopped shop whose database is still on schema version 1.
fn stopped_v1_shop() -> Shop {
    let mut shop = Shop::new();
    shop.stop();
    let connection = Connection::open(&shop.paths.database).expect("open the test shop");
    common::remove_return_schema(&connection);
    connection
        .execute_batch(
            "ALTER TABLE sales DROP COLUMN cash_received_cents;
             ALTER TABLE register_sessions DROP COLUMN opening_difference_cents;
             DELETE FROM schema_migrations WHERE version > 1;
             PRAGMA user_version = 1;",
        )
        .expect("recreate the v1 schema");
    drop(connection);
    // The setup records describe the current schema, so they do not belong to this older one.
    fs::remove_dir_all(&shop.paths.recovery).expect("remove setup records");
    shop
}

#[test]
fn a_backup_that_cannot_be_made_is_a_storage_problem_and_changes_nothing() {
    let mut shop = stopped_v1_shop();
    // A plain file where the backups folder belongs: the safety copy cannot be created.
    if shop.paths.backups.exists() {
        fs::remove_dir_all(&shop.paths.backups).expect("remove backups");
    }
    fs::write(&shop.paths.backups, b"not a folder").expect("block the backups path");
    let before = fs::read(&shop.paths.database).expect("database");

    shop.start();

    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "recovery");
    assert_eq!(status["reason"], "storage_error");
    assert_eq!(status["schema_version"], 1);
    assert_eq!(fs::read(&shop.paths.database).expect("database"), before);
    assert_eq!(
        fs::read(&shop.paths.backups).expect("blocking file"),
        b"not a folder"
    );
}

#[test]
fn a_successful_upgrade_leaves_only_the_verified_copy_and_its_hash() {
    let mut shop = stopped_v1_shop();

    shop.start();

    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "ready");
    assert_eq!(status["schema_version"], SCHEMA_VERSION);
    let mut files: Vec<_> = fs::read_dir(shop.paths.backups.join("pre-upgrade"))
        .expect("pre-upgrade folder")
        .map(|entry| entry.expect("entry").path())
        .collect();
    files.sort();
    let [hash, copy] = files.as_slice() else {
        panic!("expected the copy and its hash, got {files:?}");
    };
    assert_eq!(copy.extension().unwrap(), "sqlite3");
    assert_eq!(*hash, copy.with_extension("sha256"));
    assert_eq!(
        fs::read_to_string(hash).expect("hash"),
        db::file_sha256(copy).expect("copy hash")
    );
    assert_eq!(db::inspect(copy).expect("valid copy").schema_version, 1);
}
