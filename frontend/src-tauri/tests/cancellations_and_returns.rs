//! Cancelling sales and returning items.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use rusqlite::Connection;
use serde_json::{Value, json};
use uuid::Uuid;

fn sale_id(sold: &Value) -> i64 {
    sold["sale"]["id"].as_i64().expect("sale id")
}

fn sale_in_history(shop: &mut Shop, id: i64) -> Value {
    let sales = shop.rows("sales_list", json!({})).expect("sales_list");
    sales
        .as_array()
        .expect("a list of sales")
        .iter()
        .find(|sale| sale["id"] == id)
        .expect("the sale is in the history")
        .clone()
}

fn drawer_movements(shop: &mut Shop, drawer: i64) -> Vec<Value> {
    let movements = shop
        .call("register_movements", json!({"session": drawer}))
        .expect("register_movements");
    movements.as_array().expect("a list of movements").clone()
}

fn cash_outs(movements: &[Value]) -> Vec<&Value> {
    movements
        .iter()
        .filter(|movement| movement["kind"] == "cash_out")
        .collect()
}

fn cancel(shop: &mut Shop, sale: i64) -> Value {
    shop.cancel(&json!(sale)).expect("sale_cancel")
}

#[test]
fn cancelling_a_cash_sale_refunds_the_cash_and_keeps_the_sale() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    let sale = sale_id(&sold);

    let reply = cancel(&mut shop, sale);

    assert_eq!(reply["sale"]["is_cancelled"], true);
    let movements = drawer_movements(&mut shop, drawer);
    let refunds = cash_outs(&movements);
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0]["amount"], "100.00");
    let in_history = sale_in_history(&mut shop, sale);
    assert_eq!(in_history["is_cancelled"], true);
    assert_eq!(in_history["total"], "100.00");

    // docs/level-understanding.md — "What the app always does": the cancel is audited with who did it
    // and the reason they typed (the harness cancels with the reason "Wrong order").
    let audit = shop
        .rows("audit_list", json!({"action": "cancel", "entity_type": "sale"}))
        .unwrap();
    let rows = audit.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["username"], OWNER);
    assert_eq!(rows[0]["entity_id"].to_string().trim_matches('"'), sale.to_string());
    let details: Value = serde_json::from_str(rows[0]["details"].as_str().unwrap()).unwrap();
    assert_eq!(details["reason"], "Wrong order");
}

#[test]
fn cancelling_refunds_all_the_cash_taken_in_the_drawer_open_now() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let drawer_a = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "40.00", "cash", Some("Ali"));
    let sale = sale_id(&sold);
    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let debt = debts[0]["id"].as_i64().expect("Ali's debt id");
    shop.receive(debt, "20.00", "cash");
    shop.call(
        "register_close",
        json!({"id": drawer_a, "counted_total": "60.00"}),
    )
    .expect("register_close");
    let drawer_b = shop.open_drawer("59.99");
    assert_eq!(
        shop.call_err("sale_cancel", common::cancel_input(&json!(sale)))
            .0,
        "insufficient_drawer_cash"
    );
    assert_eq!(sale_in_history(&mut shop, sale)["is_cancelled"], false);
    assert_eq!(
        shop.call("debt_get", json!({"id": debt})).unwrap()["remaining_balance"],
        "40.00"
    );
    assert!(drawer_movements(&mut shop, drawer_b).is_empty());
    shop.call(
        "cash_movement_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "session": drawer_b, "kind": "cash_in", "amount": "0.01", "reason": "Change"
        }),
    )
    .unwrap();
    let a_before = drawer_movements(&mut shop, drawer_a).len();

    cancel(&mut shop, sale);

    let b_movements = drawer_movements(&mut shop, drawer_b);
    let refunds = cash_outs(&b_movements);
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0]["amount"], "60.00");
    let a_movements = drawer_movements(&mut shop, drawer_a);
    assert_eq!(a_movements.len(), a_before);
    assert!(cash_outs(&a_movements).is_empty());
    let ali = shop
        .call("debt_get", json!({"id": debt}))
        .expect("debt_get");
    assert_eq!(ali["status"], "cancelled");
    assert_eq!(ali["remaining_balance"], "0.00");
    let in_history = sale_in_history(&mut shop, sale);
    assert_eq!(in_history["is_cancelled"], true);
    assert_eq!(in_history["total"], "100.00");
    assert_eq!(in_history["amount_paid"], "60.00");
    assert_eq!(in_history["remaining"], "0.00");
    assert_eq!(in_history["returns"][0]["debt_reduced"], "40.00");
}

