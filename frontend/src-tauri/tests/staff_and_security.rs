//! Staff management, sessions, password rules and limits, idle lock, recovery code, settings, and audit.

mod common;

use argon2::{Algorithm, Argon2, Params, Version, password_hash::PasswordHasher};
use base64::{Engine, engine::general_purpose::STANDARD};
use common::{OWNER, OWNER_PASSWORD, Shop, cancel_input, wait_for};
use pbkdf2::pbkdf2_hmac;
use rusqlite::Connection;
use safqa::password::{
    HashKind, Verification, hash_password, supported_usable_hash, verify_password,
};
use serde_json::{Value, json};
use sha2::Sha256;
use std::time::{Duration, Instant};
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

const START: &str = "2026-11-22T06:00:00.000000Z";

fn owner_now(shop: &mut Shop) -> Value {
    let users = shop.call("users_list", json!({})).expect("users_list");
    users
        .as_array()
        .expect("a list of users")
        .iter()
        .find(|user| user["username"] == OWNER)
        .expect("the owner is in the list")
        .clone()
}

fn owner_id(shop: &mut Shop) -> i64 {
    owner_now(shop)["id"].as_i64().expect("user id")
}

fn details(entry: &Value) -> Value {
    serde_json::from_str(entry["details"].as_str().expect("details text")).expect("details JSON")
}

fn audit(shop: &mut Shop, action: &str, entity_type: &str) -> Vec<Value> {
    shop.rows(
        "audit_list",
        json!({"action": action, "entity_type": entity_type}),
    )
    .unwrap()
    .as_array()
    .unwrap()
    .clone()
}

fn sql(shop: &Shop, statement: &str) {
    Connection::open(&shop.paths.database)
        .expect("open the shop database")
        .execute_batch(statement)
        .expect("sql");
}

fn recovery_hash(shop: &Shop) -> Option<String> {
    Connection::open(&shop.paths.database)
        .unwrap()
        .query_row("SELECT code_hash FROM recovery_codes", [], |row| row.get(0))
        .ok()
}

fn code_shape(code: &str) -> bool {
    let groups: Vec<&str> = code.split('-').collect();
    groups.len() == 4
        && groups.iter().all(|group| {
            group.len() == 4
                && group
                    .chars()
                    .all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c))
        })
}

fn keys_and_values(settings: &Value) -> Vec<(String, String)> {
    settings
        .as_array()
        .expect("a list of settings")
        .iter()
        .map(|setting| {
            (
                setting["key"].as_str().expect("key").to_owned(),
                setting["value"].as_str().expect("value").to_owned(),
            )
        })
        .collect()
}

// ---------------------------------------------------------------- staff and sessions

#[test]
fn the_owner_cannot_switch_themself_off() {
    let mut shop = Shop::new();
    let me = owner_id(&mut shop);

    let (code, _details) = shop.call_err("user_update", json!({"id": me, "is_active": false}));

    assert_eq!(code, "self_deactivation");
    assert_eq!(owner_now(&mut shop)["is_active"], true);
}

#[test]
fn the_only_owner_cannot_become_a_cashier() {
    let mut shop = Shop::new();
    let me = owner_id(&mut shop);

    let (code, _details) = shop.call_err("user_update", json!({"id": me, "role": "user"}));

    assert_eq!(code, "last_admin");
    assert_eq!(owner_now(&mut shop)["role"], "admin");
}

#[test]
fn a_cashiers_old_password_stops_working_after_an_owner_reset() {
    let mut shop = Shop::new();
    let owner = owner_id(&mut shop);
    shop.add_cashier("sara");
    let users = shop.call("users_list", json!({})).unwrap();
    let sara = users
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["username"] == "sara")
        .unwrap();
    let id = sara["id"].as_i64().unwrap();
    assert_eq!(sara["must_change_password"], false);

    let reset = shop
        .call(
            "auth_reset_password",
            json!({"user_id": id, "new_password": "morning9"}),
        )
        .unwrap();
    assert_eq!(
        reset,
        json!({
            "user": {"id": id, "username": "sara", "role": "user", "is_active": true,
                     "must_change_password": true, "is_admin": false},
            "reauthenticate": false
        })
    );

    shop.restart();
    assert_eq!(shop.call_err("auth_me", json!({})).0, "unauthenticated");
    assert_eq!(
        shop.call_err(
            "auth_login",
            json!({"username": "sara", "password": "password2"})
        )
        .0,
        "invalid_credentials"
    );
    shop.login("sara", "morning9");
    let session = shop.session().unwrap();
    assert_eq!(
        shop.call("auth_me", json!({})).unwrap(),
        json!({
            "session_id": session, "user": reset["user"], "locked": false
        })
    );
    assert_eq!(
        shop.call_err("products_list", json!({})).0,
        "must_change_password"
    );
    assert_eq!(shop.call("auth_logout", json!({})).unwrap(), Value::Null);
    assert_eq!(shop.call_err("auth_me", json!({})).0, "unauthenticated");

    shop.set_session(None);
    shop.login(OWNER, OWNER_PASSWORD);
    let audit = shop
        .rows(
            "audit_list",
            json!({"action": "update", "entity_type": "user", "limit": 1}),
        )
        .unwrap();
    assert_eq!(audit.as_array().unwrap().len(), 1);
    assert_eq!(audit[0]["user"], owner);
    assert_eq!(audit[0]["entity_id"], id);
    assert_eq!(audit[0]["entity_label"], "sara");
    assert_eq!(audit[0]["username"], OWNER);
    assert_eq!(details(&audit[0]), json!({"password_reset": true}));
}

#[test]
fn a_cashier_cannot_manage_staff_or_read_audit_and_a_disabled_cashier_stays_locked_out() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "2.00")])[0];
    shop.add_cashier("rana");
    let users = shop.call("users_list", json!({})).unwrap();
    let rana = users
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["username"] == "rana")
        .unwrap();
    let id = rana["id"].as_i64().unwrap();
    let create_rana = json!({"username": "rana", "password": "password3", "role": "user"});
    assert_eq!(
        shop.call_err("user_create", create_rana).0,
        "username_taken"
    );

    shop.login("rana", "password2");
    let sold = shop.sell(&[(tea, 2, "2.00")], "4.00", "card", None);
    let deactivate = json!({"id": id, "is_active": false});
    assert_eq!(shop.call_err("users_list", json!({})).0, "forbidden");
    assert_eq!(
        shop.call_err("user_update", json!({"id": id, "role": "admin"}))
            .0,
        "forbidden"
    );
    assert_eq!(shop.call_err("audit_list", json!({})).0, "forbidden");
    assert_eq!(
        shop.call_err("user_update", deactivate.clone()).0,
        "forbidden"
    );
    assert_eq!(
        shop.call_err(
            "auth_reset_password",
            json!({"user_id": id, "new_password": "morning9"})
        )
        .0,
        "forbidden"
    );

    shop.login(OWNER, OWNER_PASSWORD);
    let mut disabled = rana.clone();
    disabled["is_active"] = json!(false);
    assert_eq!(shop.call("user_update", deactivate).unwrap(), disabled);

    shop.restart();
    assert_eq!(
        shop.call_err(
            "auth_login",
            json!({"username": "rana", "password": "password2"})
        )
        .0,
        "invalid_credentials"
    );
    shop.login(OWNER, OWNER_PASSWORD);
    let after = shop.call("users_list", json!({})).unwrap();
    assert_eq!(after.as_array().unwrap().len(), 2);
    assert_eq!(
        after
            .as_array()
            .unwrap()
            .iter()
            .find(|user| user["id"] == id),
        Some(&disabled)
    );

    // docs/level-understanding.md — "Manage cashiers": her old sale keeps her name, in the history
    // and on its receipt, after she is switched off and the app restarts.
    let sales = shop.rows("sales_list", json!({})).unwrap();
    assert_eq!(sales[0]["created_by_username"], "rana");
    let receipt = shop
        .document(json!({"kind": "receipt", "id": sold["sale"]["id"]}))
        .unwrap();
    assert!(
        receipt.to_string().contains("rana"),
        "the receipt keeps the cashier's name: {receipt}"
    );
}

#[cfg(feature = "desktop")]
#[test]
fn queued_owner_work_loses_authority_after_the_session_rotates() {
    use safqa::{
        data_root,
        db::Paths,
        dispatch,
        dto::{AppStatus, Empty},
        migrations::SCHEMA_VERSION,
        state::{AppState, Gate, Store},
    };

    let folder = tempfile::tempdir().unwrap();
    let override_dir = folder.path().join("test-shop");
    let app_local = folder.path().join("default-shop");
    let root = data_root(
        Some(override_dir.clone().into_os_string()),
        app_local.clone(),
    );
    let expected_root = if cfg!(debug_assertions) {
        override_dir
    } else {
        app_local
    };
    assert_eq!(root, expected_root);
    let paths = Paths::app_local(root);
    let state = AppState::new(Store::startup(paths.clone()));

    tauri::async_runtime::block_on(async {
        let setup = serde_json::from_value(common::setup_input()).unwrap();
        let created = state.setup_create(setup).await.unwrap();
        assert!(!created.recovery_code.is_empty());
        let ready = created.status;
        assert!(matches!(
            &ready,
            AppStatus::Ready {
                schema_version: SCHEMA_VERSION,
                ..
            }
        ));
        assert_eq!(
            serde_json::to_value(state.status(Empty {}).unwrap()).unwrap(),
            serde_json::to_value(ready).unwrap()
        );
        let owner = state
            .blocking(|store| {
                dispatch::execute(
                    store,
                    "auth_login",
                    json!({"input": {"username": OWNER, "password": OWNER_PASSWORD}}),
                )
            })
            .await
            .unwrap();
        let old = owner["session_id"].as_str().unwrap().to_owned();
        let generation = state
            .blocking({
                let old = old.clone();
                move |store| store.generation(&old)
            })
            .await
            .unwrap();
        let changed = state
            .blocking(move |store| {
                dispatch::execute(
                    store,
                    "auth_change_password",
                    json!({"request": {
                        "session_id": old,
                        "input": {"current": OWNER_PASSWORD, "new_password": "morning9"}
                    }}),
                )
            })
            .await
            .unwrap();
        assert_eq!(changed["user"]["username"], OWNER);
        let stale = state
            .authenticated(generation, Gate::Admin, move |store, _| {
                dispatch::execute(
                    store,
                    "settings_save",
                    json!({"request": {
                        "session_id": changed["session_id"],
                        "input": {"values": {"shop_name": "Should never be saved"}}
                    }}),
                )
            })
            .await
            .unwrap_err();
        assert_eq!(stale.code, "stale_session");
    });
    drop(state);

    let mut reopened = Store::startup(paths);
    let session = dispatch::execute(
        &mut reopened,
        "auth_login",
        json!({
            "input": {"username": OWNER, "password": "morning9"}
        }),
    )
    .unwrap();
    let settings = dispatch::execute(
        &mut reopened,
        "settings_get",
        json!({
            "request": {"session_id": session["session_id"], "input": {}}
        }),
    )
    .unwrap();
    assert_eq!(
        settings
            .as_array()
            .unwrap()
            .iter()
            .find(|setting| setting["key"] == "shop_name")
            .unwrap()["value"],
        "Test"
    );
}

#[test]
fn a_session_whose_user_is_deactivated_or_missing_a_profile_is_retired_so_another_user_can_sign_in()
{
    for statement in [
        "UPDATE users SET is_active=0 WHERE username='sara'",
        "DELETE FROM user_profiles WHERE user_id=(SELECT id FROM users WHERE username='sara')",
    ] {
        let mut shop = Shop::new();
        shop.add_cashier("sara");
        shop.login("sara", "password2");
        sql(&shop, statement);

        assert_eq!(
            shop.call("products_list", json!({})),
            Err("unauthenticated".to_string())
        );

        shop.set_session(None);
        let signed_in = shop
            .call(
                "auth_login",
                json!({"username": OWNER, "password": OWNER_PASSWORD}),
            )
            .expect("the owner can sign in");
        assert_eq!(signed_in["user"]["username"], OWNER);
    }
}

#[test]
fn a_request_from_an_old_session_does_not_end_the_current_one() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    let current = shop.session();
    sql(&shop, "UPDATE users SET is_active=0 WHERE username='sara'");

    shop.set_session(Some(Uuid::new_v4().to_string()));
    assert_eq!(
        shop.call("products_list", json!({})),
        Err("stale_session".to_string())
    );
    shop.set_session(None);
    assert_eq!(
        shop.call(
            "auth_login",
            json!({"username": OWNER, "password": OWNER_PASSWORD})
        ),
        Err("already_authenticated".to_string())
    );

    sql(&shop, "UPDATE users SET is_active=1 WHERE username='sara'");
    shop.set_session(current);
    shop.call("products_list", json!({}))
        .expect("the current session still works");
}

// ---------------------------------------------------------------- passwords and hash limits

#[test]
fn changing_password_gives_a_new_session_and_ends_the_old_one() {
    let mut shop = Shop::new();
    let old_session = shop.session().expect("logged in");

    assert_eq!(
        shop.call_err(
            "auth_change_password",
            json!({"current": "wrongpass", "new_password": "password9"})
        )
        .0,
        "invalid_credentials"
    );
    assert_eq!(
        shop.call_err(
            "auth_change_password",
            json!({"current": "password1", "new_password": "short"})
        )
        .0,
        "validation"
    );

    let changed: Value = shop
        .call(
            "auth_change_password",
            json!({"current": "password1", "new_password": "password9"}),
        )
        .expect("change password");
    let new_session = changed["session_id"]
        .as_str()
        .expect("session id")
        .to_owned();
    assert_ne!(new_session, old_session);

    shop.set_session(Some(old_session));
    assert_eq!(
        shop.call("settings_get", json!({})),
        Err("stale_session".to_string())
    );

    shop.set_session(Some(new_session.clone()));
    assert!(shop.call("settings_get", json!({})).is_ok());
    let me = shop.call("auth_me", json!({})).expect("auth_me");
    assert_eq!(me["session_id"], new_session);
    let audit = shop
        .rows(
            "audit_list",
            json!({"action": "update", "entity_type": "user", "limit": 1}),
        )
        .expect("password change audit");
    assert_eq!(audit[0]["entity_label"], OWNER);
}

