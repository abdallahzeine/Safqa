//! The whole-database check reads every page of a 300 MB file, so the app runs it once on each
//! file it has to prove sound: the live file at start, and the daily copy it writes. Every other
//! look at the same bytes is a light check (application id, schema, migrations, identity).
//! These tests count the checks and say which file each ran on, and they check that damage that
//! only the full check can see is still refused.

mod common;

use common::{Shop, wait_for};
use rusqlite::{Connection, OpenFlags};
use safqa::{
    backup::create_manual_snapshot,
    daily_backup::ensure_daily_backup,
    db::{self, CheckRun, Database},
    dto::RecoveryReason,
    time::UtcMicros,
};
use serde_json::json;
use std::{
    fs::{self, OpenOptions},
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const FIRST_DAY: &str = "2026-11-22T06:00:00.000000Z";

const FULL: &str = "full";
const LIGHT: &str = "light";
const LIVE: &str = "live file";
const INSPECTION: &str = "inspection copy";
const TEMPORARY: &str = "daily copy, temporary name";
const FINAL: &str = "daily copy, final name";

fn which_file(run: &CheckRun) -> &'static str {
    let name = run.file.file_name().and_then(|name| name.to_str()).unwrap_or("");
    let folder = run
        .file
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if folder.starts_with("safqa-inspect-") {
        INSPECTION
    } else if name == "safqa.db" {
        LIVE
    } else if name.starts_with(".safqa-manual-") {
        TEMPORARY
    } else if name.starts_with("auto-") {
        FINAL
    } else {
        "another file"
    }
}

/// The checks this thread ran since the last call: how deep, and on which file.
fn checks() -> Vec<(&'static str, &'static str)> {
    db::take_checks()
        .iter()
        .map(|run| (if run.full { FULL } else { LIGHT }, which_file(run)))
        .collect()
}

/// Zero the first page of an index of an empty table. The file still opens, its schema and
/// every table read fine, and only a check of every page finds the damage.
fn damage_an_index(database: &Path) {
    let connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open the file to damage");
    let page: i64 = connection
        .query_row(
            "SELECT rootpage FROM sqlite_schema WHERE name='debts_created'",
            [],
            |r| r.get(0),
        )
        .expect("the index of debts");
    let size: i64 = connection
        .pragma_query_value(None, "page_size", |r| r.get(0))
        .expect("page size");
    drop(connection);
    let mut file = OpenOptions::new()
        .write(true)
        .open(database)
        .expect("open the file to damage");
    file.seek(SeekFrom::Start(((page - 1) * size) as u64)).expect("seek");
    file.write_all(&vec![0u8; size as usize]).expect("write the damage");
    file.sync_all().expect("sync the damage");
}

fn only_a_full_check_sees_the_damage(database: &Path) {
    let connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open the damaged file");
    let first: String = connection
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .expect("integrity_check runs");
    assert_ne!(first, "ok", "the damage must be real");
    let names: i64 = connection
        .query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))
        .expect("the schema reads");
    assert!(names > 0);
    let sales: i64 = connection
        .query_row("SELECT count(*) FROM sales", [], |r| r.get(0))
        .expect("the tables read");
    assert_eq!(sales, 0);
}

