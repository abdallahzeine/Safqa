//! Retry safety: looking up saved requests by reference and storing pending requests per user.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, customer_payment_input, payment_input, sale_input};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::Path,
    time::{Duration, SystemTime},
};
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

// ---------------------------------------------------------------- another person's unconfirmed requests

fn others(shop: &mut Shop) -> Value {
    shop.call("pending_operations_others", json!({}))
        .expect("pending_operations_others")
}

fn written_at(path: &Path, at: SystemTime) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

#[test]
fn another_persons_unconfirmed_list_is_reported_to_whoever_is_signed_in() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let waiting = json!({"value": "{\"operations\":[1]}"});
    assert_eq!(others(&mut shop), json!(false));

    shop.call("pending_operations_save", waiting.clone())
        .unwrap();
    assert_eq!(
        others(&mut shop),
        json!(false),
        "your own list does not count"
    );

    shop.login("sara", "password2");
    assert_eq!(others(&mut shop), json!(true));
    shop.call("pending_operations_save", waiting).unwrap();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(others(&mut shop), json!(true));

    shop.login("sara", "password2");
    shop.call("pending_operations_save", json!({"value": null}))
        .unwrap();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(others(&mut shop), json!(false), "a cleared list is empty");

    shop.set_session(None);
    assert_eq!(
        shop.call_err("pending_operations_others", json!({})).0,
        "stale_session"
    );
}

#[test]
fn only_a_recent_list_of_this_dataset_under_the_expected_name_counts() {
    let mut shop = Shop::new();
    let status = shop.call("app_status", json!({})).unwrap();
    let epoch = status["dataset_epoch"].as_str().unwrap().to_owned();
    let folder = shop.root().join("pending-requests");
    assert!(!folder.exists());
    assert_eq!(others(&mut shop), json!(false), "no folder at all");
    fs::create_dir(&folder).unwrap();

    let other_epoch = Uuid::new_v4().to_string();
    for name in [
        format!("{epoch}-1.json"),
        format!("{other_epoch}-2.json"),
        format!("{epoch}-02.json"),
        format!("{epoch}-+2.json"),
        format!("{epoch}-0.json"),
        format!("{epoch}-.json"),
        format!("{epoch}-two.json"),
        format!("{epoch}-2.json.bak"),
        format!("{epoch}-2.{other_epoch}.pending"),
        format!("x{epoch}-2.json"),
    ] {
        fs::write(folder.join(name), "waiting").unwrap();
    }
    fs::write(folder.join(format!("{epoch}-3.json")), "").unwrap();
    fs::create_dir(folder.join(format!("{epoch}-4.json"))).unwrap();
    assert_eq!(others(&mut shop), json!(false));

    let list = folder.join(format!("{epoch}-2.json"));
    fs::write(&list, "waiting").unwrap();
    assert_eq!(others(&mut shop), json!(true));
    let day = Duration::from_secs(24 * 60 * 60);
    written_at(&list, SystemTime::now() - 8 * day);
    assert_eq!(others(&mut shop), json!(false), "older than a week");
    written_at(
        &list,
        SystemTime::now() - 7 * day + Duration::from_secs(600),
    );
    assert_eq!(others(&mut shop), json!(true), "just inside the week");
    written_at(&list, SystemTime::now() + 30 * day);
    assert_eq!(others(&mut shop), json!(true), "a time ahead is recent");

    // A link is never followed. Making one needs a right that not every PC gives.
    fs::remove_file(&list).unwrap();
    let elsewhere = shop.root().join("elsewhere.json");
    fs::write(&elsewhere, "waiting").unwrap();
    if std::os::windows::fs::symlink_file(&elsewhere, &list).is_ok() {
        assert_eq!(others(&mut shop), json!(false), "a link");
    }
}

// ---------------------------------------------------------------- saved request texts

