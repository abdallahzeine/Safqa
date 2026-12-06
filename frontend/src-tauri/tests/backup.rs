//! Story 2.10: backup and restore. See IMPLEMENTATION-PLAN.md, section 2.10.
//!
//! The shop sells Tea (one size, 100.00). Backup files go in their own temp folder,
//! never inside the shop folder. Import refusal uses an incompatible SQLite file
//! created in a temporary directory.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, sale_input};
use rusqlite::Connection;
use safqa::migrations::SCHEMA_VERSION;
use serde_json::{Value, json};
use std::{fs, path::Path};

// How many sales History shows right now.
fn sales_count(shop: &mut Shop) -> usize {
    let sales = shop.call("sales_list", json!({})).expect("sales_list");
    sales.as_array().expect("a list of sales").len()
}

// The app's state: "first_run", "ready", "recovery" ...
fn state(shop: &mut Shop) -> String {
    let status = shop.call("app_status", json!({})).expect("app_status");
    status["state"].as_str().expect("state text").to_owned()
}

// Names of the products the Products page lists.
fn product_names(shop: &mut Shop) -> Vec<String> {
    let products = shop
        .call("products_list", json!({}))
        .expect("products_list");
    products
        .as_array()
        .expect("a list of products")
        .iter()
        .map(|product| product["name"].as_str().expect("product name").to_owned())
        .collect()
}

// 1. Back up, sell, restore: the shop goes back to how it was at the backup.
#[test]
fn restoring_a_backup_removes_what_was_sold_after_it() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let backup_folder = tempfile::tempdir().expect("temp folder for the backup");
    let backup_file = backup_folder.path().join("test-backup.sqlite3");

    // Back up (no sales yet).
    shop.backup_to(&backup_file).expect("backup_create");
    assert!(backup_file.exists(), "the backup file was written");

    // Sell Tea once, after the backup.
    shop.open_drawer("0.00");
    shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    assert_eq!(sales_count(&mut shop), 1);

    // Pick the backup and restore it, as the owner.
    let candidate = shop
        .restore_prepare_from(&backup_file)
        .expect("restore_prepare");
    assert!(!candidate.is_null(), "restore_prepare shows a candidate");
    let candidate_id = candidate["candidate_id"].as_str().expect("candidate id");
    let old_session = shop.session().expect("logged in");
    let status = shop
        .call(
            "restore_apply",
            json!({"candidate_id": candidate_id, "username": OWNER, "password": OWNER_PASSWORD}),
        )
        .expect("restore_apply");
    assert_eq!(status["state"], "ready");

    // Everyone must log in again: the old session no longer works.
    shop.set_session(Some(old_session));
    assert_eq!(
        shop.call("settings_get", json!({})),
        Err("unauthenticated".to_string())
    );

    // After logging in again, the sale made after the backup is gone.
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(sales_count(&mut shop), 0);
}

// 2. A file that is not a Safqa backup is refused, and nothing changes.
#[test]
fn a_file_that_is_not_a_backup_is_refused_and_nothing_changes() {
    let mut shop = Shop::new();
    shop.product("Tea", &[("Standard", "100.00")]);
    let backup_folder = tempfile::tempdir().expect("temp folder for the fake backup");
    let not_a_backup = backup_folder.path().join("garbage.sqlite3");
    write_garbage(&not_a_backup);

    let refused = shop.restore_prepare_from(&not_a_backup);

    assert_eq!(refused, Err("invalid_backup".to_string()));
    assert_eq!(state(&mut shop), "ready");
    // The same session still works, and the data is unchanged.
    let settings = shop.call("settings_get", json!({})).unwrap();
    assert_eq!(
        settings
            .as_array()
            .unwrap()
            .iter()
            .find(|setting| setting["key"] == "shop_name")
            .unwrap()["value"],
        "Test"
    );
    assert_eq!(product_names(&mut shop), vec!["Tea".to_string()]);
}

#[test]
fn a_newer_backup_is_refused_without_touching_the_current_shop() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "2.55")])[0];
    shop.sell(&[(tea, 2, "2.55")], "5.10", "card", None);
    let backup_folder = tempfile::tempdir().unwrap();
    let file = backup_folder.path().join("newer.sqlite3");
    let backup = shop.backup_to(&file).unwrap();
    assert_eq!(backup["schema_version"], SCHEMA_VERSION);
    let candidate = Connection::open(&file).unwrap();
    candidate
        .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    candidate.close().unwrap();

    let before = shop.call("app_status", json!({})).unwrap();
    assert_eq!(
        shop.restore_prepare_from(&file),
        Err("unsupported_schema".into())
    );
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(shop.call("app_status", json!({})).unwrap(), before);
    let history = shop.call("sales_list", json!({})).unwrap();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["total"], "5.10");
}

