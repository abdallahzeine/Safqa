//! A sign-in whose user can no longer be authorized must not block the next sign-in.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use rusqlite::Connection;
use serde_json::{Value, json};
use uuid::Uuid;

/// A shop where cashier "sara" is the one signed in.
fn shop_with_sara_signed_in() -> Shop {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    shop
}

// Change the data behind the running app's back.
fn sql(shop: &Shop, statement: &str) {
    let db = Connection::open(&shop.paths.database).expect("open the shop database");
    db.execute_batch(statement).expect("sql");
}

fn sign_in_owner(shop: &mut Shop) -> Result<Value, String> {
    shop.set_session(None);
    shop.call(
        "auth_login",
        json!({"username": OWNER, "password": OWNER_PASSWORD}),
    )
}

fn assert_session_is_retired_after(statement: &str) {
    let mut shop = shop_with_sara_signed_in();
    sql(&shop, statement);

    assert_eq!(
        shop.call("products_list", json!({})),
        Err("unauthenticated".to_string())
    );

    let signed_in = sign_in_owner(&mut shop).expect("the owner can sign in");
    assert_eq!(signed_in["user"]["username"], OWNER);
}

#[test]
fn after_the_signed_in_user_is_switched_off_someone_else_can_sign_in() {
    assert_session_is_retired_after("UPDATE users SET is_active=0 WHERE username='sara'");
}

#[test]
fn after_the_signed_in_user_loses_their_profile_someone_else_can_sign_in() {
    assert_session_is_retired_after(
        "DELETE FROM user_profiles WHERE user_id=(SELECT id FROM users WHERE username='sara')",
    );
}

#[test]
fn a_request_from_an_old_session_does_not_end_the_current_one() {
    let mut shop = shop_with_sara_signed_in();
    let current = shop.session();
    // Even with the user switched off, a stale request proves nothing about this session.
    sql(&shop, "UPDATE users SET is_active=0 WHERE username='sara'");

    shop.set_session(Some(Uuid::new_v4().to_string()));
    assert_eq!(
        shop.call("products_list", json!({})),
        Err("stale_session".to_string())
    );
    assert_eq!(
        sign_in_owner(&mut shop),
        Err("already_authenticated".to_string())
    );

    sql(&shop, "UPDATE users SET is_active=1 WHERE username='sara'");
    shop.set_session(current);
    shop.call("products_list", json!({}))
        .expect("the current session still works");
}
