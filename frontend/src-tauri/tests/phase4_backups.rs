mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, wait_for};
use serde_json::{Value, json};
use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};

#[test]
fn catalogue_write_makes_a_daily_copy_and_following_sales_do_not_read_it() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    assert_eq!(copies.as_array().unwrap().len(), 1);
    let file = walk_copy(shop.root(), copies[0]["name"].as_str().unwrap());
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
    assert!(std::fs::File::open(&file).is_err());
    let sale = shop.sell(&[(tea, 1, "1.50")], "1.50", "card", None);
    assert_eq!(sale["sale"]["order_number"], 2);
    drop(locked);
    assert_eq!(shop.call("daily_copies_list", json!({})).unwrap(), copies);
}

fn walk_copy(root: &std::path::Path, name: &str) -> std::path::PathBuf {
    let daily = root.join("backups/daily");
    let database = std::fs::read_dir(daily)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let epoch = std::fs::read_dir(database)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    epoch.join(name)
}

#[test]
fn a_shift_close_copy_restores_the_closed_drawer_and_the_sales() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let drawer = shop.open_drawer("10.00");
    shop.sell(&[(tea, 1, "1.50")], "1.50", "cash", None);
    shop.freeze_clock("2026-11-22T09:00:00.000000Z");
    shop.call(
        "register_close",
        json!({"id":drawer,"counted_total":"11.50"}),
    )
    .unwrap();
    let copies = shop.call("daily_copies_list", json!({})).unwrap();
    assert_eq!(copies[0]["created_at"], "2026-11-22T09:00:00.000000Z");
    let candidate = shop
        .call("restore_prepare", json!({"daily_copy":copies[0]["name"]}))
        .unwrap();
    assert_eq!(candidate["counts"]["sales"], 1);
    shop.call(
        "restore_apply",
        json!({"candidate_id":candidate["candidate_id"]}),
    )
    .unwrap();
    shop.login(OWNER, OWNER_PASSWORD);
    let drawers = shop.call("register_sessions", json!({})).unwrap();
    assert_eq!(drawers[0]["status"], "closed");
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
        json!({"candidate_id":candidate["candidate_id"]}),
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
                "candidate_id":preview["candidate_id"], "username":OWNER, "password":OWNER_PASSWORD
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
fn restoring_staff_access_needs_confirmation() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let folder = tempfile::tempdir().unwrap();
    let backup = folder.path().join("staff.sqlite3");
    shop.backup_to(&backup).unwrap();
    shop.call(
        "user_update",
        json!({"id":2, "is_active":false, "role":"admin"}),
    )
    .unwrap();
    shop.call(
        "auth_reset_password",
        json!({"user_id":2, "new_password":"password3"}),
    )
    .unwrap();
    shop.add_cashier("eli");
    let preview = shop.restore_prepare_from(&backup).unwrap();
    assert_eq!(
        preview["staff_changes"],
        json!([
            {"username":"eli","changes":["removed"]},
            {"username":"sara","changes":["reactivated","role_changed","password_changed"]},
        ])
    );
    let apply = json!({"candidate_id":preview["candidate_id"]});
    assert_eq!(shop.call("restore_apply", apply), Err("validation".into()));
    shop.call(
        "restore_apply",
        json!({
            "candidate_id":preview["candidate_id"], "confirm_staff_changes":true
        }),
    )
    .unwrap();
}

#[test]
fn the_second_folder_gets_a_verified_copy_and_an_unplug_does_not_block_sales() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "1.50")])[0];
    let external = tempfile::tempdir().unwrap();
    let second = external.path().join("second");
    std::fs::create_dir(&second).unwrap();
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
    let primary = walk_copy(shop.root(), copies[0]["name"].as_str().unwrap());
    let relative = primary
        .strip_prefix(shop.paths.backups.join("daily"))
        .unwrap();
    let secondary = second.join("Safqa-backups").join(relative);
    wait_for(|| secondary.is_file());
    assert_eq!(
        std::fs::read(&primary).unwrap(),
        std::fs::read(&secondary).unwrap()
    );
    let moved = external.path().join("disconnected");
    // Wait for the asynchronous verification and pruning handles to close.
    wait_for(|| std::fs::rename(&second, &moved).is_ok());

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
        shop.call("backup_location_set", json!({"clear":true}))
            .unwrap(),
        Value::Null
    );
    assert_eq!(
        shop.call("backup_location_get", json!({})).unwrap(),
        Value::Null
    );
}
