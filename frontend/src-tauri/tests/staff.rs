//! Story 2.9: staff. See IMPLEMENTATION-PLAN.md, section 2.9.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use serde_json::{Value, json};

// The owner as the staff list shows them right now.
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

// The owner's own user id.
fn owner_id(shop: &mut Shop) -> i64 {
    owner_now(shop)["id"].as_i64().expect("user id")
}

// 1. The owner cannot switch their own account off (they would lock themself out).
#[test]
fn the_owner_cannot_switch_themself_off() {
    let mut shop = Shop::new();
    let me = owner_id(&mut shop);

    let (code, _details) = shop.call_err("user_update", json!({"id": me, "is_active": false}));

    assert_eq!(code, "self_deactivation");
    assert_eq!(owner_now(&mut shop)["is_active"], true);
}

// 2. The shop must always keep one owner: the only owner cannot become a cashier.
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
        .call(
            "audit_list",
            json!({"action": "update", "entity_type": "user", "limit": 1}),
        )
        .unwrap();
    assert_eq!(audit.as_array().unwrap().len(), 1);
    assert_eq!(audit[0]["user"], owner);
    assert_eq!(audit[0]["entity_id"], id);
    assert_eq!(audit[0]["entity_label"], "sara");
    assert_eq!(audit[0]["username"], OWNER);
    assert_eq!(
        serde_json::from_str::<Value>(audit[0]["details"].as_str().unwrap()).unwrap(),
        json!({"password_reset": true})
    );
}

#[test]
fn a_cashier_cannot_manage_staff_and_a_disabled_cashier_stays_locked_out() {
    let mut shop = Shop::new();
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
    let deactivate = json!({"id": id, "is_active": false});
    assert_eq!(shop.call_err("users_list", json!({})).0, "forbidden");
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
}

#[cfg(feature = "desktop")]
#[test]
fn queued_owner_work_loses_authority_after_the_session_rotates() {
    use safqa::{
        auth_commands, data_root,
        db::Paths,
        dto::{AppStatus, Empty},
        migrations::SCHEMA_VERSION,
        settings_commands,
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
                auth_commands::auth_login(
                    store,
                    json!({"input": {"username": OWNER, "password": OWNER_PASSWORD}}),
                )
            })
            .await
            .unwrap();
        let old = owner.session_id.to_string();
        let generation = state
            .blocking({
                let old = old.clone();
                move |store| store.generation(&old)
            })
            .await
            .unwrap();
        let changed = state
            .blocking(move |store| {
                auth_commands::auth_change_password(
                    store,
                    json!({"request": {
                        "session_id": old,
                        "input": {"current": OWNER_PASSWORD, "new_password": "morning9"}
                    }}),
                )
            })
            .await
            .unwrap();
        assert_eq!(changed.user.username, OWNER);
        let stale = state
            .authenticated(generation, Gate::Admin, move |store, _| {
                settings_commands::settings_save(
                    store,
                    json!({"request": {
                        "session_id": changed.session_id,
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
    let session = auth_commands::auth_login(
        &mut reopened,
        json!({
            "input": {"username": OWNER, "password": "morning9"}
        }),
    )
    .unwrap();
    let settings = settings_commands::settings_get(
        &reopened,
        json!({
            "request": {"session_id": session.session_id, "input": {}}
        }),
    )
    .unwrap();
    assert_eq!(
        settings
            .iter()
            .find(|setting| setting.key == "shop_name")
            .unwrap()
            .value,
        "Test"
    );
}
