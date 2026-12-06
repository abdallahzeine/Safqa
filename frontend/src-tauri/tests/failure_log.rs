//! Operational failures use the real Store and a disposable shop.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use rusqlite::Connection;
use safqa::printer::FakeFailure;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

const NOW: &str = "2026-11-29T09:30:00.123456Z";

fn failures_path(shop: &Shop) -> PathBuf {
    shop.paths.logs.join("failures.jsonl")
}

fn open_drawer_then_break_daily_backup(shop: &mut Shop) {
    shop.open_drawer("0.00");
    let daily = shop.paths.backups.join("daily");
    common::wait_for(|| fs::rename(&daily, shop.paths.backups.join("opening-copy")).is_ok());
    fs::write(daily, b"not a directory").unwrap();
}

fn list(shop: &mut Shop, input: Value) -> Value {
    shop.call("failure_log_list", input).unwrap()
}

fn backup_failure() -> Value {
    json!({
        "at_utc": NOW,
        "kind": "daily_backup_failed",
        "code": "invalid_backup",
        "detail": "The backup source or destination is invalid."
    })
}

#[test]
fn a_cashier_sale_is_refused_without_a_verified_local_copy_and_the_log_survives_restart() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "2.35")])[0];
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    shop.freeze_clock(NOW);
    open_drawer_then_break_daily_backup(&mut shop);

    let mut sale = common::sale_input(
        &uuid::Uuid::new_v4().to_string(),
        &[(tea, 3, "2.35")],
        "7.05",
        "cash",
        None,
    );
    sale["cash_received"] = json!("10.00");
    assert_eq!(shop.call("sale_create", sale), Err("invalid_backup".into()));
    assert_eq!(shop.call("sales_list", json!({})).unwrap(), json!([]));
    let expected = json!([backup_failure()]);
    assert_eq!(list(&mut shop, json!({})), expected);

    shop.restart();
    assert_eq!(
        shop.call_err("failure_log_list", json!({})).0,
        "unauthenticated"
    );
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(list(&mut shop, json!({})), expected);
}

#[test]
fn a_corrupt_database_exposes_the_startup_failure_without_sign_in() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOW);
    shop.stop();
    fs::OpenOptions::new()
        .write(true)
        .open(&shop.paths.database)
        .unwrap()
        .set_len(4096)
        .unwrap();
    let original = fs::read(&shop.paths.database).unwrap();
    shop.start();

    let status = shop.call("app_status", json!({})).unwrap();
    assert_eq!(status["state"], "recovery");
    assert_eq!(status["reason"], "corrupt_database");
    assert_eq!(shop.session(), None);
    assert_eq!(
        list(&mut shop, json!({})),
        json!([{
            "at_utc": NOW,
            "kind": "startup_recovery",
            "code": "corrupt_database",
            "detail": "Safqa storage: reconcile fresh activation failed: recovery_required: Storage recovery is required.\nSafqa startup: reconcile storage operation failed: recovery_required: Storage recovery is required."
        }])
    );
    assert_eq!(fs::read(&shop.paths.database).unwrap(), original);
}

#[test]
fn crossing_a_thousand_lines_retains_the_newest_five_hundred_in_order() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "2.35")])[0];
    shop.freeze_clock(NOW);
    open_drawer_then_break_daily_backup(&mut shop);
    let path = failures_path(&shop);
    fs::create_dir_all(&shop.paths.logs).unwrap();
    let entry = |n| json!({"at_utc": NOW, "kind": "print_failed", "code": "printer_missing", "detail": format!("Entry {n}")});
    let lines: String = (1..=1000).map(|n| format!("{}\n", entry(n))).collect();
    fs::write(&path, lines).unwrap();
    let sale = common::sale_input(
        &uuid::Uuid::new_v4().to_string(),
        &[(tea, 1, "2.35")],
        "2.35",
        "cash",
        None,
    );
    assert_eq!(shop.call("sale_create", sale), Err("invalid_backup".into()));

    let expected: Vec<_> = std::iter::once(backup_failure())
        .chain((502..=1000).rev().map(entry))
        .collect();
    let all = list(&mut shop, json!({"limit": 1001}));
    assert_eq!(all, json!(expected));
    assert_eq!(list(&mut shop, json!({})), json!(expected[..200]));
    assert_eq!(list(&mut shop, json!({"limit": 2})), json!(expected[..2]));
    assert_eq!(list(&mut shop, json!({"limit": 0})), json!([]));
    let retained: Vec<Value> = fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(retained.into_iter().rev().collect::<Vec<_>>(), expected);
}

#[test]
fn missing_log_is_empty_and_malformed_lines_are_skipped() {
    let mut shop = Shop::new();
    assert_eq!(list(&mut shop, json!({})), json!([]));
    fs::create_dir_all(&shop.paths.logs).unwrap();
    let first = json!({"at_utc": NOW, "kind": "print_failed", "code": "printer_missing", "detail": "First"});
    let last =
        json!({"at_utc": NOW, "kind": "print_failed", "code": "print_failed", "detail": "Last"});
    let mut lines = format!("{first}\n{{bad json}}\n{{\"kind\":\"print_failed\"}}\n").into_bytes();
    lines.extend(b"\xff\n");
    lines.extend(last.to_string().as_bytes());
    fs::write(failures_path(&shop), lines).unwrap();

    assert_eq!(list(&mut shop, json!({})), json!([last, first]));
}

