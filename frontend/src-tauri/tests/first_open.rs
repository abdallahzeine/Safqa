//! First open, shop setup, startup crash recovery, and the recovery screen.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, setup_input};
use rusqlite::Connection;
use safqa::{
    db::{self, Paths},
    dto::{AppStatus, SetupCreate},
    maintenance::{self, PreparedImage},
    migrations::SCHEMA_VERSION,
    setup,
    state::Store,
};
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    path::PathBuf,
};

fn state(shop: &mut Shop) -> String {
    let status = shop.call("app_status", json!({})).expect("app_status");
    status["state"].as_str().expect("state text").to_owned()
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

#[test]
fn second_setup_is_refused() {
    let mut shop = Shop::new();

    let again = shop.call("setup_create", setup_input());

    assert_eq!(again, Err("setup_already_completed".to_string()));
    assert_eq!(state(&mut shop), "ready");
}

#[test]
fn invalid_setup_details_are_refused_and_leave_the_shop_on_first_run() {
    let mut shop = Shop::empty();
    for (field, value) in [
        ("shop_name", json!("   ")),
        ("password", json!("short")),
        ("username", json!("")),
        ("currency", json!("")),
        // docs/level-understanding.md — "Start a new shop": only Arabic and English are offered.
        ("language", json!("fr")),
    ] {
        let mut input = setup_input();
        input[field] = value;
        assert_eq!(
            shop.call_err("setup_create", input).0,
            "validation",
            "{field}"
        );
    }
    assert_eq!(state(&mut shop), "first_run");
    assert!(!shop.paths.database.exists());
}

#[test]
fn a_new_shop_gets_the_default_receipt_footer_for_its_language() {
    for (language, expected_footer) in [("en", "Thank you"), ("ar", "شكراً لكم")] {
        let mut shop = Shop::empty();
        let mut input = setup_input();
        input["language"] = json!(language);
        shop.call("setup_create", input).expect("setup_create");
        shop.login(OWNER, OWNER_PASSWORD);

        let settings = shop.call("settings_get", json!({})).expect("settings_get");
        let footer = settings
            .as_array()
            .expect("a list of settings")
            .iter()
            .find(|setting| setting["key"] == "receipt_footer")
            .expect("a receipt_footer setting")["value"]
            .as_str()
            .expect("footer text");
        assert_eq!(footer, expected_footer, "{language}");
    }
}

#[test]
fn relocated_completed_setup_opens_and_upgrades() {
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
    let identity = db::inspect(&shop.paths.database).expect("valid v1 shop");
    assert_eq!(identity.schema_version, 1);

    let operation = fs::read_dir(&shop.paths.recovery)
        .expect("setup recovery directory")
        .next()
        .expect("one setup operation")
        .expect("setup operation directory")
        .path();
    let manifest_path = operation.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["new_identity"]["schema_version"] = json!(1);
    manifest["candidate_sha256"] = json!(db::file_sha256(&shop.paths.database).unwrap());
    let manifest = serde_json::to_vec(&manifest).unwrap();
    fs::write(manifest_path, &manifest).unwrap();
    for name in ["published.json", "complete.json"] {
        let path = operation.join(name);
        let mut receipt: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        receipt["manifest_sha256"] = json!(db::sha256(&manifest));
        fs::write(path, serde_json::to_vec(&receipt).unwrap()).unwrap();
    }

    let relocated = tempfile::tempdir().expect("new shop root");
    let paths = Paths::app_local(relocated.path().to_path_buf());
    fs::rename(&shop.paths.database, &paths.database).unwrap();
    fs::rename(&shop.paths.staging, &paths.staging).unwrap();
    fs::rename(&shop.paths.recovery, &paths.recovery).unwrap();

    for _ in 0..2 {
        let status = Store::startup(paths.clone()).status().expect("app status");
        let AppStatus::Ready {
            schema_version,
            dataset_epoch,
            ..
        } = status
        else {
            panic!("expected a ready shop, got {status:?}");
        };
        assert_eq!(schema_version, SCHEMA_VERSION);
        assert_eq!(dataset_epoch, identity.dataset_epoch);
    }
}

#[test]
fn setup_cut_off_halfway_returns_to_first_run_and_keeps_the_leftovers() {
    let mut shop = Shop::empty();

    let input: SetupCreate = serde_json::from_value(setup_input()).expect("setup input");
    let image = setup::build_staging(&shop.paths, &input).expect("build the setup image");
    let prepared = maintenance::prepare_fresh(
        &shop.paths,
        PreparedImage {
            path: image.path(),
            identity: image.identity(),
            sha256: image.sha256(),
        },
    )
    .expect("prepare the setup");
    let id = prepared.operation_id();
    drop(prepared);

    shop.restart();

    assert_eq!(state(&mut shop), "first_run");
    let kept = shop.root().join("aborted-setups").join(id.to_string());
    assert!(kept.join("recovery").join("manifest.json").is_file());
    let image_file = kept
        .join("staging")
        .join(format!("fresh-activation-{id}"))
        .join("activation.sqlite3");
    assert!(image_file.is_file());
    assert!(!shop.root().join("safqa.db").exists());

    shop.restart();
    assert_eq!(state(&mut shop), "first_run");

    shop.call("setup_create", setup_input())
        .expect("setup_create after the cut-off one");
    assert_eq!(state(&mut shop), "ready");
}

#[test]
fn completed_setup_reopens_when_the_temporary_activation_directory_is_gone() {
    let mut shop = Shop::new();
    shop.product("أرز", &[("1 kg", "2.85")]);
    let before = shop.call("app_status", json!({})).unwrap();
    shop.stop();
    let evidence = fs::read_dir(&shop.paths.recovery)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let manifest: Value =
        serde_json::from_slice(&fs::read(evidence.join("manifest.json")).unwrap()).unwrap();
    let candidate = PathBuf::from(manifest["candidate_path"].as_str().unwrap());
    let activation_dir = candidate.parent().unwrap().canonicalize().unwrap();
    assert_eq!(
        activation_dir.parent().unwrap(),
        shop.paths.staging.canonicalize().unwrap()
    );
    assert!(
        !candidate.exists(),
        "setup has already published the live database"
    );
    fs::remove_dir(activation_dir).unwrap();

    shop.start();
    assert_eq!(shop.call("app_status", json!({})).unwrap(), before);
    shop.login(OWNER, OWNER_PASSWORD);
    let products = shop.call("products_list", json!({})).unwrap();
    assert_eq!(products.as_array().unwrap().len(), 1);
    assert_eq!(products[0]["name"], "أرز");
    assert_eq!(products[0]["price"], "2.85");
}

#[test]
fn a_damaged_database_opens_recovery_and_preserves_the_file_and_sidecars() {
    for leave_sidecars in [false, true] {
        let mut shop = Shop::new();
        let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
        shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
        shop.stop();

        if leave_sidecars {
            for name in ["safqa.db-wal", "safqa.db-shm"] {
                OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(shop.root().join(name))
                    .expect("leave a SQLite sidecar behind");
            }
        } else {
            for name in ["safqa.db-wal", "safqa.db-shm", "safqa.db-journal"] {
                assert!(!shop.root().join(name).exists());
            }
        }
        let damaged = truncate_database(&shop);

        shop.start();

        let status = shop.call("app_status", json!({})).expect("app_status");
        assert_eq!(status["state"], "recovery");
        assert_eq!(status["reason"], "corrupt_database");
        assert_eq!(
            fs::read(&shop.paths.database).expect("database kept"),
            damaged
        );
        if leave_sidecars {
            for name in ["safqa.db-wal", "safqa.db-shm"] {
                assert!(shop.root().join(name).is_file(), "sidecar {name} kept");
            }
        }
    }
}

#[test]
fn recovery_retry_reopens_the_same_shop_after_a_storage_problem_is_cleared() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "1.95")])[0];
    shop.sell(&[(tea, 2, "1.95")], "3.90", "card", None);
    let ready = shop.call("app_status", json!({})).unwrap();
    assert_eq!(
        shop.call_err("recovery_retry", json!({})).0,
        "recovery_required"
    );
    shop.stop();

    let saved = shop.root().join("parked.sqlite3");
    fs::rename(&shop.paths.database, &saved).unwrap();
    fs::write(&shop.paths.database, vec![0x42; 4096]).unwrap();
    shop.start();
    assert_eq!(
        shop.call("recovery_retry", json!({})).unwrap()["reason"],
        "corrupt_database"
    );
    fs::remove_file(&shop.paths.database).unwrap();
    fs::rename(saved, &shop.paths.database).unwrap();

    assert_eq!(shop.call("recovery_retry", json!({})).unwrap(), ready);
    assert_eq!(shop.call_err("auth_me", json!({})).0, "unauthenticated");
    shop.login(OWNER, OWNER_PASSWORD);
    let history = shop.rows("sales_list", json!({})).unwrap();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["order_number"], 1);
    assert_eq!(history[0]["total"], "3.90");
}