#[test]
fn a_forced_password_change_needs_a_different_password() {
    let mut shop = Shop::new();
    let sara = shop
        .call(
            "user_create",
            json!({"username": "sara", "password": "password1", "role": "user"}),
        )
        .unwrap();
    shop.login("sara", "password1");
    assert_eq!(
        shop.call(
            "auth_change_password",
            json!({"current": "password1", "new_password": "password1"})
        ),
        Err("same_password".into())
    );
    assert_eq!(
        shop.call("auth_me", json!({})).unwrap()["user"]["must_change_password"],
        true
    );
    let changed = shop
        .call(
            "auth_change_password",
            json!({"current": "password1", "new_password": "password2"}),
        )
        .unwrap();
    assert_eq!(changed["locked"], false);
    shop.set_session(Some(changed["session_id"].as_str().unwrap().into()));

    shop.login(OWNER, OWNER_PASSWORD);
    shop.call(
        "auth_reset_password",
        json!({"user_id": sara["id"], "new_password": "temporary1"}),
    )
    .unwrap();
    shop.login("sara", "temporary1");
    assert_eq!(
        shop.call(
            "auth_change_password",
            json!({"current": "temporary1", "new_password": "temporary1"})
        ),
        Err("same_password".into())
    );
}

#[test]
fn an_old_owner_password_is_updated_at_sign_in_even_while_the_daily_copy_fails() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    shop.product("Tea", &[("Cup", "1.50")]);
    let daily = shop.paths.backups.join("daily");
    wait_for(|| std::fs::rename(&daily, shop.paths.backups.join("moved")).is_ok());
    std::fs::write(&daily, b"not a folder").unwrap();

    let mut digest = [0u8; 32];
    pbkdf2_hmac::<Sha256>(OWNER_PASSWORD.as_bytes(), b"oldSalt", 1000, &mut digest);
    let legacy = format!("pbkdf2_sha256$1000$oldSalt${}", STANDARD.encode(digest));
    let database = Connection::open(&shop.paths.database).unwrap();
    database
        .execute(
            "UPDATE users SET password_hash=?1 WHERE username=?2",
            (&legacy, OWNER),
        )
        .unwrap();

    shop.freeze_clock("2026-11-23T06:00:00.000000Z");
    shop.login(OWNER, OWNER_PASSWORD);
    let hash: String = database
        .query_row(
            "SELECT password_hash FROM users WHERE username=?1",
            [OWNER],
            |row| row.get(0),
        )
        .unwrap();
    assert_ne!(hash, legacy);
    assert_eq!(
        shop.call("failure_log_list", json!({})).unwrap()[0]["kind"],
        "daily_backup_failed"
    );
    assert_eq!(shop.backup_failures().len(), 1);
    shop.login(OWNER, OWNER_PASSWORD);
}

const HASH_PASSWORD: &str = "password1";

const REFUSED_HASH: Verification = Verification {
    verified: false,
    hash_kind: None,
    needs_rehash: false,
};

fn argon2_hash(m: u32, t: u32, p: u32) -> String {
    let params = Params::new(m, t, p, Some(32)).expect("test costs");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(HASH_PASSWORD.as_bytes())
        .expect("hash")
        .to_string()
}

fn django_hash(iterations: u32) -> String {
    let mut digest = [0u8; 32];
    pbkdf2_hmac::<Sha256>(HASH_PASSWORD.as_bytes(), b"testSalt", iterations, &mut digest);
    format!(
        "pbkdf2_sha256${iterations}$testSalt${}",
        STANDARD.encode(digest)
    )
}

#[test]
fn password_hashes_above_cost_limits_are_refused_without_doing_the_work() {
    let fake_argon = |params: &str| {
        format!(
            "$argon2id$v=19${params}$c29tZXNhbHRzb21lc2FsdA$\
             AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
        )
    };
    let above_ceiling = [
        argon2_hash(262_145, 1, 1),
        argon2_hash(64, 11, 1),
        argon2_hash(128, 1, 9),
        django_hash(2_000_001),
    ];
    for encoded in above_ceiling {
        assert_eq!(verify_password(HASH_PASSWORD, &encoded), REFUSED_HASH);
        assert!(!supported_usable_hash(&encoded));
    }

    let started = Instant::now();
    for encoded in [
        fake_argon("m=4294967295,t=1,p=1"),
        fake_argon("m=64,t=4294967295,p=1"),
        format!(
            "pbkdf2_sha256$4294967295$testSalt${}",
            STANDARD.encode([0; 32])
        ),
    ] {
        assert_eq!(verify_password(HASH_PASSWORD, &encoded), REFUSED_HASH);
        assert!(!supported_usable_hash(&encoded));
    }
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn password_hashes_within_cost_limits_verify_and_flag_legacy_hashes_for_rehash() {
    let own = hash_password(HASH_PASSWORD).expect("hash");
    assert_eq!(
        verify_password(HASH_PASSWORD, &own),
        Verification {
            verified: true,
            hash_kind: Some(HashKind::Argon2),
            needs_rehash: false,
        }
    );

    for encoded in [
        argon2_hash(262_144, 1, 1),
        argon2_hash(64, 10, 1),
        argon2_hash(64, 1, 8),
    ] {
        let checked = verify_password(HASH_PASSWORD, &encoded);
        assert!(checked.verified);
        assert_eq!(checked.hash_kind, Some(HashKind::Argon2));
        assert!(supported_usable_hash(&encoded));
    }

    for iterations in [1_500_000, 2_000_000] {
        assert_eq!(
            verify_password(HASH_PASSWORD, &django_hash(iterations)),
            Verification {
                verified: true,
                hash_kind: Some(HashKind::DjangoPbkdf2Sha256),
                needs_rehash: true,
            }
        );
    }
}

// ---------------------------------------------------------------- idle lock

#[test]
fn an_idle_session_locks_in_the_backend_and_only_the_same_password_unlocks_it() {
    let mut shop = Shop::new();
    shop.freeze_clock(START);
    shop.call(
        "settings_save",
        json!({"values": {"idle_lock_minutes": "5"}}),
    )
    .unwrap();
    let session = shop.session().unwrap();

    shop.idle_clock("2026-11-22T06:04:59.000000Z");
    shop.call("products_list", json!({})).unwrap();
    shop.idle_clock("2026-11-22T06:09:58.000000Z");
    shop.call("auth_activity", json!({})).unwrap();
    shop.idle_clock("2026-11-22T06:14:58.000000Z");
    for command in [
        "products_list",
        "settings_get",
        "auth_activity",
        "audit_list",
    ] {
        assert_eq!(
            shop.call(command, json!({})),
            Err("session_locked".into()),
            "{command}"
        );
    }
    let tea = json!({"id": null, "name": "Tea", "category": "", "is_active": true,
        "variants": [{"id": null, "name": "Cup", "price": "1.00", "is_active": true}]});
    assert_eq!(
        shop.call("product_save", tea.clone()),
        Err("session_locked".into())
    );
    shop.idle_clock(START);
    assert_eq!(
        shop.call("products_list", json!({})),
        Err("session_locked".into())
    );

    let me = shop.call("auth_me", json!({})).unwrap();
    assert_eq!(me["locked"], true);
    assert_eq!(me["session_id"], session);
    assert_eq!(
        shop.call("auth_unlock", json!({"password": "wrong-password"})),
        Err("invalid_credentials".into())
    );
    assert_eq!(
        shop.call("products_list", json!({})),
        Err("session_locked".into())
    );
    let unlocked = shop
        .call("auth_unlock", json!({"password": OWNER_PASSWORD}))
        .unwrap();
    assert_eq!(unlocked["locked"], false);
    assert_eq!(unlocked["session_id"], session);
    assert_eq!(unlocked["user"]["username"], OWNER);
    shop.call("product_save", tea).unwrap();
    assert_eq!(shop.call("auth_me", json!({})).unwrap()["locked"], false);
}

#[test]
fn the_default_idle_time_is_ten_minutes_and_a_reading_does_not_count_as_activity() {
    let mut shop = Shop::new();
    shop.freeze_clock(START);
    assert_eq!(
        shop.call(
            "auth_login",
            json!({"username": OWNER, "password": OWNER_PASSWORD})
        ),
        Err("already_authenticated".into())
    );
    assert_eq!(shop.call("auth_me", json!({})).unwrap()["locked"], false);
    shop.idle_clock("2026-11-22T06:09:59.000000Z");
    assert_eq!(shop.call("auth_me", json!({})).unwrap()["locked"], false);
    shop.idle_clock("2026-11-22T06:10:00.000000Z");
    assert_eq!(shop.call("auth_me", json!({})).unwrap()["locked"], true);
    assert_eq!(
        shop.call("auth_activity", json!({})),
        Err("session_locked".into())
    );
}

#[test]
fn a_locked_till_can_be_handed_to_someone_else_and_lock_now_works() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    shop.call("auth_lock", json!({})).unwrap();
    shop.call("auth_lock", json!({})).unwrap();
    assert_eq!(
        shop.call("users_list", json!({})),
        Err("session_locked".into())
    );
    assert_eq!(
        shop.call("auth_unlock", json!({"password": "password2"})),
        Err("invalid_credentials".into())
    );
    shop.call("auth_logout", json!({})).unwrap();
    shop.set_session(None);
    shop.login("sara", "password2");
    shop.call("products_list", json!({})).unwrap();
    assert_eq!(
        shop.call("auth_unlock", json!({"password": OWNER_PASSWORD})),
        Err("invalid_credentials".into())
    );
}

#[test]
fn the_idle_time_setting_takes_whole_minutes_from_one_to_sixty_or_zero_for_off() {
    let mut shop = Shop::new();
    for bad in ["00", "61", "", "ten", "1.5", "-1", "-5", "05"] {
        assert_eq!(
            shop.call(
                "settings_save",
                json!({"values": {"idle_lock_minutes": bad}})
            ),
            Err("validation".into()),
            "{bad:?}"
        );
    }
    for good in ["1", "60", "0", "10"] {
        let saved = shop
            .call(
                "settings_save",
                json!({"values": {"idle_lock_minutes": good}}),
            )
            .unwrap();
        let value = saved
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["key"] == "idle_lock_minutes")
            .unwrap()["value"]
            .clone();
        assert_eq!(value, good);
    }
}

#[test]
fn with_the_automatic_lock_off_an_idle_till_stays_open_but_can_still_be_locked() {
    let mut shop = Shop::new();
    shop.freeze_clock(START);
    shop.call(
        "settings_save",
        json!({"values": {"idle_lock_minutes": "0"}}),
    )
    .unwrap();

    shop.idle_clock("2026-11-23T06:00:00.000000Z");
    assert_eq!(shop.call("auth_me", json!({})).unwrap()["locked"], false);
    shop.call("products_list", json!({})).unwrap();

    shop.call("auth_lock", json!({})).unwrap();
    assert_eq!(shop.call("auth_me", json!({})).unwrap()["locked"], true);
    assert_eq!(
        shop.call("products_list", json!({})),
        Err("session_locked".into())
    );
    let unlocked = shop
        .call("auth_unlock", json!({"password": OWNER_PASSWORD}))
        .unwrap();
    assert_eq!(unlocked["locked"], false);
    shop.call("products_list", json!({})).unwrap();
}

// ---------------------------------------------------------------- recovery code

#[test]
fn setup_shows_a_recovery_code_that_is_stored_only_as_a_hash() {
    let mut shop = Shop::empty();
    let ready = shop.call("setup_create", common::setup_input()).unwrap();
    assert_eq!(ready["state"], "ready");
    let code = ready["recovery_code"].as_str().unwrap().to_string();
    assert!(code_shape(&code), "{code}");
    assert_eq!(
        shop.call("app_status", json!({})).unwrap()["dataset_epoch"],
        ready["dataset_epoch"]
    );
    let hash = recovery_hash(&shop).unwrap();
    assert!(hash.starts_with("$argon2id$"));
    assert!(!hash.contains(&code) && !hash.contains(&code.replace('-', "")));
    let bytes = std::fs::read(&shop.paths.database).unwrap();
    let plain = code.replace('-', "");
    assert!(
        !bytes.windows(plain.len()).any(|w| w == plain.as_bytes()),
        "the code is not in the file"
    );

    shop.login(OWNER, OWNER_PASSWORD);
    let status = shop.call("recovery_code_get", json!({})).unwrap();
    assert_eq!(status["username"], OWNER);
    assert!(status["created_at"].is_string());
    assert_eq!(status["works"], true);
    // The code itself is shown once, at setup; it can never be read back.
    assert!(status.get("recovery_code").is_none(), "{status}");
}

