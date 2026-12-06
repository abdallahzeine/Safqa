mod common;

use common::Shop;
use serde_json::json;
use uuid::Uuid;

#[test]
fn a_cashier_cannot_create_a_manual_debt() {
    let mut shop = Shop::new();
    shop.add_cashier("cashier");
    shop.login("cashier", "password2");

    let (code, _) = shop.call_err(
        "debt_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "customer_name": "أحمد",
            "original_amount": "1.00",
        }),
    );

    assert_eq!(code, "forbidden");
    assert_eq!(
        shop.call("debts_list", json!({})).expect("debts_list"),
        json!([])
    );
}

#[test]
fn the_owner_can_create_a_manual_debt() {
    let mut shop = Shop::new();

    let created = shop.debt("أحمد", "50.00");
    let debt = &created["debt"];

    assert_eq!(debt["customer_name"], "أحمد");
    assert_eq!(debt["original_amount"], "50.00");
    assert_eq!(debt["remaining_balance"], "50.00");
    let saved = shop
        .call("debt_get", json!({"id": debt["id"]}))
        .expect("debt_get");
    assert_eq!(&saved, debt);
}

#[test]
fn a_cashier_can_collect_cash_on_a_manual_debt() {
    let mut shop = Shop::new();
    shop.add_cashier("cashier");
    shop.open_drawer("0.00");
    let debt_id = shop.debt("أحمد", "50.00")["debt"]["id"]
        .as_i64()
        .expect("debt id");
    shop.login("cashier", "password2");

    let received = shop.receive(debt_id, "10.00", "cash");

    assert_eq!(received["payment"]["amount"], "10.00");
    assert_eq!(received["payment"]["method"], "cash");
    assert_eq!(received["debt"]["remaining_balance"], "40.00");
    let saved = shop
        .call("debt_get", json!({"id": debt_id}))
        .expect("debt_get");
    assert_eq!(saved["remaining_balance"], "40.00");
    assert_eq!(saved["payments"], json!([received["payment"]]));
}