#[cfg(feature = "desktop")]
#[test]
fn a_broken_storage_lock_is_reported_as_recovery_not_as_an_error() {
    use safqa::{
        dto::{Empty, RecoveryReason},
        state::AppState,
    };

    let folder = tempfile::tempdir().expect("temp folder");
    let state = AppState::new(Store::startup(Paths::app_local(
        folder.path().to_path_buf(),
    )));
    let shared = state.store.clone();
    std::thread::spawn(move || {
        let _held = shared.lock().expect("lock");
        panic!("poison the storage lock on purpose");
    })
    .join()
    .expect_err("the thread must panic");

    let status = tauri::async_runtime::block_on(state.app_status(Empty {}));

    assert!(
        matches!(
            status,
            Ok(AppStatus::Recovery {
                schema_version: None,
                dataset_epoch: None,
                reason: RecoveryReason::StorageError,
            })
        ),
        "{status:?}"
    );
}

fn leave_hot_rollback_journal(shop: &Shop) {
    let database = &shop.paths.database;
    let journal = shop.root().join("safqa.db-journal");
    let writer = Connection::open(database).unwrap();
    writer
        .execute_batch(
            "PRAGMA cache_size=1;
         PRAGMA synchronous=FULL;
         BEGIN IMMEDIATE;
         UPDATE products SET name='Uncommitted' WHERE id=1;
         CREATE TABLE crash_test (payload BLOB);
         INSERT INTO crash_test VALUES (zeroblob(262144));",
        )
        .unwrap();

    let dirty = fs::read(database).unwrap();
    let recovery = fs::read(&journal).unwrap();
    assert!(
        dirty
            .windows(b"Uncommitted".len())
            .any(|window| window == b"Uncommitted")
    );
    assert_eq!(
        &recovery[..8],
        &[0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7]
    );
    writer.execute_batch("ROLLBACK").unwrap();
    writer.close().unwrap();
    fs::write(database, dirty).unwrap();
    fs::write(journal, recovery).unwrap();
}