#[test]
fn forgot_owner_password_resets_with_the_code_once_and_gives_a_fresh_code() {
    let mut shop = Shop::new();
    let code = shop.recovery_code().to_string();
    shop.logout();
    assert_eq!(
        shop.call(
            "auth_recover",
            json!({"recovery_code": "0000-0000-0000-0000", "new_password": "brandnew1"})
        ),
        Err("invalid_recovery_code".into())
    );
    assert_eq!(
        shop.call(
            "auth_recover",
            json!({"recovery_code": code, "new_password": "short"})
        ),
        Err("validation".into())
    );
    let typed = format!(" {} ", code.replace('-', "").to_lowercase());
    let recovered = shop
        .call(
            "auth_recover",
            json!({"recovery_code": typed, "new_password": "brandnew1"}),
        )
        .unwrap();
    assert_eq!(recovered["username"], OWNER);
    let fresh = recovered["recovery_code"].as_str().unwrap().to_string();
    assert!(code_shape(&fresh));
    assert_ne!(fresh, code);

    assert_eq!(
        shop.call(
            "auth_login",
            json!({"username": OWNER, "password": OWNER_PASSWORD})
        ),
        Err("invalid_credentials".into())
    );
    shop.login(OWNER, "brandnew1");
    assert_eq!(
        shop.call("auth_me", json!({})).unwrap()["user"]["must_change_password"],
        false
    );
    let rows = audit(&mut shop, "update", "user");
    let entry = rows
        .iter()
        .find(|row| details(row)["password_recovered"] == true)
        .expect("the reset is audited");
    assert_eq!(entry["username"], OWNER);
    for row in shop
        .rows("audit_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
    {
        let text = row["details"].as_str().unwrap();
        assert!(!text.contains(&code) && !text.contains(&fresh));
    }

    shop.logout();
    assert_eq!(
        shop.call(
            "auth_recover",
            json!({"recovery_code": code, "new_password": "brandnew2"})
        ),
        Err("invalid_recovery_code".into())
    );
    shop.call(
        "auth_recover",
        json!({"recovery_code": fresh, "new_password": "brandnew2"}),
    )
    .unwrap();
    shop.login(OWNER, "brandnew2");
}

#[test]
fn recovery_ends_the_owners_locked_session() {
    let mut shop = Shop::new();
    let code = shop.recovery_code().to_string();
    shop.call("auth_lock", json!({})).unwrap();
    shop.call(
        "auth_recover",
        json!({"recovery_code": code, "new_password": "brandnew1"}),
    )
    .unwrap();
    assert_eq!(
        shop.call("products_list", json!({})),
        Err("unauthenticated".into())
    );
    shop.set_session(None);
    shop.login(OWNER, "brandnew1");
}

#[test]
fn wrong_recovery_codes_are_slowed_down() {
    let mut shop = Shop::new();
    shop.freeze_clock(START);
    let code = shop.recovery_code().to_string();
    shop.logout();
    let attempt = |shop: &mut Shop, code: &str| {
        shop.run(
            "auth_recover",
            json!({"recovery_code": code, "new_password": "brandnew1"}),
        )
    };
    for _ in 0..3 {
        assert_eq!(
            attempt(&mut shop, "AAAA-AAAA-AAAA-AAAA").unwrap_err().code,
            "invalid_recovery_code"
        );
    }
    let slowed = attempt(&mut shop, &code).unwrap_err();
    assert_eq!(slowed.code, "too_many_attempts");
    assert_eq!(slowed.details, Some(json!({"retry_after_seconds": 30})));
    shop.idle_clock("2026-11-22T06:00:20.000000Z");
    assert_eq!(
        attempt(&mut shop, &code).unwrap_err().details,
        Some(json!({"retry_after_seconds": 10}))
    );
    shop.idle_clock("2026-11-22T06:00:30.000000Z");
    assert_eq!(
        attempt(&mut shop, "AAAA-AAAA-AAAA-AAAA").unwrap_err().code,
        "invalid_recovery_code"
    );
    assert_eq!(
        attempt(&mut shop, &code).unwrap_err().details,
        Some(json!({"retry_after_seconds": 60}))
    );
    shop.restart();
    assert_eq!(
        attempt(&mut shop, &code).unwrap_err().code,
        "too_many_attempts"
    );
    shop.idle_clock("2026-11-22T06:01:30.000000Z");
    let fresh = attempt(&mut shop, &code).unwrap()["recovery_code"]
        .as_str()
        .unwrap()
        .to_string();
    for _ in 0..3 {
        assert_eq!(
            attempt(&mut shop, "AAAA-AAAA-AAAA-AAAA").unwrap_err().code,
            "invalid_recovery_code"
        );
    }
    assert_eq!(
        attempt(&mut shop, &fresh).unwrap_err().code,
        "too_many_attempts"
    );
}

#[test]
fn the_owner_can_make_a_new_code_in_settings_which_replaces_the_old_one() {
    let mut shop = Shop::new();
    let old = shop.recovery_code().to_string();
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    assert_eq!(
        shop.call("recovery_code_get", json!({})),
        Err("forbidden".into())
    );
    assert_eq!(
        shop.call("recovery_code_create", json!({"password": "password2"})),
        Err("forbidden".into())
    );
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call(
            "recovery_code_create",
            json!({"password": "wrong-password"})
        ),
        Err("invalid_credentials".into())
    );
    let made = shop
        .call("recovery_code_create", json!({"password": OWNER_PASSWORD}))
        .unwrap();
    let new = made["recovery_code"].as_str().unwrap().to_string();
    assert!(code_shape(&new));
    assert_eq!(made["username"], OWNER);
    assert_eq!(
        shop.call("recovery_code_get", json!({})).unwrap()["created_at"],
        made["created_at"]
    );
    let rows = audit(&mut shop, "update", "user");
    assert!(
        rows.iter()
            .any(|row| details(row) == json!({"recovery_code_created": true}))
    );
    shop.logout();
    assert_eq!(
        shop.call(
            "auth_recover",
            json!({"recovery_code": old, "new_password": "brandnew1"})
        ),
        Err("invalid_recovery_code".into())
    );
    shop.call(
        "auth_recover",
        json!({"recovery_code": new, "new_password": "brandnew1"}),
    )
    .unwrap();
}

#[test]
fn a_shop_without_a_code_keeps_working_and_a_code_of_a_former_owner_is_refused() {
    let mut shop = Shop::new();
    sql(&shop, "DELETE FROM recovery_codes");
    assert_eq!(
        shop.call("recovery_code_get", json!({})).unwrap(),
        json!({"created_at": null, "username": null, "works": false})
    );
    shop.logout();
    assert_eq!(
        shop.call(
            "auth_recover",
            json!({"recovery_code": "AAAA-AAAA-AAAA-AAAA", "new_password": "brandnew1"})
        ),
        Err("recovery_unavailable".into())
    );
    shop.login(OWNER, OWNER_PASSWORD);
    let code = shop
        .call("recovery_code_create", json!({"password": OWNER_PASSWORD}))
        .unwrap()["recovery_code"]
        .as_str()
        .unwrap()
        .to_string();
    shop.logout();
    sql(&shop, "UPDATE users SET is_active=0 WHERE username='owner'");
    assert_eq!(
        shop.call(
            "auth_recover",
            json!({"recovery_code": code, "new_password": "brandnew1"})
        ),
        Err("recovery_unavailable".into())
    );
}

/// A second owner, "owner2", who signed in once and chose their own password. Leaves the
/// first owner signed in.
fn add_second_owner(shop: &mut Shop) -> i64 {
    shop.call(
        "user_create",
        json!({"username": "owner2", "password": "init_pass1", "role": "admin"}),
    )
    .expect("create owner2");
    shop.login("owner2", "init_pass1");
    let changed = shop
        .call(
            "auth_change_password",
            json!({"current": "init_pass1", "new_password": "owner2_pass1"}),
        )
        .expect("owner2 chooses a password");
    shop.set_session(Some(changed["session_id"].as_str().unwrap().to_owned()));
    shop.login(OWNER, OWNER_PASSWORD);
    user_id_by_name(shop, "owner2")
}

fn recover_with(shop: &mut Shop, code: &str) -> Result<Value, String> {
    shop.call(
        "auth_recover",
        json!({"recovery_code": code, "new_password": "brandnew1"}),
    )
}

#[test]
fn a_code_made_by_an_active_owner_is_shown_as_working() {
    let mut shop = Shop::new();
    let status = shop.call("recovery_code_get", json!({})).unwrap();
    assert_eq!(status["works"], true);
    assert_eq!(status["username"], OWNER);

    // Another owner looking at Settings sees the same thing while the maker is still an owner.
    add_second_owner(&mut shop);
    shop.login("owner2", "owner2_pass1");
    let status = shop.call("recovery_code_get", json!({})).unwrap();
    assert_eq!(status["works"], true);
    assert_eq!(status["username"], OWNER);
}

#[test]
fn a_code_made_by_an_owner_who_was_turned_off_is_shown_as_not_working() {
    let mut shop = Shop::new();
    let code = shop.recovery_code().to_string();
    let first_owner = owner_id(&mut shop);
    add_second_owner(&mut shop);
    shop.login("owner2", "owner2_pass1");
    shop.call("user_update", json!({"id": first_owner, "is_active": false}))
        .expect("owner2 turns the first owner off");

    let status = shop.call("recovery_code_get", json!({})).unwrap();
    assert_eq!(status["works"], false);
    // The status still says whose code it is and when it was made.
    assert_eq!(status["username"], OWNER);
    assert!(status["created_at"].is_string());
    shop.logout();
    assert_eq!(
        recover_with(&mut shop, &code),
        Err("recovery_unavailable".into())
    );

    // Making a new code puts it right.
    shop.login("owner2", "owner2_pass1");
    shop.call("recovery_code_create", json!({"password": "owner2_pass1"}))
        .expect("owner2 makes a new code");
    let status = shop.call("recovery_code_get", json!({})).unwrap();
    assert_eq!(status["works"], true);
    assert_eq!(status["username"], "owner2");
}

#[test]
fn a_code_made_by_an_owner_who_became_a_cashier_is_shown_as_not_working() {
    let mut shop = Shop::new();
    let code = shop.recovery_code().to_string();
    let first_owner = owner_id(&mut shop);
    add_second_owner(&mut shop);
    shop.login("owner2", "owner2_pass1");
    shop.call("user_update", json!({"id": first_owner, "role": "user"}))
        .expect("owner2 makes the first owner a cashier");

    let status = shop.call("recovery_code_get", json!({})).unwrap();
    assert_eq!(status["works"], false);
    assert_eq!(status["username"], OWNER);
    shop.logout();
    assert_eq!(
        recover_with(&mut shop, &code),
        Err("recovery_unavailable".into())
    );
}

fn wait_seconds(error: &safqa::error::ApiError) -> i64 {
    error
        .details
        .as_ref()
        .and_then(|details| details["retry_after_seconds"].as_i64())
        .expect("retry_after_seconds")
}

#[test]
fn wrong_current_passwords_in_change_password_are_slowed_and_logged_like_sign_in() {
    let mut shop = Shop::new();
    let change = |shop: &mut Shop, current: &str| {
        shop.run(
            "auth_change_password",
            json!({"current": current, "new_password": "newpass99"}),
        )
    };
    for expected in 1..=4 {
        assert_eq!(
            change(&mut shop, "wrong").unwrap_err().code,
            "invalid_credentials"
        );
        assert_eq!(attempt_row(&shop, OWNER), Some((expected, None)));
    }
    assert_eq!(
        change(&mut shop, "wrong").unwrap_err().code,
        "invalid_credentials"
    );
    let (failed, retry_at) = attempt_row(&shop, OWNER).expect("the fifth wrong try is counted");
    assert_eq!(failed, 5);
    assert!(retry_at.is_some(), "the wait starts at the fifth wrong try");

    // During the wait even the right password is refused, and nothing changes.
    let waiting = change(&mut shop, OWNER_PASSWORD).unwrap_err();
    assert_eq!(waiting.code, "too_many_attempts");
    assert!((1..=30).contains(&wait_seconds(&waiting)));
    assert_eq!(attempt_row(&shop, OWNER).map(|(n, _)| n), Some(5));

    // Each wrong try wrote one entry, in the place where it happened; the refused one wrote none.
    let rows = audit(&mut shop, "wrong_password", "user");
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert_eq!(rows[0]["entity_id"], owner_id(&mut shop));
    assert!(rows[0]["user"].is_null());
    assert_eq!(
        details(&rows[0]),
        json!({"screen": "change_password", "failed_attempts": 5, "wait_seconds": 30})
    );
    assert_eq!(
        details(&rows[4]),
        json!({"screen": "change_password", "failed_attempts": 1})
    );

    // After the wait the right password works, clears the count, and the new password is in.
    sql(&shop, "UPDATE password_attempts SET retry_at = retry_at - 60000000");
    let changed = change(&mut shop, OWNER_PASSWORD).expect("right password after the wait");
    assert_eq!(attempt_row(&shop, OWNER), None);
    shop.set_session(Some(changed["session_id"].as_str().unwrap().to_owned()));
    shop.login(OWNER, "newpass99");
}

#[test]
fn wrong_passwords_for_a_new_recovery_code_are_slowed_and_logged_like_sign_in() {
    let mut shop = Shop::new();
    let old_hash = recovery_hash(&shop).expect("the setup code");
    let make = |shop: &mut Shop, password: &str| {
        shop.run("recovery_code_create", json!({"password": password}))
    };
    for expected in 1..=4 {
        assert_eq!(
            make(&mut shop, "wrong").unwrap_err().code,
            "invalid_credentials"
        );
        assert_eq!(attempt_row(&shop, OWNER), Some((expected, None)));
    }
    assert_eq!(
        make(&mut shop, "wrong").unwrap_err().code,
        "invalid_credentials"
    );
    assert!(attempt_row(&shop, OWNER).is_some_and(|(n, at)| n == 5 && at.is_some()));

    let waiting = make(&mut shop, OWNER_PASSWORD).unwrap_err();
    assert_eq!(waiting.code, "too_many_attempts");
    assert!((1..=30).contains(&wait_seconds(&waiting)));
    assert_eq!(
        recovery_hash(&shop).as_deref(),
        Some(old_hash.as_str()),
        "a refused try leaves the code alone"
    );

    let rows = audit(&mut shop, "wrong_password", "user");
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert_eq!(
        details(&rows[0]),
        json!({"screen": "recovery_code", "failed_attempts": 5, "wait_seconds": 30})
    );
    assert_eq!(
        details(&rows[4]),
        json!({"screen": "recovery_code", "failed_attempts": 1})
    );

    sql(&shop, "UPDATE password_attempts SET retry_at = retry_at - 60000000");
    make(&mut shop, OWNER_PASSWORD).expect("right password after the wait");
    assert_eq!(attempt_row(&shop, OWNER), None);
    assert_ne!(recovery_hash(&shop).as_deref(), Some(old_hash.as_str()));
}

#[test]
fn wrong_tries_in_change_password_and_at_sign_in_add_up_for_the_same_user() {
    let mut shop = Shop::new();
    for _ in 0..3 {
        assert_eq!(
            shop.run(
                "auth_change_password",
                json!({"current": "wrong", "new_password": "newpass99"})
            )
            .unwrap_err()
            .code,
            "invalid_credentials"
        );
    }
    shop.logout();
    for _ in 0..2 {
        assert_eq!(
            shop.run("auth_login", json!({"username": OWNER, "password": "wrong"}))
                .unwrap_err()
                .code,
            "invalid_credentials"
        );
    }
    assert_eq!(attempt_row(&shop, OWNER).map(|(n, _)| n), Some(5));
    assert_eq!(
        shop.run(
            "auth_login",
            json!({"username": OWNER, "password": OWNER_PASSWORD})
        )
        .unwrap_err()
        .code,
        "too_many_attempts"
    );
}

#[test]
fn a_right_password_at_sign_in_clears_wrong_tries_made_in_change_password() {
    let mut shop = Shop::new();
    for _ in 0..2 {
        assert_eq!(
            shop.run(
                "auth_change_password",
                json!({"current": "wrong", "new_password": "newpass99"})
            )
            .unwrap_err()
            .code,
            "invalid_credentials"
        );
    }
    assert_eq!(attempt_row(&shop, OWNER).map(|(n, _)| n), Some(2));
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(attempt_row(&shop, OWNER), None);
}

#[test]
fn a_restored_backup_brings_its_own_recovery_code() {
    let mut shop = Shop::new();
    let old = shop.recovery_code().to_string();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("before.sqlite3");
    shop.backup_to(&file).unwrap();
    let new = shop
        .call("recovery_code_create", json!({"password": OWNER_PASSWORD}))
        .unwrap()["recovery_code"]
        .as_str()
        .unwrap()
        .to_string();
    let candidate = shop.restore_prepare_from(&file).unwrap();
    shop.call(
        "restore_apply",
        json!({"candidate_id": candidate["candidate_id"], "confirm_staff_changes": true}),
    )
    .unwrap();
    shop.set_session(None);
    assert_eq!(
        shop.call(
            "auth_recover",
            json!({"recovery_code": new, "new_password": "brandnew1"})
        ),
        Err("invalid_recovery_code".into())
    );
    shop.call(
        "auth_recover",
        json!({"recovery_code": old, "new_password": "brandnew1"}),
    )
    .unwrap();
}

