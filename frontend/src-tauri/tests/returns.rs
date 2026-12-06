mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use serde_json::{Value, json};
use uuid::Uuid;

#[test]
fn an_owner_returns_part_of_a_sale_debt_first_and_refunds_only_the_remainder() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T20:59:59.999999Z");
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let sold = shop.sell(&[(tea, 4, "10.00")], "15.00", "card", Some("Ali"));
    let sale = &sold["sale"];
    let debts = shop.call("debts_list", json!({})).unwrap();
    let debt = &debts[0]["id"];
    let original_report = shop.today_report();
    shop.freeze_clock("2026-11-22T21:00:00.000000Z");
    let input = json!({
        "client_reference": Uuid::new_v4().to_string(), "id": sale["id"],
        "lines": [{"item_id": sale["items"][0]["id"], "quantity": 3}],
        "reason": " Wrong size ", "refund_cash": "0.00",
    });
    let returned = shop.call("sale_return", input.clone()).unwrap();
    assert_eq!(returned["return_entry"]["debt_reduced"], "25.00");
    assert_eq!(returned["return_entry"]["refund_card"], "5.00");
    assert_eq!(returned["return_entry"]["reason"], "Wrong size");
    assert_eq!(returned["sale"]["remaining"], "0.00");
    assert_eq!(
        shop.call("debt_get", json!({"id": debt})).unwrap()["status"],
        "paid"
    );
    assert_eq!(
        shop.call(
            "sales_report",
            json!({"from_date":"2026-11-22","to_date":"2026-11-22"})
        )
        .unwrap()["summary"],
        original_report["summary"]
    );
    let report = shop.today_report();
    assert_eq!(report["returns"]["count"], 1);
    assert_eq!(report["returns"]["total"], "30.00");
    assert_eq!(report["net_sales"], "-30.00");
    assert_eq!(report["best_sellers"][0]["quantity_sold"], -3);
    let audit = shop
        .call("audit_list", json!({"action": "return"}))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(audit[0]["details"].as_str().unwrap()).unwrap()["reason"],
        "Wrong size"
    );

    shop.stop();
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);
    let replayed = shop.call("sale_return", input.clone()).unwrap();
    assert_eq!(replayed["duplicate"], true);
    assert_eq!(replayed["return_entry"], returned["return_entry"]);
    assert_eq!(
        shop.lookup("sale_return", &input).unwrap()["state"],
        "committed"
    );

    let mut too_many = input;
    too_many["client_reference"] = json!(Uuid::new_v4().to_string());
    too_many["lines"][0]["quantity"] = json!(2);
    assert_eq!(shop.call_err("sale_return", too_many).0, "validation");
    let receipt = shop.call("document_get", json!({
        "kind": "return_receipt", "id": returned["return_entry"]["id"], "utc_offset_minutes": 180,
    })).unwrap();
    assert!(receipt.to_string().contains("Wrong size"));

    let cancelled = shop
        .call(
            "sale_cancel",
            json!({
                "id": sale["id"], "reason": "Rest returned", "refund_cash": "0.00",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .unwrap();
    assert_eq!(cancelled["return_entry"]["refund_card"], "10.00");
    assert_eq!(cancelled["sale"]["is_cancelled"], true);
    let today = shop.today_report();
    assert_eq!(today["net_sales"], "-40.00");
    assert_eq!(today["cancelled"], json!({"count":1, "total":"10.00"}));
    assert_eq!(
        shop.call(
            "sales_report",
            json!({"from_date":"2026-11-22","to_date":"2026-11-22"})
        )
        .unwrap()["cancelled"]["count"],
        0
    );
}

#[test]
fn a_return_splits_cash_and_card_and_refuses_to_overdraw_the_drawer() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 3, "10.00")], "12.00", "cash", Some("Ali"));
    let debt = shop.call("debts_list", json!({})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    shop.receive(debt, "8.00", "card");
    shop.call(
        "register_close",
        json!({"id":drawer,"counted_total":"12.00"}),
    )
    .unwrap();
    let mut input = json!({
        "client_reference": Uuid::new_v4().to_string(), "id": sold["sale"]["id"],
        "lines": [{"item_id": sold["sale"]["items"][0]["id"], "quantity": 2}],
        "reason": "Wrong size", "refund_cash": "1.99",
    });
    assert_eq!(shop.call_err("sale_return", input.clone()).0, "validation");
    input["refund_cash"] = json!("2.00");
    assert_eq!(
        shop.call_err("sale_return", input.clone()).0,
        "register_required"
    );
    let small_drawer = shop.open_drawer("1.99");
    assert_eq!(
        shop.call_err("sale_return", input.clone()).0,
        "insufficient_drawer_cash"
    );
    assert_eq!(
        shop.call("debt_get", json!({"id":debt})).unwrap()["remaining_balance"],
        "10.00"
    );
    assert_eq!(shop.today_report()["returns"]["count"], 0);
    shop.call(
        "register_close",
        json!({"id":small_drawer,"counted_total":"1.99"}),
    )
    .unwrap();
    let drawer = shop.open_drawer("12.00");
    let result = shop.call("sale_return", input.clone()).unwrap();
    assert_eq!(result["return_entry"]["refund_cash"], "2.00");
    assert_eq!(result["return_entry"]["refund_card"], "8.00");
    assert_eq!(result["return_entry"]["debt_reduced"], "10.00");
    input["reason"] = json!("Another reason");
    assert_eq!(shop.call_err("sale_return", input).0, "reference_conflict");
    let last = shop.cancel(&sold["sale"]["id"]).unwrap();
    assert_eq!(last["return_entry"]["refund_cash"], "10.00");
    assert_eq!(last["sale"]["returns"].as_array().unwrap().len(), 2);
    assert_eq!(
        shop.call("register_movements", json!({"session":drawer}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let report = shop.today_report();
    assert_eq!(report["returns"]["cash"], "12.00");
    assert_eq!(report["returns"]["card"], "8.00");
    assert_eq!(report["returns"]["debt_reduced"], "10.00");
    assert_eq!(report["net_sales"], "0.00");
}

#[test]
fn an_owner_can_collect_the_remaining_debt_after_a_return_and_only_the_owner_can_return() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let sold = shop.sell(&[(tea, 4, "10.00")], "0.00", "cash", Some("Ali"));
    let debt = shop.call("debts_list", json!({})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    let mut input = json!({
        "client_reference": Uuid::new_v4().to_string(), "id": sold["sale"]["id"],
        "lines": [{"item_id": sold["sale"]["items"][0]["id"], "quantity": 1}],
        "reason": " ",
    });
    assert_eq!(shop.call_err("sale_return", input.clone()).0, "validation");
    assert_eq!(shop.call_err("sale_cancel", json!({
        "id": sold["sale"]["id"], "reason":"", "client_reference":Uuid::new_v4().to_string(),
    })).0, "validation");
    input["reason"] = json!("Wrong size");
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    assert_eq!(shop.call_err("sale_return", input.clone()).0, "forbidden");
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("sale_return", input).unwrap()["sale"]["remaining"],
        "30.00"
    );
    let collected = shop.receive(debt, "30.00", "card");
    assert_eq!(collected["sale"]["remaining"], "0.00");
    assert_eq!(collected["debt"]["remaining_balance"], "0.00");
    let fully_returned = shop
        .call(
            "sale_return",
            json!({
                "client_reference": Uuid::new_v4().to_string(), "id": sold["sale"]["id"],
                "lines": [{"item_id": sold["sale"]["items"][0]["id"], "quantity": 3}],
                "reason": "Return the rest",
            }),
        )
        .unwrap();
    assert_eq!(fully_returned["return_entry"]["refund_card"], "30.00");
    assert_eq!(fully_returned["sale"]["is_cancelled"], false);
    assert_eq!(shop.today_report()["net_sales"], "0.00");
}

#[test]
fn a_preexisting_cancel_keeps_its_original_report_treatment() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T20:59:59.999999Z");
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let sold = shop.sell(&[(tea, 1, "10.00")], "10.00", "card", None);
    let id = &sold["sale"]["id"];
    let connection = rusqlite::Connection::open(&shop.paths.database).unwrap();
    connection
        .execute(
            "UPDATE sales SET is_cancelled=1 WHERE id=?1",
            [id.as_i64().unwrap()],
        )
        .unwrap();
    drop(connection);
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let original = shop.today_report();
    assert_eq!(original["cancelled"], json!({"count":1,"total":"10.00"}));
    assert_eq!(original["summary"]["total_sales"], "0.00");
    assert_eq!(original["returns"]["count"], 0);
    shop.freeze_clock("2026-11-22T21:00:00.000000Z");
    let duplicate = shop.cancel(id).unwrap();
    assert_eq!(duplicate["duplicate"], true);
    assert_eq!(duplicate["return_entry"], Value::Null);
    assert_eq!(shop.today_report()["returns"]["count"], 0);
}