fn assert_hot_journal_recovers(shop: &mut Shop) {
    let before = shop.call("app_status", json!({})).unwrap();
    shop.stop();
    leave_hot_rollback_journal(shop);
    shop.start();

    assert_eq!(shop.call("app_status", json!({})).unwrap(), before);
    assert!(!shop.root().join("safqa.db-journal").exists());
    shop.login(OWNER, OWNER_PASSWORD);
    let products = shop.call("products_list", json!({})).unwrap();
    assert_eq!(products.as_array().unwrap().len(), 1);
    assert_eq!(products[0]["name"], "Committed");
}

#[test]
fn completed_setup_recovers_an_interrupted_pos_write() {
    let mut shop = Shop::new();
    shop.product("Committed", &[("Standard", "2.85")]);
    assert_hot_journal_recovers(&mut shop);
}

#[test]
fn aborted_healthy_restore_recovers_an_interrupted_pos_write() {
    let mut shop = Shop::new();
    shop.product("Committed", &[("Standard", "2.85")]);
    let backup = tempfile::tempdir().unwrap();
    let snapshot = backup.path().join("backup.sqlite3");
    shop.backup_to(&snapshot).unwrap();
    shop.stop();
    let image = safqa::restore::build_staging(&shop.paths, &snapshot).unwrap();
    let database = db::open_existing(&shop.paths).unwrap();
    let prepared = maintenance::prepare_healthy_restore(
        &shop.paths,
        database,
        PreparedImage {
            path: image.path(),
            identity: image.identity(),
            sha256: image.sha256(),
        },
    )
    .unwrap_or_else(|error| panic!("prepare healthy restore: {}", error.error));
    drop(prepared);
    shop.start();
    assert_eq!(state(&mut shop), "ready");
    assert!(
        fs::read_dir(&shop.paths.recovery)
            .unwrap()
            .any(|entry| entry.unwrap().path().join("aborted.json").is_file())
    );
    assert_hot_journal_recovers(&mut shop);
}