// ---------------------------------------------------------------- settings and audit trail

#[test]
fn saving_settings_updates_only_changed_keys_audits_them_and_refuses_invalid_or_cashier_saves() {
    let mut shop = Shop::new();
    let before = keys_and_values(&shop.call("settings_get", json!({})).expect("settings_get"));
    assert!(
        before.iter().any(|(key, _)| key == "paper_width"),
        "a new shop has a paper_width setting"
    );

    // Cashiers cannot save settings; unknown keys and blank shop names are refused.
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    assert_eq!(
        shop.call_err("settings_save", json!({"values": {"shop_name": "Other"}}))
            .0,
        "forbidden"
    );
    shop.login(OWNER, OWNER_PASSWORD);
    for bad in [
        json!({"unknown_setting": "1"}),
        json!({"shop_name": "   "}),
        // One good value next to an unknown key must not be saved either.
        json!({"shop_name": "Should Not Save", "unknown_setting": "1"}),
    ] {
        assert_eq!(
            shop.call_err("settings_save", json!({"values": bad})).0,
            "validation"
        );
    }
    assert_eq!(
        keys_and_values(&shop.call("settings_get", json!({})).expect("settings_get")),
        before
    );

    shop.call(
        "settings_save",
        json!({"values": {"shop_name": "Corner", "currency": "USD", "idle_lock_minutes": "15"}}),
    )
    .unwrap();
    let after = keys_and_values(&shop.call("settings_get", json!({})).expect("settings_get"));
    let mut expected: Vec<(String, String)> = before
        .into_iter()
        .map(|(key, value)| {
            match key.as_str() {
                "shop_name" => (key, "Corner".to_owned()),
                "currency" => (key, "USD".to_owned()),
                _ => (key, value),
            }
        })
        .collect();
    expected.push(("idle_lock_minutes".to_owned(), "15".to_owned()));
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(after, expected);

    let rows = audit(&mut shop, "update", "setting");
    let mut changes: Vec<Value> = rows.iter().map(details).collect();
    changes.sort_by_key(|value| value["key"].as_str().unwrap().to_string());
    assert_eq!(
        changes,
        vec![
            json!({"key": "currency", "from": "SYP", "to": "USD"}),
            json!({"key": "idle_lock_minutes", "from": null, "to": "15"}),
            json!({"key": "shop_name", "from": "Test", "to": "Corner"}),
        ]
    );
    assert!(rows.iter().all(|row| row["username"] == OWNER));

    // Saving the same values again writes no audit entry, and everything survives restart.
    shop.call(
        "settings_save",
        json!({"values": {"shop_name": "Corner", "idle_lock_minutes": "15"}}),
    )
    .unwrap();
    assert_eq!(audit(&mut shop, "update", "setting").len(), 3);

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        keys_and_values(&shop.call("settings_get", json!({})).unwrap()),
        expected
    );
}

#[test]
fn product_changes_and_deletions_are_audited() {
    let mut shop = Shop::new();
    let created = shop
        .call(
            "product_save",
            json!({"id": null, "name": "Tea", "category": "Drinks", "is_active": true, "variants": [
                {"id": null, "name": "Small", "price": "1.00", "is_active": true},
                {"id": null, "name": "Large", "price": "2.00", "is_active": true}
            ]}),
        )
        .unwrap();
    let product = created["id"].clone();
    let small = created["variants"][0]["id"].clone();
    let large = created["variants"][1]["id"].clone();
    let rows = audit(&mut shop, "create", "product");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["entity_id"], product);
    assert_eq!(
        details(&rows[0]),
        json!({"name": "Tea", "category": "Drinks", "is_active": true, "variants": [
            {"name": "Small", "price": "1.00", "is_active": true},
            {"name": "Large", "price": "2.00", "is_active": true}
        ]})
    );

    shop.call(
        "product_save",
        json!({"id": product, "name": "Green tea", "category": "Hot", "is_active": true, "variants": [
            {"id": small, "name": "Small", "price": "1.25", "is_active": true},
            {"id": large, "name": "Big", "price": "2.00", "is_active": false},
            {"id": null, "name": "Medium", "price": "1.50", "is_active": true}
        ]}),
    )
    .unwrap();
    let rows = audit(&mut shop, "update", "product");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        details(&rows[0]),
        json!({"name": {"from": "Tea", "to": "Green tea"}, "category": {"from": "Drinks", "to": "Hot"}})
    );
    let mut variants: Vec<Value> = audit(&mut shop, "update", "variant")
        .iter()
        .map(details)
        .collect();
    variants.sort_by_key(|value| value["name"].as_str().unwrap().to_string());
    assert_eq!(
        variants,
        vec![
            json!({"product": "Green tea", "name": "Big", "renamed_from": "Large",
                "is_active": {"from": true, "to": false}}),
            json!({"product": "Green tea", "name": "Small", "price": {"from": "1.00", "to": "1.25"}}),
        ]
    );
    let added = audit(&mut shop, "create", "variant");
    assert_eq!(added.len(), 1);
    assert_eq!(
        details(&added[0]),
        json!({"product": "Green tea", "name": "Medium", "price": "1.50", "is_active": true})
    );

    let saved = shop
        .call(
            "product_save",
            json!({"id": product, "name": "Green tea", "category": "Hot", "is_active": true, "variants": [
                {"id": small, "name": "Small", "price": "1.25", "is_active": true}
            ]}),
        )
        .unwrap();
    assert_eq!(saved["variants"].as_array().unwrap().len(), 1);
    let removed: Vec<Value> = audit(&mut shop, "delete", "variant")
        .iter()
        .map(details)
        .collect();
    assert_eq!(removed.len(), 2);
    assert!(removed.contains(&json!({
        "product": "Green tea", "name": "Big", "price": "2.00",
        "forced": false, "deleted": true, "deactivated": false
    })));

    let before = shop
        .rows("audit_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .len();
    shop.call(
        "product_save",
        json!({"id": product, "name": "Green tea", "category": "Hot", "is_active": true, "variants": [
            {"id": small, "name": "Small", "price": "1.25", "is_active": true}
        ]}),
    )
    .unwrap();
    assert_eq!(
        shop.rows("audit_list", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        before
    );

    shop.call(
        "product_set_active",
        json!({"id": product, "is_active": false}),
    )
    .unwrap();
    shop.call(
        "product_set_active",
        json!({"id": product, "is_active": false}),
    )
    .unwrap();
    shop.call(
        "product_set_active",
        json!({"id": product, "is_active": true}),
    )
    .unwrap();
    let switches: Vec<Value> = audit(&mut shop, "update", "product")
        .iter()
        .map(details)
        .filter(|d| d.get("is_active").is_some())
        .collect();
    assert_eq!(
        switches,
        vec![
            json!({"is_active": {"from": false, "to": true}}),
            json!({"is_active": {"from": true, "to": false}}),
        ]
    );

    // Direct deletion of an unused size and an unused product is also audited.
    let sizes = shop.product("Juice", &[("Cup", "1.00"), ("Jug", "3.00")]);
    shop.call("variant_delete", json!({"id": sizes[1], "force": false}))
        .unwrap();
    let variant_deletes: Vec<Value> = audit(&mut shop, "delete", "variant")
        .iter()
        .map(details)
        .collect();
    assert!(variant_deletes.contains(&json!({
        "name": "Jug", "product": "Juice", "forced": false, "deleted": true, "deactivated": false
    })));
    let juice_id = shop
        .call("products_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Juice")
        .unwrap()["id"]
        .clone();
    shop.call("product_delete", json!({"id": juice_id, "force": false}))
        .unwrap();
    let product_deletes = audit(&mut shop, "delete", "product");
    assert_eq!(product_deletes.len(), 1);
    assert_eq!(
        details(&product_deletes[0]),
        json!({"name": "Juice", "forced": false, "deleted": true, "deactivated": false})
    );

    // The log can be narrowed to one person's rows or to the newest few.
    shop.add_cashier("nabil");
    let nabil = shop
        .call("users_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["username"] == "nabil")
        .unwrap()["id"]
        .clone();
    shop.login("nabil", "password2");
    shop.open_drawer("10.00");
    shop.login(OWNER, OWNER_PASSWORD);
    let all = shop.rows("audit_list", json!({})).unwrap();
    let nabils = shop.rows("audit_list", json!({"user": nabil})).unwrap();
    let nabils = nabils.as_array().unwrap();
    assert!(!nabils.is_empty());
    assert!(nabils.iter().all(|row| row["user"] == nabil));
    assert!(nabils.len() < all.as_array().unwrap().len());
    let newest = shop.rows("audit_list", json!({"limit": 2})).unwrap();
    assert_eq!(newest.as_array().unwrap().len(), 2);
    assert_eq!(newest[0], all[0]);
}

// docs/level-understanding.md — "Shop settings" (Who: owner)
#[test]
fn a_cashier_cannot_change_any_shop_setting() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let before = shop.call("settings_get", json!({})).expect("before");

    shop.login("sara", "password2");
    for (key, value) in [
        ("shop_name", "Hijacked"),
        ("currency", "USD"),
        ("language", "en"),
        ("receipt_header", "Fake Header"),
        ("receipt_footer", "Fake Footer"),
        ("auto_print", "1"),
        ("paper_width", "58"),
        ("idle_lock_minutes", "1"),
        ("time_zone", "UTC"),
        ("day_ends_at", "02:00"),
    ] {
        assert_eq!(
            shop.call_err("settings_save", json!({"values": {key: value}})).0,
            "forbidden",
            "cashier should not be able to change setting {key}"
        );
    }

    let after = shop.call("settings_get", json!({})).expect("after");
    assert_eq!(before, after);
}

// docs/level-understanding.md — "What the owner does -> 4. See sales" (Who: owner)
#[test]
fn a_cashier_cannot_view_or_print_sales_reports() {
    let mut shop = Shop::new();
    shop.add_cashier("mona");
    shop.login("mona", "password2");

    let mut allowed = Vec::new();
    for (cmd, input) in [
        ("sales_report", json!({"preset": "today"})),
        ("document_image", json!({"kind": "report", "preset": "today"})),
        ("print_document", json!({"kind": "report", "preset": "today"})),
    ] {
        match shop.run(cmd, input) {
            Ok(_) => allowed.push(cmd),
            Err(err) => assert_eq!(
                err.code, "forbidden",
                "{cmd} returned unexpected error for cashier: {err:?}"
            ),
        }
    }
    assert!(
        allowed.is_empty(),
        "cashier was allowed to call owner-only report commands: {allowed:?}"
    );
}

// docs/level-understanding.md — "What the owner does -> 2. See who owes money" ("The owner can also add a debt by hand ... and print a statement for the customer.")
#[test]
fn a_cashier_cannot_print_a_customer_statement() {
    let mut shop = Shop::new();
    let cust_id = shop
        .call("customer_create", json!({"name": "Fadi"}))
        .expect("create fadi")["id"]
        .as_i64()
        .unwrap();
    shop.call(
        "debt_create",
        json!({"client_reference": Uuid::new_v4().to_string(), "customer_id": cust_id, "original_amount": "15.00"}),
    )
    .expect("manual debt");
    shop.add_cashier("mona");
    shop.login("mona", "password2");

    let mut allowed = Vec::new();
    for (cmd, input) in [
        ("document_image", json!({"kind": "statement", "customer_id": cust_id})),
        ("print_document", json!({"kind": "statement", "customer_id": cust_id})),
    ] {
        match shop.run(cmd, input) {
            Ok(_) => allowed.push(cmd),
            Err(err) => assert_eq!(
                err.code, "forbidden",
                "{cmd} returned unexpected error for cashier: {err:?}"
            ),
        }
    }
    assert!(
        allowed.is_empty(),
        "cashier was allowed to call owner-only statement commands: {allowed:?}"
    );
}

// docs/level-understanding.md — "What the cashier does" & "See who owes money" & "Count the drawer"
#[test]
fn a_cashier_can_sell_manage_drawer_look_up_history_create_customer_and_collect_debt() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "3.50")])[0];
    shop.add_cashier("layla");

    shop.login("layla", "password2");
    assert_eq!(
        shop.call("products_list", json!({})).expect("products").as_array().unwrap().len(),
        1
    );
    assert_eq!(
        shop.call("variants_list", json!({"is_active": true})).expect("variants").as_array().unwrap().len(),
        1
    );
    assert!(!shop.call("settings_get", json!({})).expect("settings").as_array().unwrap().is_empty());

    let drawer_id = shop.open_drawer("25.00");
    let cust_id = shop
        .call("customer_create", json!({"name": "Omar", "phone": "079888"}))
        .expect("customer_create")["id"]
        .as_i64()
        .unwrap();

    // Cash sale + pay-later sale.
    let cash_sale = shop.sell_cash(&[(tea, 2, "3.50")], "7.00", "10.00");
    assert_eq!(cash_sale["sale"]["created_by_username"], "layla");
    assert_eq!(cash_sale["sale"]["change"], "3.00");

    let credit_sale = shop
        .call(
            "sale_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "lines": [{"variant": tea, "quantity": 4, "expected_unit_price": "3.50"}],
                "method": "cash",
                "amount_paid": "0.00",
                "customer_id": cust_id,
            }),
        )
        .expect("pay later");
    assert_eq!(credit_sale["sale"]["remaining"], "14.00");

    // Look up history and receipt.
    let history = shop.rows("sales_list", json!({})).expect("sales_list");
    assert_eq!(history.as_array().unwrap().len(), 2);
    let receipt = shop
        .document(json!({"kind": "receipt", "id": cash_sale["sale"]["id"]}))
        .expect("receipt");
    // The receipt's bold Total row carries the 7.00 sale, then the cash handed over and the change.
    let row_values = |doc: &Value| -> Vec<String> {
        doc["lines"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|line| line["type"] == "row")
            .map(|line| line["value"].as_str().unwrap().to_owned())
            .collect()
    };
    let total_row = receipt["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["type"] == "row" && line["bold"] == true)
        .expect("a bold total row");
    // Total-type lines name the currency: the number isolated, then the symbol.
    assert_eq!(total_row["value"], "\u{200F}\u{2066}7.00\u{2069} ل.س");
    let receipt_values = row_values(&receipt);
    assert!(receipt_values.contains(&"\u{200F}\u{2066}10.00\u{2069} ل.س".to_owned()), "{receipt_values:?}");
    assert!(receipt_values.contains(&"\u{200F}\u{2066}3.00\u{2069} ل.س".to_owned()), "{receipt_values:?}");

    // Look up debt and collect cash & card payments.
    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let debt_id = debts[0]["id"].as_i64().unwrap();
    shop.receive(debt_id, "4.00", "cash");
    shop.receive(debt_id, "6.00", "card");
    let ledger = shop
        .call("customer_ledger", json!({"customer_id": cust_id}))
        .expect("ledger");
    assert_eq!(ledger["total_remaining"], "4.00");

    // The owner takes the cash out (a cashier cannot), then layla closes the drawer: 25 + 7 + 4 - 5 = 31.00.
    shop.login(OWNER, OWNER_PASSWORD);
    shop.call(
        "cash_movement_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "session": drawer_id,
            "kind": "cash_out",
            "amount": "5.00",
            "reason": "Ice",
        }),
    )
    .expect("cash out");
    shop.login("layla", "password2");
    let closed = shop
        .call("register_close", json!({"id": drawer_id, "counted_total": "31.00"}))
        .expect("close");
    assert_eq!(closed["summary"]["expected"], "31.00");
    assert_eq!(closed["summary"]["difference"], "0.00");

    let closeout = shop
        .document(json!({"kind": "closeout", "id": drawer_id}))
        .expect("closeout");
    // The close-out opened and closed by layla: opening 25.00, her 7.00 of cash sales, 4.00 of cash
    // debt payments, nothing put in, 5.00 taken out, 31.00 expected, 31.00 counted, no difference.
    let values = row_values(&closeout);
    assert_eq!(values.iter().filter(|value| *value == "layla").count(), 2, "{values:?}");
    assert_eq!(
        values[values.len() - 8..],
        [
            "\u{200F}\u{2066}25.00\u{2069} ل.س",
            "\u{200F}\u{2066}7.00\u{2069} ل.س",
            "\u{200F}\u{2066}4.00\u{2069} ل.س",
            "\u{200F}\u{2066}0.00\u{2069} ل.س",
            "\u{200F}\u{2066}5.00\u{2069} ل.س",
            "\u{200F}\u{2066}31.00\u{2069} ل.س",
            "\u{200F}\u{2066}31.00\u{2069} ل.س",
            "\u{200F}\u{2066}0.00\u{2069} ل.س",
        ],
        "{values:?}"
    );
}