#[test]
fn cancelling_a_card_sale_does_not_touch_the_drawer() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
    let sale = sale_id(&sold);
    let before = drawer_movements(&mut shop, drawer).len();

    let reply = cancel(&mut shop, sale);

    assert_eq!(reply["sale"]["is_cancelled"], true);
    let after = drawer_movements(&mut shop, drawer);
    assert_eq!(after.len(), before);
    assert!(cash_outs(&after).is_empty());
}

#[test]
fn cancelling_the_same_sale_twice_refunds_once() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    let sale = sale_id(&sold);

    let first = cancel(&mut shop, sale);
    let second = cancel(&mut shop, sale);

    assert_eq!(first["duplicate"], false);
    assert_eq!(second["duplicate"], true);
    let movements = drawer_movements(&mut shop, drawer);
    assert_eq!(cash_outs(&movements).len(), 1);
}

#[test]
fn a_cash_sale_cannot_be_cancelled_with_no_drawer_open() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    let sale = sale_id(&sold);
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "100.00"}),
    )
    .expect("register_close");

    let (code, _details) = shop.call_err("sale_cancel", common::cancel_input(&json!(sale)));

    assert_eq!(code, "register_required");
    assert_eq!(sale_in_history(&mut shop, sale)["is_cancelled"], false);
}

#[test]
fn a_cashier_cannot_cancel_or_return_a_sale() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 2, "100.00")], "200.00", "cash", None);
    let sale = sale_id(&sold);

    shop.login("sara", "password2");
    assert_eq!(
        shop.call_err("sale_cancel", common::cancel_input(&json!(sale)))
            .0,
        "forbidden"
    );
    assert_eq!(
        shop.call_err(
            "sale_return",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "id": sale,
                "lines": [{"item_id": sold["sale"]["items"][0]["id"], "quantity": 1}],
                "reason": "Wrong size",
            })
        )
        .0,
        "forbidden"
    );
    shop.login(OWNER, OWNER_PASSWORD);

    assert_eq!(sale_in_history(&mut shop, sale)["is_cancelled"], false);
    assert!(cash_outs(&drawer_movements(&mut shop, drawer)).is_empty());
}

#[test]
fn cash_never_put_in_a_drawer_is_refunded_with_no_drawer_open() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    Connection::open(&shop.paths.database)
        .unwrap()
        .execute(
            "DELETE FROM register_movements WHERE session_id=?1",
            [drawer],
        )
        .unwrap();
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "0.00"}),
    )
    .unwrap();
    assert_eq!(
        sale_in_history(&mut shop, sale_id(&sold))["payments"][0]["cash_attached"],
        false
    );

    let reply = cancel(&mut shop, sale_id(&sold));

    assert_eq!(reply["sale"]["is_cancelled"], true);
    let movements = shop
        .call("register_movements", json!({}))
        .expect("register_movements");
    assert_eq!(movements, json!([]));
}

#[test]
fn cancelling_takes_out_of_the_drawer_only_the_cash_that_went_into_one() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let first = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "10.00")], "4.00", "cash", Some("Ali"));
    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let debt = debts[0]["id"].as_i64().expect("Ali's debt id");
    shop.receive(debt, "2.00", "cash");
    Connection::open(&shop.paths.database)
        .unwrap()
        .execute(
            "DELETE FROM register_movements WHERE kind='debt_payment'",
            [],
        )
        .unwrap();
    shop.call(
        "register_close",
        json!({"id": first, "counted_total": "4.00"}),
    )
    .unwrap();
    let history = sale_in_history(&mut shop, sale_id(&sold));
    let payment = history["payments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|payment| payment["amount"] == "2.00")
        .unwrap();
    assert_eq!(payment["cash_attached"], false);
    let second = shop.open_drawer("10.00");

    cancel(&mut shop, sale_id(&sold));

    let movements = drawer_movements(&mut shop, second);
    assert_eq!(movements.len(), 1);
    assert_eq!(movements[0]["kind"], "cash_out");
    assert_eq!(movements[0]["amount"], "4.00");
}

