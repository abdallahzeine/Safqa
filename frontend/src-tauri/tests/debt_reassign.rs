//! Moving a debt to a customer account selected by id, including when names collide.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

fn create_customer(shop: &mut Shop, name: &str, phone: Option<&str>) -> i64 {
    shop.call(
        "customer_create",
        json!({"name": name, "phone": phone, "note": null}),
    )
    .expect("customer_create")["id"]
        .as_i64()
        .expect("customer id")
}

fn create_manual_debt(shop: &mut Shop, customer_id: i64, amount: &str) -> i64 {
    shop.call(
        "debt_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "customer_id": customer_id,
            "original_amount": amount,
        }),
    )
    .expect("debt_create")["debt"]["id"]
        .as_i64()
        .expect("debt id")
}

fn debt_now(shop: &mut Shop, id: i64) -> Value {
    shop.call("debt_get", json!({"id": id})).expect("debt_get")
}

fn balance_of(shop: &mut Shop, customer_id: i64) -> String {
    shop.call("customers_list", json!({}))
        .expect("customers_list")
        .as_array()
        .expect("customers")
        .iter()
        .find(|row| row["id"] == customer_id)
        .expect("customer row")["balance"]
        .as_str()
        .expect("balance")
        .to_owned()
}

fn ledger_of(shop: &mut Shop, customer_id: i64) -> Value {
    shop.call("customer_ledger", json!({"customer_id": customer_id}))
        .expect("customer_ledger")
}

fn set_credit_limit(shop: &mut Shop, id: i64, name: &str, phone: Option<&str>, limit: Value) {
    shop.call(
        "customer_update",
        json!({"id": id, "name": name, "phone": phone, "note": null, "credit_limit": limit}),
    )
    .expect("customer_update");
}

fn update_audits(shop: &mut Shop, debt_id: i64) -> Vec<Value> {
    shop.rows(
        "audit_list",
        json!({"action": "update", "entity_type": "debt"}),
    )
    .expect("audit_list")
    .as_array()
    .expect("audit rows")
    .iter()
    .filter(|row| row["entity_id"] == debt_id)
    .cloned()
    .collect()
}

fn audit_details(row: &Value) -> Value {
    serde_json::from_str(row["details"].as_str().expect("details json")).expect("valid json")
}

