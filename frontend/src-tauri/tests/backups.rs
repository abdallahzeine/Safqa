//! Manual backups, automatic daily copies, second backup folder, retention, restore previews,
//! restore refusals, interrupted restores, upgrade backups, and order numbers after restore.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, sale_input, wait_for};
use rusqlite::{Connection, params};
use safqa::{
    db,
    maintenance::{self, PreparedImage},
    migrations::SCHEMA_VERSION,
    restore,
};
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use tempfile::TempDir;
use uuid::Uuid;

fn setting_value(settings: &Value, key: &str) -> Option<String> {
    settings
        .as_array()
        .expect("settings array")
        .iter()
        .find(|s| s["key"].as_str() == Some(key))
        .and_then(|s| s["value"].as_str())
        .map(str::to_owned)
}

const OLDER: &str = "2026-11-20T10:00:00.123456Z";
const NEWER: &str = "2026-11-21T10:00:00.654321Z";
const PREVIEW_SHOP_NAME: &str = "متجر صفقة";

fn sales_count(shop: &mut Shop) -> usize {
    let sales = shop.rows("sales_list", json!({})).expect("sales_list");
    sales.as_array().expect("a list of sales").len()
}

fn state(shop: &mut Shop) -> String {
    let status = shop.call("app_status", json!({})).expect("app_status");
    status["state"].as_str().expect("state text").to_owned()
}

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

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .expect("copy name")
}

fn write_garbage(path: &Path) {
    let bytes: Vec<u8> = (0..8192u32).map(|i| (i * 7 % 251) as u8).collect();
    fs::write(path, bytes).expect("write the garbage file");
}

fn truncate_database(shop: &Shop) -> Vec<u8> {
    let database = OpenOptions::new()
        .write(true)
        .open(&shop.paths.database)
        .expect("open the stopped shop database");
    assert!(database.metadata().expect("database metadata").len() > 4096);
    database
        .set_len(4096)
        .expect("cut the database to one page");
    fs::read(&shop.paths.database).expect("read the damaged database")
}

fn daily_folder(shop: &Shop) -> PathBuf {
    let database = fs::read_dir(shop.root().join("backups/daily"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::read_dir(database)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
}

fn entry_names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn copy_count(shop: &mut Shop) -> usize {
    shop.call("daily_copies_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .len()
}

fn shop_data(shop: &mut Shop) -> Value {
    let sales = shop.rows("sales_list", json!({})).expect("sales_list");
    let mut read = |command: &str| shop.call(command, json!({})).expect(command);
    json!({
        "products": read("products_list"),
        "sales": sales,
        "debts": read("debts_list")["rows"].clone(),
        "drawers": read("register_sessions"),
        "movements": read("register_movements"),
        "settings": read("settings_get"),
        "staff": read("users_list"),
    })
}

fn restore_daily_copy(shop: &mut Shop, copy: &Value) -> Value {
    let candidate = shop
        .call("restore_prepare", json!({"daily_copy": copy["name"]}))
        .expect("prepare the daily copy");
    let status = shop
        .call(
            "restore_apply",
            json!({"candidate_id": candidate["candidate_id"], "username": OWNER, "password": OWNER_PASSWORD}),
        )
        .expect("restore_apply");
    assert_eq!(status["state"], "ready");
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    candidate
}

fn shop_ready_to_restore() -> (Shop, Value, TempDir) {
    let mut shop = Shop::new();
    shop.product("Tea", &[("Standard", "1.00")]);
    let folder = tempfile::tempdir().expect("backup folder");
    let backup = folder.path().join("backup.sqlite3");
    shop.backup_to(&backup).expect("backup");
    let candidate = shop.restore_prepare_from(&backup).expect("restore_prepare");
    (shop, candidate, folder)
}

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
    fs::remove_dir_all(&shop.paths.recovery).expect("remove setup records");
    shop
}

// ---------------------------------------------------------------- manual backup and restore

#[test]
fn restoring_a_backup_removes_what_was_sold_after_it() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let backup_folder = tempfile::tempdir().expect("temp folder for the backup");
    let backup_file = backup_folder.path().join("test-backup.sqlite3");
    let second_folder = tempfile::tempdir().expect("second backup folder");
    shop.select_second_backup_folder(second_folder.path())
        .expect("set the second backup folder");

    shop.backup_to(&backup_file).expect("backup_create");
    assert!(backup_file.exists(), "the backup file was written");

    shop.open_drawer("0.00");
    shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    assert_eq!(sales_count(&mut shop), 1);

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

    shop.set_session(Some(old_session));
    assert_eq!(
        shop.call("settings_get", json!({})),
        Err("unauthenticated".to_string())
    );

    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(sales_count(&mut shop), 0);

    // docs/level-understanding.md — "Back up the shop data": the second folder is this PC's choice,
    // so a restore keeps it until the owner clears it.
    assert_eq!(
        shop.call("backup_location_get", json!({})).unwrap(),
        json!(second_folder.path())
    );
    assert_eq!(
        shop.call("backup_location_set", json!({"clear": true}))
            .unwrap(),
        Value::Null
    );
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("backup_location_get", json!({})).unwrap(),
        Value::Null
    );
}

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
    let history = shop.rows("sales_list", json!({})).unwrap();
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
    assert_eq!(
        shop.call_err(
            "restore_apply",
            json!({
                "candidate_id": candidate["candidate_id"], "username": OWNER, "password": OWNER_PASSWORD,
            })
        )
        .0,
        "candidate_expired"
    );
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        product_names(&mut shop),
        vec!["Cake".to_string(), "Tea".to_string()]
    );
}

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

#[test]
fn a_cashier_cannot_manage_backups_or_restore_the_shop() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let folder = tempfile::tempdir().unwrap();
    let backup = folder.path().join("backup.sqlite3");
    shop.backup_to(&backup).unwrap();
    let second = folder.path().join("second");
    fs::create_dir(&second).unwrap();

    shop.login("sara", "password2");
    assert_eq!(
        shop.backup_to(&folder.path().join("cashier.sqlite3")),
        Err("forbidden".into())
    );
    assert_eq!(
        shop.call_err("backup_location_get", json!({})).0,
        "forbidden"
    );
    assert_eq!(
        shop.select_second_backup_folder(&second),
        Err("forbidden".into())
    );
    assert_eq!(
        shop.call_err("backup_location_set", json!({"clear": true}))
            .0,
        "forbidden"
    );
    assert_eq!(
        shop.call_err("daily_copies_list", json!({})).0,
        "forbidden"
    );
    assert_eq!(shop.restore_prepare_from(&backup), Err("forbidden".into()));
}

// ---------------------------------------------------------------- daily copies, second folder, retention

#[test]
fn daily_copies_are_listed_newest_first_by_their_saved_dates() {
    let mut shop = Shop::new();
    let older = shop.make_daily_copy(OLDER);
    let candidate = shop.restore_prepare_from(&older).expect("prepare restore");
    shop.call(
        "restore_apply",
        json!({"candidate_id": candidate["candidate_id"]}),
    )
    .expect("restore the copy to start a new epoch");
    shop.login(OWNER, OWNER_PASSWORD);
    let newer = shop.make_daily_copy(NEWER);
    assert_ne!(older.parent(), newer.parent());

    let copies = shop
        .call("daily_copies_list", json!({}))
        .expect("list copies");

    assert_eq!(
        copies,
        json!([
            {"name": file_name(&newer), "created_at": NEWER},
            {"name": file_name(&older), "created_at": OLDER},
        ])
    );
}

#[test]
fn a_file_without_a_daily_copy_name_is_ignored() {
    let mut shop = Shop::new();
    let copy = shop.make_daily_copy(OLDER);
    let other_file = copy.with_file_name("manual.sqlite3");
    fs::copy(&copy, &other_file)
        .expect("put a readable backup with a different name beside the copy");

    let copies = shop
        .call("daily_copies_list", json!({}))
        .expect("list copies");

    assert_eq!(
        copies,
        json!([{"name": file_name(&copy), "created_at": OLDER}])
    );
}

