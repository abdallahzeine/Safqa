//! Retry safety: looking up saved requests by reference and storing pending requests per user.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, customer_payment_input, payment_input, sale_input};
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
fn lookup_reports_mismatch_for_different_payload_command_or_inner_reference() {
    let mut shop = Shop::new();
    let size = shop.product("Tea", &[("Standard", "1.00")])[0];

    let sale_ref = reference();
    let sent = sale_input(&sale_ref, &[(size, 1, "1.00")], "1.00", "card", None);
    shop.call("sale_create", sent.clone()).expect("sale_create");

    // Different payload under the same reference.
    let other = sale_input(&sale_ref, &[(size, 2, "1.00")], "2.00", "card", None);
    assert_eq!(lookup(&mut shop, "sale_create", &other), mismatch());

    // Invalid payload cannot match the saved one.
    let mut broken = sent;
    broken["amount_paid"] = json!("lots");
    assert_eq!(lookup(&mut shop, "sale_create", &broken), mismatch());

    // Different command or unknown command under the same reference.
    let debt_ref = reference();
    let mut debt = json!({
        "client_reference": debt_ref,
        "customer_name": "Ahmad",
        "original_amount": "5.00",
    });
    shop.call("debt_create", debt.clone()).expect("debt_create");

    let drawer = json!({"client_reference": debt_ref, "opening_float": "5.00"});
    assert_eq!(lookup(&mut shop, "register_open", &drawer), mismatch());
    assert_eq!(lookup(&mut shop, "no_such_command", &drawer), mismatch());

    // Request carrying a different client_reference than the lookup key.
    debt["client_reference"] = json!(reference());
    let found = shop
        .call(
            "operation_lookup",
            json!({"client_reference": debt_ref, "command": "debt_create", "request": debt}),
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

// Sends the request twice. The second answer is the first one, marked as a repeat.
fn sent_twice(shop: &mut Shop, command: &str, request: Value) -> Value {
    let first = shop.call(command, request.clone()).expect(command);
    assert_eq!(first["duplicate"], false, "{command}");
    let again = shop.call(command, request).expect(command);
    let mut saved = first.clone();
    saved["duplicate"] = json!(true);
    assert_eq!(again, saved, "{command}");
    first
}

#[test]
fn every_recorded_command_answers_a_repeat_with_its_saved_result() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let sale = |shop: &mut Shop| {
        let request = sale_input(&reference(), &[(tea, 1, "10.00")], "10.00", "card", None);
        sent_twice(shop, "sale_create", request)
    };
    let debt = |shop: &mut Shop, name: &str| {
        let request = json!({"client_reference": reference(), "customer_name": name, "original_amount": "5.00"});
        sent_twice(shop, "debt_create", request)["debt"].clone()
    };

    let opened = sent_twice(
        &mut shop,
        "register_open",
        json!({"client_reference": reference(), "opening_float": "10.00"}),
    );
    sent_twice(
        &mut shop,
        "cash_movement_create",
        json!({
            "client_reference": reference(), "session": opened["session"]["id"],
            "kind": "cash_in", "amount": "2.00", "reason": "change",
        }),
    );

    let returned = sale(&mut shop);
    sent_twice(
        &mut shop,
        "sale_return",
        json!({
            "client_reference": reference(), "id": returned["sale"]["id"],
            "lines": [{"item_id": returned["sale"]["items"][0]["id"], "quantity": 1}],
            "reason": "Wrong size", "refund_cash": "0.00",
        }),
    );
    let cancelled = sale(&mut shop);
    sent_twice(
        &mut shop,
        "sale_cancel",
        json!({
            "client_reference": reference(), "id": cancelled["sale"]["id"], "reason": "Wrong order",
        }),
    );

    let ahmad = debt(&mut shop, "Ahmad");
    let sami = debt(&mut shop, "Sami");
    let paid = sent_twice(
        &mut shop,
        "debt_payment_create",
        payment_input(&reference(), ahmad["id"].as_i64().unwrap(), "1.00", "card"),
    );
    sent_twice(
        &mut shop,
        "customer_payment_create",
        customer_payment_input(&reference(), &ahmad["customer_id"], "1.00", "card"),
    );
    sent_twice(
        &mut shop,
        "debt_payment_move",
        json!({
            "client_reference": reference(), "id": paid["payment"]["id"], "debt": sami["id"],
            "reason": "Wrong account",
        }),
    );
    sent_twice(
        &mut shop,
        "debt_payment_reverse",
        json!({
            "client_reference": reference(), "id": paid["payment"]["id"], "reason": "Wrong amount",
        }),
    );
    sent_twice(
        &mut shop,
        "customer_merge",
        json!({
            "client_reference": reference(), "source": ahmad["customer_id"],
            "target": sami["customer_id"], "reason": "Duplicate account",
        }),
    );
}

#[test]
fn another_persons_saved_request_is_a_mismatch_and_an_unused_reference_is_absent() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let size = shop.product("Tea", &[("Standard", "1.00")])[0];
    shop.login("sara", "password2");
    let sent = sale_input(&reference(), &[(size, 1, "1.00")], "1.00", "card", None);
    shop.call("sale_create", sent.clone()).expect("sale_create");

    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(lookup(&mut shop, "sale_create", &sent), mismatch());

    let unused = sale_input(&reference(), &[(size, 1, "1.00")], "1.00", "card", None);
    assert_eq!(
        lookup(&mut shop, "sale_create", &unused),
        json!({"state": "absent"})
    );
}

#[test]
fn pending_requests_are_kept_in_a_file_per_person_and_survive_a_restart() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    assert_eq!(
        shop.call("pending_operations_load", json!({})).unwrap(),
        Value::Null
    );
    let saved = r#"{"operations":[1]}"#;
    assert_eq!(
        shop.call("pending_operations_save", json!({"value": saved}))
            .unwrap(),
        Value::Null
    );

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("pending_operations_load", json!({})).unwrap(),
        json!(saved)
    );
    shop.login("sara", "password2");
    assert_eq!(
        shop.call("pending_operations_load", json!({})).unwrap(),
        Value::Null
    );

    shop.login(OWNER, OWNER_PASSWORD);
    shop.call("pending_operations_save", json!({"value": null}))
        .unwrap();
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("pending_operations_load", json!({})).unwrap(),
        Value::Null
    );
    let huge = "x".repeat(1024 * 1024 + 1);
    assert_eq!(
        shop.call("pending_operations_save", json!({"value": huge})),
        Err("validation".into())
    );
    shop.logout();
    assert_eq!(
        shop.call("pending_operations_load", json!({})),
        Err("unauthenticated".into())
    );
}