#[test]
fn an_occupied_backup_destination_keeps_the_old_file_and_a_discarded_preview_cannot_restore() {
    let mut shop = Shop::new();
    shop.product("Tea", &[("Standard", "2.55")]);
    let backup_folder = tempfile::tempdir().unwrap();
    let file = backup_folder.path().join("last-week.sqlite3");
    let first = shop.backup_to(&file).unwrap();
    let bytes = fs::read(&file).unwrap();
    shop.product("Cake", &[("Slice", "3.20")]);

    assert_eq!(shop.backup_to(&file), Err("invalid_backup".into()));
    assert_eq!(fs::read(&file).unwrap(), bytes);
    let candidate = shop.restore_prepare_from(&file).unwrap();
    assert_eq!(candidate["backup_created_at"], first["created_at"]);
    assert_eq!(candidate["counts"]["products"], 1);
    let input = json!({"candidate_id": candidate["candidate_id"]});
    assert_eq!(
        shop.call("candidate_discard", input.clone()).unwrap(),
        Value::Null
    );
    assert_eq!(shop.call("candidate_discard", input).unwrap(), Value::Null);
    assert_eq!(shop.call_err("restore_apply", json!({
        "candidate_id": candidate["candidate_id"], "username": OWNER, "password": OWNER_PASSWORD,
    })).0, "candidate_expired");
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        product_names(&mut shop),
        vec!["Cake".to_string(), "Tea".to_string()]
    );
}

#[test]
fn first_open_refuses_an_incompatible_old_database_and_can_still_start_a_new_shop() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("older-till.sqlite3");
    let connection = Connection::open(&file).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE old_products (id INTEGER PRIMARY KEY, name TEXT, price TEXT);
         INSERT INTO old_products VALUES (7, 'Tea', '2.55');",
        )
        .unwrap();
    connection.close().unwrap();
    let original = fs::read(&file).unwrap();
    let mut shop = Shop::empty();

    assert_eq!(
        shop.import_prepare_from(&file),
        Err("import_invalid".into())
    );
    assert_eq!(fs::read(&file).unwrap(), original);
    assert_eq!(state(&mut shop), "first_run");
    assert_eq!(shop.call_err("import_apply", json!({
        "candidate_id": uuid::Uuid::new_v4().to_string(), "username": OWNER, "password": OWNER_PASSWORD,
    })).0, "candidate_expired");
    shop.restart();
    assert_eq!(state(&mut shop), "first_run");
    assert_eq!(
        shop.call("setup_create", common::setup_input()).unwrap()["state"],
        "ready"
    );
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(shop.call("products_list", json!({})).unwrap(), json!([]));
}

// A checkout is saved but its reply is lost, and before it is sorted out the owner restores an
// older backup. Nothing of that request may turn into a sale in the restored shop. The window
// keeps its pending requests per data set (see recorded.test.ts), so the data set id must
// change and the old sessions must be dead.
#[test]
fn a_checkout_left_pending_on_newer_data_does_not_appear_in_a_restored_older_shop() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.add_cashier("sara");
    let folder = tempfile::tempdir().unwrap();
    let older = folder.path().join("older.sqlite3");
    shop.backup_to(&older).unwrap();
    let newer_data = shop.call("app_status", json!({})).unwrap()["dataset_epoch"].clone();

    shop.login("sara", "password2");
    let reference = uuid::Uuid::new_v4().to_string();
    let request = sale_input(&reference, &[(tea, 1, "100.00")], "100.00", "card", None);
    let _lost_reply = shop.call("sale_create", request.clone()).unwrap();
    assert_eq!(sales_count(&mut shop), 1);
    let sara_session = shop.session();

    shop.login(OWNER, OWNER_PASSWORD);
    let owner_session = shop.session();
    let candidate = shop.restore_prepare_from(&older).unwrap();
    shop.call(
        "restore_apply",
        json!({"candidate_id": candidate["candidate_id"], "username": OWNER, "password": OWNER_PASSWORD}),
    )
    .unwrap();

    let restored = shop.call("app_status", json!({})).unwrap()["dataset_epoch"].clone();
    assert_ne!(restored, newer_data);
    // Windows still holding a session from before the restore cannot send it.
    for old in [sara_session, owner_session] {
        shop.set_session(old);
        assert_eq!(
            shop.call("sale_create", request.clone()),
            Err("unauthenticated".to_string())
        );
    }
    shop.set_session(None);
    shop.restart();
    shop.login("sara", "password2");
    assert_eq!(
        shop.lookup("sale_create", &request).unwrap(),
        json!({"state": "absent"})
    );
    assert_eq!(sales_count(&mut shop), 0);
}

// 8192 bytes of nonsense: bigger than a SQLite header, but not a database.
fn write_garbage(path: &Path) {
    let bytes: Vec<u8> = (0..8192u32).map(|i| (i * 7 % 251) as u8).collect();
    fs::write(path, bytes).expect("write the garbage file");
}