#[test]
fn a_damaged_database_comes_back_exactly_from_the_automatic_daily_copy() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let tea = shop.product("شاي", &[("كوب", "1.50"), ("إبريق", "6.00")])[0];
    shop.add_cashier("sara");
    let drawer = shop.open_drawer("20.00");
    shop.sell(&[(tea, 2, "1.50")], "3.00", "cash", None);
    shop.sell(&[(tea, 4, "1.50")], "1.00", "cash", Some("أحمد"));
    let debts = shop.rows("debts_list", json!({})).unwrap();
    shop.receive(debts[0]["id"].as_i64().unwrap(), "2.00", "cash");
    shop.freeze_clock("2026-11-22T07:00:00.000000Z");
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "26.00"}),
    )
    .unwrap();
    let before = shop_data(&mut shop);
    assert_eq!(before["sales"].as_array().unwrap().len(), 2);
    assert_eq!(before["debts"][0]["remaining_balance"], "3.00");
    assert_eq!(before["drawers"][0]["expected_total"], "26.00");

    shop.freeze_clock("2026-11-23T05:00:00.000000Z");
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    assert!(shop.backup_failures().is_empty());

    shop.stop();
    truncate_database(&shop);
    shop.start();
    let status = shop.call("app_status", json!({})).unwrap();
    assert_eq!(status["state"], "recovery");
    assert_eq!(status["reason"], "corrupt_database");

    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    assert_eq!(copies.as_array().unwrap().len(), 3);
    assert_eq!(copies[0]["created_at"], "2026-11-23T05:00:00.000000Z");
    assert_eq!(copies[1]["created_at"], "2026-11-22T07:00:00.000000Z");
    assert_eq!(copies[2]["created_at"], "2026-11-22T06:00:00.000000Z");
    let candidate = restore_daily_copy(&mut shop, &copies[0]);
    assert_eq!(candidate["kind"], "backup_restore");
    assert_eq!(candidate["source_filename"], copies[0]["name"]);
    assert_eq!(candidate["backup_created_at"], "2026-11-23T05:00:00.000000Z");
    assert_eq!(candidate["shop_name"], "Test");
    assert_eq!(candidate["requires_owner_login"], true);
    assert_eq!(
        candidate["counts"],
        json!({"products": 1, "sales": 2, "open_debts": 1, "users": 2})
    );

    assert_eq!(shop_data(&mut shop), before);
}

#[test]
fn after_thirty_two_days_both_folders_hold_the_same_thirty_copies_and_the_oldest_restores() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-01T08:00:00.000000Z");
    let external = tempfile::tempdir().unwrap();
    shop.select_second_backup_folder(external.path()).unwrap();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let first_day = chrono::NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
    let morning = |day: u64| {
        format!(
            "{}T08:00:00.000000Z",
            first_day + chrono::Days::new(day - 1)
        )
    };
    for day in 1..=32 {
        shop.freeze_clock(&morning(day));
        shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
        assert!(shop.backup_failures().is_empty(), "day {day}");
    }

    let epoch = daily_folder(&shop);
    wait_for(|| entry_names(&epoch).len() == 30);
    let secondary = external.path().join("Safqa-backups").join(
        epoch
            .strip_prefix(shop.paths.backups.join("daily"))
            .unwrap(),
    );
    let expected = entry_names(&epoch);
    wait_for(|| secondary.is_dir() && entry_names(&secondary) == expected);

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    let dates: Vec<&str> = copies
        .as_array()
        .unwrap()
        .iter()
        .map(|copy| copy["created_at"].as_str().unwrap())
        .collect();
    assert_eq!(dates, (3..=32).rev().map(morning).collect::<Vec<_>>());

    let candidate = restore_daily_copy(&mut shop, &copies[29]);
    assert_eq!(candidate["backup_created_at"], morning(3));
    assert_eq!(candidate["counts"]["sales"], 2);
    let history = shop.rows("sales_list", json!({})).unwrap();
    let mut sold: Vec<&str> = history
        .as_array()
        .unwrap()
        .iter()
        .map(|sale| sale["occurred_at"].as_str().unwrap())
        .collect();
    sold.sort();
    assert_eq!(sold, [morning(1), morning(2)]);
}

fn break_daily_folder(shop: &Shop) {
    let daily = shop.paths.backups.join("daily");
    wait_for(|| {
        !daily.is_dir() || fs::rename(&daily, shop.paths.backups.join("daily-moved")).is_ok()
    });
    fs::write(&daily, b"not a folder").unwrap();
}

fn repair_daily_folder(shop: &Shop) {
    fs::remove_file(shop.paths.backups.join("daily")).unwrap();
}

fn daily_failures_logged(shop: &mut Shop) -> usize {
    shop.call("failure_log_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "daily_backup_failed")
        .count()
}

fn failed() -> Value {
    json!({"code": "invalid_backup"})
}

fn shop_whose_daily_folder_breaks_on_the_second_day() -> (Shop, i64) {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-01T06:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    shop.freeze_clock("2026-12-02T06:00:00.000000Z");
    break_daily_folder(&shop);
    (shop, tea)
}

fn sell_by_card(shop: &mut Shop, tea: i64) {
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
}

#[test]
fn a_sale_is_saved_when_the_daily_copy_fails_and_the_window_is_told_once() {
    let (mut shop, tea) = shop_whose_daily_folder_breaks_on_the_second_day();

    let sale = shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);

    assert_eq!(sale["sale"]["order_number"], 1);
    assert_eq!(sales_count(&mut shop), 1);
    assert_eq!(shop.backup_failures(), [failed()]);
    assert_eq!(daily_failures_logged(&mut shop), 1);
}

#[test]
fn five_minutes_after_a_failed_copy_a_sale_is_saved_without_a_second_message() {
    let (mut shop, tea) = shop_whose_daily_folder_breaks_on_the_second_day();
    sell_by_card(&mut shop, tea);

    shop.freeze_clock("2026-12-02T06:05:00.000000Z");
    sell_by_card(&mut shop, tea);

    assert_eq!(sales_count(&mut shop), 2);
    assert_eq!(shop.backup_failures(), [failed()]);
    assert_eq!(daily_failures_logged(&mut shop), 1);
}

#[test]
fn eleven_minutes_after_a_failed_copy_and_still_broken_the_copy_is_tried_and_told_again() {
    let (mut shop, tea) = shop_whose_daily_folder_breaks_on_the_second_day();
    sell_by_card(&mut shop, tea);
    shop.freeze_clock("2026-12-02T06:05:00.000000Z");
    sell_by_card(&mut shop, tea);

    shop.freeze_clock("2026-12-02T06:11:00.000000Z");
    sell_by_card(&mut shop, tea);

    assert_eq!(sales_count(&mut shop), 3);
    assert_eq!(shop.backup_failures(), [failed(), failed()]);
    assert_eq!(daily_failures_logged(&mut shop), 2);
}

#[test]
fn eleven_minutes_after_a_failed_copy_and_fixed_the_copy_is_made_once_for_the_day() {
    let (mut shop, tea) = shop_whose_daily_folder_breaks_on_the_second_day();
    sell_by_card(&mut shop, tea);
    repair_daily_folder(&shop);

    shop.freeze_clock("2026-12-02T06:11:00.000000Z");
    sell_by_card(&mut shop, tea);

    assert_eq!(sales_count(&mut shop), 2);
    assert_eq!(shop.backup_failures(), [failed()]);
    assert_eq!(daily_failures_logged(&mut shop), 1);
    assert_eq!(copy_count(&mut shop), 1);

    shop.freeze_clock("2026-12-02T15:00:00.000000Z");
    sell_by_card(&mut shop, tea);
    assert_eq!(copy_count(&mut shop), 1);
    assert_eq!(shop.backup_failures(), [failed()]);
}

#[test]
fn closing_the_drawer_works_when_the_daily_copy_fails_and_the_copy_after_the_close_warns_too() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-01T06:00:00.000000Z");
    shop.product("Tea", &[("Cup", "1.50")]);
    let drawer = shop.open_drawer("10.00");
    shop.freeze_clock("2026-12-02T06:00:00.000000Z");
    break_daily_folder(&shop);

    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "10.00"}),
    )
    .expect("the drawer closes");

    let drawers = shop.call("register_sessions", json!({})).unwrap();
    assert_eq!(drawers[0]["status"], "closed");
    // The daily copy before the close, then the shift-close copy after it.
    assert_eq!(shop.backup_failures(), [failed(), failed()]);
    assert_eq!(daily_failures_logged(&mut shop), 2);
}

#[test]
fn the_wait_after_a_failed_copy_does_not_stop_the_copy_after_a_drawer_close() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-01T06:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let drawer = shop.open_drawer("10.00");
    shop.freeze_clock("2026-12-02T06:00:00.000000Z");
    break_daily_folder(&shop);
    sell_by_card(&mut shop, tea);
    assert_eq!(shop.backup_failures(), [failed()]);

    shop.freeze_clock("2026-12-02T06:02:00.000000Z");
    repair_daily_folder(&shop);
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "10.00"}),
    )
    .expect("the drawer closes");

    assert_eq!(shop.backup_failures(), [failed()]);
    assert_eq!(copy_count(&mut shop), 1);
}

#[test]
fn saving_settings_works_when_the_daily_copy_fails() {
    let (mut shop, _tea) = shop_whose_daily_folder_breaks_on_the_second_day();

    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("settings are saved");

    let settings = shop.call("settings_get", json!({})).unwrap();
    assert_eq!(setting_value(&settings, "language").as_deref(), Some("en"));
    assert_eq!(shop.backup_failures(), [failed()]);
}

