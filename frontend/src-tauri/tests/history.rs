//! Story 2.7: history and cancelling. See IMPLEMENTATION-PLAN.md, section 2.7.

mod common;

use common::Shop;
use rusqlite::Connection;
use serde_json::{Value, json};

// The id of the sale inside a `sale_create` reply.
fn sale_id(sold: &Value) -> i64 {
    sold["sale"]["id"].as_i64().expect("sale id")
}

// The sale as the history list shows it right now.
fn sale_in_history(shop: &mut Shop, id: i64) -> Value {
    let sales = shop.call("sales_list", json!({})).expect("sales_list");
    sales
        .as_array()
        .expect("a list of sales")
        .iter()
        .find(|sale| sale["id"] == id)
        .expect("the sale is in the history")
        .clone()
}

// Everything that went in or out of one drawer.
fn drawer_movements(shop: &mut Shop, drawer: i64) -> Vec<Value> {
    let movements = shop
        .call("register_movements", json!({"session": drawer}))
        .expect("register_movements");
    movements.as_array().expect("a list of movements").clone()
}

// Only the cash-out lines (refunds look like this).
fn cash_outs(movements: &[Value]) -> Vec<&Value> {
    movements
        .iter()
        .filter(|movement| movement["kind"] == "cash_out")
        .collect()
}

// The owner cancels a sale. Returns the whole `sale_cancel` reply.
fn cancel(shop: &mut Shop, sale: i64) -> Value {
    shop.cancel(&json!(sale)).expect("sale_cancel")
}

// 1. Cancelling a cash sale gives the cash back out of the drawer, and the sale stays in history.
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
    // The history still shows the sale with its total.
    let in_history = sale_in_history(&mut shop, sale);
    assert_eq!(in_history["is_cancelled"], true);
    assert_eq!(in_history["total"], "100.00");
}

// 2. The worked example: 100.00 sale, 40.00 paid at the till, 20.00 collected later, all cash.
//    The drawer is changed before the cancel. The refund (60.00) goes into the drawer that is
//    open now, as one line.
#[test]
fn cancelling_refunds_all_the_cash_taken_in_the_drawer_open_now() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let drawer_a = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "40.00", "cash", Some("Ali"));
    let sale = sale_id(&sold);
    let debts = shop.call("debts_list", json!({})).expect("debts_list");
    let debt = debts[0]["id"].as_i64().expect("Ali's debt id");
    shop.receive(debt, "20.00", "cash");
    // Close drawer A (the count does not matter here) and open drawer B.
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
            "client_reference": uuid::Uuid::new_v4().to_string(),
            "session": drawer_b, "kind": "cash_in", "amount": "0.01", "reason": "Change"
        }),
    )
    .unwrap();
    let a_before = drawer_movements(&mut shop, drawer_a).len();

    cancel(&mut shop, sale);

    // Drawer B holds exactly one refund of 60.00. Drawer A got nothing new.
    let b_movements = drawer_movements(&mut shop, drawer_b);
    let refunds = cash_outs(&b_movements);
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0]["amount"], "60.00");
    let a_movements = drawer_movements(&mut shop, drawer_a);
    assert_eq!(a_movements.len(), a_before);
    assert!(cash_outs(&a_movements).is_empty());
    // Ali no longer owes anything.
    let ali = shop
        .call("debt_get", json!({"id": debt}))
        .expect("debt_get");
    assert_eq!(ali["status"], "cancelled");
    assert_eq!(ali["remaining_balance"], "0.00");
    // The sale keeps its numbers for the history.
    let in_history = sale_in_history(&mut shop, sale);
    assert_eq!(in_history["is_cancelled"], true);
    assert_eq!(in_history["total"], "100.00");
    assert_eq!(in_history["amount_paid"], "60.00");
    assert_eq!(in_history["remaining"], "0.00");
    assert_eq!(in_history["returns"][0]["debt_reduced"], "40.00");
}

// 3. A card sale never touched the drawer, so cancelling it does not either.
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

// 4. Pressing "Cancel" twice refunds once.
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

// 5. A cash refund needs an open drawer. Without one, nothing changes.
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

// 6. Only the owner cancels. A cashier is refused and the sale stays as it was.
#[test]
fn a_cashier_cannot_cancel_a_sale() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    let sale = sale_id(&sold);

    shop.login("sara", "password2");
    let (code, _details) = shop.call_err("sale_cancel", common::cancel_input(&json!(sale)));
    shop.login(common::OWNER, common::OWNER_PASSWORD);

    assert_eq!(code, "forbidden");
    assert_eq!(sale_in_history(&mut shop, sale)["is_cancelled"], false);
    assert!(cash_outs(&drawer_movements(&mut shop, drawer)).is_empty());
}

// Cash taken with no drawer open never went into a drawer, so giving it back takes nothing
// out of one and needs none open.
#[test]
fn cash_never_put_in_a_drawer_is_refunded_with_no_drawer_open() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    // Model an old payment saved before the drawer was required.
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

// 4.00 went into the drawer and 2.00 was collected with no drawer open: only the 4.00 comes
// out of the drawer.
#[test]
fn cancelling_takes_out_of_the_drawer_only_the_cash_that_went_into_one() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let first = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "10.00")], "4.00", "cash", Some("Ali"));
    let debts = shop.call("debts_list", json!({})).expect("debts_list");
    let debt = debts[0]["id"].as_i64().expect("Ali's debt id");
    shop.receive(debt, "2.00", "cash");
    // Model an old cash collection that was saved outside the drawer.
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