#[test]
fn an_unwritable_logs_directory_preserves_the_primary_backup_error() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "2.35")])[0];
    shop.freeze_clock(NOW);
    open_drawer_then_break_daily_backup(&mut shop);
    fs::write(&shop.paths.logs, b"not a directory").unwrap();

    let sale = common::sale_input(
        &uuid::Uuid::new_v4().to_string(),
        &[(tea, 2, "2.35")],
        "4.70",
        "cash",
        None,
    );
    assert_eq!(shop.call("sale_create", sale), Err("invalid_backup".into()));
    assert_eq!(shop.call("sales_list", json!({})).unwrap(), json!([]));
    assert_eq!(fs::read(&shop.paths.logs).unwrap(), b"not a directory");
}

#[test]
fn daily_backup_pruning_logs_the_exact_warning_counts() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "2.35")])[0];
    let yesterday = "2026-11-28T09:30:00.000000Z";
    let copy = shop.make_daily_copy(yesterday);
    shop.freeze_clock(yesterday);
    shop.open_drawer("0.00");
    fs::write(copy.with_file_name("unrecognized.txt"), b"keep this").unwrap();
    shop.freeze_clock(NOW);
    shop.sell_cash(&[(tea, 1, "2.35")], "2.35", "2.35");

    common::wait_for(|| !list(&mut shop, json!({})).as_array().unwrap().is_empty());
    assert_eq!(
        list(&mut shop, json!({})),
        json!([{
            "at_utc": NOW,
            "kind": "daily_backup_pruning",
            "code": "pruning_warnings",
            "detail": "unrecognized=1 unverifiable=0 delete_failed=0 scan_failed=0"
        }])
    );
}

#[test]
fn a_failed_receipt_print_preserves_its_error_and_records_it() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "2.35")])[0];
    shop.freeze_clock(NOW);
    shop.open_drawer("0.00");
    let sold = shop.sell_cash(&[(tea, 1, "2.35")], "2.35", "2.35");
    shop.printer().fail_with(Some(FakeFailure::Missing));

    let (code, details) = shop.call_err(
        "print_document",
        json!({
            "kind": "receipt", "id": sold["sale"]["id"], "utc_offset_minutes": 180
        }),
    );
    assert_eq!((code.as_str(), details), ("printer_missing", Value::Null));
    assert_eq!(
        list(&mut shop, json!({})),
        json!([{
            "at_utc": NOW, "kind": "print_failed", "code": "printer_missing",
            "detail": "The printer was not found."
        }])
    );
}

// A shop with one cash sale in an open drawer and one debt; returns the sale and drawer ids.
fn shop_with_sale_drawer_and_debt(shop: &mut Shop) -> (Value, i64) {
    let tea = shop.product("Tea", &[("Standard", "2.35")])[0];
    let drawer = shop.open_drawer("10.00");
    let sold = shop.sell_cash(&[(tea, 1, "2.35")], "2.35", "2.35");
    shop.debt("Ali", "5.00");
    (sold["sale"]["id"].clone(), drawer)
}

// Every way the app reads the receipt settings for paper or screen.
fn document_calls(sale: &Value, drawer: i64) -> [(&'static str, Value); 4] {
    let receipt = json!({"kind": "receipt", "id": sale, "utc_offset_minutes": 180});
    [
        ("debt_statement", json!({"customer": "Ali"})),
        ("register_receipt", json!({"id": drawer})),
        ("document_get", receipt.clone()),
        ("print_document", receipt),
    ]
}

#[test]
fn complete_receipt_settings_write_no_entry() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOW);
    let (sale, drawer) = shop_with_sale_drawer_and_debt(&mut shop);

    for (name, input) in document_calls(&sale, drawer) {
        shop.call(name, input)
            .unwrap_or_else(|code| panic!("{name} failed: {code}"));
    }

    assert_eq!(list(&mut shop, json!({})), json!([]));
}

#[test]
fn a_missing_receipt_setting_is_logged_once_on_every_document_path() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOW);
    let (sale, drawer) = shop_with_sale_drawer_and_debt(&mut shop);
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute("DELETE FROM settings WHERE key = 'receipt_footer'", [])
        .expect("remove the footer");
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let entry = json!({
        "at_utc": NOW, "kind": "receipt_settings", "code": "default_used",
        "detail": "receipt_footer"
    });
    for (done, (name, input)) in document_calls(&sale, drawer).into_iter().enumerate() {
        shop.call(name, input)
            .unwrap_or_else(|code| panic!("{name} failed: {code}"));
        let entries = list(&mut shop, json!({}));
        assert_eq!(entries.as_array().unwrap().len(), done + 1, "after {name}");
        assert_eq!(entries[0], entry, "after {name}");
    }
}

#[test]
fn a_closed_drawer_receipt_whose_total_no_longer_matches_is_logged() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOW);
    let (_, drawer) = shop_with_sale_drawer_and_debt(&mut shop);
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "12.35"}),
    )
    .expect("register_close");
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute(
            "INSERT INTO register_movements(session_id, kind, amount_cents, method, occurred_at)
             SELECT id, 'cash_in', 100, 'cash', opened_at FROM register_sessions WHERE id=?1",
            [drawer],
        )
        .expect("a movement added after close");
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    shop.call("register_receipt", json!({"id": drawer}))
        .expect("register_receipt");

    assert_eq!(
        list(&mut shop, json!({})),
        json!([{
            "at_utc": NOW, "kind": "register_receipt", "code": "closed_expected_mismatch",
            "detail": format!("session={drawer} saved=12.35 recomputed=13.35")
        }])
    );
}