/// A stopped shop with the index damaged, opened as a live connection the way the app holds it
/// after a good start: the damage came later.
fn shop_damaged_after_start() -> (Shop, Database) {
    let mut shop = Shop::new();
    shop.stop();
    let identity = db::inspect(&shop.paths.database).expect("the shop is sound");
    damage_an_index(&shop.paths.database);
    only_a_full_check_sees_the_damage(&shop.paths.database);
    let connection = Connection::open_with_flags(
        &shop.paths.database,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .expect("open the damaged shop");
    connection
        .busy_timeout(std::time::Duration::from_millis(5000))
        .unwrap();
    connection.pragma_update(None, "foreign_keys", "ON").unwrap();
    connection.pragma_update(None, "journal_mode", "DELETE").unwrap();
    connection.pragma_update(None, "synchronous", "EXTRA").unwrap();
    (shop, Database { connection, identity })
}

fn daily_folder(shop: &Shop) -> PathBuf {
    let database = fs::read_dir(shop.root().join("backups/daily"))
        .expect("daily folder")
        .next()
        .expect("a database folder")
        .unwrap()
        .path();
    fs::read_dir(database)
        .unwrap()
        .next()
        .expect("an epoch folder")
        .unwrap()
        .path()
}

fn daily_names(shop: &Shop) -> Vec<String> {
    if !shop.root().join("backups/daily").exists() {
        return Vec::new();
    }
    fs::read_dir(daily_folder(shop))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

// ------------------------------------------------------------------------------------- start

#[test]
fn opening_the_database_runs_one_full_check_on_the_inspection_copy_and_light_checks_on_the_live_file()
{
    let mut shop = Shop::new();
    shop.stop();

    db::watch_checks();
    let database = db::open_existing(&shop.paths).expect("the shop opens");

    assert_eq!(
        checks(),
        [(FULL, INSPECTION), (LIGHT, LIVE), (LIGHT, LIVE)]
    );
    drop(database);
}

// Migration 8 adds one index (`debts_created`), so a shop one step behind is the current shop
// with that index and the record of the step taken away.
fn stopped_v7_shop() -> Shop {
    let mut shop = Shop::new();
    shop.stop();
    let connection = Connection::open(&shop.paths.database).expect("open the test shop");
    connection
        .execute_batch(
            "DROP TABLE password_attempts;
             DROP INDEX debts_created;
             DELETE FROM schema_migrations WHERE version > 7;
             PRAGMA user_version = 7;",
        )
        .expect("recreate the v7 schema");
    common::remove_customer_payment_schema(&connection);
    drop(connection);
    shop
}

#[test]
fn opening_an_old_shop_ends_with_a_full_check_of_the_live_file_after_the_migration() {
    let shop = stopped_v7_shop();
    assert_eq!(db::inspect(&shop.paths.database).expect("a v7 shop").schema_version, 7);

    db::watch_checks();
    let database = db::open_existing(&shop.paths).expect("the old shop opens");

    assert_eq!(database.identity.schema_version, safqa::migrations::SCHEMA_VERSION);
    let runs = checks();
    assert_eq!(runs.last(), Some(&(FULL, LIVE)), "{runs:?}");
    drop(database);
}

#[test]
fn the_app_start_runs_one_full_check_on_the_inspection_copy_and_ends_with_light_checks() {
    let mut shop = Shop::new();
    shop.stop();

    db::watch_checks();
    shop.start();

    let runs = checks();
    assert_eq!(
        runs.iter().filter(|run| **run == (FULL, INSPECTION)).count(),
        1,
        "{runs:?}"
    );
    // After the live file is opened for use, nothing reads every page of it again.
    let first_light = runs.iter().position(|run| run.0 == LIGHT).expect("a light check");
    assert!(runs[first_light..].iter().all(|run| *run == (LIGHT, LIVE)), "{runs:?}");
    assert_eq!(runs[first_light..].len(), 2, "{runs:?}");
    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "ready");
}

#[test]
fn damage_that_only_a_full_check_finds_is_refused_at_open_and_at_start() {
    let mut shop = Shop::new();
    shop.stop();
    damage_an_index(&shop.paths.database);
    only_a_full_check_sees_the_damage(&shop.paths.database);

    let failure = db::open_existing(&shop.paths)
        .err()
        .expect("the damaged file is refused");
    assert_eq!(failure.reason, RecoveryReason::CorruptDatabase);

    shop.start();
    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "recovery");
    assert_eq!(status["reason"], "corrupt_database");
}

// ------------------------------------------------------------------------------- daily copy

#[test]
fn the_first_write_of_a_day_runs_one_full_check_on_the_finished_copy() {
    let mut shop = Shop::new();
    shop.freeze_clock(FIRST_DAY);
    assert!(daily_names(&shop).is_empty());

    db::watch_checks();
    shop.product("Tea", &[("Cup", "1.50")]);

    assert_eq!(
        checks(),
        [
            (LIGHT, LIVE),
            (LIGHT, LIVE),
            (LIGHT, TEMPORARY),
            (LIGHT, TEMPORARY),
            (FULL, TEMPORARY),
            (LIGHT, FINAL),
        ]
    );
    assert_eq!(
        daily_names(&shop).iter().filter(|name| name.starts_with("auto-")).count(),
        1
    );
}