// docs/level-understanding.md — "What the cashier does -> 1. Log in" ("While the till is locked, the app refuses every action")
#[test]
fn a_locked_till_refuses_reads_writes_and_printing_until_unlocked() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T10:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "2.00")])[0];
    let drawer_id = shop.open_drawer("50.00");
    let sale = shop.sell(&[(tea, 1, "2.00")], "2.00", "cash", None);
    let sale_id = sale["sale"]["id"].clone();

    shop.call("auth_lock", json!({})).expect("lock");
    let me = shop.call("auth_me", json!({})).expect("auth_me while locked");
    assert_eq!(me["locked"], true);

    // Every gated read, write, report, document, backup, recovery-code, and pending-operation command is refused.
    let gated_calls = vec![
        ("products_list", json!({})),
        ("variants_list", json!({})),
        ("sales_list", json!({})),
        ("customers_list", json!({})),
        ("debts_list", json!({})),
        ("debts_outstanding", json!({})),
        ("payments_history", json!({"preset": "today"})),
        ("register_current", json!({})),
        ("register_sessions", json!({})),
        ("register_movements", json!({})),
        ("document_image", json!({"kind": "closeout", "id": drawer_id})),
        ("settings_get", json!({})),
        ("settings_save", json!({"values": {"shop_name": "Locked"}})),
        ("sales_report", json!({"preset": "today"})),
        ("audit_list", json!({})),
        ("users_list", json!({})),
        ("printers_list", json!({})),
        ("recovery_code_get", json!({})),
        ("backup_location_get", json!({})),
        ("daily_copies_list", json!({})),
        ("failure_log_list", json!({})),
        ("operation_lookup", json!({"client_reference": Uuid::new_v4().to_string(), "command": "sale_create", "request": {}})),
        ("document_image", json!({"kind": "receipt", "id": sale_id})),
        ("print_document", json!({"kind": "receipt", "id": sale_id})),
        ("pending_operations_load", json!({})),
        ("pending_operations_save", json!({"value": "[]"})),
        ("auth_activity", json!({})),
        ("auth_change_password", json!({"current": OWNER_PASSWORD, "new_password": "new_pass123"})),
        ("register_close", json!({"id": drawer_id, "counted_total": "52.00"})),
        ("sale_cancel", cancel_input(&sale_id)),
        (
            "sale_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "lines": [{"variant": tea, "quantity": 1, "expected_unit_price": "2.00"}],
                "method": "cash",
                "amount_paid": "2.00",
            }),
        ),
    ];
    let mut leaked = Vec::new();
    for (cmd, input) in gated_calls {
        match shop.run(cmd, input) {
            Ok(_) => leaked.push(format!("{cmd}: succeeded")),
            Err(err) if err.code != "session_locked" => {
                leaked.push(format!("{cmd}: got {}", err.code));
            }
            Err(_) => {}
        }
    }
    assert!(
        leaked.is_empty(),
        "commands were not refused with session_locked while till was locked: {leaked:?}"
    );

    // Wrong password does not unlock.
    assert_eq!(
        shop.call_err("auth_unlock", json!({"password": "wrong_password"})).0,
        "invalid_credentials"
    );
    assert_eq!(
        shop.call_err("products_list", json!({})).0,
        "session_locked"
    );

    // Right password unlocks, and nothing was modified while locked.
    let unlocked = shop
        .call("auth_unlock", json!({"password": OWNER_PASSWORD}))
        .expect("unlock");
    assert_eq!(unlocked["locked"], false);
    assert_eq!(
        shop.rows("sales_list", json!({})).expect("sales").as_array().unwrap().len(),
        1
    );
    assert_eq!(
        shop.rows("sales_list", json!({})).expect("sales")[0]["is_cancelled"],
        false
    );
    assert_eq!(
        setting_value(&shop.call("settings_get", json!({})).unwrap(), "shop_name").as_deref(),
        Some("Test")
    );
    assert_eq!(
        shop.call("register_current", json!({})).expect("drawer")["session"]["status"],
        "open"
    );
}

// docs/level-understanding.md — "What the owner does -> 6. Manage cashiers" (second owner role)
#[test]
fn a_second_owner_has_full_owner_rights_and_loses_them_when_demoted_to_cashier() {
    let mut shop = Shop::new();
    shop.call(
        "user_create",
        json!({"username": "owner2", "password": "temp_pass1", "role": "admin"}),
    )
    .expect("create second owner");
    let users = shop.call("users_list", json!({})).expect("users");
    let owner2_id = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == "owner2")
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    // owner2 logs in, sets personal password, and performs owner-only actions.
    shop.login("owner2", "temp_pass1");
    let changed = shop
        .call(
            "auth_change_password",
            json!({"current": "temp_pass1", "new_password": "owner2_pass"}),
        )
        .expect("owner2 password");
    shop.set_session(Some(changed["session_id"].as_str().unwrap().to_owned()));

    shop.call("settings_save", json!({"values": {"shop_name": "Shared Shop"}}))
        .expect("owner2 saves settings");
    let tea = shop.product("Mint Tea", &[("Glass", "3.00")])[0];
    let sale = shop.sell(&[(tea, 1, "3.00")], "3.00", "card", None);
    shop.cancel(&sale["sale"]["id"]).expect("owner2 cancels sale");
    assert!(!shop.rows("audit_list", json!({})).expect("audit").as_array().unwrap().is_empty());

    // Original owner demotes owner2 to cashier; owner2 loses owner powers immediately.
    shop.login(OWNER, OWNER_PASSWORD);
    shop.call("user_update", json!({"id": owner2_id, "role": "user"}))
        .expect("demote owner2");

    shop.login("owner2", "owner2_pass");
    assert_eq!(
        shop.call_err("settings_save", json!({"values": {"shop_name": "Nope"}}))
            .0,
        "forbidden"
    );
    assert_eq!(shop.call_err("audit_list", json!({})).0, "forbidden");
    assert_eq!(shop.call_err("users_list", json!({})).0, "forbidden");
}

// ESSENTIALS-PLAN.md Phase 5 — "Owner recovery code" (backoff doubles, new code clears counter & binds to creating owner)
#[test]
fn recovery_backoff_doubles_clears_on_new_code_and_second_owner_can_replace_code() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T10:00:00.000000Z");
    let first_code = shop.recovery_code().to_owned();

    // Add second owner.
    shop.call(
        "user_create",
        json!({"username": "owner2", "password": "init_pass1", "role": "admin"}),
    )
    .expect("create owner2");
    shop.login("owner2", "init_pass1");
    let changed = shop
        .call(
            "auth_change_password",
            json!({"current": "init_pass1", "new_password": "owner2_pass1"}),
        )
        .expect("owner2 password");
    shop.set_session(Some(changed["session_id"].as_str().unwrap().to_owned()));
    shop.logout();

    // 3 wrong tries at 10:00:00 -> 30s wait.
    for _ in 0..3 {
        assert_eq!(
            shop.call_err(
                "auth_recover",
                json!({"recovery_code": "AAAA-BBBB-CCCC-DDDD", "new_password": "new_pass1"})
            )
            .0,
            "invalid_recovery_code"
        );
    }
    // Trying during the wait at +10s returns too_many_attempts (~20s left) and does not escalate.
    shop.freeze_clock("2026-06-15T10:00:10.000000Z");
    let (code1, det1) = shop.call_err(
        "auth_recover",
        json!({"recovery_code": "AAAA-BBBB-CCCC-DDDD", "new_password": "new_pass1"}),
    );
    assert_eq!(code1, "too_many_attempts");
    assert_eq!(det1["retry_after_seconds"], 20);

    // At +30s, 4th wrong try doubles the wait to 60s.
    shop.freeze_clock("2026-06-15T10:00:30.000000Z");
    assert_eq!(
        shop.call_err(
            "auth_recover",
            json!({"recovery_code": "AAAA-BBBB-CCCC-DDDD", "new_password": "new_pass1"})
        )
        .0,
        "invalid_recovery_code"
    );
    shop.freeze_clock("2026-06-15T10:00:31.000000Z");
    let (code2, det2) = shop.call_err(
        "auth_recover",
        json!({"recovery_code": "AAAA-BBBB-CCCC-DDDD", "new_password": "new_pass1"}),
    );
    assert_eq!(code2, "too_many_attempts");
    assert_eq!(det2["retry_after_seconds"], 59);

    // owner2 signs in and makes a new recovery code: clears wrong-try count and binds code to owner2.
    shop.login("owner2", "owner2_pass1");
    let created = shop
        .call("recovery_code_create", json!({"password": "owner2_pass1"}))
        .expect("owner2 makes code");
    let owner2_code = created["recovery_code"].as_str().unwrap().to_owned();
    assert_eq!(created["username"], "owner2");
    assert_eq!(
        shop.call("recovery_code_get", json!({})).unwrap()["username"],
        "owner2"
    );
    shop.logout();

    // Wrong-try counter was cleared, so a wrong try returns invalid_recovery_code immediately (no backoff).
    assert_eq!(
        shop.call_err(
            "auth_recover",
            json!({"recovery_code": first_code, "new_password": "new_pass1"})
        )
        .0,
        "invalid_recovery_code"
    );

    // Recovering with owner2's code resets owner2's password and leaves original owner's password intact.
    let recovered = shop
        .call(
            "auth_recover",
            json!({"recovery_code": owner2_code, "new_password": "owner2_recovered"}),
        )
        .expect("recover owner2");
    assert_eq!(recovered["username"], "owner2");
    shop.login("owner2", "owner2_recovered");
    shop.login(OWNER, OWNER_PASSWORD);
}

// docs/level-understanding.md — "6. Manage cashiers" ("Reset password ... They choose a new one at their next login, and it must differ from the one the owner gave them")
#[test]
fn password_reset_by_owner_forces_different_new_password_and_self_reset_signs_owner_out() {
    let mut shop = Shop::new();
    shop.add_cashier("tarek");
    let users = shop.call("users_list", json!({})).expect("users");
    let id_of = |name: &str| -> i64 {
        users
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["username"] == name)
            .unwrap()["id"]
            .as_i64()
            .unwrap()
    };
    let tarek_id = id_of("tarek");
    let owner_id = id_of(OWNER);

    // Owner resets tarek's password.
    let reset = shop
        .call(
            "auth_reset_password",
            json!({"user_id": tarek_id, "new_password": "temp_reset99"}),
        )
        .expect("reset tarek");
    assert_eq!(reset["reauthenticate"], false);
    assert_eq!(reset["user"]["must_change_password"], true);

    shop.login("tarek", "temp_reset99");
    assert_eq!(
        shop.call_err("products_list", json!({})).0,
        "must_change_password"
    );
    assert_eq!(
        shop.call_err(
            "auth_change_password",
            json!({"current": "temp_reset99", "new_password": "temp_reset99"})
        )
        .0,
        "same_password"
    );
    let changed = shop
        .call(
            "auth_change_password",
            json!({"current": "temp_reset99", "new_password": "tarek_final1"}),
        )
        .expect("tarek picks new password");
    assert_eq!(changed["user"]["must_change_password"], false);
    shop.set_session(Some(changed["session_id"].as_str().unwrap().to_owned()));

    // Owner resets their own password -> reauthenticate: true and live session ends.
    shop.login(OWNER, OWNER_PASSWORD);
    let self_reset = shop
        .call(
            "auth_reset_password",
            json!({"user_id": owner_id, "new_password": "owner_temp99"}),
        )
        .expect("self reset");
    assert_eq!(self_reset["reauthenticate"], true);
    assert_eq!(shop.call_err("products_list", json!({})).0, "unauthenticated");

    shop.set_session(None);
    shop.login(OWNER, "owner_temp99");
    assert_eq!(
        shop.call_err(
            "auth_change_password",
            json!({"current": "owner_temp99", "new_password": "owner_temp99"})
        )
        .0,
        "same_password"
    );
    let owner_changed = shop
        .call(
            "auth_change_password",
            json!({"current": "owner_temp99", "new_password": "owner_final1"}),
        )
        .expect("owner changes password");
    shop.set_session(Some(owner_changed["session_id"].as_str().unwrap().to_owned()));
    shop.call("products_list", json!({})).expect("owner works again");
}