#[test]
fn moving_a_debt_by_account_id_works_when_two_customers_share_a_name() {
    let mut shop = Shop::new();
    let ahmad_one = create_customer(&mut shop, "Ahmad", Some("0911111111"));
    let ahmad_two = create_customer(&mut shop, "Ahmad", Some("0922222222"));
    let sami = create_customer(&mut shop, "Sami", Some("0933333333"));

    let debt = create_manual_debt(&mut shop, ahmad_one, "100.00");
    shop.receive(debt, "30.00", "card");

    let moved = shop
        .call(
            "debt_update",
            json!({"id": debt, "customer_id": ahmad_two}),
        )
        .expect("move debt to the second Ahmad");
    assert_eq!(moved["customer_id"], ahmad_two);
    assert_eq!(moved["customer_name"], "Ahmad");
    assert_eq!(moved["remaining_balance"], "70.00");
    assert_eq!(moved["payments"].as_array().unwrap().len(), 1);
    assert_eq!(moved["payments"][0]["amount"], "30.00");

    assert_eq!(balance_of(&mut shop, ahmad_one), "0.00");
    assert_eq!(balance_of(&mut shop, ahmad_two), "70.00");

    let outstanding = shop
        .call("debts_outstanding", json!({}))
        .expect("debts_outstanding");
    assert_eq!(
        outstanding,
        json!([{
            "customer_id": ahmad_two,
            "customer_name": "Ahmad",
            "customer_phone": "0922222222",
            "total_outstanding": "70.00",
            "count": 1,
        }])
    );

    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    assert_eq!(debts.as_array().unwrap().len(), 1);
    assert_eq!(debts[0]["customer_id"], ahmad_two);

    let first_ledger = ledger_of(&mut shop, ahmad_one);
    assert_eq!(first_ledger["debt_count"], 0);
    assert_eq!(first_ledger["payment_count"], 0);
    assert_eq!(first_ledger["total_remaining"], "0.00");

    let second_ledger = ledger_of(&mut shop, ahmad_two);
    assert_eq!(second_ledger["debt_count"], 1);
    assert_eq!(second_ledger["payment_count"], 1);
    assert_eq!(second_ledger["total_debts"], "100.00");
    assert_eq!(second_ledger["total_paid"], "30.00");
    assert_eq!(second_ledger["total_remaining"], "70.00");

    let audits = update_audits(&mut shop, debt);
    assert_eq!(audits.len(), 1);
    assert_eq!(
        audit_details(&audits[0]),
        json!({
            "customer_id": {"from": ahmad_one, "to": ahmad_two},
            "customer_name": {"from": "Ahmad", "to": "Ahmad"},
        })
    );

    // Moving to an account with a different name updates customer_name to that account's name.
    let renamed = shop
        .call("debt_update", json!({"id": debt, "customer_id": sami}))
        .expect("move debt to Sami");
    assert_eq!(renamed["customer_id"], sami);
    assert_eq!(renamed["customer_name"], "Sami");
    assert_eq!(balance_of(&mut shop, ahmad_two), "0.00");
    assert_eq!(balance_of(&mut shop, sami), "70.00");

    let audits = update_audits(&mut shop, debt);
    assert_eq!(audits.len(), 2);
    assert_eq!(
        audit_details(&audits[0]),
        json!({
            "customer_id": {"from": ahmad_two, "to": sami},
            "customer_name": {"from": "Ahmad", "to": "Sami"},
        })
    );

    // Re-saving with the same account id is a no-op and writes no audit row.
    shop.call("debt_update", json!({"id": debt, "customer_id": sami}))
        .expect("same account is a no-op");
    assert_eq!(update_audits(&mut shop, debt).len(), 2);

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(debt_now(&mut shop, debt)["customer_id"], sami);
    assert_eq!(debt_now(&mut shop, debt)["customer_name"], "Sami");
    assert_eq!(balance_of(&mut shop, sami), "70.00");
}

#[test]
fn updating_a_debt_with_only_a_shared_name_is_still_refused() {
    let mut shop = Shop::new();
    create_customer(&mut shop, "Ahmad", Some("0911111111"));
    create_customer(&mut shop, "Ahmad", Some("0922222222"));
    let sami = create_customer(&mut shop, "Sami", None);
    let debt = create_manual_debt(&mut shop, sami, "40.00");

    let error = shop
        .run("debt_update", json!({"id": debt, "customer_name": "Ahmad"}))
        .expect_err("shared name without account id must be refused");
    assert_eq!(error.code, "validation");
    assert_eq!(
        error.fields,
        Some(BTreeMap::from([(
            "customer_id".into(),
            vec!["Select the customer by account.".into()],
        )]))
    );

    assert_eq!(debt_now(&mut shop, debt)["customer_id"], sami);
    assert_eq!(balance_of(&mut shop, sami), "40.00");
    assert!(update_audits(&mut shop, debt).is_empty());
}