#[test]
fn changing_a_password_works_when_the_daily_copy_fails_and_the_new_password_signs_in() {
    let (mut shop, _tea) = shop_whose_daily_folder_breaks_on_the_second_day();

    let changed = shop
        .call(
            "auth_change_password",
            json!({"current": OWNER_PASSWORD, "new_password": "password3"}),
        )
        .expect("the password is changed");

    shop.set_session(Some(changed["session_id"].as_str().unwrap().to_owned()));
    shop.login(OWNER, "password3");
    assert_eq!(shop.backup_failures(), [failed()]);
}

#[test]
fn after_a_restart_the_first_change_tries_the_copy_again_even_within_ten_minutes() {
    let (mut shop, tea) = shop_whose_daily_folder_breaks_on_the_second_day();
    sell_by_card(&mut shop, tea);
    assert_eq!(daily_failures_logged(&mut shop), 1);

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    shop.freeze_clock("2026-12-02T06:03:00.000000Z");
    sell_by_card(&mut shop, tea);

    assert_eq!(sales_count(&mut shop), 2);
    assert_eq!(shop.backup_failures(), [failed(), failed()]);
    assert_eq!(daily_failures_logged(&mut shop), 2);
}

#[test]
fn catalogue_write_makes_a_daily_copy_and_following_sales_do_not_read_it() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    // docs/level-understanding.md — "Back up the shop data": the first write of the day makes the copy.
    assert_eq!(shop.call("daily_copies_list", json!({})).unwrap(), json!([]));
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    assert_eq!(copies.as_array().unwrap().len(), 1);
    let file = daily_folder(&shop).join(copies[0]["name"].as_str().unwrap());
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);

    let mut locked = None;
    wait_for(|| {
        locked = OpenOptions::new()
            .write(true)
            .share_mode(2)
            .open(&file)
            .ok();
        locked.is_some()
    });
    assert!(fs::File::open(&file).is_err());
    let sale = shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    assert_eq!(sale["sale"]["order_number"], 2);
    drop(locked);
    assert_eq!(shop.call("daily_copies_list", json!({})).unwrap(), copies);
}

#[test]
fn the_first_staff_settings_and_customer_write_of_each_day_makes_the_daily_copy() {
    let mut shop = Shop::new();
    let days = [
        "2026-11-22T06:00:00.000000Z",
        "2026-11-23T06:00:00.000000Z",
        "2026-11-24T06:00:00.000000Z",
        "2026-11-25T06:00:00.000000Z",
        "2026-11-26T06:00:00.000000Z",
    ];
    let writes: [(&str, Value); 5] = [
        (
            "user_create",
            json!({"username": "sara", "password": "password1", "role": "user"}),
        ),
        ("user_update", json!({"id": 2, "is_active": false})),
        ("settings_save", json!({"values": {"language": "en"}})),
        ("customer_create", json!({"name": "Ali", "phone": "079222"})),
        (
            "auth_reset_password",
            json!({"user_id": 2, "new_password": "password3"}),
        ),
    ];
    for (day, (command, input)) in days.iter().zip(writes) {
        shop.freeze_clock(day);
        let before = copy_count(&mut shop);
        shop.call(command, input).unwrap();
        assert_eq!(copy_count(&mut shop), before + 1, "{command} on {day}");
    }
}

#[test]
fn a_refused_or_repeated_customer_correction_makes_no_daily_copy() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let source = shop.debt("Source", "12.00");
    let target = shop.debt("Destination", "10.00");
    let source_debt = source["debt"]["id"].as_i64().unwrap();
    let payment = shop.receive(source_debt, "4.00", "card")["payment"]["id"].clone();
    // Each correction on its own day, then the same request again the next day. The extra requests
    // are refused before anything is written.
    let corrections = [
        (
            "debt_payment_move",
            json!({"id": payment, "debt": target["debt"]["id"], "reason": "Wrong account"}),
            vec![],
        ),
        (
            "debt_payment_reverse",
            json!({"id": payment, "reason": "Wrong amount"}),
            vec![],
        ),
        (
            "customer_merge",
            json!({
                "source": source["debt"]["customer_id"], "target": target["debt"]["customer_id"],
                "reason": "Duplicate account",
            }),
            vec![
                json!({"target": source["debt"]["customer_id"]}),
                json!({"target": 9999}),
            ],
        ),
    ];
    let days = [
        ("2026-11-23T06:00:00.000000Z", "2026-11-24T06:00:00.000000Z"),
        ("2026-11-25T06:00:00.000000Z", "2026-11-26T06:00:00.000000Z"),
        ("2026-11-27T06:00:00.000000Z", "2026-11-28T06:00:00.000000Z"),
    ];
    for ((command, fields, refused), (first_day, later_day)) in corrections.into_iter().zip(days) {
        let request = |reference: &str, reason: &str, change: &Value| {
            let mut request = fields.clone();
            request["client_reference"] = json!(reference);
            request["reason"] = json!(reason);
            for (key, value) in change.as_object().into_iter().flatten() {
                request[key] = value.clone();
            }
            request
        };
        shop.freeze_clock(first_day);
        let before = copy_count(&mut shop);
        let fresh = || Uuid::new_v4().to_string();
        let no_change = json!({});
        let mut refused_requests = vec![
            request("not-a-uuid", "Reason", &no_change),
            request(&fresh(), "  ", &no_change),
        ];
        for change in &refused {
            refused_requests.push(request(&fresh(), "Reason", change));
        }
        for refused_request in refused_requests {
            let (code, _) = shop.call_err(command, refused_request);
            assert!(
                ["validation", "not_found"].contains(&code.as_str()),
                "{command}: {code}"
            );
        }
        assert_eq!(copy_count(&mut shop), before, "{command}: refused");

        let sent = request(&fresh(), "Reason", &no_change);
        let first = shop.call(command, sent.clone()).unwrap();
        assert_eq!(first["duplicate"], false);
        assert_eq!(copy_count(&mut shop), before + 1, "{command}: first write");

        shop.freeze_clock(later_day);
        assert_eq!(shop.call(command, sent).unwrap()["duplicate"], true);
        assert_eq!(copy_count(&mut shop), before + 1, "{command}: repeated");
    }
}

#[test]
fn cancelling_a_sale_that_is_already_cancelled_makes_no_daily_copy_and_saves_nothing() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let sold = shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    let first = shop.cancel(&sold["sale"]["id"]).unwrap();
    assert_eq!(first["duplicate"], false);

    shop.freeze_clock("2026-11-23T06:00:00.000000Z");
    let before = copy_count(&mut shop);
    let another_try = common::cancel_input(&sold["sale"]["id"]);
    let second = shop.call("sale_cancel", another_try.clone()).unwrap();

    assert_eq!(second["duplicate"], true);
    assert_eq!(second["sale"], first["sale"]);
    assert_eq!(second["return_entry"], first["return_entry"]);
    assert_eq!(copy_count(&mut shop), before);
    assert_eq!(
        shop.lookup("sale_cancel", &another_try).unwrap(),
        json!({"state": "absent"})
    );
}

#[test]
fn closing_a_shift_makes_a_copy_in_both_folders_that_restores_the_closed_drawer() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let external = tempfile::tempdir().unwrap();
    shop.select_second_backup_folder(external.path()).unwrap();
    let drawer = shop.open_drawer("10.00");
    shop.sell(&[(tea, 1, "1.50")], "1.50", "cash", None);
    let relative = daily_folder(&shop)
        .strip_prefix(shop.paths.backups.join("daily"))
        .unwrap()
        .to_owned();
    let secondary = external.path().join("Safqa-backups").join(relative);

    shop.freeze_clock("2026-11-22T09:00:00.000000Z");
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "11.50"}),
    )
    .unwrap();
    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    assert_eq!(copies[0]["created_at"], "2026-11-22T09:00:00.000000Z");
    let newest = copies[0]["name"].as_str().unwrap().to_owned();
    wait_for(|| secondary.join(&newest).is_file());
    assert_eq!(
        fs::read(daily_folder(&shop).join(&newest)).unwrap(),
        fs::read(secondary.join(&newest)).unwrap()
    );

    let candidate = shop
        .call("restore_prepare", json!({"daily_copy": newest}))
        .unwrap();
    assert_eq!(candidate["counts"]["sales"], 1);
    shop.call(
        "restore_apply",
        json!({"candidate_id": candidate["candidate_id"]}),
    )
    .unwrap();
    shop.login(OWNER, OWNER_PASSWORD);
    let drawers = shop.call("register_sessions", json!({})).unwrap();
    assert_eq!(drawers[0]["status"], "closed");
}

