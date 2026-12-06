//! Plan 1.9: list daily copies and prepare one by name, even in Recovery.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use serde_json::{Value, json};
use std::{fs, path::Path};

const OLDER: &str = "2026-11-20T10:00:00.123456Z";
const NEWER: &str = "2026-11-21T10:00:00.654321Z";

fn name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .expect("copy name")
}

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
            {"name": name(&newer), "created_at": NEWER},
            {"name": name(&older), "created_at": OLDER},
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

    assert_eq!(copies, json!([{"name": name(&copy), "created_at": OLDER}]));
}

#[test]
fn recovery_lists_daily_copies_and_prepares_the_newest_by_name() {
    let mut shop = Shop::new();
    let older = shop.make_daily_copy(OLDER);
    shop.freeze_clock(OLDER);
    shop.product("Tea", &[("Standard", "100.00")]);
    let newer = shop.make_daily_copy(NEWER);
    shop.freeze_clock(NEWER);
    shop.product("Water", &[("Standard", "50.00")]);
    shop.stop();
    fs::OpenOptions::new()
        .write(true)
        .open(&shop.paths.database)
        .expect("open the stopped shop database")
        .set_len(4096)
        .expect("cut the database to one page");
    shop.start();
    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "recovery");
    assert_eq!(status["reason"], "corrupt_database");

    let copies = shop
        .call("daily_copies_list", json!({}))
        .expect("list copies in Recovery");
    assert_eq!(
        copies,
        json!([
            {"name": name(&newer), "created_at": NEWER},
            {"name": name(&older), "created_at": OLDER},
        ])
    );
    let candidate = shop
        .call("restore_prepare", json!({"daily_copy": copies[0]["name"]}))
        .expect("prepare the newest copy in Recovery");

    assert_eq!(candidate["kind"], "backup_restore");
    assert_eq!(candidate["source_filename"], name(&newer));
    assert_eq!(candidate["backup_created_at"], NEWER);
    assert_eq!(candidate["shop_name"], "Test");
    assert_eq!(
        candidate["counts"],
        json!({"products": 1, "sales": 0, "open_debts": 0, "users": 1})
    );
    assert_eq!(candidate["requires_owner_login"], true);
}

// Everything the shop's screens show.
fn shop_data(shop: &mut Shop) -> Value {
    let mut read = |command: &str| shop.call(command, json!({})).expect(command);
    json!({
        "products": read("products_list"),
        "sales": read("sales_list"),
        "debts": read("debts_list"),
        "drawers": read("register_sessions"),
        "movements": read("register_movements"),
        "settings": read("settings_get"),
        "staff": read("users_list"),
    })
}

// Restore one listed daily copy as the owner and sign in again.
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

// Day one is a real trading day. On day two the first sale makes the app write its own copy
// before saving anything; then the database is damaged. Restoring that copy gives back the
// shop exactly as it stood before that first sale of day two.
#[test]
fn a_damaged_database_comes_back_exactly_from_the_automatic_daily_copy() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let tea = shop.product("شاي", &[("كوب", "1.50"), ("إبريق", "6.00")])[0];
    shop.add_cashier("sara");
    let drawer = shop.open_drawer("20.00");
    shop.sell(&[(tea, 2, "1.50")], "3.00", "cash", None);
    shop.sell(&[(tea, 4, "1.50")], "1.00", "cash", Some("أحمد"));
    let debts = shop.call("debts_list", json!({})).unwrap();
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
    assert_eq!(shop.backup_warning(), None);

    shop.stop();
    fs::OpenOptions::new()
        .write(true)
        .open(&shop.paths.database)
        .expect("open the stopped shop database")
        .set_len(4096)
        .expect("cut the database to one page");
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
    assert_eq!(
        candidate["counts"],
        json!({"products": 1, "sales": 2, "open_debts": 1, "users": 2})
    );

    assert_eq!(shop_data(&mut shop), before);
}

// Fifteen trading days: only the newest fourteen daily copies are kept, and the oldest one
// that is kept still restores.
#[test]
fn after_fifteen_days_fourteen_copies_remain_and_the_oldest_of_them_restores() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-01T08:00:00.000000Z");
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let morning = |day: u32| format!("2026-11-{day:02}T08:00:00.000000Z");
    // The copy of day N is written before that day's sale, so it holds N - 1 sales.
    for day in 1..=15 {
        shop.freeze_clock(&morning(day));
        shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
        assert_eq!(shop.backup_warning(), None, "day {day}");
    }

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    let dates: Vec<&str> = copies
        .as_array()
        .unwrap()
        .iter()
        .map(|copy| copy["created_at"].as_str().unwrap())
        .collect();
    assert_eq!(dates, (2..=15).rev().map(morning).collect::<Vec<_>>());
    let folder = fs::read_dir(shop.root().join("backups").join("daily"))
        .unwrap()
        .next()
        .expect("the database folder")
        .unwrap()
        .path();
    let epoch = fs::read_dir(folder)
        .unwrap()
        .next()
        .expect("the data set folder")
        .unwrap()
        .path();
    common::wait_for(|| fs::read_dir(&epoch).unwrap().count() == 14);

    let candidate = restore_daily_copy(&mut shop, &copies[13]);
    assert_eq!(candidate["backup_created_at"], morning(2));
    assert_eq!(candidate["counts"]["sales"], 1);
    let history = shop.call("sales_list", json!({})).unwrap();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["order_number"], 1);
    assert_eq!(history[0]["total"], "100.00");
    assert_eq!(history[0]["occurred_at"], morning(1));
}
