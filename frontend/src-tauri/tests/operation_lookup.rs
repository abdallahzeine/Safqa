//! "Was my request saved?" must answer yes only for that very request.

mod common;

use common::{Shop, payment_input, sale_input};
use serde_json::{Value, json};
use uuid::Uuid;

fn lookup(shop: &mut Shop, command: &str, request: &Value) -> Value {
    shop.lookup(command, request).expect("operation_lookup")
}

fn reference() -> String {
    Uuid::new_v4().to_string()
}

fn mismatch() -> Value {
    json!({"state": "mismatch"})
}

#[test]
fn a_matching_sale_is_committed_even_when_written_differently() {
    let mut shop = Shop::new();
    let sizes = shop.product("Tea", &[("Small", "1.00"), ("Large", "2.00")]);
    let reference = reference();
    let sent = sale_input(
        &reference,
        &[(sizes[0], 1, "1.00"), (sizes[1], 1, "2.00")],
        "3.00",
        "card",
        None,
    );
    shop.call("sale_create", sent.clone()).expect("sale_create");

    // Same sale to the shop: line order and spaces around the note do not count.
    let mut same = sale_input(
        &reference,
        &[(sizes[1], 1, "2.00"), (sizes[0], 1, "1.00")],
        "3.00",
        "card",
        None,
    );
    same["notes"] = json!("  ");

    for request in [&sent, &same] {
        let found = lookup(&mut shop, "sale_create", request);
        assert_eq!(found["state"], "committed");
        assert_eq!(found["command"], "sale_create");
        assert_eq!(found["result"]["duplicate"], true);
    }
}

#[test]
fn another_payload_under_the_same_reference_is_a_mismatch() {
    let mut shop = Shop::new();
    let size = shop.product("Tea", &[("Standard", "1.00")])[0];
    let reference = reference();
    let sent = sale_input(&reference, &[(size, 1, "1.00")], "1.00", "card", None);
    shop.call("sale_create", sent.clone()).expect("sale_create");

    let other = sale_input(&reference, &[(size, 2, "1.00")], "2.00", "card", None);
    assert_eq!(lookup(&mut shop, "sale_create", &other), mismatch());

    // A request that is not even valid cannot be the saved one.
    let mut broken = sent;
    broken["amount_paid"] = json!("lots");
    assert_eq!(lookup(&mut shop, "sale_create", &broken), mismatch());
}

#[test]
fn another_command_under_the_same_reference_is_a_mismatch() {
    let mut shop = Shop::new();
    let reference = reference();
    let debt = json!({
        "client_reference": reference,
        "customer_name": "Ahmad",
        "original_amount": "5.00",
    });
    shop.call("debt_create", debt).expect("debt_create");

    let drawer = json!({"client_reference": reference, "opening_float": "5.00"});
    assert_eq!(lookup(&mut shop, "register_open", &drawer), mismatch());
    assert_eq!(lookup(&mut shop, "no_such_command", &drawer), mismatch());
}

#[test]
fn a_request_carrying_another_reference_is_a_mismatch() {
    let mut shop = Shop::new();
    let reference = reference();
    let mut debt = json!({
        "client_reference": reference,
        "customer_name": "Ahmad",
        "original_amount": "5.00",
    });
    shop.call("debt_create", debt.clone()).expect("debt_create");

    debt["client_reference"] = json!(Uuid::new_v4().to_string());
    let found = shop
        .call(
            "operation_lookup",
            json!({"client_reference": reference, "command": "debt_create", "request": debt}),
        )
        .expect("operation_lookup");
    assert_eq!(found, mismatch());
}

#[test]
fn every_recorded_command_matches_its_own_request() {
    let mut shop = Shop::new();
    let open = json!({"client_reference": reference(), "opening_float": "10.00", "note": " am "});
    let drawer = shop
        .call("register_open", open.clone())
        .expect("register_open")["session"]["id"]
        .as_i64()
        .expect("drawer id");
    let movement = json!({
        "client_reference": reference(),
        "session": drawer,
        "kind": "cash_in",
        "amount": "2.00",
        "reason": " change ",
    });
    shop.call("cash_movement_create", movement.clone())
        .expect("cash_movement_create");
    let debt = json!({
        "client_reference": reference(),
        "customer_name": " Ahmad ",
        "original_amount": "5.00",
    });
    let debt_id = shop.call("debt_create", debt.clone()).expect("debt_create")["debt"]["id"]
        .as_i64()
        .expect("debt id");
    let payment = payment_input(&reference(), debt_id, "1.00", "cash");
    shop.call("debt_payment_create", payment.clone())
        .expect("debt_payment_create");

    for (command, request, field, other) in [
        ("register_open", open, "opening_float", json!("11.00")),
        ("cash_movement_create", movement, "kind", json!("cash_out")),
        ("debt_create", debt, "customer_name", json!("Sami")),
        ("debt_payment_create", payment, "amount", json!("2.00")),
    ] {
        let found = lookup(&mut shop, command, &request);
        assert_eq!(found["state"], "committed", "{command}");
        assert_eq!(found["command"], command);

        let mut changed = request;
        changed[field] = other;
        assert_eq!(
            lookup(&mut shop, command, &changed),
            mismatch(),
            "{command}"
        );
    }
}

#[test]
fn another_persons_saved_request_is_a_mismatch_and_an_unused_reference_is_absent() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let size = shop.product("Tea", &[("Standard", "1.00")])[0];
    shop.login("sara", "password2");
    let sent = sale_input(&reference(), &[(size, 1, "1.00")], "1.00", "card", None);
    shop.call("sale_create", sent.clone()).expect("sale_create");

    shop.login(common::OWNER, common::OWNER_PASSWORD);
    assert_eq!(lookup(&mut shop, "sale_create", &sent), mismatch());

    let unused = sale_input(&reference(), &[(size, 1, "1.00")], "1.00", "card", None);
    assert_eq!(
        lookup(&mut shop, "sale_create", &unused),
        json!({"state": "absent"})
    );
}