#[test]
fn an_owner_returns_part_of_a_sale_debt_first_and_refunds_only_the_remainder() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T20:59:59.999999Z");
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let sold = shop.sell(&[(tea, 4, "10.00")], "15.00", "card", Some("Ali"));
    let sale = &sold["sale"];
    let debts = shop.rows("debts_list", json!({})).unwrap();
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
    // The sale's own day keeps its revenue and its items: the return is counted the next day. Only
    // what the sale still owes went down, by the 25.00 of debt the return reduced.
    assert_eq!(original_report["summary"]["total_remaining"], "25.00");
    let mut after_return = original_report["summary"].clone();
    after_return["total_remaining"] = json!("0.00");
    assert_eq!(
        shop.call(
            "sales_report",
            json!({"from_date": "2026-11-22", "to_date": "2026-11-22"})
        )
        .unwrap()["summary"],
        after_return
    );
    let report = shop.today_report();
    assert_eq!(report["returns"]["count"], 1);
    assert_eq!(report["returns"]["total"], "30.00");
    assert_eq!(report["net_sales"], "-30.00");
    assert_eq!(report["best_sellers"][0]["quantity_sold"], -3);
    // Items sold are net: nothing was sold this day and three were taken back.
    assert_eq!(report["summary"]["order_count"], 0);
    assert_eq!(report["summary"]["total_items_sold"], -3);
    let audit = shop
        .rows("audit_list", json!({"action": "return"}))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(audit[0]["details"].as_str().unwrap()).unwrap()["reason"],
        "Wrong size"
    );

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let replayed = shop.call("sale_return", input.clone()).unwrap();
    assert_eq!(replayed["duplicate"], true);
    assert_eq!(replayed["return_entry"], returned["return_entry"]);
    assert_eq!(
        shop.lookup("sale_return", &input).unwrap()["state"],
        "committed"
    );
    // ESSENTIALS-PLAN.md Phase 2 — the same reference with a different request is a conflict, and
    // the lookup says it does not match what was saved.
    let mut altered = input.clone();
    altered["lines"][0]["quantity"] = json!(2);
    assert_eq!(
        shop.call_err("sale_return", altered.clone()).0,
        "reference_conflict"
    );
    assert_eq!(shop.lookup("sale_return", &altered).unwrap()["state"], "mismatch");

    let mut too_many = input;
    too_many["client_reference"] = json!(Uuid::new_v4().to_string());
    too_many["lines"][0]["quantity"] = json!(2);
    assert_eq!(shop.call_err("sale_return", too_many).0, "validation");
    let receipt = shop
        .call(
            "document_get",
            json!({
                "kind": "return_receipt", "id": returned["return_entry"]["id"],
            }),
        )
        .unwrap();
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
    // The sale was made on 22 Nov and cancelled the next day, so that day's report still holds it
    // as a sale (the part returned the next day is not on it). The return and the cancel are both
    // deductions on the day they were made: the 30.00 returned and the 10.00 left.
    let today = shop.today_report();
    assert_eq!(today["returns"]["count"], 2);
    assert_eq!(today["returns"]["total"], "40.00");
    assert_eq!(today["returns"]["debt_reduced"], "25.00");
    assert_eq!(today["returns"]["card"], "15.00");
    assert_eq!(today["returns"]["cash"], "0.00");
    assert_eq!(today["net_sales"], "-40.00");
    assert_eq!(today["summary"]["order_count"], 0);
    assert_eq!(today["summary"]["total_items_sold"], -4);
    assert_eq!(today["best_sellers"][0]["quantity_sold"], -4);
    assert_eq!(today["cancelled"], json!({"count": 0, "total": "0.00"}));
    let sale_day = shop
        .call(
            "sales_report",
            json!({"from_date": "2026-11-22", "to_date": "2026-11-22"}),
        )
        .unwrap();
    assert_eq!(sale_day["cancelled"], json!({"count": 0, "total": "0.00"}));
    assert_eq!(sale_day["summary"]["order_count"], 1);
    assert_eq!(sale_day["summary"]["total_sales"], "40.00");
    assert_eq!(sale_day["summary"]["total_items_sold"], 4);
    assert_eq!(sale_day["summary"]["total_remaining"], "0.00");
    assert_eq!(sale_day["net_sales"], "40.00");
    // Both days together: the sale was made and cancelled inside them, so it is only cancelled.
    let both = shop
        .call(
            "sales_report",
            json!({"from_date": "2026-11-22", "to_date": "2026-11-23"}),
        )
        .unwrap();
    assert_eq!(both["cancelled"], json!({"count": 1, "total": "40.00"}));
    assert_eq!(both["summary"]["order_count"], 0);
    assert_eq!(both["returns"]["count"], 0);
    assert_eq!(both["net_sales"], "0.00");
}

