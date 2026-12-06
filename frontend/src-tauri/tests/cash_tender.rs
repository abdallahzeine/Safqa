//! Cash tender through the desktop commands (FIX-PLAN.md, step 1.1).

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, sale_input};
use rusqlite::Connection;
use serde_json::{Value, json};
use uuid::Uuid;

fn shop_with_soap() -> (Shop, [(i64, i64, &'static str); 1]) {
    let mut shop = Shop::new();
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    shop.open_drawer("500.00");
    (shop, [(soap, 1, "4000.00")])
}

fn history(shop: &mut Shop) -> Vec<Value> {
    let sales = shop.call("sales_list", json!({})).expect("sales_list");
    serde_json::from_value(sales).expect("sales list")
}

#[test]
fn short_cash_is_refused_without_saving_a_sale() {
    let (mut shop, lines) = shop_with_soap();
    let before = history(&mut shop).len();
    let mut input = sale_input(&Uuid::new_v4().to_string(), &lines, "4000.00", "cash", None);
    input["cash_received"] = json!("3999.99");

    let (code, details) = shop.call_err("sale_create", input);
    assert_eq!(code, "cash_short");
    assert_eq!(details, json!({"short_by": "0.01"}));
    assert_eq!(history(&mut shop).len(), before);
}

#[test]
fn paid_cash_sale_returns_tender_and_change() {
    let (mut shop, lines) = shop_with_soap();
    let reply = shop.sell_cash(&lines, "4000.00", "5000.01");

    assert_eq!(reply["sale"]["status"], "paid");
    assert_eq!(reply["sale"]["cash_received"], "5000.01");
    assert_eq!(reply["sale"]["change"], "1000.01");
}

#[test]
fn drawer_counts_cash_paid_after_giving_change() {
    let (mut shop, lines) = shop_with_soap();
    shop.sell_cash(&lines, "4000.00", "5000.01");

    let drawer = shop
        .call("register_current", json!({}))
        .expect("register_current");
    assert_eq!(drawer["summary"]["expected"], "4500.00");
}

#[test]
fn card_cannot_include_cash_received() {
    let (mut shop, lines) = shop_with_soap();
    let mut input = sale_input(&Uuid::new_v4().to_string(), &lines, "4000.00", "card", None);
    input["cash_received"] = json!("4000.00");

    let (code, details) = shop.call_err("sale_create", input);
    assert_eq!(code, "validation");
    assert_eq!(details, json!({"field": "cash_received"}));
}

#[test]
fn partial_cash_tender_leaves_the_unpaid_balance_as_debt() {
    let (mut shop, lines) = shop_with_soap();
    let mut input = sale_input(
        &Uuid::new_v4().to_string(),
        &lines,
        "1250.25",
        "cash",
        Some("Sara"),
    );
    input["cash_received"] = json!("1250.25");

    let reply = shop.call("sale_create", input).expect("sale_create");
    assert_eq!(reply["sale"]["status"], "partial");
    assert_eq!(reply["sale"]["change"], "0.00");
    let debts = shop.call("debts_list", json!({})).expect("debts_list");
    assert_eq!(debts[0]["customer_name"], "Sara");
    assert_eq!(debts[0]["remaining_balance"], "2749.75");
}

#[test]
fn cash_without_tender_returns_null_change() {
    let (mut shop, lines) = shop_with_soap();
    let reply = shop.sell(&lines, "4000.00", "cash", None);

    assert_eq!(reply["sale"]["status"], "paid");
    assert_eq!(reply["sale"].get("change"), Some(&Value::Null));
}

#[test]
fn repeating_the_same_reference_returns_the_same_change() {
    let (mut shop, lines) = shop_with_soap();
    let mut input = sale_input(&Uuid::new_v4().to_string(), &lines, "4000.00", "cash", None);
    input["cash_received"] = json!("5000.01");

    let first = shop
        .call("sale_create", input.clone())
        .expect("first sale_create");
    let second = shop
        .call("sale_create", input)
        .expect("replayed sale_create");
    assert_eq!(first["sale"]["change"], "1000.01");
    assert_eq!(second["duplicate"], true);
    assert_eq!(second["sale"]["change"], "1000.01");
}

#[test]
fn sale_details_keep_tender_and_change_after_restart() {
    let (mut shop, lines) = shop_with_soap();
    let reply = shop.sell_cash(&lines, "4000.00", "5000.01");
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);

    let sales = history(&mut shop);
    assert_eq!(sales[0]["id"], reply["sale"]["id"]);
    assert_eq!(sales[0]["cash_received"], "5000.01");
    assert_eq!(sales[0]["change"], "1000.01");
}

#[test]
fn backup_from_before_cash_tender_restores_an_old_sale() {
    let (mut source, lines) = shop_with_soap();
    let old_sale = source.sell(&lines, "4000.00", "cash", None);
    let backup_folder = tempfile::tempdir().expect("backup folder");
    let backup_file = backup_folder.path().join("before-tender.sqlite3");
    source.backup_to(&backup_file).expect("backup_create");

    // Recreate the v1 schema and receipts in the disposable backup only.
    let connection = Connection::open(&backup_file).expect("open backup fixture");
    common::remove_return_schema(&connection);
    connection
        .execute_batch(
            "BEGIN;
             ALTER TABLE sales DROP COLUMN cash_received_cents;
             ALTER TABLE register_sessions DROP COLUMN opening_difference_cents;
             DELETE FROM schema_migrations WHERE version > 1;
             PRAGMA user_version = 1;
             UPDATE operation_receipts SET response_json =
                 json_remove(response_json, '$.sale.cash_received', '$.sale.change')
                 WHERE command = 'sale_create';
             UPDATE operation_receipts SET response_json =
                 json_remove(response_json, '$.session.opening_difference')
                 WHERE command = 'register_open';
             COMMIT;",
        )
        .expect("recreate v1 backup");
    connection.close().expect("close backup fixture");

    let mut shop = Shop::new();
    let candidate = shop
        .restore_prepare_from(&backup_file)
        .expect("restore_prepare");
    let status = shop
        .call(
            "restore_apply",
            json!({"candidate_id": candidate["candidate_id"], "confirm_staff_changes": true}),
        )
        .expect("restore_apply");
    assert_eq!(status["state"], "ready");
    shop.set_session(None);
    shop.login(OWNER, OWNER_PASSWORD);

    let sales = history(&mut shop);
    assert_eq!(sales[0]["id"], old_sale["sale"]["id"]);
    assert_eq!(sales[0].get("cash_received"), Some(&Value::Null));
    assert_eq!(sales[0].get("change"), Some(&Value::Null));
}

// Soap at 10.00, for the pay-later cases below.
fn shop_with_cheap_soap() -> (Shop, [(i64, i64, &'static str); 1]) {
    let mut shop = Shop::new();
    let soap = shop.product("Soap", &[("Bar", "10.00")])[0];
    (shop, [(soap, 1, "10.00")])
}

// A sale with nothing paid, with or without a cash received amount.
fn pay_later(lines: &[(i64, i64, &str)], received: Option<&str>) -> Value {
    let reference = Uuid::new_v4().to_string();
    let mut input = sale_input(&reference, lines, "0.00", "cash", Some("Ali"));
    if let Some(received) = received {
        input["cash_received"] = json!(received);
    }
    input
}

#[test]
fn cash_received_with_nothing_paid_is_refused_without_saving_a_sale() {
    let (mut shop, lines) = shop_with_cheap_soap();

    let error = shop
        .run("sale_create", pay_later(&lines, Some("5.00")))
        .expect_err("cash received with nothing paid");

    assert_eq!(error.code.to_string(), "validation");
    assert_eq!(
        serde_json::to_value(&error.fields).expect("fields are JSON"),
        json!({"cash_received": ["Cash received needs an amount paid."]})
    );
    assert_eq!(error.details, Some(json!({"field": "cash_received"})));
    assert!(history(&mut shop).is_empty());
    assert_eq!(shop.call("debts_list", json!({})).unwrap(), json!([]));
}

#[test]
fn pay_later_with_no_cash_or_zero_cash_received_owes_the_total_with_no_change() {
    let (mut shop, lines) = shop_with_cheap_soap();

    for received in [None, Some("0.00")] {
        let reply = shop
            .call("sale_create", pay_later(&lines, received))
            .expect("sale_create");
        assert_eq!(reply["sale"]["status"], "debt");
        assert_eq!(reply["sale"]["remaining"], "10.00");
        assert_eq!(reply["sale"]["change"], Value::Null);
    }
    let debts = shop.call("debts_list", json!({})).expect("debts_list");
    assert_eq!(debts[0]["remaining_balance"], "10.00");
}

// A sale saved before cash received was refused with nothing paid: it still reads, and shows no
// cash exchange.
#[test]
fn an_old_sale_with_cash_received_and_nothing_paid_shows_no_change() {
    let (mut shop, lines) = shop_with_cheap_soap();
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("settings_save");
    let sold = shop
        .call("sale_create", pay_later(&lines, None))
        .expect("sale_create");
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute(
            "UPDATE sales SET cash_received_cents=500 WHERE id=?1",
            [sold["sale"]["id"].as_i64().expect("sale id")],
        )
        .expect("record an old cash tender");
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let sales = history(&mut shop);
    assert_eq!(sales[0]["cash_received"], "5.00");
    assert_eq!(sales[0]["change"], Value::Null);
    let receipt = shop
        .call(
            "document_get",
            json!({"kind": "receipt", "id": sold["sale"]["id"], "utc_offset_minutes": 180}),
        )
        .expect("receipt");
    let labels: Vec<&str> = receipt["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .filter_map(|line| line["label"].as_str())
        .collect();
    assert!(labels.contains(&"Paid"), "{labels:?}");
    assert!(!labels.contains(&"Cash received"), "{labels:?}");
    assert!(!labels.contains(&"Change"), "{labels:?}");
}
