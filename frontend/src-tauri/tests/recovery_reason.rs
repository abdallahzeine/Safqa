//! Startup recovery reasons for damaged storage and interrupted replacement.

mod common;

use common::Shop;
use safqa::{
    maintenance::{self, PreparedImage},
    restore,
};
use serde_json::json;
use std::fs::{self, OpenOptions};

fn shop_with_one_sale() -> Shop {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
    shop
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

fn assert_recovery_reason(shop: &mut Shop, reason: &str) {
    let status = shop.call("app_status", json!({})).expect("app_status");
    assert_eq!(status["state"], "recovery");
    assert_eq!(status["reason"], reason);
}

#[test]
fn truncated_database_with_sidecars_reports_corruption() {
    let mut shop = shop_with_one_sale();
    shop.stop();
    // A clean close normally removes these. Leave any existing sidecars intact.
    for name in ["safqa.db-wal", "safqa.db-shm"] {
        OpenOptions::new()
            .append(true)
            .create(true)
            .open(shop.root().join(name))
            .expect("leave a SQLite sidecar behind");
    }
    let damaged = truncate_database(&shop);

    shop.start();

    assert_recovery_reason(&mut shop, "corrupt_database");
    assert_eq!(
        fs::read(&shop.paths.database).expect("database kept"),
        damaged
    );
    for name in ["safqa.db-wal", "safqa.db-shm"] {
        assert!(shop.root().join(name).is_file(), "sidecar {name} kept");
    }
}

#[test]
fn truncated_database_without_sidecars_reports_corruption() {
    let mut shop = shop_with_one_sale();
    shop.stop();
    for name in ["safqa.db-wal", "safqa.db-shm", "safqa.db-journal"] {
        assert!(!shop.root().join(name).exists());
    }
    let damaged = truncate_database(&shop);

    shop.start();

    assert_recovery_reason(&mut shop, "corrupt_database");
    assert_eq!(
        fs::read(&shop.paths.database).expect("database kept"),
        damaged
    );
}

#[test]
fn restore_interrupted_before_publication_reports_interruption() {
    let mut shop = shop_with_one_sale();
    let backup_folder = tempfile::tempdir().expect("temp folder for the backup");
    let backup = backup_folder.path().join("test-backup.sqlite3");
    shop.backup_to(&backup).expect("backup_create");
    shop.stop();
    let damaged = truncate_database(&shop);

    let image = restore::build_staging(&shop.paths, &backup).expect("stage the restore image");
    // Use the same storage prepare step as restore_apply. Stop after it records the
    // operation, before it moves the live file or publishes the backup.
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

    assert_recovery_reason(&mut shop, "replacement_interrupted");
    assert_eq!(
        fs::read(&shop.paths.database).expect("database kept"),
        damaged
    );
}

#[test]
fn manifestless_corrupt_preparation_preserves_evidence_and_allows_restore() {
    let mut shop = shop_with_one_sale();
    let folder = tempfile::tempdir().unwrap();
    let backup = folder.path().join("test-backup.sqlite3");
    shop.backup_to(&backup).unwrap();
    shop.stop();
    let damaged = truncate_database(&shop);

    // Older versions prepared directly inside the UUID directory.
    let id = uuid::Uuid::new_v4();
    let incomplete = shop.paths.recovery.join(id.to_string());
    fs::create_dir_all(incomplete.join("evidence")).unwrap();
    fs::create_dir(incomplete.join("originals")).unwrap();
    fs::write(incomplete.join("evidence").join("safqa.db"), &damaged).unwrap();

    shop.start();

    assert_recovery_reason(&mut shop, "corrupt_database");
    let candidate = shop.restore_prepare_from(&backup).unwrap();
    let restored = shop
        .call(
            "restore_apply",
            json!({
                "candidate_id": candidate["candidate_id"],
                "username": common::OWNER, "password": common::OWNER_PASSWORD,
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