#[test]
fn a_return_splits_cash_and_card_and_refuses_to_overdraw_the_drawer() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 3, "10.00")], "12.00", "cash", Some("Ali"));
    let debt = shop.rows("debts_list", json!({})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    shop.receive(debt, "8.00", "card");
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "12.00"}),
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
        shop.call("debt_get", json!({"id": debt})).unwrap()["remaining_balance"],
        "10.00"
    );
    assert_eq!(shop.today_report()["returns"]["count"], 0);
    shop.call(
        "register_close",
        json!({"id": small_drawer, "counted_total": "1.99"}),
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
        shop.call("register_movements", json!({"session": drawer}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // The sale ended up cancelled, so neither the part returned first nor the cancel is a return in
    // the report. The refunds are in the drawer (checked above).
    let report = shop.today_report();
    assert_eq!(report["returns"]["count"], 0);
    assert_eq!(report["returns"]["cash"], "0.00");
    assert_eq!(report["returns"]["card"], "0.00");
    assert_eq!(report["returns"]["debt_reduced"], "0.00");
    assert_eq!(report["net_sales"], "0.00");
    assert_eq!(report["summary"]["total_remaining"], "0.00");
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "30.00"}));
}

#[test]
fn an_owner_can_collect_the_remaining_debt_after_a_return_and_blank_reasons_are_refused() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let sold = shop.sell(&[(tea, 4, "10.00")], "0.00", "cash", Some("Ali"));
    let debt = shop.rows("debts_list", json!({})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    let mut input = json!({
        "client_reference": Uuid::new_v4().to_string(), "id": sold["sale"]["id"],
        "lines": [{"item_id": sold["sale"]["items"][0]["id"], "quantity": 1}],
        "reason": " ",
    });
    assert_eq!(shop.call_err("sale_return", input.clone()).0, "validation");
    assert_eq!(
        shop.call_err(
            "sale_cancel",
            json!({
                "id": sold["sale"]["id"], "reason": "", "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );
    input["reason"] = json!("Wrong size");
    // docs/level-understanding.md — "Look back at old sales": a return lowers the debt first, so with
    // no drawer open nothing is refunded in cash or touched in the drawer.
    let first_return = shop.call("sale_return", input).unwrap();
    assert_eq!(first_return["sale"]["remaining"], "30.00");
    assert_eq!(first_return["return_entry"]["total"], "10.00");
    assert_eq!(first_return["return_entry"]["debt_reduced"], "10.00");
    assert_eq!(first_return["return_entry"]["refund_cash"], "0.00");
    assert_eq!(first_return["return_entry"]["drawer_cash"], "0.00");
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
    let connection = Connection::open(&shop.paths.database).unwrap();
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
    assert_eq!(original["cancelled"], json!({"count": 1, "total": "10.00"}));
    assert_eq!(original["summary"]["total_sales"], "0.00");
    assert_eq!(original["returns"]["count"], 0);
    shop.freeze_clock("2026-11-22T21:00:00.000000Z");
    let duplicate = shop.cancel(id).unwrap();
    assert_eq!(duplicate["duplicate"], true);
    assert_eq!(duplicate["return_entry"], Value::Null);
    assert_eq!(shop.today_report()["returns"]["count"], 0);
}

#[test]
fn invalid_returns_missing_sales_and_returning_a_cancelled_sale_are_refused() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let sold = shop.sell(&[(tea, 2, "10.00")], "20.00", "card", None);
    let sale = sold["sale"]["id"].clone();
    let item_id = sold["sale"]["items"][0]["id"].clone();

    for lines in [
        json!([]),
        json!([{"item_id": item_id, "quantity": 0}]),
        json!([{"item_id": 9999, "quantity": 1}]),
    ] {
        assert_eq!(
            shop.call_err(
                "sale_return",
                json!({
                    "client_reference": Uuid::new_v4().to_string(),
                    "id": sale,
                    "lines": lines,
                    "reason": "Damaged",
                })
            )
            .0,
            "validation"
        );
    }
    assert_eq!(
        shop.call_err("sale_cancel", common::cancel_input(&json!(9999)))
            .0,
        "not_found"
    );
    assert_eq!(
        shop.call_err(
            "sale_return",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "id": 9999,
                "lines": [{"item_id": item_id, "quantity": 1}],
                "reason": "Damaged",
            })
        )
        .0,
        "not_found"
    );

    shop.cancel(&sale).unwrap();
    assert_eq!(
        shop.call_err(
            "sale_return",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "id": sale,
                "lines": [{"item_id": item_id, "quantity": 1}],
                "reason": "Already cancelled",
            })
        )
        .0,
        "cancelled"
    );
}