/// The text each recorded command saves beside its receipt, written out by hand: these are what
/// this release and the ones before it left on shop PCs. A request whose text is built
/// differently would no longer match its own saved receipt, so a failure here means the app
/// changed, not that a line below should.
fn saved_requests() -> Vec<(&'static str, Value, &'static str)> {
    vec![
        (
            "register_open",
            json!({"opening_float": "100", "note": "  صباح  "}),
            r#"{"actor_id":1,"opening_float":"100.00","note":"صباح"}"#,
        ),
        // The first release's sale: no cash received and no chosen customer. Lines are sent in
        // cart order and saved by size.
        (
            "sale_create",
            json!({"lines": [
                {"variant": 2, "quantity": 1, "expected_unit_price": "2.00"},
                {"variant": 1, "quantity": 2, "expected_unit_price": "1.50"}
            ], "method": "card", "amount_paid": "5"}),
            r#"{"actor_id":1,"lines":[{"variant":1,"quantity":2,"expected_unit_price":"1.50"},{"variant":2,"quantity":1,"expected_unit_price":"2.00"}],"method":"card","amount_paid":"5.00","customer_name":"","notes":""}"#,
        ),
        (
            "sale_create",
            json!({"lines": [{"variant": 1, "quantity": 2, "expected_unit_price": "1.50"}],
                "method": "cash", "amount_paid": "1.00", "cash_received": "2", "customer_name": " أحمد "}),
            r#"{"actor_id":1,"lines":[{"variant":1,"quantity":2,"expected_unit_price":"1.50"}],"method":"cash","amount_paid":"1.00","cash_received":"2.00","customer_name":"أحمد","notes":""}"#,
        ),
        (
            "sale_create",
            json!({"lines": [{"variant": 2, "quantity": 1, "expected_unit_price": "2.00"}],
                "method": "card", "amount_paid": "0", "customer_id": 1, "notes": " Later "}),
            r#"{"actor_id":1,"lines":[{"variant":2,"quantity":1,"expected_unit_price":"2.00"}],"method":"card","amount_paid":"0.00","customer_name":"","customer_id":1,"notes":"Later"}"#,
        ),
        (
            "debt_create",
            json!({"customer_name": " Sara ", "original_amount": "20"}),
            r#"{"actor_id":1,"customer_name":"Sara","original_amount":"20.00","notes":""}"#,
        ),
        (
            "debt_create",
            json!({"customer_id": 1, "original_amount": "10.00", "notes": "Rice"}),
            r#"{"actor_id":1,"customer_name":"","customer_id":1,"original_amount":"10.00","notes":"Rice"}"#,
        ),
        (
            "debt_payment_create",
            json!({"debt": 3, "amount": "5", "method": "cash"}),
            r#"{"actor_id":1,"debt":3,"amount":"5.00","method":"cash"}"#,
        ),
        (
            "customer_payment_create",
            json!({"customer_id": 2, "amount": "3", "method": "card"}),
            r#"{"actor_id":1,"customer_id":2,"amount":"3.00","method":"card"}"#,
        ),
        (
            "cash_movement_create",
            json!({"session": 1, "kind": "cash_in", "amount": "7.5", "reason": " Change "}),
            r#"{"actor_id":1,"session":1,"kind":"cash_in","amount":"7.50","reason":"Change"}"#,
        ),
        (
            "sale_return",
            json!({"id": 1, "lines": [{"item_id": 2, "quantity": 1}], "reason": " Wrong size "}),
            r#"{"actor_id":1,"id":1,"lines":{"2":1},"reason":"Wrong size","refund_cash":null}"#,
        ),
        (
            "sale_cancel",
            json!({"id": 1, "reason": "Mistake"}),
            r#"{"actor_id":1,"id":1,"lines":null,"reason":"Mistake","refund_cash":null}"#,
        ),
        (
            "sale_cancel",
            json!({"id": 2, "reason": "Mistake", "refund_cash": "1"}),
            r#"{"actor_id":1,"id":2,"lines":null,"reason":"Mistake","refund_cash":"1.00"}"#,
        ),
        (
            "debt_payment_move",
            json!({"id": 1, "debt": 4, "reason": " Wrong account "}),
            r#"{"actor":1,"fields":{"debt":4,"id":1},"reason":"Wrong account"}"#,
        ),
        (
            "debt_payment_reverse",
            json!({"id": 2, "reason": "Wrong amount"}),
            r#"{"actor":1,"fields":{"id":2},"reason":"Wrong amount"}"#,
        ),
        (
            "customer_merge",
            json!({"source": 2, "target": 1, "reason": "Duplicate"}),
            r#"{"actor":1,"fields":{"source":2,"target":1},"reason":"Duplicate"}"#,
        ),
    ]
}

/// Every command the table of receipts accepts: a new recorded command cannot save a receipt
/// without being added there.
fn recorded_commands(connection: &Connection) -> BTreeSet<String> {
    let table: String = connection
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name='operation_receipts'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let list = table.split_once("command IN (").unwrap().1;
    list.split_once(')')
        .unwrap()
        .0
        .split(',')
        .map(|name| name.trim().trim_matches('\'').to_owned())
        .collect()
}

#[test]
fn every_saved_request_text_still_matches_its_receipt() {
    let mut shop = Shop::new();
    assert_eq!(
        shop.product("Tea", &[("Small", "1.50"), ("Large", "2.00")]),
        [1, 2]
    );

    let mut sent = Vec::new();
    for (command, mut request, text) in saved_requests() {
        request["client_reference"] = json!(reference());
        let reply = shop
            .call(command, request.clone())
            .unwrap_or_else(|code| panic!("{command} {request}: {code}"));
        sent.push((command, request, text, reply));
    }

    shop.stop();
    let connection = Connection::open(&shop.paths.database).unwrap();
    let covered: BTreeSet<String> = sent.iter().map(|row| row.0.to_owned()).collect();
    assert_eq!(covered, recorded_commands(&connection));
    assert_eq!(covered.len(), 11);
    for (command, request, text, _) in &sent {
        let changed = connection
            .execute(
                "UPDATE operation_receipts SET request_json=?1 WHERE client_reference=?2 AND command=?3",
                (text, request["client_reference"].as_str(), command),
            )
            .unwrap();
        assert_eq!(changed, 1, "{command}");
    }
    drop(connection);
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    for (command, request, text, mut reply) in sent {
        reply["duplicate"] = json!(true);
        assert_eq!(
            lookup(&mut shop, command, &request),
            json!({"state": "committed", "command": command, "result": reply}),
            "{command}: {text}"
        );
        assert_eq!(shop.call(command, request), Ok(reply), "{command}: {text}");
    }
}