// docs/level-understanding.md — "Shop settings" (auto_print & paper_width validation and persistence)
#[test]
fn changing_paper_width_and_auto_print_persists_audits_and_rejects_invalid_values() {
    let mut shop = Shop::new();

    for bad_width in ["40", "72", "80mm", ""] {
        assert_eq!(
            shop.call_err("settings_save", json!({"values": {"paper_width": bad_width}}))
                .0,
            "validation"
        );
    }
    for bad_auto in ["true", "false", "2", "yes", ""] {
        assert_eq!(
            shop.call_err("settings_save", json!({"values": {"auto_print": bad_auto}}))
                .0,
            "validation"
        );
    }

    shop.call(
        "settings_save",
        json!({"values": {"paper_width": "58", "auto_print": "1"}}),
    )
    .expect("save valid printer prefs");

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let settings = shop.call("settings_get", json!({})).expect("settings");
    assert_eq!(setting_value(&settings, "paper_width").as_deref(), Some("58"));
    assert_eq!(setting_value(&settings, "auto_print").as_deref(), Some("1"));

    // Both changes are audited, with the old and new value and who made them.
    let rows = audit(&mut shop, "update", "setting");
    let mut changes: Vec<Value> = rows.iter().map(details).collect();
    changes.sort_by_key(|value| value["key"].as_str().unwrap().to_string());
    assert_eq!(
        changes,
        vec![
            json!({"key": "auto_print", "from": "0", "to": "1"}),
            json!({"key": "paper_width", "from": "80", "to": "58"}),
        ]
    );
    assert!(rows.iter().all(|row| row["username"] == OWNER));
}

// ---- Paging the activity log: `limit`, `offset` and `next_offset` ---------------------------

fn audit_ids(rows: &Value) -> Vec<i64> {
    rows.as_array()
        .expect("log rows")
        .iter()
        .map(|row| row["id"].as_i64().expect("entry id"))
        .collect()
}

/// A shop whose log also holds `count` made-up entries (action "probe") written straight into
/// the database. Entries come in pairs that share a minute, so the order has ties, and the
/// newest are the highest. The made-up ones are newer than anything the shop wrote itself.
/// Odd entries are the owner's and even ones are nabil's; the entity type is "alpha" or "beta".
/// Returns the shop and nabil's id.
fn shop_with_probe_log(count: i64) -> (Shop, i64) {
    let mut shop = Shop::new();
    shop.add_cashier("nabil");
    let nabil = shop
        .call("users_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["username"] == "nabil")
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let owner = owner_id(&mut shop);
    shop.stop();
    {
        let connection = Connection::open(&shop.paths.database).expect("open the shop");
        let base: i64 = 1_893_456_000_000_000; // 2030-01-01T00:00:00Z, in microseconds
        for entry in 1..=count {
            connection
                .execute(
                    "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json)
                     VALUES(?1,'probe',?2,?3,?4,'{}')",
                    rusqlite::params![
                        if entry % 2 == 1 { owner } else { nabil },
                        if entry % 4 < 2 { "alpha" } else { "beta" },
                        entry,
                        base + (entry / 2) * 60_000_000,
                    ],
                )
                .expect("a made-up entry");
        }
    }
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);
    (shop, nabil)
}

/// The ids of the made-up entries, newest first and the higher id first among equals: what the
/// log's order must be, read from the database by itself.
fn probe_order(shop: &Shop, extra: &str) -> Vec<i64> {
    Connection::open(&shop.paths.database)
        .expect("open the shop")
        .prepare(&format!(
            "SELECT id FROM audit_log WHERE action='probe' {extra} ORDER BY occurred_at DESC, id DESC"
        ))
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn an_audit_limit_outside_1_to_200_or_an_offset_that_is_not_a_whole_number_is_refused_by_name() {
    let mut shop = Shop::new();
    let refusal = |shop: &mut Shop, input: Value| {
        let error = shop.run("audit_list", input).unwrap_err();
        (error.code.to_owned(), error.fields.expect("a field error"))
    };
    let field = |name: &str, message: &str| {
        std::collections::BTreeMap::from([(name.to_owned(), vec![message.to_owned()])])
    };

    for bad in [json!(0), json!(201), json!(-1), json!(1.5), json!("ten"), json!(null)] {
        assert_eq!(
            refusal(&mut shop, json!({"limit": bad})),
            ("validation".to_owned(), field("limit", "Use a limit from 1 to 200.")),
            "limit {bad}"
        );
    }
    for bad in [json!(-1), json!(1.5), json!("ten"), json!(null)] {
        assert_eq!(
            refusal(&mut shop, json!({"offset": bad})),
            ("validation".to_owned(), field("offset", "Use a whole number from 0 up.")),
            "offset {bad}"
        );
    }
    for limit in [1usize, 50, 200] {
        let page = shop.call("audit_list", json!({"limit": limit, "offset": 0})).unwrap();
        let rows = page["rows"].as_array().unwrap().len();
        assert!((1..=limit).contains(&rows), "limit {limit}: {rows} rows");
    }
}

#[test]
fn log_pages_walk_the_entries_newest_first_and_the_last_one_has_no_next_offset() {
    let (mut shop, _) = shop_with_probe_log(7);
    let oracle = probe_order(&shop, "");
    assert_eq!(oracle.len(), 7);
    let page = |shop: &mut Shop, input: Value| {
        let mut input = input;
        input["action"] = json!("probe");
        shop.call("audit_list", input).unwrap()
    };

    let first = page(&mut shop, json!({"limit": 3}));
    assert_eq!(audit_ids(&first["rows"]), oracle[0..3]);
    assert_eq!(first["next_offset"], 3);
    let middle = page(&mut shop, json!({"limit": 3, "offset": 3}));
    assert_eq!(audit_ids(&middle["rows"]), oracle[3..6]);
    assert_eq!(middle["next_offset"], 6);
    let last = page(&mut shop, json!({"limit": 3, "offset": 6}));
    assert_eq!(audit_ids(&last["rows"]), oracle[6..7]);
    assert!(last["next_offset"].is_null());

    // Exactly the rows that are left: no empty extra page follows.
    let exact = page(&mut shop, json!({"limit": 3, "offset": 4}));
    assert_eq!(audit_ids(&exact["rows"]), oracle[4..7]);
    assert!(exact["next_offset"].is_null());
    let whole = page(&mut shop, json!({"limit": 7}));
    assert_eq!(audit_ids(&whole["rows"]), oracle);
    assert!(whole["next_offset"].is_null());

    // Past the end: an empty page, and the reply has only the two fields.
    for offset in [7, 8, 1000] {
        assert_eq!(
            page(&mut shop, json!({"limit": 3, "offset": offset})),
            json!({"rows": [], "next_offset": null}),
            "offset {offset}"
        );
    }
}

#[test]
fn a_log_call_with_no_limit_gives_50_entries_and_load_more_walks_back_through_the_whole_log() {
    // 260 made-up entries and what the shop wrote itself: more than the 200 the screen used to stop at.
    let (mut shop, _) = shop_with_probe_log(260);
    let whole_log: Vec<i64> = Connection::open(&shop.paths.database)
        .unwrap()
        .prepare("SELECT id FROM audit_log ORDER BY occurred_at DESC, id DESC")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(whole_log.len() > 260);

    let first = shop.call("audit_list", json!({})).unwrap();
    assert_eq!(first["rows"].as_array().unwrap().len(), 50, "the default is one page of 50");
    assert_eq!(first["next_offset"], 50);
    assert_eq!(audit_ids(&first["rows"]), whole_log[..50]);

    // Load more, 50 at a time, reaches the first entry ever written and sees each entry once.
    let mut walked = Vec::new();
    let mut offset = 0;
    loop {
        let page = shop.call("audit_list", json!({"limit": 50, "offset": offset})).unwrap();
        walked.extend(audit_ids(&page["rows"]));
        let Some(next) = page["next_offset"].as_u64() else { break };
        assert_eq!(next, offset + 50);
        offset = next;
    }
    assert_eq!(walked, whole_log);

    // 200 at a time is allowed and the log is still not cut there.
    let big = shop.call("audit_list", json!({"limit": 200})).unwrap();
    assert_eq!(audit_ids(&big["rows"]), whole_log[..200]);
    assert_eq!(big["next_offset"], 200);
    let rest = shop.call("audit_list", json!({"limit": 200, "offset": 200})).unwrap();
    assert_eq!(audit_ids(&rest["rows"]), whole_log[200..400.min(whole_log.len())]);
}

#[test]
fn the_log_filters_apply_before_the_cut_and_each_page_keeps_the_order() {
    let (mut shop, nabil) = shop_with_probe_log(40);

    // Nabil's entries (the even ones), 6 at a time.
    let nabils = probe_order(&shop, &format!("AND user_id={nabil}"));
    assert_eq!(nabils.len(), 20);
    let mut walked = Vec::new();
    let mut offset = 0;
    loop {
        let page = shop
            .call("audit_list", json!({"user": nabil, "action": "probe", "limit": 6, "offset": offset}))
            .unwrap();
        assert!(page["rows"].as_array().unwrap().iter().all(|row| row["user"] == nabil));
        walked.extend(audit_ids(&page["rows"]));
        let Some(next) = page["next_offset"].as_u64() else { break };
        assert_eq!(next, offset + 6);
        offset = next;
    }
    assert_eq!(walked, nabils);

    // An entity type, and a search on the person's name, the action or the entity type.
    let betas = probe_order(&shop, "AND entity_type='beta'");
    let page = shop
        .call("audit_list", json!({"action": "probe", "entity_type": "beta", "limit": 200}))
        .unwrap();
    assert_eq!(audit_ids(&page["rows"]), betas);
    let by_name = shop.call("audit_list", json!({"search": "nabil", "limit": 5})).unwrap();
    assert_eq!(by_name["rows"].as_array().unwrap().len(), 5);
    assert!(by_name["rows"].as_array().unwrap().iter().all(|row| row["username"] == "nabil"));
    assert_eq!(by_name["next_offset"], 5);
    let by_action = shop.call("audit_list", json!({"search": "probe", "limit": 200})).unwrap();
    assert_eq!(audit_ids(&by_action["rows"]), probe_order(&shop, ""));

    // Nothing found: an empty page.
    assert_eq!(
        shop.call("audit_list", json!({"search": "no-such-text-anywhere"})).unwrap(),
        json!({"rows": [], "next_offset": null})
    );
}

#[test]
fn a_log_row_carries_what_it_always_did_and_an_old_row_is_found_on_a_later_page() {
    let (mut shop, _) = shop_with_probe_log(12);
    let sample = shop.call("audit_list", json!({"limit": 1})).unwrap();
    let entry = &sample["rows"][0];
    let mut keys: Vec<&str> = entry.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["action", "details", "entity_id", "entity_label", "entity_type", "id", "occurred_at", "user", "username"]
    );
    // The shop's own first entries are the oldest, so they are on the last page.
    let last_page = shop.call("audit_list", json!({"limit": 200, "offset": 12})).unwrap();
    assert!(!last_page["rows"].as_array().unwrap().is_empty());
    assert!(last_page["rows"].as_array().unwrap().iter().all(|row| row["action"] != "probe"));
}

// ---------------------------------------------------------------- activity log search & entries (10.6)

fn user_id_by_name(shop: &mut Shop, username: &str) -> i64 {
    shop.call("users_list", json!({}))
        .expect("users_list")
        .as_array()
        .expect("users array")
        .iter()
        .find(|u| u["username"] == username)
        .expect("user exists")["id"]
        .as_i64()
        .expect("user id")
}

#[test]
fn audit_search_finds_renamed_customer_by_saved_name_and_folded_current_name() {
    let mut shop = Shop::new();
    let id = shop
        .call("customer_create", json!({"name": "أحمد"}))
        .expect("customer_create")["id"]
        .as_i64()
        .expect("customer id");
    shop.call(
        "customer_update",
        json!({"id": id, "name": "احمد علي", "credit_limit": null}),
    )
    .expect("customer_update");

    let rows = shop
        .rows("audit_list", json!({"search": "أحمد", "limit": 200}))
        .expect("audit_list search");
    let rows = rows.as_array().expect("rows");
    assert!(
        rows.iter()
            .any(|row| row["action"] == "create" && row["entity_type"] == "customer" && row["entity_id"] == id),
        "expected create/customer entry for saved name in {rows:?}"
    );
    assert!(
        rows.iter().any(|row| {
            row["action"] == "customer_update" && row["entity_type"] == "customer" && row["entity_id"] == id
        }),
        "expected customer_update entry for folded current name in {rows:?}"
    );
}

#[test]
fn audit_search_finds_sale_order_number_and_exact_drawer_label() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];

    let mut d3 = 0;
    let mut d13 = 0;
    for n in 1..=13 {
        let id = shop.open_drawer("100.00");
        shop.call("register_close", json!({"id": id, "counted_total": "100.00"}))
            .expect("close drawer");
        if n == 3 {
            d3 = id;
            shop.call(
                "register_count_fix",
                json!({"id": d3, "counted_total": "90.00", "reason": "recount"}),
            )
            .expect("fix drawer 3");
        }
        if n == 13 {
            d13 = id;
        }
    }

    let drawer3_rows = shop
        .rows("audit_list", json!({"search": format!("#{d3}"), "limit": 200}))
        .expect("audit_list drawer #3");
    let drawer3_rows = drawer3_rows.as_array().expect("rows");
    assert!(
        drawer3_rows.iter().any(|row| {
            row["entity_type"] == "register_session"
                && row["entity_id"] == d3
                && row["entity_label"] == format!("#{d3}")
                && row["action"] == "update"
                && details(row)["count_fix"].is_null()
        }),
        "expected close entry for drawer #{d3} in {drawer3_rows:?}"
    );
    assert!(
        drawer3_rows.iter().any(|row| {
            row["entity_type"] == "register_session"
                && row["entity_id"] == d3
                && row["entity_label"] == format!("#{d3}")
                && row["action"] == "update"
                && details(row)["count_fix"] == true
        }),
        "expected count-fix entry for drawer #{d3} in {drawer3_rows:?}"
    );
    assert!(
        !drawer3_rows.iter().any(|row| {
            row["entity_type"] == "register_session" && row["entity_id"] == d13
        }),
        "drawer #{d13} must not match #{d3}: {drawer3_rows:?}"
    );

    shop.open_drawer("100.00");
    let mut sale12 = Value::Null;
    for _ in 1..=12 {
        sale12 = shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None)["sale"].clone();
    }
    assert_eq!(sale12["order_number"], 12);
    shop.call(
        "sale_cancel",
        json!({"id": sale12["id"], "reason": "wrong key pressed", "client_reference": Uuid::new_v4().to_string()}),
    )
    .expect("cancel sale 12");

    let sale_rows = shop
        .rows("audit_list", json!({"search": "12", "limit": 200}))
        .expect("audit_list 12");
    assert!(
        sale_rows.as_array().expect("rows").iter().any(|row| {
            row["action"] == "cancel"
                && row["entity_type"] == "sale"
                && row["entity_id"] == sale12["id"]
        }),
        "expected cancel entry for sale #12 in {sale_rows:?}"
    );
}