#[test]
fn the_second_folder_gets_a_verified_copy_and_an_unplug_does_not_block_sales() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let external = tempfile::tempdir().unwrap();
    let second = external.path().join("second");
    fs::create_dir(&second).unwrap();
    assert_eq!(
        shop.select_second_backup_folder(&second).unwrap(),
        json!(second)
    );
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("backup_location_get", json!({})).unwrap(),
        json!(second)
    );

    shop.freeze_clock("2026-11-23T06:00:00.000000Z");
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    let primary = daily_folder(&shop).join(copies[0]["name"].as_str().unwrap());
    let relative = primary
        .strip_prefix(shop.paths.backups.join("daily"))
        .unwrap();
    let secondary = second.join("Safqa-backups").join(relative);
    wait_for(|| secondary.is_file());
    assert_eq!(fs::read(&primary).unwrap(), fs::read(&secondary).unwrap());
    let moved = external.path().join("disconnected");
    wait_for(|| fs::rename(&second, &moved).is_ok());

    shop.freeze_clock("2026-11-24T06:00:00.000000Z");
    let sale = shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    assert_eq!(sale["sale"]["order_number"], 2);
    wait_for(|| {
        shop.call("failure_log_list", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["kind"] == "secondary_backup_failed")
    });
    assert_eq!(
        shop.call("backup_location_set", json!({"clear": true}))
            .unwrap(),
        Value::Null
    );
    assert_eq!(
        shop.call("backup_location_get", json!({})).unwrap(),
        Value::Null
    );
}

#[test]
fn half_written_copies_are_cleared_and_never_reported_as_strangers() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let external = tempfile::tempdir().unwrap();
    shop.select_second_backup_folder(external.path()).unwrap();

    let primary = daily_folder(&shop);
    let relative = primary
        .strip_prefix(shop.paths.backups.join("daily"))
        .unwrap()
        .to_owned();
    let secondary = external.path().join("Safqa-backups").join(&relative);
    // Count only finished copies: a copy still being written sits in the folder as a `.pending` file.
    let finished_copies = |folder: &Path| {
        entry_names(folder)
            .iter()
            .filter(|name| name.starts_with("auto-"))
            .count()
    };
    // The copy made when the folder was chosen.
    wait_for(|| secondary.is_dir() && finished_copies(&secondary) == 1);
    let primary_leftover = primary.join(format!(
        ".safqa-manual-{}.sqlite3.pending",
        uuid::Uuid::new_v4()
    ));
    let secondary_leftover =
        secondary.join(format!(".safqa-copy-{}.pending", uuid::Uuid::new_v4()));
    fs::write(&primary_leftover, b"cut off").unwrap();
    fs::write(&secondary_leftover, b"cut off").unwrap();

    shop.freeze_clock("2026-11-23T06:00:00.000000Z");
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    assert!(!primary_leftover.exists());
    wait_for(|| !secondary_leftover.exists() && finished_copies(&secondary) == 2);

    shop.freeze_clock("2026-11-24T06:00:00.000000Z");
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    wait_for(|| finished_copies(&secondary) == 3);
    assert!(entry_names(&primary).iter().all(|name| name.starts_with("auto-")));
    assert_eq!(shop.call("failure_log_list", json!({})).unwrap(), json!([]));
}

// ---------------------------------------------------------------- restore preview, staff confirmation, order numbers

fn backup_of_the_preview_shop() -> (TempDir, PathBuf, Value) {
    let mut shop = Shop::new();
    shop.add_cashier("cashier");
    shop.call(
        "settings_save",
        json!({"values": {"shop_name": PREVIEW_SHOP_NAME}}),
    )
    .expect("settings_save");
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let water = shop.product("Water", &[("Standard", "50.00")])[0];
    shop.open_drawer("500.00");

    shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.sell(&[(water, 1, "50.00")], "50.00", "card", None);
    shop.sell(&[(tea, 1, "100.00")], "0.00", "cash", Some("محمد"));

    let later = shop.sell(&[(water, 1, "50.00")], "0.00", "cash", Some("Sara"));
    shop.cancel(&json!(later["sale"]["id"]))
        .expect("sale_cancel");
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
    assert_eq!(candidate["shop_name"], PREVIEW_SHOP_NAME);
    assert_eq!(
        candidate["counts"],
        json!({"products": 2, "sales": 3, "open_debts": 1, "users": 2})
    );
}

#[test]
fn restore_preview_shows_the_same_date_name_and_counts_from_settings_first_open_and_recovery() {
    let (_folder, file, created_at) = backup_of_the_preview_shop();

    // 1. Settings (owner signed in)
    let mut settings_shop = Shop::new();
    settings_shop.product("Soap", &[("Standard", "10.00")]);
    let settings_candidate = settings_shop
        .restore_prepare_from(&file)
        .expect("restore_prepare from settings");
    assert_preview(&settings_candidate, &created_at);
    assert_eq!(settings_candidate["requires_owner_login"], false);

    // 2. First open (no shop yet)
    let mut first_open_shop = Shop::empty();
    assert_eq!(state(&mut first_open_shop), "first_run");
    let first_open_candidate = first_open_shop
        .restore_prepare_from(&file)
        .expect("restore_prepare from first open");
    assert_preview(&first_open_candidate, &created_at);
    assert_eq!(first_open_candidate["requires_owner_login"], true);
    // ESSENTIALS-PLAN.md Phase 4: with no staff in the shop yet there is nothing to compare.
    assert_eq!(first_open_candidate["staff_changes"], Value::Null);

    // 3. Recovery (damaged shop) — wrong owner password refused, right password restores.
    let mut recovery_shop = Shop::new();
    let tea = recovery_shop.product("Tea", &[("Standard", "100.00")])[0];
    recovery_shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
    recovery_shop.stop();
    truncate_database(&recovery_shop);
    recovery_shop.start();
    let status = recovery_shop.call("app_status", json!({})).unwrap();
    assert_eq!(status["state"], "recovery");

    let candidate = recovery_shop
        .restore_prepare_from(&file)
        .expect("restore_prepare from recovery");
    assert_preview(&candidate, &created_at);
    assert_eq!(candidate["requires_owner_login"], true);
    assert_eq!(candidate["staff_changes"], Value::Null);

    let candidate_id = &candidate["candidate_id"];
    assert_eq!(
        recovery_shop
            .call_err(
                "restore_apply",
                json!({
                    "candidate_id": candidate_id, "username": OWNER, "password": "wrongpass",
                })
            )
            .0,
        "invalid_credentials"
    );
    assert_eq!(
        recovery_shop.call("app_status", json!({})).unwrap(),
        status
    );
    let ready = recovery_shop
        .call(
            "restore_apply",
            json!({
                "candidate_id": candidate_id, "username": OWNER, "password": OWNER_PASSWORD,
            }),
        )
        .unwrap();
    assert_eq!(ready["state"], "ready");
    recovery_shop.restart();
    assert_eq!(recovery_shop.call("app_status", json!({})).unwrap(), ready);
    recovery_shop.login(OWNER, OWNER_PASSWORD);
    let report = recovery_shop
        .call("sales_report", json!({"preset": "allTime"}))
        .unwrap();
    // Four sales, one of them cancelled: the cancelled one is no order and adds no revenue.
    assert_eq!(report["summary"]["order_count"], 3);
    assert_eq!(report["summary"]["total_sales"], "250.00");
    assert_eq!(report["net_sales"], "250.00");
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "50.00"}));
    let accounts = recovery_shop
        .call("customers_list", json!({"search": "محمد"}))
        .unwrap();
    let id = accounts[0]["id"].as_i64().expect("restored customer ID");
    assert_eq!(
        recovery_shop.call("debts_outstanding", json!({})).unwrap(),
        json!([
            {"customer_id": id, "customer_name": "محمد", "customer_phone": null, "total_outstanding": "100.00", "count": 1}
        ])
    );
}

fn backup_with_zone(zone: Option<&str>) -> (tempfile::TempDir, std::path::PathBuf) {
    let mut shop = Shop::new();
    if let Some(zone) = zone {
        shop.call("settings_save", json!({"values": {"time_zone": zone}}))
            .expect("settings_save");
    }
    let folder = tempfile::tempdir().expect("temp folder for the backup");
    let file = folder.path().join("zone-backup.sqlite3");
    shop.backup_to(&file).expect("backup_create");
    (folder, file)
}

#[test]
fn restore_preview_carries_the_time_zone_of_the_backup_not_of_the_shop_that_restores_it() {
    let (_riyadh_folder, riyadh) = backup_with_zone(Some("Asia/Riyadh"));
    let (_default_folder, default) = backup_with_zone(None);

    // 1. Settings: a signed-in shop on another zone restores a Riyadh backup.
    let mut london_shop = Shop::new();
    london_shop
        .call(
            "settings_save",
            json!({"values": {"time_zone": "Europe/London"}}),
        )
        .expect("settings_save");
    let candidate = london_shop
        .restore_prepare_from(&riyadh)
        .expect("restore_prepare from settings");
    assert_eq!(candidate["time_zone"], "Asia/Riyadh");

    // 2. First open (no shop yet, so no settings at all to read a zone from).
    let mut first_open_shop = Shop::empty();
    assert_eq!(state(&mut first_open_shop), "first_run");
    let candidate = first_open_shop
        .restore_prepare_from(&riyadh)
        .expect("restore_prepare from first open");
    assert_eq!(candidate["time_zone"], "Asia/Riyadh");

    // A backup whose shop never picked a zone restores to the default one.
    let candidate = first_open_shop
        .restore_prepare_from(&default)
        .expect("restore_prepare of a backup with no zone");
    assert_eq!(candidate["time_zone"], "Asia/Damascus");
}