#[test]
fn a_later_write_of_the_same_day_checks_nothing() {
    let mut shop = Shop::new();
    shop.freeze_clock(FIRST_DAY);
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];

    db::watch_checks();
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);

    assert_eq!(checks(), []);
}

#[test]
fn a_daily_copy_of_a_file_damaged_after_start_is_refused_and_never_kept() {
    let (shop, source) = shop_damaged_after_start();
    let now = UtcMicros::parse(FIRST_DAY).unwrap();

    db::watch_checks();
    let refused = ensure_daily_backup(&source, &shop.paths, now).expect_err("the copy is refused");

    assert_eq!(refused.code, "invalid_backup");
    // The copy was proven sound last, on its finished bytes, and that check is the one that failed.
    assert_eq!(checks().last(), Some(&(FULL, TEMPORARY)));
    assert!(
        daily_names(&shop).iter().all(|name| !name.starts_with("auto-")),
        "no copy under a daily name: {:?}",
        daily_names(&shop)
    );
    let marker: Option<String> = source
        .connection
        .query_row("SELECT value FROM app_meta WHERE key='last_daily_backup'", [], |r| r.get(0))
        .ok();
    assert_eq!(marker, None);
}

#[test]
fn a_manual_backup_of_a_file_damaged_after_start_is_refused_and_writes_nothing() {
    let (shop, source) = shop_damaged_after_start();
    let folder = tempfile::tempdir().expect("backup folder");
    let destination = folder.path().join("backup.sqlite3");

    db::watch_checks();
    let refused = create_manual_snapshot(&source, &shop.paths, &destination)
        .expect_err("the backup is refused");

    assert_eq!(refused.code, "invalid_backup");
    assert_eq!(checks().last(), Some(&(FULL, TEMPORARY)));
    assert!(!destination.exists());
}

#[test]
fn a_damaged_daily_copy_is_not_offered_for_restore() {
    let mut shop = Shop::new();
    shop.freeze_clock(FIRST_DAY);
    shop.product("Tea", &[("Cup", "1.50")]);
    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    assert_eq!(copies.as_array().unwrap().len(), 1);
    let copy = daily_folder(&shop).join(copies[0]["name"].as_str().unwrap());

    // The check that retires old copies may still hold the file: wait until it is free.
    wait_for(|| OpenOptions::new().write(true).open(&copy).is_ok());
    damage_an_index(&copy);
    only_a_full_check_sees_the_damage(&copy);

    assert_eq!(shop.call("daily_copies_list", json!({})).unwrap(), json!([]));
}

#[test]
fn out_of_range_ids_in_customers_and_sale_returns_fail_validation() {
    use safqa::dto::MAX_SAFE_ID;
    for (table, bad_id) in [
        ("customers", 0i64),
        ("customers", MAX_SAFE_ID + 1),
        ("sale_returns", 0i64),
        ("sale_returns", MAX_SAFE_ID + 1),
    ] {
        let mut shop = Shop::new();
        let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
        let sale_id = shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None)["sale"]["id"]
            .as_i64()
            .expect("sale id");
        shop.stop();

        let connection = Connection::open(&shop.paths.database).expect("open shop db");
        connection
            .pragma_update(None, "ignore_check_constraints", "ON")
            .unwrap();
        match table {
            "customers" => {
                connection
                    .execute(
                        "INSERT INTO customers(id, name) VALUES(?1, 'Bad')",
                        [bad_id],
                    )
                    .expect("insert bad customer id");
            }
            "sale_returns" => {
                connection
                    .execute(
                        "INSERT INTO sale_returns(id, sale_id, is_cancel, value_cents, debt_reduced_cents,
                             cash_cents, card_cents, other_cents, drawer_cash_cents, reason, actor_id,
                             occurred_at, client_reference)
                         VALUES(?1, ?2, 0, 0, 0, 0, 0, 0, 0, 'Bad', 1, 1000, 'bad-return-ref')",
                        rusqlite::params![bad_id, sale_id],
                    )
                    .expect("insert bad sale_return id");
            }
            _ => unreachable!(),
        }
        connection
            .pragma_update(None, "ignore_check_constraints", "OFF")
            .unwrap();

        let Err(failure) = db::validate(&connection) else {
            panic!("{table} id {bad_id} must fail validation");
        };
        assert_eq!(failure.reason, RecoveryReason::CorruptDatabase);
    }
}