#[test]
fn conflicting_customer_id_and_name_is_refused() {
    let mut shop = Shop::new();
    let ahmad = create_customer(&mut shop, "Ahmad", Some("0911111111"));
    let sami = create_customer(&mut shop, "Sami", Some("0922222222"));
    let debt = create_manual_debt(&mut shop, ahmad, "25.00");

    let error = shop
        .run(
            "debt_update",
            json!({"id": debt, "customer_id": sami, "customer_name": "Ahmad"}),
        )
        .expect_err("disagreeing customer_id and customer_name");
    assert_eq!(error.code, "validation");
    assert_eq!(
        error.fields,
        Some(BTreeMap::from([(
            "customer_id".into(),
            vec!["Customer name does not match the selected account.".into()],
        )]))
    );
    assert_eq!(debt_now(&mut shop, debt)["customer_id"], ahmad);

    let same_id_wrong_name = shop
        .run(
            "debt_update",
            json!({"id": debt, "customer_id": ahmad, "customer_name": "Sami"}),
        )
        .expect_err("same customer_id with wrong customer_name");
    assert_eq!(same_id_wrong_name.code, "validation");
    assert_eq!(
        same_id_wrong_name.fields,
        Some(BTreeMap::from([(
            "customer_id".into(),
            vec!["Customer name does not match the selected account.".into()],
        )]))
    );
    assert!(update_audits(&mut shop, debt).is_empty());

    let moved = shop
        .call(
            "debt_update",
            json!({"id": debt, "customer_id": sami, "customer_name": "Sami"}),
        )
        .expect("matching customer_id and customer_name succeeds");
    assert_eq!(moved["customer_id"], sami);
    assert_eq!(moved["customer_name"], "Sami");
}