#[test]
fn restore_preview_does_not_count_a_cancelled_sales_debt_as_open() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "7.00")])[0];
    shop.debt("Ali", "3.00");
    let sold = shop.sell(&[(tea, 1, "7.00")], "7.00", "card", None);
    shop.cancel(&json!(sold["sale"]["id"]))
        .expect("sale_cancel");
    Connection::open(&shop.paths.database)
        .expect("open the test shop")
        .execute(
            "INSERT INTO debts (customer_name, sale_id, original_amount_cents,
                remaining_balance_cents, status, notes, created_by, created_at, updated_at)
             SELECT 'Sara', id, 700, 700, 'open', '', created_by, occurred_at, occurred_at
             FROM sales WHERE id=?1",
            params![sold["sale"]["id"].as_i64().expect("sale id")],
        )
        .expect("leftover debt");

    let folder = tempfile::tempdir().expect("backup folder");
    let backup = folder.path().join("backup.sqlite3");
    shop.backup_to(&backup).expect("backup");

    let candidate = shop.restore_prepare_from(&backup).expect("restore_prepare");
    assert_eq!(candidate["counts"]["open_debts"], 1);
}

#[test]
fn restoring_staff_access_lists_every_change_and_requires_confirmation_only_when_staff_changed() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let folder = tempfile::tempdir().unwrap();

    // Backup with sara active.
    let active_backup = folder.path().join("staff-active.sqlite3");
    shop.backup_to(&active_backup).unwrap();

    // Backup with sara deactivated.
    shop.call("user_update", json!({"id": 2, "is_active": false}))
        .unwrap();
    let deactivated_backup = folder.path().join("staff-off.sqlite3");
    shop.backup_to(&deactivated_backup).unwrap();

    // Reactivate sara and preview the deactivated backup: lists "deactivated".
    shop.call("user_update", json!({"id": 2, "is_active": true}))
        .unwrap();
    let preview = shop.restore_prepare_from(&deactivated_backup).unwrap();
    assert_eq!(
        preview["staff_changes"],
        json!([{"username": "sara", "changes": ["deactivated"]}])
    );
    shop.call(
        "candidate_discard",
        json!({"candidate_id": preview["candidate_id"]}),
    )
    .unwrap();

    // Identical staff needs no confirmation.
    let same = folder.path().join("same.sqlite3");
    shop.backup_to(&same).unwrap();
    let preview = shop.restore_prepare_from(&same).unwrap();
    assert_eq!(preview["staff_changes"], json!([]));
    shop.call(
        "restore_apply",
        json!({"candidate_id": preview["candidate_id"]}),
    )
    .unwrap();
    shop.login(OWNER, OWNER_PASSWORD);

    // Changing sara's role/status/password and adding eli requires confirmation to restore active_backup.
    shop.call(
        "user_update",
        json!({"id": 2, "is_active": false, "role": "admin"}),
    )
    .unwrap();
    shop.call(
        "auth_reset_password",
        json!({"user_id": 2, "new_password": "password3"}),
    )
    .unwrap();
    shop.add_cashier("eli");
    let preview = shop.restore_prepare_from(&active_backup).unwrap();
    assert_eq!(
        preview["staff_changes"],
        json!([
            {"username": "eli", "changes": ["removed"]},
            {"username": "sara", "changes": ["reactivated", "role_changed", "password_changed"]},
        ])
    );
    assert_eq!(
        shop.call(
            "restore_apply",
            json!({"candidate_id": preview["candidate_id"]})
        ),
        Err("validation".into())
    );
    shop.call(
        "restore_apply",
        json!({
            "candidate_id": preview["candidate_id"], "confirm_staff_changes": true
        }),
    )
    .unwrap();

    // Sara is a cashier again with her old password, and eli is gone.
    shop.set_session(None);
    shop.login("sara", "password2");
    assert_eq!(
        shop.call("auth_me", json!({})).unwrap()["user"]["role"],
        "user"
    );
    shop.logout();
    assert_eq!(
        shop.call_err(
            "auth_login",
            json!({"username": "eli", "password": "password2"})
        )
        .0,
        "invalid_credentials"
    );
}

#[test]
fn order_numbers_survive_an_older_restore_and_follow_its_backup_to_a_fresh_pc() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let folder = tempfile::tempdir().unwrap();
    let old = folder.path().join("old.sqlite3");
    shop.backup_to(&old).unwrap();
    for order in 1..=2 {
        assert_eq!(
            shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None)["sale"]["order_number"],
            order
        );
    }
    let candidate = shop.restore_prepare_from(&old).unwrap();
    shop.call(
        "restore_apply",
        json!({"candidate_id": candidate["candidate_id"]}),
    )
    .unwrap();
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let carried = folder.path().join("carried.sqlite3");
    shop.backup_to(&carried).unwrap();

    let mut fresh = Shop::empty();
    let preview = fresh.restore_prepare_from(&carried).unwrap();
    fresh
        .call(
            "restore_apply",
            json!({
                "candidate_id": preview["candidate_id"], "username": OWNER, "password": OWNER_PASSWORD
            }),
        )
        .unwrap();
    fresh.login(OWNER, OWNER_PASSWORD);
    for target in [&mut shop, &mut fresh] {
        assert_eq!(
            target.sell(&[(tea, 1, "1.50")], "1.50", "card", None)["sale"]["order_number"],
            3
        );
    }
}

#[test]
fn a_sale_is_not_saved_when_its_order_number_cannot_be_remembered() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    let mark = shop.root().join("order-high-water");
    assert_eq!(fs::read_to_string(&mark).unwrap(), "1");

    // A file that is open without delete sharing cannot be replaced, so the mark cannot be raised.
    let held = OpenOptions::new()
        .read(true)
        .share_mode(1 | 2)
        .open(&mark)
        .unwrap();
    assert_eq!(
        shop.try_sell(&[(tea, 1, "1.50")], "1.50", "card", None),
        Err("storage_error".into())
    );
    assert_eq!(sales_count(&mut shop), 1);
    drop(held);

    let sale = shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    assert_eq!(sale["sale"]["order_number"], 2);
    assert_eq!(sales_count(&mut shop), 2);
    assert_eq!(fs::read_to_string(&mark).unwrap(), "2");
}

#[test]
fn a_shop_from_before_the_order_mark_gets_it_when_the_app_starts() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    let mark = shop.root().join("order-high-water");
    fs::remove_file(&mark).unwrap();

    shop.restart();
    assert_eq!(fs::read_to_string(&mark).unwrap(), "2");
    fs::write(&mark, "1").unwrap();
    shop.restart();
    assert_eq!(fs::read_to_string(&mark).unwrap(), "2");
    fs::write(&mark, "40").unwrap();
    shop.restart();
    assert_eq!(fs::read_to_string(&mark).unwrap(), "40");
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None)["sale"]["order_number"],
        41
    );
}

// ---------------------------------------------------------------- restore preparation, interruptions, upgrade backups

#[test]
fn a_failed_pre_restore_backup_leaves_the_shop_ready_with_its_data() {
    let (mut shop, candidate, _folder) = shop_ready_to_restore();
    let before = shop.call("app_status", json!({})).expect("app_status");
    fs::create_dir_all(&shop.paths.backups).expect("backups");
    fs::write(shop.paths.backups.join("pre-restore"), b"not a folder").expect("block");

    assert!(
        shop.call(
            "restore_apply",
            json!({"candidate_id": candidate["candidate_id"]})
        )
        .is_err()
    );

    assert_eq!(shop.call("app_status", json!({})).unwrap(), before);
    shop.set_session(None);
    shop.login(OWNER, OWNER_PASSWORD);
    let products = shop.call("products_list", json!({})).expect("products");
    assert_eq!(products.as_array().unwrap().len(), 1);
    assert_eq!(products[0]["name"], "Tea");
}

#[test]
fn an_unfinished_storage_operation_still_sends_the_shop_to_recovery() {
    let (mut shop, candidate, _folder) = shop_ready_to_restore();
    let operation = fs::read_dir(&shop.paths.recovery)
        .expect("recovery folder")
        .next()
        .expect("the setup record")
        .expect("entry")
        .path();
    fs::remove_file(operation.join("complete.json")).expect("remove completion");

    assert!(
        shop.call(
            "restore_apply",
            json!({"candidate_id": candidate["candidate_id"]})
        )
        .is_err()
    );

    assert_eq!(state(&mut shop), "recovery");
}