#[test]
fn audit_search_matches_typed_reason_and_detail_names_but_not_json_keys() {
    let mut shop = Shop::new();
    let sizes = shop.product("Tea", &[("Cup", "10.00"), ("Pot", "20.00")]);
    let tea = sizes[0];
    shop.open_drawer("100.00");
    let sale_id = shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None)["sale"]["id"]
        .as_i64()
        .expect("sale id");
    shop.call(
        "sale_cancel",
        json!({"id": sale_id, "reason": "wrong key pressed", "client_reference": Uuid::new_v4().to_string()}),
    )
    .expect("cancel sale");

    let by_reason = shop
        .rows("audit_list", json!({"search": "wrong key", "limit": 200}))
        .expect("audit_list reason");
    assert!(
        by_reason.as_array().expect("rows").iter().any(|row| {
            row["action"] == "cancel" && row["entity_type"] == "sale" && row["entity_id"] == sale_id
        }),
        "expected cancel entry matched by reason in {by_reason:?}"
    );

    let by_key_name = shop
        .rows("audit_list", json!({"search": "reason", "limit": 200}))
        .expect("audit_list key name");
    assert!(
        by_key_name.as_array().expect("rows").is_empty(),
        "searching 'reason' must not match JSON key names: {by_key_name:?}"
    );

    // Detail names for merged source customer, deleted debt customer, and edited variant product.
    let src = shop
        .call("customer_create", json!({"name": "OldDupName"}))
        .expect("src")["id"]
        .as_i64()
        .unwrap();
    let dst = shop
        .call("customer_create", json!({"name": "KeptCustomer"}))
        .expect("dst")["id"]
        .as_i64()
        .unwrap();
    shop.call(
        "customer_merge",
        json!({"source": src, "target": dst, "reason": "duplicate", "client_reference": Uuid::new_v4().to_string()}),
    )
    .expect("merge");
    let by_source = shop
        .rows("audit_list", json!({"search": "olddupname", "limit": 200}))
        .expect("audit_list source_name");
    assert!(
        by_source.as_array().expect("rows").iter().any(|row| {
            row["action"] == "customer_merge" && row["entity_id"] == dst
        }),
        "expected merge entry matched by source_name in {by_source:?}"
    );

    let debt_id = shop.debt("ManualDebtor", "15.00")["debt"]["id"]
        .as_i64()
        .unwrap();
    shop.call("debt_delete", json!({"id": debt_id}))
        .expect("debt_delete");
    let by_customer_name = shop
        .rows("audit_list", json!({"search": "manualdebtor", "limit": 200}))
        .expect("audit_list customer_name");
    assert!(
        by_customer_name.as_array().expect("rows").iter().any(|row| {
            row["action"] == "delete" && row["entity_type"] == "debt" && row["entity_id"] == debt_id
        }),
        "expected debt delete entry matched by customer_name in {by_customer_name:?}"
    );

    shop.call("variant_delete", json!({"id": sizes[1]}))
        .expect("variant_delete of a size with no sales");
    let by_product = shop
        .rows("audit_list", json!({"search": "tea", "limit": 200}))
        .expect("audit_list product");
    assert!(
        by_product.as_array().expect("rows").iter().any(|row| {
            row["action"] == "delete" && row["entity_type"] == "variant"
        }),
        "expected variant delete entry matched by details.product in {by_product:?}"
    );
}

#[test]
fn audit_search_finds_entries_by_and_about_a_user_and_unfiltered_returns_all_newest_first() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let sara_id = user_id_by_name(&mut shop, "sara");
    shop.login("sara", "password2");
    shop.call("customer_create", json!({"name": "FromSara"}))
        .expect("customer_create by sara");
    shop.logout();

    assert_eq!(
        shop.call_err("auth_login", json!({"username": "sara", "password": "wrong"}))
            .0,
        "invalid_credentials"
    );
    shop.login(OWNER, OWNER_PASSWORD);

    let by_sara = shop
        .rows("audit_list", json!({"search": "sara", "limit": 200}))
        .expect("audit_list sara");
    let by_sara = by_sara.as_array().expect("rows");
    assert!(
        by_sara.iter().any(|row| row["username"] == "sara" && row["action"] == "create" && row["entity_type"] == "customer"),
        "expected entry done by sara in {by_sara:?}"
    );
    assert!(
        by_sara.iter().any(|row| {
            row["action"] == "wrong_password"
                && row["entity_type"] == "user"
                && row["entity_id"] == sara_id
        }),
        "expected wrong_password entry about sara in {by_sara:?}"
    );

    let whole_log: Vec<i64> = Connection::open(&shop.paths.database)
        .unwrap()
        .prepare("SELECT id FROM audit_log ORDER BY occurred_at DESC, id DESC")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let page = shop.call("audit_list", json!({"limit": 200})).unwrap();
    assert_eq!(audit_ids(&page["rows"]), whole_log);
}

#[test]
fn creating_a_customer_records_an_audit_row_on_every_creation_path_only() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let sara_id = user_id_by_name(&mut shop, "sara");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];

    // 1. customer_create by cashier with phone.
    shop.login("sara", "password2");
    let created = shop
        .call("customer_create", json!({"name": "أبو عمر", "phone": "0790000000"}))
        .expect("customer_create with phone");
    let created_id = created["id"].as_i64().unwrap();
    // 2. customer_create without phone (blank trimmed away).
    let no_phone_id = shop
        .call("customer_create", json!({"name": "NoPhone", "phone": "   "}))
        .expect("customer_create without phone")["id"]
        .as_i64()
        .unwrap();
    // 3. sale_create on tab with a new typed customer name.
    shop.sell(&[(tea, 1, "10.00")], "0.00", "cash", Some("TabNew"));
    // 4. sale_create on tab picking an existing customer by customer_id.
    let mut existing_sale = common::sale_input(
        &Uuid::new_v4().to_string(),
        &[(tea, 1, "10.00")],
        "0.00",
        "cash",
        None,
    );
    existing_sale["customer_id"] = json!(created_id);
    shop.call("sale_create", existing_sale)
        .expect("sale_create existing customer");

    shop.login(OWNER, OWNER_PASSWORD);
    // 5. debt_create with a new typed customer name.
    let manual_debt_id = shop.debt("DebtNew", "20.00")["debt"]["id"]
        .as_i64()
        .unwrap();
    // 6. debt_update renaming debt to a brand-new customer name.
    shop.call(
        "debt_update",
        json!({"id": manual_debt_id, "customer_name": "DebtEditedNew"}),
    )
    .expect("debt_update new name");

    let rows = audit(&mut shop, "create", "customer");
    assert_eq!(rows.len(), 5, "expected 5 create/customer rows, got {rows:?}");

    let abu = rows.iter().find(|r| r["entity_id"] == created_id).expect("أبو عمر row");
    assert_eq!(abu["user"], sara_id);
    assert_eq!(abu["username"], "sara");
    assert_eq!(details(abu), json!({"name": "أبو عمر", "phone": "0790000000"}));

    let nophone = rows.iter().find(|r| r["entity_id"] == no_phone_id).expect("NoPhone row");
    assert_eq!(details(nophone), json!({"name": "NoPhone"}));
    assert!(details(nophone).as_object().unwrap().get("phone").is_none());

    for name in ["TabNew", "DebtNew", "DebtEditedNew"] {
        assert_eq!(
            rows.iter().filter(|r| details(r)["name"] == name).count(),
            1,
            "expected one create/customer row for {name} in {rows:?}"
        );
    }
}

#[test]
fn wrong_passwords_are_audited_with_screen_count_and_wait_seconds_without_logging_waits_or_unknowns() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let sara_id = user_id_by_name(&mut shop, "sara");
    shop.logout();

    // Unknown username writes no entry.
    assert_eq!(
        shop.call_err("auth_login", json!({"username": "ghost", "password": "wrong"}))
            .0,
        "invalid_credentials"
    );

    // 1st to 5th wrong passwords for sara at login.
    for _ in 1..=5 {
        assert_eq!(
            shop.call_err("auth_login", json!({"username": "sara", "password": "wrong"}))
                .0,
            "invalid_credentials"
        );
    }

    // Any password during the wait writes no entry.
    assert_eq!(
        shop.call_err("auth_login", json!({"username": "sara", "password": "password2"}))
            .0,
        "too_many_attempts"
    );

    // Clear the wait and lock sara's session to test unlock.
    sql(&shop, "UPDATE password_attempts SET retry_at = retry_at - 60000000");
    shop.login("sara", "password2");
    shop.call("auth_lock", json!({})).expect("auth_lock");
    assert_eq!(
        shop.call_err("auth_unlock", json!({"password": "wrong"})).0,
        "invalid_credentials"
    );
    shop.logout();

    shop.login(OWNER, OWNER_PASSWORD);
    let rows = audit(&mut shop, "wrong_password", "user");
    assert_eq!(rows.len(), 6, "expected 5 login + 1 unlock rows, got {rows:?}");

    // Rows come back newest first.
    assert_eq!(rows[0]["entity_id"], sara_id);
    assert!(rows[0]["user"].is_null());
    assert!(rows[0]["username"].is_null());
    assert_eq!(rows[0]["entity_label"], "sara");
    assert_eq!(
        details(&rows[0]),
        json!({"screen": "unlock", "failed_attempts": 1})
    );

    let fifth = &rows[1];
    assert_eq!(fifth["entity_id"], sara_id);
    assert!(fifth["user"].is_null());
    assert_eq!(
        details(fifth),
        json!({"screen": "login", "failed_attempts": 5, "wait_seconds": 30})
    );

    let first = &rows[5];
    assert_eq!(first["entity_id"], sara_id);
    assert!(first["user"].is_null());
    assert_eq!(
        details(first),
        json!({"screen": "login", "failed_attempts": 1})
    );
    assert!(details(first).as_object().unwrap().get("wait_seconds").is_none());
}

#[test]
fn cash_movement_create_records_the_trimmed_reason_in_audit_details() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("50.00");
    let movement_id = shop
        .call(
            "cash_movement_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "session": drawer,
                "kind": "cash_out",
                "amount": "5.00",
                "reason": "  bread  ",
            }),
        )
        .expect("cash_movement_create")["movement"]["id"]
        .as_i64()
        .unwrap();

    let rows = audit(&mut shop, "create", "register_movement");
    let entry = rows
        .iter()
        .find(|row| row["entity_id"] == movement_id)
        .expect("cash movement audit entry");
    assert_eq!(details(entry)["reason"], "bread");
}

#[test]
fn audit_search_skips_details_values_that_are_not_text_without_failing() {
    let mut shop = Shop::new();
    sql(
        &shop,
        r#"INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) VALUES
           (NULL,'probe','thing',1,1893456000000000,
            '{"reason":55,"name":{"from":"Zzold","to":"Zznew"},"product":true,"customer_name":{"from":"Qqfrom","to":"Qqto"},"source_name":null}'),
           (NULL,'probe','thing',2,1893456000000001,'{"name":"Visible"}')"#,
    );

    for not_text in ["55", "zznew", "qqto", "true"] {
        let found = shop
            .rows("audit_list", json!({"search": not_text, "limit": 200}))
            .expect("a search never fails on odd stored values");
        assert!(
            found.as_array().unwrap().is_empty(),
            "{not_text:?} must not match a value that is not text: {found:?}"
        );
    }
    let found = shop
        .rows("audit_list", json!({"search": "visible", "limit": 200}))
        .expect("audit_list visible");
    let found = found.as_array().unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["entity_id"], 2);
}

// ---------------------------------------------------------------- password guess limits (10.4)

fn attempt_row(shop: &Shop, username: &str) -> Option<(i64, Option<i64>)> {
    use rusqlite::OptionalExtension;
    Connection::open(&shop.paths.database)
        .expect("open shop database")
        .query_row(
            "SELECT pa.failed_attempts, pa.retry_at
             FROM password_attempts pa JOIN users u ON u.id = pa.user_id
             WHERE u.username = ?1",
            [username],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .expect("query password_attempts")
}

fn attempt_count(shop: &Shop) -> i64 {
    Connection::open(&shop.paths.database)
        .expect("open shop database")
        .query_row("SELECT count(*) FROM password_attempts", [], |row| row.get(0))
        .expect("count password_attempts")
}

#[test]
fn wrong_passwords_at_login_wait_after_five_tries_double_after_the_wait_and_clear_on_success() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    shop.logout();

    let try_login = |shop: &mut Shop, password: &str| {
        shop.run("auth_login", json!({"username": "sara", "password": password}))
    };

    // 1st to 4th wrong passwords: invalid_credentials, counter 1..=4, no wait.
    for expected_count in 1..=4 {
        let err = try_login(&mut shop, "wrong").unwrap_err();
        assert_eq!(err.code, "invalid_credentials");
        assert_eq!(attempt_row(&shop, "sara"), Some((expected_count, None)));
    }

    // 5th wrong password: invalid_credentials, counter 5, 30-second wait starts.
    let fifth = try_login(&mut shop, "wrong").unwrap_err();
    assert_eq!(fifth.code, "invalid_credentials");
    let (failed, retry_at) = attempt_row(&shop, "sara").expect("attempt row after 5th wrong");
    assert_eq!(failed, 5);
    assert!(retry_at.is_some());

    // During the wait, even the right password returns too_many_attempts (1..=30) and creates no session.
    let waiting = try_login(&mut shop, "password2").unwrap_err();
    assert_eq!(waiting.code, "too_many_attempts");
    assert_eq!(
        waiting.message,
        "Too many wrong passwords. Wait before trying again."
    );
    let secs = waiting
        .details
        .as_ref()
        .and_then(|d| d["retry_after_seconds"].as_i64())
        .expect("retry_after_seconds");
    assert!((1..=30).contains(&secs), "expected 1..=30, got {secs}");
    assert_eq!(
        shop.call("auth_me", json!({})),
        Err("unauthenticated".into())
    );

    // Move retry_at into the past so the first wait has ended, then give another wrong password.
    sql(&shop, "UPDATE password_attempts SET retry_at = retry_at - 60000000");
    let sixth = try_login(&mut shop, "wrong").unwrap_err();
    assert_eq!(sixth.code, "invalid_credentials");
    let doubled = try_login(&mut shop, "password2").unwrap_err();
    assert_eq!(doubled.code, "too_many_attempts");
    let secs2 = doubled
        .details
        .as_ref()
        .and_then(|d| d["retry_after_seconds"].as_i64())
        .expect("retry_after_seconds");
    assert!((31..=60).contains(&secs2), "expected 31..=60, got {secs2}");

    // Move retry_at into the past again: the right password signs in and clears the counter row.
    sql(&shop, "UPDATE password_attempts SET retry_at = retry_at - 120000000");
    let session = try_login(&mut shop, "password2").expect("right password signs in after wait");
    assert_eq!(session["user"]["username"], "sara");
    assert_eq!(attempt_row(&shop, "sara"), None);
}