#[test]
fn unknown_merged_or_null_customer_id_is_refused() {
    let mut shop = Shop::new();
    let ahmad = create_customer(&mut shop, "Ahmad", Some("0911111111"));
    let temp = create_customer(&mut shop, "Temp", Some("0922222222"));
    let debt = create_manual_debt(&mut shop, ahmad, "20.00");

    let unknown = shop
        .run("debt_update", json!({"id": debt, "customer_id": 9999}))
        .expect_err("unknown customer id");
    assert_eq!(unknown.code, "not_found");
    assert_eq!(unknown.message, "Customer was not found.");

    shop.call(
        "customer_merge",
        json!({
            "source": temp,
            "target": ahmad,
            "reason": "Duplicate",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("merge temp into Ahmad");

    let merged = shop
        .run("debt_update", json!({"id": debt, "customer_id": temp}))
        .expect_err("merged-away customer id");
    assert_eq!(merged.code, "not_found");
    assert_eq!(merged.message, "Customer was not found.");

    let null_id = shop
        .run("debt_update", json!({"id": debt, "customer_id": null}))
        .expect_err("null customer_id");
    assert_eq!(null_id.code, "validation");

    assert_eq!(debt_now(&mut shop, debt)["customer_id"], ahmad);
    assert_eq!(balance_of(&mut shop, ahmad), "20.00");
    assert!(update_audits(&mut shop, debt).is_empty());
}

#[test]
fn cashier_cannot_move_a_debt_and_sale_and_cancelled_rules_hold() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let ahmad_one = create_customer(&mut shop, "Ahmad", Some("0911111111"));
    let ahmad_two = create_customer(&mut shop, "Ahmad", Some("0922222222"));
    let variant = shop.product("Tea", &[("Box", "35.00")])[0];

    let mut sale_req =
        common::sale_input(&Uuid::new_v4().to_string(), &[(variant, 1, "35.00")], "0.00", "cash", None);
    sale_req["customer_id"] = json!(ahmad_one);
    let sale = shop.call("sale_create", sale_req).expect("sale_create")["sale"]["id"].clone();
    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let sale_debt = debts[0]["id"].as_i64().expect("sale debt id");

    shop.login("sara", "password2");
    assert_eq!(
        shop.call_err(
            "debt_update",
            json!({"id": sale_debt, "customer_id": ahmad_two})
        )
        .0,
        "forbidden"
    );
    assert_eq!(debt_now(&mut shop, sale_debt)["customer_id"], ahmad_one);

    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call_err(
            "debt_update",
            json!({"id": sale_debt, "customer_id": ahmad_two, "original_amount": "40.00"})
        )
        .0,
        "linked_amount_immutable"
    );
    assert_eq!(debt_now(&mut shop, sale_debt)["customer_id"], ahmad_one);

    let moved = shop
        .call(
            "debt_update",
            json!({"id": sale_debt, "customer_id": ahmad_two}),
        )
        .expect("moving a sale-linked debt by account id works");
    assert_eq!(moved["customer_id"], ahmad_two);
    assert_eq!(balance_of(&mut shop, ahmad_one), "0.00");
    assert_eq!(balance_of(&mut shop, ahmad_two), "35.00");

    shop.cancel(&sale).expect("cancel sale");
    assert_eq!(
        shop.call_err(
            "debt_update",
            json!({"id": sale_debt, "customer_id": ahmad_one})
        )
        .0,
        "cancelled"
    );
    assert_eq!(debt_now(&mut shop, sale_debt)["customer_id"], ahmad_two);
}

#[test]
fn moving_a_debt_by_account_id_checks_the_new_accounts_credit_limit() {
    let mut shop = Shop::new();
    let ahmad_one = create_customer(&mut shop, "Ahmad", Some("0911111111"));
    let ahmad_two = create_customer(&mut shop, "Ahmad", Some("0922222222"));
    set_credit_limit(&mut shop, ahmad_two, "Ahmad", Some("0922222222"), json!("500.00"));
    create_manual_debt(&mut shop, ahmad_two, "450.00");

    let big = create_manual_debt(&mut shop, ahmad_one, "100.00");
    let part_paid = create_manual_debt(&mut shop, ahmad_one, "100.00");
    shop.receive(part_paid, "50.00", "card");
    let paid = create_manual_debt(&mut shop, ahmad_one, "40.00");
    shop.receive(paid, "40.00", "card");

    let refused = shop
        .run("debt_update", json!({"id": big, "customer_id": ahmad_two}))
        .expect_err("450 + 100 exceeds 500");
    assert_eq!(refused.code, "credit_limit");
    assert_eq!(
        refused.details,
        Some(json!({"limit": "500.00", "balance": "450.00"}))
    );
    assert_eq!(debt_now(&mut shop, big)["customer_id"], ahmad_one);
    assert_eq!(balance_of(&mut shop, ahmad_two), "450.00");
    assert!(update_audits(&mut shop, big).is_empty());

    // Only the remaining 50.00 counts against the new account's limit.
    let moved = shop
        .call(
            "debt_update",
            json!({"id": part_paid, "customer_id": ahmad_two}),
        )
        .expect("450 + 50 equals 500");
    assert_eq!(moved["customer_id"], ahmad_two);
    assert_eq!(balance_of(&mut shop, ahmad_two), "500.00");

    // A paid-off debt adds nothing, so it can move even when the target is at its limit.
    let moved_paid = shop
        .call("debt_update", json!({"id": paid, "customer_id": ahmad_two}))
        .expect("paid-off debt adds nothing");
    assert_eq!(moved_paid["customer_id"], ahmad_two);
    assert_eq!(balance_of(&mut shop, ahmad_two), "500.00");
}

// ---- Moving a debt payment to another customer ------------------------------------------------
//
// The drawer's record of a cash debt payment must read as if the cash had been taken against the
// debt it now sits on: it names that debt's customer, and it links to a sale the same way a fresh
// payment does.

/// The drawer's "debt payment" movements: the money taken in on debts.
fn debt_collections(shop: &mut Shop, drawer: i64) -> Vec<Value> {
    shop.call("register_movements", json!({"session": drawer}))
        .expect("register_movements")
        .as_array()
        .expect("movements")
        .iter()
        .filter(|movement| movement["kind"] == "debt_payment")
        .cloned()
        .collect()
}

fn move_payment(shop: &mut Shop, payment: &Value, debt: i64) {
    shop.call(
        "debt_payment_move",
        json!({
            "id": payment["payment"]["id"],
            "debt": debt,
            "reason": "Wrong account",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("debt_payment_move");
}

#[test]
fn a_moved_cash_payment_is_recorded_in_the_drawer_under_the_new_customer() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("0.00");
    let ahmad = create_customer(&mut shop, "Ahmad", None);
    let sami = create_customer(&mut shop, "Sami", None);
    let ahmad_debt = create_manual_debt(&mut shop, ahmad, "100.00");
    let sami_debt = create_manual_debt(&mut shop, sami, "80.00");

    let payment = shop.receive(ahmad_debt, "30.00", "cash");
    let before = debt_collections(&mut shop, drawer);
    assert_eq!(before.len(), 1);
    assert_eq!(before[0]["reason"], "تحصيل دين: Ahmad");

    move_payment(&mut shop, &payment, sami_debt);

    let moved = debt_collections(&mut shop, drawer);
    assert_eq!(moved.len(), 1, "the move changes the record, it adds none");
    assert_eq!(moved[0]["id"], before[0]["id"]);
    assert_eq!(moved[0]["amount"], "30.00");
    assert_eq!(moved[0]["debt_payment"], payment["payment"]["id"]);

    // The record reads exactly like a payment taken on Sami's debt in the first place.
    shop.receive(sami_debt, "10.00", "cash");
    let all = debt_collections(&mut shop, drawer);
    let fresh = all
        .iter()
        .find(|movement| movement["amount"] == "10.00")
        .expect("the fresh payment's record");
    assert_eq!(fresh["reason"], "تحصيل دين: Sami");
    let moved = all
        .iter()
        .find(|movement| movement["amount"] == "30.00")
        .expect("the moved payment's record");
    assert_eq!(moved["reason"], fresh["reason"]);
    assert_eq!(moved["sale"], fresh["sale"]);
    assert_eq!(moved["method"], fresh["method"]);
}

#[test]
fn a_moved_cash_payment_links_to_a_sale_the_way_a_fresh_payment_does() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("0.00");
    let ahmad = create_customer(&mut shop, "Ahmad", None);
    let sami = create_customer(&mut shop, "Sami", None);
    let tea = shop.product("Tea", &[("Box", "50.00")])[0];
    let mut sale_request = common::sale_input(
        &Uuid::new_v4().to_string(),
        &[(tea, 1, "50.00")],
        "0.00",
        "cash",
        None,
    );
    sale_request["customer_id"] = json!(sami);
    shop.call("sale_create", sale_request).expect("sale_create");
    let sami_debt = shop.rows("debts_list", json!({})).expect("debts_list")[0]["id"]
        .as_i64()
        .expect("Sami's sale debt");
    let ahmad_debt = create_manual_debt(&mut shop, ahmad, "100.00");

    let payment = shop.receive(ahmad_debt, "20.00", "cash");
    shop.receive(sami_debt, "5.00", "cash");
    move_payment(&mut shop, &payment, sami_debt);

    let all = debt_collections(&mut shop, drawer);
    let fresh = all
        .iter()
        .find(|movement| movement["amount"] == "5.00")
        .expect("the fresh payment's record");
    let moved = all
        .iter()
        .find(|movement| movement["amount"] == "20.00")
        .expect("the moved payment's record");
    assert_eq!(moved["reason"], "تحصيل دين: Sami");
    assert_eq!(moved["reason"], fresh["reason"]);
    assert_eq!(moved["sale"], fresh["sale"]);
    assert_eq!(debt_now(&mut shop, sami_debt)["remaining_balance"], "25.00");
}

#[test]
fn a_moved_card_payment_has_no_drawer_record_before_or_after() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("0.00");
    let ahmad = create_customer(&mut shop, "Ahmad", None);
    let sami = create_customer(&mut shop, "Sami", None);
    let ahmad_debt = create_manual_debt(&mut shop, ahmad, "100.00");
    let sami_debt = create_manual_debt(&mut shop, sami, "80.00");

    let payment = shop.receive(ahmad_debt, "30.00", "card");
    let listed = |shop: &mut Shop| {
        shop.call("register_movements", json!({"session": drawer}))
            .expect("register_movements")
    };
    assert_eq!(listed(&mut shop), json!([]));

    move_payment(&mut shop, &payment, sami_debt);

    assert_eq!(listed(&mut shop), json!([]));
    assert_eq!(debt_now(&mut shop, sami_debt)["remaining_balance"], "50.00");
}