#[test]
fn restore_interrupted_before_publication_reports_interruption() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
    let backup_folder = tempfile::tempdir().expect("temp folder for the backup");
    let backup = backup_folder.path().join("test-backup.sqlite3");
    shop.backup_to(&backup).expect("backup_create");
    shop.stop();
    let damaged = truncate_database(&shop);

    let image = restore::build_staging(&shop.paths, &backup).expect("stage the restore image");
    let prepared = maintenance::prepare_corrupt_restore(
        &shop.paths,
        PreparedImage {
            path: image.path(),
            identity: image.identity(),
            sha256: image.sha256(),
        },
    )
    .expect("prepare the restore");
    drop(prepared);

    shop.start();

    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "recovery");
    assert_eq!(status["reason"], "replacement_interrupted");
    assert_eq!(
        fs::read(&shop.paths.database).expect("database kept"),
        damaged
    );
}

#[test]
fn manifestless_corrupt_preparation_preserves_evidence_and_allows_restore() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
    let folder = tempfile::tempdir().unwrap();
    let backup = folder.path().join("test-backup.sqlite3");
    shop.backup_to(&backup).unwrap();
    shop.stop();
    let damaged = truncate_database(&shop);

    let id = uuid::Uuid::new_v4();
    let incomplete = shop.paths.recovery.join(id.to_string());
    fs::create_dir_all(incomplete.join("evidence")).unwrap();
    fs::create_dir(incomplete.join("originals")).unwrap();
    fs::write(incomplete.join("evidence").join("safqa.db"), &damaged).unwrap();

    shop.start();

    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "recovery");
    assert_eq!(status["reason"], "corrupt_database");
    let candidate = shop.restore_prepare_from(&backup).unwrap();
    let restored = shop
        .call(
            "restore_apply",
            json!({
                "candidate_id": candidate["candidate_id"],
                "username": OWNER, "password": OWNER_PASSWORD,
            }),
        )
        .unwrap();
    assert_eq!(restored["state"], "ready");
    assert!(!incomplete.exists());
    let kept = shop
        .paths
        .staging
        .join(format!("abandoned-preparation-{id}"));
    assert_eq!(
        fs::read(kept.join("evidence").join("safqa.db")).unwrap(),
        damaged
    );
}

#[test]
fn a_failed_pre_upgrade_backup_opens_recovery_without_changing_the_database() {
    let mut shop = stopped_v1_shop();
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
fn a_database_upgrade_keeps_its_verified_pre_upgrade_copy_and_hash() {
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

// docs/level-understanding.md — "The very first time the app opens -> Restore a backup"
#[test]
fn restore_on_first_open_brings_back_data_settings_idle_time_recovery_code_and_order_sequence() {
    let mut source = Shop::new();
    source.freeze_clock("2026-06-15T10:00:00.000000Z");
    source
        .call(
            "settings_save",
            json!({"values": {
                "shop_name": "Restored Cafe",
                "currency": "EUR",
                "idle_lock_minutes": "7",
                "day_ends_at": "02:00",
            }}),
        )
        .expect("configure source");
    let tea = source.product("Tea", &[("Cup", "3.00")])[0];
    source.sell(&[(tea, 1, "3.00")], "3.00", "card", None);
    source.sell(&[(tea, 2, "3.00")], "6.00", "card", None);
    let source_code = source.recovery_code().to_owned();

    let backup_dir = tempfile::tempdir().expect("backup dir");
    let backup_file = backup_dir.path().join("shop.sqlite3");
    source.backup_to(&backup_file).expect("backup source");

    // Fresh PC on first_run restores the backup file.
    let mut fresh = Shop::empty();
    assert_eq!(
        fresh.call("app_status", json!({})).expect("status")["state"],
        "first_run"
    );
    let preview = fresh
        .restore_prepare_from(&backup_file)
        .expect("prepare restore");
    assert_eq!(preview["shop_name"], "Restored Cafe");
    assert_eq!(preview["requires_owner_login"], true);
    assert_eq!(preview["counts"]["sales"], 2);
    assert_eq!(preview["counts"]["products"], 1);
    let candidate_id = preview["candidate_id"].clone();

    // Wrong owner password refuses and leaves fresh PC on first_run.
    assert_eq!(
        fresh
            .call_err(
                "restore_apply",
                json!({"candidate_id": candidate_id, "username": OWNER, "password": "wrong_password"})
            )
            .0,
        "invalid_credentials"
    );
    assert_eq!(
        fresh.call("app_status", json!({})).expect("still first_run")["state"],
        "first_run"
    );

    // Correct owner credentials publish the restored shop.
    let ready = fresh
        .call(
            "restore_apply",
            json!({"candidate_id": candidate_id, "username": OWNER, "password": OWNER_PASSWORD}),
        )
        .expect("apply restore");
    assert_eq!(ready["state"], "ready");

    fresh.login(OWNER, OWNER_PASSWORD);
    let settings = fresh.call("settings_get", json!({})).expect("settings");
    assert_eq!(setting_value(&settings, "shop_name").as_deref(), Some("Restored Cafe"));
    assert_eq!(setting_value(&settings, "currency").as_deref(), Some("EUR"));
    assert_eq!(setting_value(&settings, "idle_lock_minutes").as_deref(), Some("7"));
    assert_eq!(setting_value(&settings, "day_ends_at").as_deref(), Some("02:00"));

    // Next sale continues after order 2 (gets order 3).
    let restored_tea = fresh.call("variants_list", json!({"is_active": true})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    let sale3 = fresh.sell(&[(restored_tea, 1, "3.00")], "3.00", "card", None);
    assert_eq!(sale3["sale"]["order_number"], 3);

    // The backup's recovery code works on the restored shop.
    fresh.logout();
    let recovered = fresh
        .call(
            "auth_recover",
            json!({"recovery_code": source_code, "new_password": "fresh_owner_pw1"}),
        )
        .expect("source recovery code works on restored shop");
    assert_eq!(recovered["username"], OWNER);
}

// Migration 8 adds one index (`debts_created`), so a shop one step behind is the current shop
// with that index and the record of the step taken away.
fn stopped_v7_shop() -> Shop {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-20T10:00:00.000000Z");
    shop.debt("Ali", "12.50");
    shop.debt("Sara", "7.00");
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
    fs::remove_dir_all(&shop.paths.recovery).expect("remove setup records");
    shop
}

fn debts_created_index(shop: &Shop) -> Option<String> {
    Connection::open(&shop.paths.database)
        .expect("open the test shop")
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type='index' AND name='debts_created'",
            [],
            |row| row.get(0),
        )
        .ok()
}

#[test]
fn a_version_7_shop_upgrades_in_place_with_the_debts_index_its_debts_and_a_pre_upgrade_copy() {
    let mut shop = stopped_v7_shop();
    assert_eq!(db::inspect(&shop.paths.database).expect("a v7 shop").schema_version, 7);
    assert_eq!(debts_created_index(&shop), None);

    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "ready");
    assert_eq!(status["schema_version"], SCHEMA_VERSION);
    assert_eq!(
        debts_created_index(&shop).as_deref(),
        Some("CREATE INDEX debts_created ON debts(created_at, id)")
    );
    let debts = shop.call("debts_list", json!({})).expect("debts_list");
    assert_eq!(debts["rows"].as_array().unwrap().len(), 2);
    assert!(debts["next_offset"].is_null());

    let copies: Vec<_> = fs::read_dir(shop.paths.backups.join("pre-upgrade"))
        .expect("pre-upgrade folder")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "sqlite3"))
        .collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(db::inspect(&copies[0]).expect("valid copy").schema_version, 7);
}

#[test]
fn restoring_a_version_7_backup_upgrades_it_to_8_and_keeps_its_debts() {
    let mut source = Shop::new();
    source.debt("Ali", "12.50");
    source.debt("Sara", "7.00");
    let folder = tempfile::tempdir().expect("backup folder");
    let backup = folder.path().join("version-7.sqlite3");
    source.backup_to(&backup).expect("backup_create");
    let connection = Connection::open(&backup).expect("open backup fixture");
    connection
        .execute_batch(
            "DROP TABLE password_attempts;
             DROP INDEX debts_created;
             DELETE FROM schema_migrations WHERE version > 7;
             PRAGMA user_version = 7;",
        )
        .expect("recreate the v7 backup");
    common::remove_customer_payment_schema(&connection);
    connection.close().expect("close backup fixture");
    assert_eq!(db::inspect(&backup).expect("a v7 backup").schema_version, 7);

    let mut shop = Shop::new();
    let candidate = shop.restore_prepare_from(&backup).expect("restore_prepare");
    let status = shop
        .call(
            "restore_apply",
            json!({"candidate_id": candidate["candidate_id"], "confirm_staff_changes": true}),
        )
        .expect("restore_apply");
    assert_eq!(status["state"], "ready");
    assert_eq!(status["schema_version"], SCHEMA_VERSION);
    shop.set_session(None);
    shop.login(OWNER, OWNER_PASSWORD);

    assert_eq!(shop.rows("debts_list", json!({})).unwrap().as_array().unwrap().len(), 2);
    assert_eq!(
        debts_created_index(&shop).as_deref(),
        Some("CREATE INDEX debts_created ON debts(created_at, id)")
    );
}