#[test]
fn unfinished_setup_with_a_sidecar_stays_in_recovery() {
    let mut shop = Shop::new();
    shop.stop();
    let operation = fs::read_dir(&shop.paths.recovery)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::remove_file(operation.join("complete.json")).unwrap();
    let journal = shop.root().join("safqa.db-journal");
    fs::write(&journal, b"unfinished").unwrap();

    shop.start();

    assert_eq!(state(&mut shop), "recovery");
    assert_eq!(fs::read(journal).unwrap(), b"unfinished");
    assert!(!operation.join("complete.json").exists());
}

#[test]
fn unpublished_fresh_preparation_is_moved_aside_and_setup_can_continue() {
    let mut shop = Shop::empty();
    let id = uuid::Uuid::new_v4();
    let scratch = shop.paths.recovery.join(format!(".preparing-{id}"));
    fs::create_dir_all(&scratch).unwrap();
    fs::write(scratch.join("manifest.json.pending"), b"{").unwrap();

    shop.restart();

    assert_eq!(state(&mut shop), "first_run");
    assert!(!scratch.exists());
    let kept = shop
        .paths
        .staging
        .join(format!("abandoned-preparation-{id}"));
    assert_eq!(fs::read(kept.join("manifest.json.pending")).unwrap(), b"{");
    shop.call("setup_create", setup_input()).unwrap();
    assert_eq!(state(&mut shop), "ready");
}

#[test]
fn interrupted_complete_receipt_is_rewritten_from_published_evidence() {
    let mut shop = Shop::new();
    let before = shop.call("app_status", json!({})).unwrap();
    shop.stop();
    let operation = fs::read_dir(&shop.paths.recovery)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let complete = operation.join("complete.json");
    let pending = operation.join("complete.json.pending");
    fs::remove_file(&complete).unwrap();
    fs::write(&pending, b"{").unwrap();

    shop.start();

    assert_eq!(shop.call("app_status", json!({})).unwrap(), before);
    assert!(complete.is_file());
    assert!(!pending.exists());
}

#[test]
fn a_final_receipt_and_its_pending_file_are_a_recovery_conflict() {
    let mut shop = Shop::new();
    shop.stop();
    let operation = fs::read_dir(&shop.paths.recovery)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let complete = fs::read(operation.join("complete.json")).unwrap();
    let pending = operation.join("complete.json.pending");
    fs::write(&pending, b"{").unwrap();

    shop.start();

    assert_eq!(state(&mut shop), "recovery");
    assert_eq!(fs::read(operation.join("complete.json")).unwrap(), complete);
    assert_eq!(fs::read(pending).unwrap(), b"{");
}
