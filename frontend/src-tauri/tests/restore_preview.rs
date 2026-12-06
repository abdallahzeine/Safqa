//! Plan 1.8: restore shows the backup date, the shop name and four counts everywhere.
//!
//! One backup file is made from the shop "متجر صفقة". Preparing a restore from it must
//! give the same date, name and counts from Settings, on first open and in Recovery.
//! Counts: products 2, sales 3 (not cancelled), open_debts 1 (money still owed, not
//! cancelled), users 2. Two extra records prove those meanings: a pay-later sale that
//! was cancelled (a cancelled sale with a cancelled debt) and a manual debt paid in full.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use serde_json::{Value, json};
use std::{fs::OpenOptions, path::PathBuf};
use tempfile::TempDir;

const SHOP_NAME: &str = "متجر صفقة";

// Make the shop, back it up into its own temp folder, and return the folder, the file
// and the date Rust says the backup was made.
fn backup_of_the_shop() -> (TempDir, PathBuf, Value) {
    let mut shop = Shop::new();
    shop.add_cashier("cashier");
    shop.call("settings_save", json!({"values": {"shop_name": SHOP_NAME}}))
        .expect("settings_save");
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let water = shop.product("Water", &[("Standard", "50.00")])[0];
    shop.open_drawer("500.00");

    // The 3 sales that count: cash, card, and one pay-later (the 1 open debt).
    shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.sell(&[(water, 1, "50.00")], "50.00", "card", None);
    shop.sell(&[(tea, 1, "100.00")], "0.00", "cash", Some("محمد"));

    // Not counted: a pay-later sale that is cancelled (its debt is cancelled too) ...
    let later = shop.sell(&[(water, 1, "50.00")], "0.00", "cash", Some("Sara"));
    shop.cancel(&json!(later["sale"]["id"]))
        .expect("sale_cancel");
    // ... and a manual debt that is paid in full.
    let ali = shop.debt("Ali", "50.00");
    shop.receive(
        ali["debt"]["id"].as_i64().expect("debt id"),
        "50.00",
        "cash",
    );

    let folder = tempfile::tempdir().expect("temp folder for the backup");
    let file = folder.path().join("test-backup.sqlite3");
    let made = shop.backup_to(&file).expect("backup_create");
    let created_at = made["created_at"].clone();
    assert!(created_at.is_string(), "the backup has a date");
    (folder, file, created_at)
}

fn assert_preview(candidate: &Value, created_at: &Value) {
    assert_eq!(candidate["kind"], "backup_restore");
    assert_eq!(&candidate["backup_created_at"], created_at);
    assert_eq!(candidate["shop_name"], SHOP_NAME);
    assert_eq!(
        candidate["counts"],
        json!({"products": 2, "sales": 3, "open_debts": 1, "users": 2})
    );
}

// Cut the stopped shop's database to one page, like recovery_reason.rs does.
fn damage(shop: &Shop) {
    let database = OpenOptions::new()
        .write(true)
        .open(&shop.paths.database)
        .expect("open the stopped shop database");
    database
        .set_len(4096)
        .expect("cut the database to one page");
}

// 1. From Settings (owner logged in) the preview shows date, name and counts.
#[test]
fn settings_restore_shows_the_date_the_name_and_the_counts() {
    let (_folder, file, created_at) = backup_of_the_shop();
    let mut shop = Shop::new();
    shop.product("Soap", &[("Standard", "10.00")]);

    let candidate = shop.restore_prepare_from(&file).expect("restore_prepare");

    assert_preview(&candidate, &created_at);
    assert_eq!(candidate["requires_owner_login"], false);
}

// 2. First open on an empty shop shows the same for the same file.
#[test]
fn first_open_restore_shows_the_same_date_name_and_counts() {
    let (_folder, file, created_at) = backup_of_the_shop();
    let mut shop = Shop::empty();
    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "first_run");

    let candidate = shop.restore_prepare_from(&file).expect("restore_prepare");

    assert_preview(&candidate, &created_at);
    assert_eq!(candidate["requires_owner_login"], true);
}

// 3. Recovery (damaged shop data) shows the same for the same file.
#[test]
fn recovery_restore_shows_the_same_date_name_and_counts() {
    let (_folder, file, created_at) = backup_of_the_shop();
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
    shop.stop();
    damage(&shop);
    shop.start();
    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "recovery");

    let candidate = shop.restore_prepare_from(&file).expect("restore_prepare");

    assert_preview(&candidate, &created_at);
    assert_eq!(candidate["requires_owner_login"], true);

    let candidate_id = &candidate["candidate_id"];
    assert_eq!(
        shop.call_err(
            "restore_apply",
            json!({
                "candidate_id": candidate_id, "username": OWNER, "password": "wrongpass",
            })
        )
        .0,
        "invalid_credentials"
    );
    assert_eq!(shop.call("app_status", json!({})).unwrap(), status);
    let ready = shop
        .call(
            "restore_apply",
            json!({
                "candidate_id": candidate_id, "username": OWNER, "password": OWNER_PASSWORD,
            }),
        )
        .unwrap();
    assert_eq!(ready["state"], "ready");
    shop.restart();
    assert_eq!(shop.call("app_status", json!({})).unwrap(), ready);
    shop.login(OWNER, OWNER_PASSWORD);
    let report = shop
        .call("sales_report", json!({"preset": "allTime"}))
        .unwrap();
    assert_eq!(report["summary"]["order_count"], 4);
    assert_eq!(report["summary"]["total_sales"], "300.00");
    assert_eq!(report["net_sales"], "250.00");
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "50.00"}));
    let accounts = shop
        .call("customers_list", json!({"search":"محمد"}))
        .unwrap();
    let id = accounts[0]["id"].as_i64().expect("restored customer ID");
    assert_eq!(
        shop.call("debts_outstanding", json!({})).unwrap(),
        json!([
            {"customer_id": id, "customer_name": "محمد", "customer_phone": null, "total_outstanding": "100.00", "count": 1}
        ])
    );
}