#[test]
fn a_version_8_shop_upgrades_to_9_and_fixes_sale_status_after_returns() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-20T10:00:00.000000Z");
    let item = shop.product("Shirt", &[("M", "20.00")])[0];

    // 1. Settled via return + collection: v8 left it `partial`, v9 fixes it to `paid`.
    let s1 = shop.sell(&[(item, 5, "20.00")], "0.00", "card", Some("Ali"));
    let s1_id = s1["sale"]["id"].as_i64().unwrap();
    let s1_item = s1["sale"]["items"][0]["id"].as_i64().unwrap();
    shop.call(
        "sale_return",
        json!({
            "id": s1_id,
            "lines": [{"item_id": s1_item, "quantity": 2}],
            "reason": "Returned 2",
            "client_reference": uuid::Uuid::new_v4().to_string(),
        }),
    )
    .expect("return on s1");
    let debts = shop.rows("debts_list", json!({})).expect("debts");
    let d1 = debts
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["sale"] == s1_id)
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    shop.receive(d1, "60.00", "card");

    // 2. Settled directly by a return on a partial sale: v8 left it `partial`, v9 fixes it to `paid`.
    let s2 = shop.sell(&[(item, 5, "20.00")], "60.00", "card", Some("Sara"));
    let s2_id = s2["sale"]["id"].as_i64().unwrap();
    let s2_item = s2["sale"]["items"][0]["id"].as_i64().unwrap();
    shop.call(
        "sale_return",
        json!({
            "id": s2_id,
            "lines": [{"item_id": s2_item, "quantity": 2}],
            "reason": "Returned 2",
            "client_reference": uuid::Uuid::new_v4().to_string(),
        }),
    )
    .expect("return on s2");

    // 3. Still partially owed after return + partial collection: stays `partial`.
    let s3 = shop.sell(&[(item, 5, "20.00")], "0.00", "card", Some("Omar"));
    let s3_id = s3["sale"]["id"].as_i64().unwrap();
    let s3_item = s3["sale"]["items"][0]["id"].as_i64().unwrap();
    shop.call(
        "sale_return",
        json!({
            "id": s3_id,
            "lines": [{"item_id": s3_item, "quantity": 2}],
            "reason": "Returned 2",
            "client_reference": uuid::Uuid::new_v4().to_string(),
        }),
    )
    .expect("return on s3");
    let debts = shop.rows("debts_list", json!({})).expect("debts");
    let d3 = debts
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["sale"] == s3_id)
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    shop.receive(d3, "20.00", "card");

    // 4. Plain debt sale with no return: keeps its status byte for byte.
    let s4 = shop.sell(&[(item, 2, "20.00")], "0.00", "card", Some("Lina"));
    let s4_id = s4["sale"]["id"].as_i64().unwrap();

    // 5. Cancelled sale with a cancel return that reduced debt: keeps its status byte for byte.
    let s5 = shop.sell(&[(item, 5, "20.00")], "40.00", "card", Some("Nour"));
    let s5_id = s5["sale"]["id"].as_i64().unwrap();
    shop.cancel(&json!(s5_id)).expect("cancel s5");

    shop.stop();
    let connection = Connection::open(&shop.paths.database).expect("open test shop");
    connection
        .execute_batch(&format!(
            "DROP TABLE password_attempts;
             UPDATE sales SET status = 'partial' WHERE id IN ({s1_id}, {s2_id});
             DELETE FROM schema_migrations WHERE version > 8;
             PRAGMA user_version = 8;"
        ))
        .expect("recreate v8 shop with stale partial statuses");
    common::remove_customer_payment_schema(&connection);
    drop(connection);
    fs::remove_dir_all(&shop.paths.recovery).expect("remove setup records");

    assert_eq!(db::inspect(&shop.paths.database).expect("a v8 shop").schema_version, 8);

    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "ready");
    assert_eq!(status["schema_version"], SCHEMA_VERSION);

    let sales = shop.rows("sales_list", json!({})).expect("sales_list");
    let status_of = |id: i64| {
        sales
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()["status"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(status_of(s1_id), "paid");
    assert_eq!(status_of(s2_id), "paid");
    assert_eq!(status_of(s3_id), "partial");
    assert_eq!(status_of(s4_id), "debt");
    assert_eq!(status_of(s5_id), "partial");

    let paid = shop
        .rows("sales_list", json!({"status": "paid"}))
        .expect("paid filter");
    let paid_ids: Vec<i64> = paid
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect();
    assert!(paid_ids.contains(&s1_id), "{paid_ids:?}");
    assert!(paid_ids.contains(&s2_id), "{paid_ids:?}");
    assert!(!paid_ids.contains(&s5_id), "{paid_ids:?}");

    let copies: Vec<_> = fs::read_dir(shop.paths.backups.join("pre-upgrade"))
        .expect("pre-upgrade folder")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "sqlite3"))
        .collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(db::inspect(&copies[0]).expect("valid copy").schema_version, 8);
}

#[test]
fn refused_second_backup_folder_makes_no_daily_copy_and_keeps_saved_location() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    assert_eq!(copy_count(&mut shop), 0);

    let inside_root = shop.root().to_path_buf();
    assert_eq!(
        shop.select_second_backup_folder(&inside_root),
        Err("invalid_backup".to_string())
    );
    assert_eq!(copy_count(&mut shop), 0);
    assert_eq!(
        shop.call("backup_location_get", json!({})).unwrap(),
        Value::Null
    );

    let external = tempfile::tempdir().expect("external backup folder");
    assert_eq!(
        shop.select_second_backup_folder(external.path()).unwrap(),
        json!(external.path())
    );
    // The daily copy before the change, and the copy into the new folder.
    assert_eq!(copy_count(&mut shop), 2);

    shop.freeze_clock("2026-11-23T06:00:00.000000Z");
    assert_eq!(
        shop.select_second_backup_folder(&inside_root),
        Err("invalid_backup".to_string())
    );
    assert_eq!(copy_count(&mut shop), 2);
    assert_eq!(
        shop.call("backup_location_get", json!({})).unwrap(),
        json!(external.path())
    );
}

#[test]
fn a_version_9_shop_upgrades_to_10_with_password_attempts_and_a_pre_upgrade_copy() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    shop.stop();

    let connection = Connection::open(&shop.paths.database).expect("open test shop");
    connection
        .execute_batch(
            "DROP TABLE IF EXISTS password_attempts;
             DELETE FROM schema_migrations WHERE version > 9;
             PRAGMA user_version = 9;",
        )
        .expect("recreate v9 shop");
    common::remove_customer_payment_schema(&connection);
    drop(connection);
    fs::remove_dir_all(&shop.paths.recovery).expect("remove setup records");

    assert_eq!(
        db::inspect(&shop.paths.database)
            .expect("a v9 shop")
            .schema_version,
        9
    );

    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);
    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "ready");
    assert_eq!(status["schema_version"], SCHEMA_VERSION);

    let copies: Vec<_> = fs::read_dir(shop.paths.backups.join("pre-upgrade"))
        .expect("pre-upgrade folder")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "sqlite3"))
        .collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(db::inspect(&copies[0]).expect("valid copy").schema_version, 9);
}

// ---------------------------------------------------------------- the shop's day, the backup status

fn backup_status(shop: &mut Shop) -> Value {
    shop.call("backup_status", json!({}))
        .expect("backup_status")
}

fn second_copy_of(shop: &Shop, external: &Path) -> PathBuf {
    let epoch = daily_folder(shop);
    external.join("Safqa-backups").join(
        epoch
            .strip_prefix(shop.paths.backups.join("daily"))
            .unwrap(),
    )
}

fn secondary_failure_logged(shop: &mut Shop) -> bool {
    shop.call("failure_log_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["kind"] == "secondary_backup_failed")
}

#[test]
fn the_daily_copy_follows_the_shops_day_not_the_calendar() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-20T09:00:00.000000Z");
    shop.call("settings_save", json!({"values": {"day_ends_at": "04:00"}}))
        .unwrap();
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let before = copy_count(&mut shop);

    // 23:00 on the 22nd in Damascus (UTC+3).
    shop.freeze_clock("2026-12-22T20:00:00.000000Z");
    sell_by_card(&mut shop, tea);
    assert_eq!(copy_count(&mut shop), before + 1);

    // 02:30 on the 23rd is still the shop's 22nd.
    shop.freeze_clock("2026-12-22T23:30:00.000000Z");
    sell_by_card(&mut shop, tea);
    assert_eq!(copy_count(&mut shop), before + 1);

    // 04:00: the 23rd begins.
    shop.freeze_clock("2026-12-23T01:00:00.000000Z");
    sell_by_card(&mut shop, tea);
    assert_eq!(copy_count(&mut shop), before + 2);

    // The file names keep the real local time.
    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    let name = |index: usize| copies[index]["name"].as_str().unwrap().to_owned();
    assert!(name(0).starts_with("auto-20261223-040000-"), "{}", name(0));
    assert!(name(1).starts_with("auto-20261222-230000-"), "{}", name(1));
}

