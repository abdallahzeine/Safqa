//! A restore that fails before any live file moves must leave a healthy shop running.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use serde_json::{Value, json};
use std::fs;

/// A set-up shop with one product and a prepared restore of its own backup.
fn shop_ready_to_restore() -> (Shop, Value, tempfile::TempDir) {
    let mut shop = Shop::new();
    shop.product("Tea", &[("Standard", "1.00")]);
    let folder = tempfile::tempdir().expect("backup folder");
    let backup = folder.path().join("backup.sqlite3");
    shop.backup_to(&backup).expect("backup");
    let candidate = shop.restore_prepare_from(&backup).expect("restore_prepare");
    (shop, candidate, folder)
}

fn apply(shop: &mut Shop, candidate: &Value) -> Result<Value, String> {
    shop.call(
        "restore_apply",
        json!({"candidate_id": candidate["candidate_id"]}),
    )
}

#[test]
fn a_failed_pre_restore_backup_leaves_the_shop_ready_with_its_data() {
    let (mut shop, candidate, _folder) = shop_ready_to_restore();
    let before = shop.call("app_status", json!({})).expect("app_status");
    // A plain file where the safety copy's folder belongs.
    fs::create_dir_all(&shop.paths.backups).expect("backups");
    fs::write(shop.paths.backups.join("pre-restore"), b"not a folder").expect("block");

    assert!(apply(&mut shop, &candidate).is_err());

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
    // Make the setup operation look cut off: it never recorded that it finished.
    let operation = fs::read_dir(&shop.paths.recovery)
        .expect("recovery folder")
        .next()
        .expect("the setup record")
        .expect("entry")
        .path();
    fs::remove_file(operation.join("complete.json")).expect("remove completion");

    assert!(apply(&mut shop, &candidate).is_err());

    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "recovery");
}