#[test]
fn password_wait_survives_reopening_the_app() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    shop.logout();

    for _ in 0..5 {
        let err = shop
            .run("auth_login", json!({"username": "sara", "password": "wrong"}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_credentials");
    }

    shop.restart();

    let err = shop
        .run("auth_login", json!({"username": "sara", "password": "password2"}))
        .unwrap_err();
    assert_eq!(err.code, "too_many_attempts");
    let secs = err
        .details
        .as_ref()
        .and_then(|d| d["retry_after_seconds"].as_i64())
        .expect("retry_after_seconds");
    assert!((1..=30).contains(&secs), "expected 1..=30, got {secs}");
}

#[test]
fn unknown_and_inactive_usernames_are_never_counted_in_password_attempts() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let sara_id = shop
        .call("users_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == "sara")
        .unwrap()["id"]
        .clone();
    shop.call("user_update", json!({"id": sara_id, "is_active": false}))
        .unwrap();
    shop.logout();

    for _ in 0..10 {
        let err = shop
            .run("auth_login", json!({"username": "nobody", "password": "wrong"}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_credentials");
    }
    for _ in 0..6 {
        let err = shop
            .run("auth_login", json!({"username": "sara", "password": "wrong"}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_credentials");
    }
    assert_eq!(attempt_count(&shop), 0);
}

#[test]
fn lock_screen_unlock_shares_the_password_wait_counter_with_login() {
    let mut shop = Shop::new();
    shop.call("auth_lock", json!({})).unwrap();

    for _ in 0..5 {
        let err = shop
            .run("auth_unlock", json!({"password": "wrong"}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_credentials");
    }

    // The right password on the lock screen gets too_many_attempts and leaves the session locked.
    let blocked = shop
        .run("auth_unlock", json!({"password": OWNER_PASSWORD}))
        .unwrap_err();
    assert_eq!(blocked.code, "too_many_attempts");
    let secs = blocked
        .details
        .as_ref()
        .and_then(|d| d["retry_after_seconds"].as_i64())
        .expect("retry_after_seconds");
    assert!((1..=30).contains(&secs), "expected 1..=30, got {secs}");
    assert_eq!(shop.call("auth_me", json!({})).unwrap()["locked"], true);

    // Signing out and trying to log in as the owner shares the same counter and wait.
    shop.logout();
    let login_blocked = shop
        .run("auth_login", json!({"username": OWNER, "password": OWNER_PASSWORD}))
        .unwrap_err();
    assert_eq!(login_blocked.code, "too_many_attempts");
}

#[test]
fn password_reset_and_owner_recovery_clear_the_password_wait_counter() {
    let mut shop = Shop::new();
    let recovery_code = shop.recovery_code().to_string();
    shop.add_cashier("sara");
    let sara_id = shop
        .call("users_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == "sara")
        .unwrap()["id"]
        .clone();
    shop.logout();

    // Put sara into a wait.
    for _ in 0..5 {
        assert_eq!(
            shop.run("auth_login", json!({"username": "sara", "password": "wrong"}))
                .unwrap_err()
                .code,
            "invalid_credentials"
        );
    }
    assert_eq!(
        shop.run("auth_login", json!({"username": "sara", "password": "password2"}))
            .unwrap_err()
            .code,
        "too_many_attempts"
    );

    // Owner resets sara's password -> sara's counter is cleared and she can sign in at once.
    shop.login(OWNER, OWNER_PASSWORD);
    shop.call(
        "auth_reset_password",
        json!({"user_id": sara_id, "new_password": "newpass99"}),
    )
    .expect("reset sara password");
    assert_eq!(attempt_row(&shop, "sara"), None);
    shop.logout();
    let sara_session = shop
        .call("auth_login", json!({"username": "sara", "password": "newpass99"}))
        .expect("sara can sign in at once after reset");
    assert_eq!(sara_session["user"]["username"], "sara");
    shop.set_session(Some(
        sara_session["session_id"].as_str().expect("session_id").to_owned(),
    ));
    shop.logout();

    // Put the owner into a wait, then recover with the recovery code -> owner's counter is cleared.
    for _ in 0..5 {
        assert_eq!(
            shop.run("auth_login", json!({"username": OWNER, "password": "wrong"}))
                .unwrap_err()
                .code,
            "invalid_credentials"
        );
    }
    assert_eq!(
        shop.run("auth_login", json!({"username": OWNER, "password": OWNER_PASSWORD}))
            .unwrap_err()
            .code,
        "too_many_attempts"
    );
    shop.call(
        "auth_recover",
        json!({"recovery_code": recovery_code, "new_password": "recovered9"}),
    )
    .expect("recover owner password");
    assert_eq!(attempt_row(&shop, OWNER), None);
    let owner_session = shop
        .call("auth_login", json!({"username": OWNER, "password": "recovered9"}))
        .expect("owner can sign in at once after recovery");
    assert_eq!(owner_session["user"]["username"], OWNER);
}

#[test]
fn counting_wrong_passwords_does_not_depend_on_the_daily_copy() {
    let mut shop = Shop::new();
    shop.logout();
    // Block the daily backup folder by placing a regular file where `backups/daily` belongs.
    std::fs::create_dir_all(&shop.paths.backups).expect("backups dir");
    let daily = shop.paths.backups.join("daily");
    if daily.is_dir() {
        std::fs::remove_dir_all(&daily).expect("clear daily dir");
    }
    std::fs::write(&daily, b"not a directory").expect("block daily dir");

    for _ in 0..5 {
        let err = shop
            .run("auth_login", json!({"username": OWNER, "password": "wrong"}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_credentials");
    }
    let blocked = shop
        .run("auth_login", json!({"username": OWNER, "password": OWNER_PASSWORD}))
        .unwrap_err();
    assert_eq!(blocked.code, "too_many_attempts");
    assert_eq!(attempt_row(&shop, OWNER).map(|(n, _)| n), Some(5));
}

// ---------------------------------------------------------------- the blind count

fn count_rows(shop: &Shop, table: &str) -> i64 {
    Connection::open(&shop.paths.database)
        .expect("open the shop database")
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))
        .expect("count rows")
}

fn cash_movement(drawer: i64, kind: &str, amount: &str, reference: &str) -> Value {
    json!({
        "client_reference": reference,
        "session": drawer,
        "kind": kind,
        "amount": amount,
        "reason": "Supplies",
    })
}

// A shift with one 30.00 cash sale, sara (a cashier) at the till and the owner back at the screen.
fn shop_with_cash_sale_by_sara() -> (Shop, i64) {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    let drawer = shop.open_drawer("100.00");
    shop.sell(&[(tea, 3, "10.00")], "30.00", "cash", None);
    (shop, drawer)
}

#[test]
fn a_cashier_gets_no_money_totals_from_history_so_she_cannot_work_out_the_drawer() {
    let (mut shop, _) = shop_with_cash_sale_by_sara();

    // Today and Cash are the filters that would let her add the float to the cash sales.
    for filter in [json!({"preset": "today", "method": "cash"}), json!({}), json!({"limit": 1})] {
        let page = shop.call("sales_list", filter.clone()).expect("sales_list");
        assert!(page["summary"].is_null(), "a cashier's {filter} page has a summary: {page}");
        assert_eq!(page["rows"].as_array().unwrap().len(), 1, "the rows stay for {filter}");
    }
    let later = shop
        .call("sales_list", json!({"preset": "today", "limit": 1, "offset": 1}))
        .expect("later page");
    assert!(later["summary"].is_null());

    shop.login(OWNER, OWNER_PASSWORD);
    let page = shop
        .call("sales_list", json!({"preset": "today", "method": "cash"}))
        .expect("owner sales_list");
    assert_eq!(page["summary"]["order_count"], 1);
    assert_eq!(page["summary"]["total_sales"], "30.00");
}

#[test]
fn only_the_owner_can_read_the_payment_list() {
    let (mut shop, _) = shop_with_cash_sale_by_sara();

    assert_eq!(shop.call_err("payments_history", json!({"preset": "today"})).0, "forbidden");

    shop.login(OWNER, OWNER_PASSWORD);
    let payments = shop
        .rows("payments_history", json!({"preset": "today"}))
        .expect("owner payments_history");
    assert_eq!(payments.as_array().unwrap().len(), 1);
}

#[test]
fn a_cashier_cannot_take_cash_out_of_the_drawer_but_can_put_cash_in_and_the_owner_can_do_both() {
    let (mut shop, drawer) = shop_with_cash_sale_by_sara();
    let movements = count_rows(&shop, "register_movements");
    let receipts = count_rows(&shop, "operation_receipts");
    let audits = count_rows(&shop, "audit_log");

    // The refusal is the same for a small and a huge amount: it must not say whether the drawer
    // holds that much.
    for amount in ["1.00", "999999.00"] {
        let reference = Uuid::new_v4().to_string();
        let input = cash_movement(drawer, "cash_out", amount, &reference);
        assert_eq!(shop.call_err("cash_movement_create", input.clone()).0, "forbidden");
        // A retry with the same reference is refused the same way.
        assert_eq!(shop.call_err("cash_movement_create", input).0, "forbidden");
    }
    assert_eq!(count_rows(&shop, "register_movements"), movements);
    assert_eq!(count_rows(&shop, "operation_receipts"), receipts);
    assert_eq!(count_rows(&shop, "audit_log"), audits);

    let put_in = shop
        .call(
            "cash_movement_create",
            cash_movement(drawer, "cash_in", "5.00", &Uuid::new_v4().to_string()),
        )
        .expect("a cashier can put cash in");
    assert_eq!(put_in["movement"]["kind"], "cash_in");

    shop.login(OWNER, OWNER_PASSWORD);
    let taken = shop
        .call(
            "cash_movement_create",
            cash_movement(drawer, "cash_out", "20.00", &Uuid::new_v4().to_string()),
        )
        .expect("the owner can take cash out");
    assert_eq!(taken["movement"]["kind"], "cash_out");
}

#[test]
fn a_cash_out_saved_by_an_owner_cannot_be_replayed_once_that_person_is_only_a_cashier() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    shop.call(
        "user_create",
        json!({"username": "owner2", "password": "temp_pass1", "role": "admin"}),
    )
    .expect("create second owner");
    shop.login("owner2", "temp_pass1");
    let changed = shop
        .call(
            "auth_change_password",
            json!({"current": "temp_pass1", "new_password": "owner2_pass"}),
        )
        .expect("owner2 password");
    shop.set_session(Some(changed["session_id"].as_str().unwrap().to_owned()));
    let drawer = shop.open_drawer("50.00");
    let reference = Uuid::new_v4().to_string();
    let input = cash_movement(drawer, "cash_out", "5.00", &reference);
    shop.call("cash_movement_create", input.clone()).expect("owner2 takes cash out");

    shop.login(OWNER, OWNER_PASSWORD);
    let owner2 = shop
        .call("users_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|user| user["username"] == "owner2")
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    shop.call("user_update", json!({"id": owner2, "role": "user"})).expect("demote owner2");

    shop.login("owner2", "owner2_pass");
    assert_eq!(shop.call_err("cash_movement_create", input).0, "forbidden");
    assert_eq!(count_rows(&shop, "register_movements"), 1);
}

// ---------------------------------------------------------------- names with a space

#[test]
fn a_name_may_have_single_spaces_and_is_tidied_when_saved_and_when_signing_in() {
    let mut shop = Shop::new();
    let create = |shop: &mut Shop, username: &str| {
        shop.call(
            "user_create",
            json!({"username": username, "password": "password1", "role": "user"}),
        )
    };
    let made = create(&mut shop, "  أبو   كريم ").expect("a name with spaces");
    assert_eq!(made["username"], "أبو كريم");
    assert_eq!(create(&mut shop, "أبو كريم"), Err("username_taken".into()));

    // Only the ordinary space counts as one.
    for bad in [
        "",
        " ",
        "a\tb",
        "a\nb",
        "sara\t",
        "a\u{00A0}b",
        "a\u{3000}b",
    ] {
        let error = shop
            .run(
                "user_create",
                json!({"username": bad, "password": "password1", "role": "user"}),
            )
            .unwrap_err();
        assert_eq!(error.code, "validation", "{bad:?}");
        let error = serde_json::to_value(error).unwrap();
        assert!(error["fields"]["username"].is_array(), "{bad:?}: {error}");
    }
    // 150 characters are counted after tidying.
    let longest = format!("  {}   b  ", "a".repeat(148));
    assert_eq!(
        create(&mut shop, &longest).expect("150 characters")["username"],
        format!("{} b", "a".repeat(148))
    );
    assert_eq!(
        create(&mut shop, &"a".repeat(151)),
        Err("validation".into())
    );

    shop.login(" أبو    كريم  ", "password1");
    assert_eq!(
        shop.call("auth_me", json!({})).unwrap()["user"]["username"],
        "أبو كريم"
    );
    shop.logout();

    // However it is typed, wrong passwords count against the one account.
    for typed in [
        "أبو كريم",
        "أبو  كريم",
        " أبو كريم",
        "أبو كريم ",
        "  أبو كريم",
    ] {
        assert_eq!(
            shop.call(
                "auth_login",
                json!({"username": typed, "password": "wrong"})
            ),
            Err("invalid_credentials".into())
        );
    }
    assert_eq!(
        shop.call(
            "auth_login",
            json!({"username": "أبو كريم", "password": "password1"})
        ),
        Err("too_many_attempts".into())
    );
}

#[test]
fn the_owner_of_a_new_shop_may_have_a_name_with_a_space() {
    let mut shop = Shop::empty();
    let mut input = common::setup_input();
    input["username"] = json!(" Abu   Karim ");
    shop.call("setup_create", input).expect("setup_create");
    shop.login("Abu  Karim", OWNER_PASSWORD);
    assert_eq!(
        shop.call("auth_me", json!({})).unwrap()["user"]["username"],
        "Abu Karim"
    );
}