#[test]
fn a_new_shop_has_no_copy_and_no_second_folder() {
    let mut shop = Shop::new();

    assert_eq!(
        backup_status(&mut shop),
        json!({"last_copy_at": null, "second_folder": false, "second_copy_at": null})
    );
}

#[test]
fn the_backup_status_tells_when_the_newest_automatic_copy_was_made() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-22T07:38:00.000000Z");
    shop.product("Tea", &[("Cup", "1.50")]);

    assert_eq!(
        backup_status(&mut shop),
        json!({"last_copy_at": "2026-12-22T07:38:00.000000Z", "second_folder": false, "second_copy_at": null})
    );
}

#[test]
fn only_the_owner_reads_the_backup_status() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    assert_eq!(shop.call_err("backup_status", json!({})).0, "forbidden");
    shop.set_session(None);
    assert_eq!(shop.call_err("backup_status", json!({})).0, "stale_session");
}

#[test]
fn a_saved_copy_that_cannot_be_trusted_reads_as_no_copy() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-22T07:38:00.000000Z");
    shop.product("Tea", &[("Cup", "1.50")]);
    let connection = Connection::open(&shop.paths.database).unwrap();
    let saved: String = connection
        .query_row(
            "SELECT value FROM app_meta WHERE key='last_daily_backup'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let save = |value: &str| {
        connection
            .execute(
                "UPDATE app_meta SET value=?1 WHERE key='last_daily_backup'",
                [value],
            )
            .unwrap();
    };
    let changed = |key: &str, value: Value| {
        let mut marker: Value = serde_json::from_str(&saved).unwrap();
        marker[key] = value;
        marker.to_string()
    };
    let made = json!("2026-12-22T07:38:00.000000Z");
    assert_eq!(backup_status(&mut shop)["last_copy_at"], made);

    for (what, value) in [
        ("damaged", "not json".to_owned()),
        (
            "another dataset",
            changed("dataset_epoch", json!(Uuid::new_v4())),
        ),
        ("no time", changed("created_at", Value::Null)),
        ("a damaged time", changed("created_at", json!("yesterday"))),
        (
            "another folder",
            changed("relative_path", json!("safqa.sqlite3")),
        ),
    ] {
        save(&value);
        assert_eq!(
            backup_status(&mut shop)["last_copy_at"],
            Value::Null,
            "{what}"
        );
    }

    save(&saved);
    assert_eq!(backup_status(&mut shop)["last_copy_at"], made);
    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    let copy = daily_folder(&shop).join(copies[0]["name"].as_str().unwrap());
    wait_for(|| fs::remove_file(&copy).is_ok());
    assert_eq!(backup_status(&mut shop)["last_copy_at"], Value::Null);
}

#[test]
fn choosing_the_second_folder_copies_into_it_right_away_and_removing_it_copies_nothing() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-22T07:38:00.000000Z");
    let external = tempfile::tempdir().unwrap();

    shop.select_second_backup_folder(external.path()).unwrap();

    wait_for(|| backup_status(&mut shop)["second_copy_at"] != Value::Null);
    // The daily copy before the change, then the copy into the new folder.
    let made = "2026-12-22T07:38:00.000001Z";
    assert_eq!(
        backup_status(&mut shop),
        json!({"last_copy_at": made, "second_folder": true, "second_copy_at": made})
    );
    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    let newest = copies[0]["name"].as_str().unwrap().to_owned();
    assert_eq!(
        entry_names(&second_copy_of(&shop, external.path())),
        [newest]
    );
    assert!(shop.backup_failures().is_empty());

    let count = copy_count(&mut shop);
    shop.call("backup_location_set", json!({"clear": true}))
        .unwrap();
    assert_eq!(
        backup_status(&mut shop),
        json!({"last_copy_at": made, "second_folder": false, "second_copy_at": null})
    );
    assert_eq!(copy_count(&mut shop), count);
}

#[test]
fn a_new_second_folder_that_gets_no_copy_does_not_show_the_old_folders_time() {
    let mut shop = Shop::new();
    let first = tempfile::tempdir().unwrap();
    shop.select_second_backup_folder(first.path()).unwrap();
    wait_for(|| backup_status(&mut shop)["second_copy_at"] != Value::Null);
    let second = tempfile::tempdir().unwrap();
    fs::write(second.path().join("Safqa-backups"), b"not a folder").unwrap();

    shop.select_second_backup_folder(second.path())
        .expect("choosing succeeds although the copy into it fails");

    assert_eq!(backup_status(&mut shop)["second_copy_at"], Value::Null);
    wait_for(|| secondary_failure_logged(&mut shop));
    let status = backup_status(&mut shop);
    assert_eq!(status["second_folder"], true);
    assert_eq!(status["second_copy_at"], Value::Null);
}

#[test]
fn choosing_the_second_folder_succeeds_when_the_copy_right_after_fails() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-22T07:38:00.000000Z");
    shop.product("Tea", &[("Cup", "1.50")]);
    break_daily_folder(&shop);
    let external = tempfile::tempdir().unwrap();

    let chosen = shop.select_second_backup_folder(external.path());

    assert_eq!(chosen, Ok(json!(external.path())));
    // The daily copy before the change, then the copy into the new folder.
    assert_eq!(shop.backup_failures(), [failed(), failed()]);
    assert_eq!(daily_failures_logged(&mut shop), 2);
}

#[test]
fn a_damaged_note_of_the_second_copy_reads_as_none() {
    let mut shop = Shop::new();
    let external = tempfile::tempdir().unwrap();
    shop.select_second_backup_folder(external.path()).unwrap();
    wait_for(|| backup_status(&mut shop)["second_copy_at"] != Value::Null);
    let note = shop.root().join("backup-location-last");
    let saved = fs::read_to_string(&note).unwrap();
    let mut other: Value = serde_json::from_str(&saved).unwrap();
    other["dataset_epoch"] = json!(Uuid::new_v4());

    for value in [
        "not json".to_owned(),
        String::new(),
        "x".repeat(100_000),
        other.to_string(),
    ] {
        fs::write(&note, &value).unwrap();
        let status = backup_status(&mut shop);
        assert_eq!(status["second_copy_at"], Value::Null);
        assert_eq!(status["second_folder"], true);
    }
}

#[test]
fn a_second_copy_whose_time_cannot_be_noted_is_not_a_warning() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-22T07:38:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let external = tempfile::tempdir().unwrap();
    shop.select_second_backup_folder(external.path()).unwrap();
    wait_for(|| backup_status(&mut shop)["second_copy_at"] != Value::Null);
    let note = shop.root().join("backup-location-last");
    fs::remove_file(&note).unwrap();
    fs::create_dir(&note).unwrap();
    let second = second_copy_of(&shop, external.path());
    let finished = |folder: &Path| {
        entry_names(folder)
            .iter()
            .filter(|name| name.starts_with("auto-"))
            .count()
    };

    // The worker takes one copy at a time: once the later one is there, the earlier one is done.
    for (day, copies) in [(23, 2), (24, 3)] {
        shop.freeze_clock(&format!("2026-12-{day}T07:38:00.000000Z"));
        sell_by_card(&mut shop, tea);
        wait_for(|| finished(&second) == copies);
    }

    assert!(shop.backup_failures().is_empty());
    assert!(!secondary_failure_logged(&mut shop));
    assert_eq!(backup_status(&mut shop)["second_copy_at"], Value::Null);
}

#[test]
fn a_backup_from_a_shop_whose_owner_has_a_space_in_the_name_restores() {
    let mut shop = Shop::empty();
    let mut input = common::setup_input();
    input["username"] = json!("أبو كريم");
    shop.call("setup_create", input).expect("setup_create");
    shop.login("أبو كريم", OWNER_PASSWORD);
    let folder = tempfile::tempdir().expect("backup folder");
    let file = folder.path().join("shop.sqlite3");
    shop.backup_to(&file).expect("backup_create");

    let candidate = shop.restore_prepare_from(&file).expect("restore_prepare");
    let status = shop
        .call(
            "restore_apply",
            json!({
                "candidate_id": candidate["candidate_id"],
                // Typed with two spaces, as at sign-in.
                "username": "أبو  كريم ",
                "password": OWNER_PASSWORD,
            }),
        )
        .expect("restore_apply");
    assert_eq!(status["state"], "ready");
    shop.set_session(None);
    shop.login("أبو كريم", OWNER_PASSWORD);
}
