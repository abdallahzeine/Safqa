//! Phase 5: idle lock, recovery code, password change rules and the catalog and settings audit.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use rusqlite::Connection;
use serde_json::{Value, json};

const START: &str = "2026-11-22T06:00:00.000000Z";

fn details(entry: &Value) -> Value {
    serde_json::from_str(entry["details"].as_str().expect("details text")).expect("details JSON")
}

fn audit(shop: &mut Shop, action: &str, entity_type: &str) -> Vec<Value> {
    shop.call(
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
    // Activity counts from the last call, not from the sign-in.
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
    // Moving the clock back does not undo a lock.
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
    // auth_me looks at the lock without keeping the session awake.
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
    // Another person's password does not open this session.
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
fn the_idle_time_setting_takes_whole_minutes_from_one_to_sixty() {
    let mut shop = Shop::new();
    for bad in ["0", "61", "", "ten", "1.5", "-5", "05"] {
        assert_eq!(
            shop.call(
                "settings_save",
                json!({"values": {"idle_lock_minutes": bad}})
            ),
            Err("validation".into()),
            "{bad:?}"
        );
    }
    for good in ["1", "60", "10"] {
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

// ---------------------------------------------------------------- password rules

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
    // Typed in lower case without dashes, with spaces around.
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
        .call("audit_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
    {
        let text = row["details"].as_str().unwrap();
        assert!(!text.contains(&code) && !text.contains(&fresh));
    }

    // The used code is spent; the fresh one works.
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
    // The count survives a restart.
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
    // Success clears the count.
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
        json!({"created_at": null, "username": null})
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

// ---------------------------------------------------------------- audit trail

#[test]
fn settings_changes_are_audited_with_old_and_new_values() {
    let mut shop = Shop::new();
    shop.call(
        "settings_save",
        json!({"values": {"shop_name": "Corner", "currency": "SYP", "idle_lock_minutes": "15"}}),
    )
    .unwrap();
    let rows = audit(&mut shop, "update", "setting");
    let mut changes: Vec<Value> = rows.iter().map(details).collect();
    changes.sort_by_key(|value| value["key"].as_str().unwrap().to_string());
    assert_eq!(
        changes,
        vec![
            json!({"key": "idle_lock_minutes", "from": null, "to": "15"}),
            json!({"key": "shop_name", "from": "Test", "to": "Corner"}),
        ]
    );
    assert!(rows.iter().all(|row| row["username"] == OWNER));
    // Saving the same values again writes nothing.
    shop.call(
        "settings_save",
        json!({"values": {"shop_name": "Corner", "idle_lock_minutes": "15"}}),
    )
    .unwrap();
    assert_eq!(audit(&mut shop, "update", "setting").len(), 2);
}

#[test]
fn product_size_price_and_switch_changes_are_audited() {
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

    // Rename, recategorise, reprice Small, rename Large, drop nothing, add Medium.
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

    // Removing an unused size.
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
    assert!(removed.contains(
        &json!({"product": "Green tea", "name": "Big", "price": "2.00",
        "forced": false, "deleted": true, "deactivated": false})
    ));

    // A save with no change writes nothing.
    let before = shop
        .call("audit_list", json!({}))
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
        shop.call("audit_list", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        before
    );

    // Switching off and on.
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
}

#[test]
fn deleting_an_unused_product_or_size_is_audited() {
    let mut shop = Shop::new();
    let sizes = shop.product("Juice", &[("Cup", "1.00"), ("Jug", "3.00")]);
    shop.call("variant_delete", json!({"id": sizes[1], "force": false}))
        .unwrap();
    let rows = audit(&mut shop, "delete", "variant");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        details(&rows[0]),
        json!({"name": "Jug", "product": "Juice", "forced": false, "deleted": true, "deactivated": false})
    );
    let product = shop.call("products_list", json!({})).unwrap()[0]["id"].clone();
    shop.call("product_delete", json!({"id": product, "force": false}))
        .unwrap();
    let rows = audit(&mut shop, "delete", "product");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        details(&rows[0]),
        json!({"name": "Juice", "forced": false, "deleted": true, "deactivated": false})
    );
}