// docs/level-understanding.md — "5. Look back at old sales and cancel one" & ESSENTIALS-PLAN.md Phase 2
#[test]
fn sequential_partial_returns_track_remaining_quantities_and_refuse_over_return() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T10:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "2.00")])[0];
    let cake = shop.product("Cake", &[("Slice", "5.00")])[0];
    shop.open_drawer("50.00");

    // 3 * 2.00 + 2 * 5.00 = 16.00 cash -> drawer expected 66.00.
    let sale = shop.sell(&[(tea, 3, "2.00"), (cake, 2, "5.00")], "16.00", "cash", None);
    let sale_id = sale["sale"]["id"].clone();
    let tea_item = sale["sale"]["items"][0]["id"].as_i64().unwrap();
    let cake_item = sale["sale"]["items"][1]["id"].as_i64().unwrap();

    // Return 1: 1 Tea (2.00).
    let r1 = shop
        .call(
            "sale_return",
            json!({
                "id": sale_id,
                "lines": [{"item_id": tea_item, "quantity": 1}],
                "reason": "Cold",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("return 1");
    assert_eq!(r1["return_entry"]["total"], "2.00");
    assert_eq!(r1["return_entry"]["refund_cash"], "2.00");

    // Return 2: remaining 2 Tea (4.00) + 1 Cake (5.00) = 9.00.
    let r2 = shop
        .call(
            "sale_return",
            json!({
                "id": sale_id,
                "lines": [
                    {"item_id": tea_item, "quantity": 2},
                    {"item_id": cake_item, "quantity": 1},
                ],
                "reason": "Stale",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("return 2");
    assert_eq!(r2["return_entry"]["total"], "9.00");

    // Over-returning already-returned Tea or more Cake than left is refused.
    assert_eq!(
        shop.call_err(
            "sale_return",
            json!({
                "id": sale_id,
                "lines": [{"item_id": tea_item, "quantity": 1}],
                "reason": "Too many tea",
                "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );
    assert_eq!(
        shop.call_err(
            "sale_return",
            json!({
                "id": sale_id,
                "lines": [{"item_id": cake_item, "quantity": 2}],
                "reason": "Too many cake",
                "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );

    // Return 3: final remaining 1 Cake (5.00).
    let r3 = shop
        .call(
            "sale_return",
            json!({
                "id": sale_id,
                "lines": [{"item_id": cake_item, "quantity": 1}],
                "reason": "Last piece",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("return 3");
    assert_eq!(r3["return_entry"]["total"], "5.00");

    // Drawer is back to opening float 50.00; report shows 3 returns totalling 16.00 and net_sales 0.00.
    assert_eq!(
        shop.call("register_current", json!({})).expect("drawer")["summary"]["expected"],
        "50.00"
    );
    let report = shop.today_report();
    assert_eq!(report["returns"]["count"], 3);
    assert_eq!(report["returns"]["total"], "16.00");
    assert_eq!(report["returns"]["cash"], "16.00");
    assert_eq!(report["net_sales"], "0.00");

    // Survives restart with all 3 return records and reasons intact.
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let sales = shop.rows("sales_list", json!({})).expect("sales");
    let returns = sales[0]["returns"].as_array().unwrap();
    assert_eq!(returns.len(), 3);
    assert_eq!(returns[0]["reason"], "Cold");
    assert_eq!(returns[1]["reason"], "Stale");
    assert_eq!(returns[2]["reason"], "Last piece");
}

// docs/level-understanding.md — "5. Look back at old sales" ("Each returned item is worth the price charged for it.")
#[test]
fn return_uses_sale_time_unit_price_even_after_catalog_price_increases() {
    let mut shop = Shop::new();
    let coffee = shop.product("Coffee", &[("Cup", "3.00")])[0];
    let product_id = shop.call("products_list", json!({})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    shop.open_drawer("20.00");

    let sale = shop.sell(&[(coffee, 2, "3.00")], "6.00", "cash", None);
    let item_id = sale["sale"]["items"][0]["id"].as_i64().unwrap();

    // Raise catalog price from 3.00 to 5.50 before returning.
    shop.call(
        "product_save",
        json!({
            "id": product_id,
            "name": "Coffee",
            "category": "",
            "is_active": true,
            "variants": [{"id": coffee, "name": "Cup", "price": "5.50", "is_active": true}],
        }),
    )
    .expect("raise price");

    let ret = shop
        .call(
            "sale_return",
            json!({
                "id": sale["sale"]["id"],
                "lines": [{"item_id": item_id, "quantity": 1}],
                "reason": "Too bitter",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("return coffee");
    assert_eq!(ret["return_entry"]["total"], "3.00");
    assert_eq!(ret["return_entry"]["refund_cash"], "3.00");
    assert_eq!(ret["return_entry"]["lines"][0]["value"], "3.00");
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "23.00"
    );
}

// docs/level-understanding.md — "5. Look back at old sales" & ESSENTIALS-PLAN.md Phase 2 (per-method refund caps)
#[test]
fn return_refund_allocation_enforces_remaining_cash_and_card_paid_caps() {
    let mut shop = Shop::new();
    let biscuit = shop.product("Biscuit", &[("Pack", "1.00")])[0];
    let karam_id = shop
        .call("customer_create", json!({"name": "Karam"}))
        .expect("karam")["id"]
        .as_i64()
        .unwrap();
    shop.open_drawer("50.00");

    // 10.00 sale: 4.00 cash at checkout, 6.00 debt; Karam pays 6.00 debt by card.
    let sale = shop
        .call(
            "sale_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "lines": [{"variant": biscuit, "quantity": 10, "expected_unit_price": "1.00"}],
                "method": "cash",
                "amount_paid": "4.00",
                "customer_id": karam_id,
            }),
        )
        .expect("sale");
    let item_id = sale["sale"]["items"][0]["id"].as_i64().unwrap();
    let debt_id = shop.rows("debts_list", json!({})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    shop.receive(debt_id, "6.00", "card");

    // Asking for 4.50 cash refund when only 4.00 was paid cash -> validation.
    assert_eq!(
        shop.call_err(
            "sale_return",
            json!({
                "id": sale["sale"]["id"],
                "lines": [{"item_id": item_id, "quantity": 5}],
                "refund_cash": "4.50",
                "reason": "Too much cash",
                "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );

    // Asking for 0.50 cash on a 7.00 return puts 6.50 on card (> 6.00 card paid) -> validation.
    assert_eq!(
        shop.call_err(
            "sale_return",
            json!({
                "id": sale["sale"]["id"],
                "lines": [{"item_id": item_id, "quantity": 7}],
                "refund_cash": "0.50",
                "reason": "Too much card",
                "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );

    // Valid split: 5.00 return -> 3.00 cash + 2.00 card (leaves 1.00 cash and 4.00 card refundable).
    let r1 = shop
        .call(
            "sale_return",
            json!({
                "id": sale["sale"]["id"],
                "lines": [{"item_id": item_id, "quantity": 5}],
                "refund_cash": "3.00",
                "reason": "First split",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("valid split 1");
    assert_eq!(r1["return_entry"]["refund_cash"], "3.00");
    assert_eq!(r1["return_entry"]["refund_card"], "2.00");

    // Second return of 3.00 asking 1.50 cash exceeds remaining 1.00 cash cap -> validation.
    assert_eq!(
        shop.call_err(
            "sale_return",
            json!({
                "id": sale["sale"]["id"],
                "lines": [{"item_id": item_id, "quantity": 3}],
                "refund_cash": "1.50",
                "reason": "Over remaining cash",
                "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );

    // Valid second split: 1.00 cash + 2.00 card.
    let r2 = shop
        .call(
            "sale_return",
            json!({
                "id": sale["sale"]["id"],
                "lines": [{"item_id": item_id, "quantity": 3}],
                "refund_cash": "1.00",
                "reason": "Second split",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("valid split 2");
    assert_eq!(r2["return_entry"]["refund_cash"], "1.00");
    assert_eq!(r2["return_entry"]["refund_card"], "2.00");
    // Drawer: 50 + 4 - 3 - 1 = 50.00.
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "50.00"
    );
}

// ESSENTIALS-PLAN.md Phase 2 — "trimmed reason (1–120 characters)" & audit log
#[test]
fn return_reason_is_trimmed_capped_at_120_chars_and_written_to_audit_log() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "2.00")])[0];
    let sale = shop.sell(&[(tea, 2, "2.00")], "4.00", "card", None);
    let item_id = sale["sale"]["items"][0]["id"].as_i64().unwrap();

    // Whitespace-only reason is refused.
    assert_eq!(
        shop.call_err(
            "sale_return",
            json!({
                "id": sale["sale"]["id"],
                "lines": [{"item_id": item_id, "quantity": 1}],
                "reason": "    ",
                "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );

    // 121-character reason is refused.
    let too_long = "x".repeat(121);
    assert_eq!(
        shop.call_err(
            "sale_return",
            json!({
                "id": sale["sale"]["id"],
                "lines": [{"item_id": item_id, "quantity": 1}],
                "reason": too_long,
                "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );

    // Exactly 120 characters after trimming succeeds and is audited.
    let max_reason = "b".repeat(120);
    let padded = format!("  {max_reason}  ");
    let ret = shop
        .call(
            "sale_return",
            json!({
                "id": sale["sale"]["id"],
                "lines": [{"item_id": item_id, "quantity": 1}],
                "reason": padded,
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("120-char trimmed reason");
    assert_eq!(ret["return_entry"]["reason"], max_reason);

    let audit = shop
        .rows("audit_list", json!({"action": "return"}))
        .expect("audit");
    let rows = audit.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let details: Value = serde_json::from_str(rows[0]["details"].as_str().unwrap()).unwrap();
    assert_eq!(details["reason"], max_reason);
}

#[test]
fn sale_status_follows_what_is_owed_after_returns_and_debt_collections() {
    let mut shop = Shop::new();
    let item = shop.product("Jacket", &[("One", "20.00")])[0];

    // 1. Debt sale 100.00 (0 paid), return 40.00 off debt, collect 20.00 (partial), then 40.00 (paid).
    let debt_sale = shop.sell(&[(item, 5, "20.00")], "0.00", "card", Some("Ali"));
    let s1 = sale_id(&debt_sale);
    let s1_item = debt_sale["sale"]["items"][0]["id"].as_i64().unwrap();
    assert_eq!(debt_sale["sale"]["status"], "debt");

    let ret1 = shop
        .call(
            "sale_return",
            json!({
                "id": s1,
                "lines": [{"item_id": s1_item, "quantity": 2}],
                "reason": "Too big",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("return 40.00");
    assert_eq!(ret1["return_entry"]["debt_reduced"], "40.00");
    assert_eq!(ret1["sale"]["status"], "debt");
    assert_eq!(ret1["sale"]["remaining"], "60.00");

    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let d1 = debts[0]["id"].as_i64().unwrap();

    let part = shop.receive(d1, "20.00", "card");
    assert_eq!(part["debt"]["status"], "open");
    assert_eq!(part["debt"]["remaining_balance"], "40.00");
    assert_eq!(part["sale"]["status"], "partial");
    assert_eq!(part["sale"]["remaining"], "40.00");

    let paid = shop.receive(d1, "40.00", "card");
    assert_eq!(paid["debt"]["status"], "paid");
    assert_eq!(paid["debt"]["remaining_balance"], "0.00");
    assert_eq!(paid["sale"]["status"], "paid");
    assert_eq!(paid["sale"]["remaining"], "0.00");

    let paid_list = shop
        .rows("sales_list", json!({"status": "paid"}))
        .expect("paid filter");
    assert!(
        paid_list.as_array().unwrap().iter().any(|row| row["id"] == s1),
        "History's paid filter must find the settled sale: {paid_list}"
    );
    let partial_list = shop
        .rows("sales_list", json!({"status": "partial"}))
        .expect("partial filter");
    assert!(
        partial_list.as_array().unwrap().iter().all(|row| row["id"] != s1),
        "Settled sale must not appear under partial filter: {partial_list}"
    );

    // 2. Partial sale 100.00 (60.00 paid at checkout), then return 40.00 off the remaining debt -> paid.
    let partial_sale = shop.sell(&[(item, 5, "20.00")], "60.00", "card", Some("Sara"));
    let s2 = sale_id(&partial_sale);
    let s2_item = partial_sale["sale"]["items"][0]["id"].as_i64().unwrap();
    assert_eq!(partial_sale["sale"]["status"], "partial");

    let ret2 = shop
        .call(
            "sale_return",
            json!({
                "id": s2,
                "lines": [{"item_id": s2_item, "quantity": 2}],
                "reason": "Returned rest",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("return 40.00 off partial sale");
    assert_eq!(ret2["return_entry"]["debt_reduced"], "40.00");
    assert_eq!(ret2["sale"]["status"], "paid");
    assert_eq!(ret2["sale"]["remaining"], "0.00");

    let paid_list = shop
        .rows("sales_list", json!({"status": "paid"}))
        .expect("paid filter");
    assert!(
        paid_list.as_array().unwrap().iter().any(|row| row["id"] == s2),
        "History's paid filter must find the sale settled by a return: {paid_list}"
    );
}

#[test]
fn payment_corrections_keep_sale_status_in_sync_when_returns_reduced_debt() {
    let mut shop = Shop::new();
    let item = shop.product("Coat", &[("One", "20.00")])[0];

    // Sale A: 100.00, 0 paid, return 40.00, collect 60.00 -> paid.
    let sale_a = shop.sell(&[(item, 5, "20.00")], "0.00", "card", Some("Ali"));
    let id_a = sale_id(&sale_a);
    let item_a = sale_a["sale"]["items"][0]["id"].as_i64().unwrap();
    shop.call(
        "sale_return",
        json!({
            "id": id_a,
            "lines": [{"item_id": item_a, "quantity": 2}],
            "reason": "Damaged",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return on A");

    // Sale B: 100.00, 0 paid, return 40.00 -> still owes 60.00 (debt).
    let sale_b = shop.sell(&[(item, 5, "20.00")], "0.00", "card", Some("Sara"));
    let id_b = sale_id(&sale_b);
    let item_b = sale_b["sale"]["items"][0]["id"].as_i64().unwrap();
    shop.call(
        "sale_return",
        json!({
            "id": id_b,
            "lines": [{"item_id": item_b, "quantity": 2}],
            "reason": "Damaged",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return on B");

    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let debt_of = |sid: i64| {
        debts
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["sale"] == sid)
            .unwrap()["id"]
            .as_i64()
            .unwrap()
    };
    let debt_a = debt_of(id_a);
    let debt_b = debt_of(id_b);

    let pay = shop.receive(debt_a, "60.00", "card");
    let pay_id = pay["payment"]["id"].as_i64().unwrap();
    assert_eq!(sale_in_history(&mut shop, id_a)["status"], "paid");

    // Move the 60.00 payment from A to B: A drops back to debt, B becomes paid.
    shop.call(
        "debt_payment_move",
        json!({
            "id": pay_id,
            "debt": debt_b,
            "reason": "Wrong sale",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("move payment");
    let after_move_a = sale_in_history(&mut shop, id_a);
    let after_move_b = sale_in_history(&mut shop, id_b);
    assert_eq!(after_move_a["status"], "debt");
    assert_eq!(after_move_a["remaining"], "60.00");
    assert_eq!(after_move_b["status"], "paid");
    assert_eq!(after_move_b["remaining"], "0.00");
    let paid_list = shop
        .rows("sales_list", json!({"status": "paid"}))
        .expect("paid filter");
    assert!(paid_list.as_array().unwrap().iter().any(|row| row["id"] == id_b));

    // Undo the 60.00 payment on B: B drops back to debt.
    shop.call(
        "debt_payment_reverse",
        json!({
            "id": pay_id,
            "reason": "Entered twice",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("reverse payment");
    let after_rev_b = sale_in_history(&mut shop, id_b);
    assert_eq!(after_rev_b["status"], "debt");
    assert_eq!(after_rev_b["remaining"], "60.00");

    // Sale C: 100.00, 20.00 paid at checkout, return 40.00 -> owed 40.00 (partial),
    // collect 40.00 -> paid, undo 40.00 -> back to partial.
    let sale_c = shop.sell(&[(item, 5, "20.00")], "20.00", "card", Some("Omar"));
    let id_c = sale_id(&sale_c);
    let item_c = sale_c["sale"]["items"][0]["id"].as_i64().unwrap();
    shop.call(
        "sale_return",
        json!({
            "id": id_c,
            "lines": [{"item_id": item_c, "quantity": 2}],
            "reason": "Returned 2",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return on C");
    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let debt_c = debts
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["sale"] == id_c)
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let pay_c = shop.receive(debt_c, "40.00", "card");
    let pay_c_id = pay_c["payment"]["id"].as_i64().unwrap();
    assert_eq!(sale_in_history(&mut shop, id_c)["status"], "paid");
    shop.call(
        "debt_payment_reverse",
        json!({
            "id": pay_c_id,
            "reason": "Reversed",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("reverse payment on C");
    let after_rev_c = sale_in_history(&mut shop, id_c);
    assert_eq!(after_rev_c["status"], "partial");
    assert_eq!(after_rev_c["remaining"], "40.00");
}
