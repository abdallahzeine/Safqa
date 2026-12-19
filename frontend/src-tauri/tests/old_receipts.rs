//! A shop that was upgraded: what an older version saved must still be readable.
//!
//! Every sale keeps a copy of the receipt it answered with. An older version wrote that copy
//! without the fields added since (`on_credit`, the cash tender, the drawer's opening difference
//! ...). Reading the sales, printing a receipt, returning or cancelling a sale and collecting a
//! debt all read that copy. These tests cut those fields out of the copies, like an older
//! version would have left them, and then work the till like a person on the upgraded shop.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, cancel_input, payment_input, sale_input};
use rusqlite::Connection;
use serde_json::{Value, json};
use uuid::Uuid;

/// The shapes an old receipt can have: what the release before `on_credit` saved, and what the
/// first release saved. Each test runs for both.
const OLD_SHAPES: [(&str, fn(&Connection)); 2] = [
    ("before on_credit", common::forget_on_credit),
    ("first release", common::forget_every_later_field),
];

/// Close the shop, let `change` edit its database like an older version left it, open it again.
fn reopen_with(shop: &mut Shop, change: impl FnOnce(&Connection)) {
    shop.stop();
    let connection = Connection::open(&shop.paths.database).expect("open the test shop");
    change(&connection);
    connection.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);
}

/// A till with everything an old shop would have saved: a drawer opened, a cash sale, a sale on
/// credit (owed by Ali), and a debt payment on it.
struct OldShop {
    shop: Shop,
    drawer_request: Value,
    cash_request: Value,
    cash_sale: Value,
    credit_request: Value,
    credit_sale: Value,
    debt: i64,
    payment_request: Value,
}

impl OldShop {
    fn new() -> OldShop {
        let mut shop = Shop::new();
        let soap = shop.product("Soap", &[("Bar", "10.00")])[0];
        let drawer_request = json!({
            "client_reference": Uuid::new_v4().to_string(),
            "opening_float": "100.00",
        });
        shop.call("register_open", drawer_request.clone())
            .expect("register_open");

        let cash_request = sale_input(
            &Uuid::new_v4().to_string(),
            &[(soap, 2, "10.00")],
            "20.00",
            "cash",
            None,
        );
        let cash_sale = shop
            .call("sale_create", cash_request.clone())
            .expect("cash sale");
        let credit_request = sale_input(
            &Uuid::new_v4().to_string(),
            &[(soap, 2, "10.00")],
            "0.00",
            "cash",
            Some("Ali"),
        );
        let credit_sale = shop
            .call("sale_create", credit_request.clone())
            .expect("credit sale");
        let debts = shop.rows("debts_list", json!({})).expect("debts_list");
        let debt = debts[0]["id"].as_i64().expect("Ali's debt");
        let payment_request = payment_input(&Uuid::new_v4().to_string(), debt, "5.00", "cash");
        shop.call("debt_payment_create", payment_request.clone())
            .expect("a first payment from Ali");
        OldShop {
            shop,
            drawer_request,
            cash_request,
            cash_sale,
            credit_request,
            credit_sale,
            debt,
            payment_request,
        }
    }

    /// The same shop after the upgrade: its saved receipts have the old shape.
    fn upgraded(shape: fn(&Connection)) -> OldShop {
        let mut old = OldShop::new();
        reopen_with(&mut old.shop, shape);
        old
    }
}

fn id_of(sale: &Value) -> i64 {
    sale["sale"]["id"].as_i64().expect("sale id")
}

fn history(shop: &mut Shop) -> Vec<Value> {
    let sales = shop.rows("sales_list", json!({})).expect("sales_list");
    serde_json::from_value(sales).expect("a list of sales")
}

fn return_input(sale: &Value, quantity: u32) -> Value {
    json!({
        "client_reference": Uuid::new_v4().to_string(),
        "id": sale["sale"]["id"],
        "lines": [{"item_id": sale["sale"]["items"][0]["id"], "quantity": quantity}],
        "reason": "Wrong size",
    })
}

#[test]
fn old_sales_show_in_the_history_and_print_a_receipt() {
    for (name, shape) in OLD_SHAPES {
        let mut old = OldShop::upgraded(shape);

        let sales = history(&mut old.shop);
        assert_eq!(sales.len(), 2, "{name}");
        let credit = sales
            .iter()
            .find(|sale| sale["id"] == id_of(&old.credit_sale))
            .expect("the credit sale is in the history");
        let cash = sales
            .iter()
            .find(|sale| sale["id"] == id_of(&old.cash_sale))
            .expect("the cash sale is in the history");
        // `on_credit` comes from the sale's debt, not from the old receipt.
        assert_eq!(credit["on_credit"], true, "{name}");
        assert_eq!(cash["on_credit"], false, "{name}");
        assert_eq!(credit["amount_paid"], "5.00", "{name}");
        for sold in [&old.cash_sale, &old.credit_sale] {
            let receipt = old.shop.call(
                "document_get",
                json!({"kind": "receipt", "id": id_of(sold)}),
            );
            assert!(receipt.is_ok(), "{name}: the receipt: {receipt:?}");
        }
    }
}

#[test]
fn an_old_sale_can_be_returned_and_another_cancelled() {
    for (name, shape) in OLD_SHAPES {
        let mut old = OldShop::upgraded(shape);

        let returned = old
            .shop
            .call("sale_return", return_input(&old.cash_sale, 1))
            .unwrap_or_else(|code| panic!("{name}: return from an old sale: {code}"));
        assert_eq!(returned["return_entry"]["total"], "10.00", "{name}");
        let cancelled = old
            .shop
            .cancel(&json!(id_of(&old.credit_sale)))
            .unwrap_or_else(|code| panic!("{name}: cancel an old sale: {code}"));
        assert_eq!(cancelled["sale"]["is_cancelled"], true, "{name}");

        let sales = history(&mut old.shop);
        let credit = sales
            .iter()
            .find(|sale| sale["id"] == id_of(&old.credit_sale))
            .expect("the credit sale");
        assert_eq!(credit["is_cancelled"], true, "{name}");
        assert_eq!(credit["on_credit"], true, "{name}");
    }
}

#[test]
fn a_debt_on_an_old_credit_sale_can_still_be_paid() {
    for (name, shape) in OLD_SHAPES {
        let mut old = OldShop::upgraded(shape);

        let paid = old
            .shop
            .call(
                "debt_payment_create",
                payment_input(&Uuid::new_v4().to_string(), old.debt, "7.00", "cash"),
            )
            .unwrap_or_else(|code| panic!("{name}: pay on an old credit sale: {code}"));
        assert_eq!(paid["debt"]["remaining_balance"], "8.00", "{name}");
        assert_eq!(paid["sale"]["amount_paid"], "12.00", "{name}");
        assert_eq!(paid["sale"]["on_credit"], true, "{name}");

        let sales = history(&mut old.shop);
        let credit = sales
            .iter()
            .find(|sale| sale["id"] == id_of(&old.credit_sale))
            .expect("the credit sale");
        assert_eq!(credit["amount_paid"], "12.00", "{name}");
        assert_eq!(credit["remaining"], "8.00", "{name}");
    }
}

#[test]
fn old_receipts_of_a_sale_a_payment_and_a_drawer_replay_instead_of_happening_twice() {
    for (name, shape) in OLD_SHAPES {
        let mut old = OldShop::upgraded(shape);

        let sale = old
            .shop
            .call("sale_create", old.cash_request.clone())
            .unwrap_or_else(|code| panic!("{name}: replay the cash sale: {code}"));
        assert_eq!(sale["duplicate"], true, "{name}");
        assert_eq!(sale["sale"]["id"], old.cash_sale["sale"]["id"], "{name}");
        let credit = old
            .shop
            .call("sale_create", old.credit_request.clone())
            .unwrap_or_else(|code| panic!("{name}: replay the credit sale: {code}"));
        assert_eq!(credit["duplicate"], true, "{name}");

        let payment = old
            .shop
            .call("debt_payment_create", old.payment_request.clone())
            .unwrap_or_else(|code| panic!("{name}: replay the payment: {code}"));
        assert_eq!(payment["duplicate"], true, "{name}");
        assert_eq!(payment["debt"]["id"], old.debt, "{name}");

        let drawer = old
            .shop
            .call("register_open", old.drawer_request.clone())
            .unwrap_or_else(|code| panic!("{name}: replay the drawer opening: {code}"));
        assert_eq!(drawer["duplicate"], true, "{name}");
        assert_eq!(drawer["session"]["opening_float"], "100.00", "{name}");

        // The lookup the window makes after a lost reply sees all of them as saved.
        for (command, request) in [
            ("sale_create", &old.cash_request),
            ("sale_create", &old.credit_request),
            ("debt_payment_create", &old.payment_request),
            ("register_open", &old.drawer_request),
        ] {
            let lookup = old.shop.lookup(command, request);
            assert_eq!(
                lookup.expect("operation_lookup")["state"],
                "committed",
                "{name}: {command}"
            );
        }
        // Nothing was sold or collected a second time.
        assert_eq!(history(&mut old.shop).len(), 2, "{name}");
        let debt = old
            .shop
            .call("debt_get", json!({"id": old.debt}))
            .expect("debt");
        assert_eq!(debt["remaining_balance"], "15.00", "{name}");
    }
}

#[test]
fn an_old_return_and_an_old_cancel_replay_instead_of_happening_twice() {
    // Returns and cancels are newer than the first release: their receipts only lack on_credit.
    let mut old = OldShop::new();
    let returned_request = return_input(&old.cash_sale, 1);
    let returned = old
        .shop
        .call("sale_return", returned_request.clone())
        .expect("sale_return");
    let cancel_request = cancel_input(&json!(id_of(&old.credit_sale)));
    let cancelled = old
        .shop
        .call("sale_cancel", cancel_request.clone())
        .expect("sale_cancel");
    reopen_with(&mut old.shop, common::forget_on_credit);

    let again = old
        .shop
        .call("sale_return", returned_request.clone())
        .expect("replay the return");
    assert_eq!(again["duplicate"], true);
    assert_eq!(again["return_entry"], returned["return_entry"]);
    let again = old
        .shop
        .call("sale_cancel", cancel_request.clone())
        .expect("replay the cancel");
    assert_eq!(again["duplicate"], true);
    assert_eq!(again["return_entry"], cancelled["return_entry"]);
    for (command, request) in [
        ("sale_return", &returned_request),
        ("sale_cancel", &cancel_request),
    ] {
        let lookup = old.shop.lookup(command, request);
        assert_eq!(
            lookup.expect("operation_lookup")["state"],
            "committed",
            "{command}"
        );
    }
    let sales = history(&mut old.shop);
    let cash = sales
        .iter()
        .find(|sale| sale["id"] == id_of(&old.cash_sale))
        .expect("the cash sale");
    assert_eq!(cash["returns"].as_array().expect("returns").len(), 1);
}

// The guard that the saved copy is exactly what the app wrote still works: a copy that was cut
// about, changed to something the app never writes, or damaged is refused, not shown.
#[test]
fn a_damaged_receipt_is_still_refused_even_when_it_is_old() {
    // (what is wrong with the receipt, SQL that makes the sale's receipt like that)
    let damage = [
        (
            "an extra field",
            "json_insert(response_json, '$.sale.discount', '5.00')",
        ),
        (
            "a total written differently",
            "json_set(response_json, '$.sale.total', '20')",
        ),
        (
            "a number as text",
            "json_set(response_json, '$.sale.order_number', '1')",
        ),
        (
            "a total of null",
            "json_set(response_json, '$.sale.total', json('null'))",
        ),
        (
            "a missing total",
            "json_remove(response_json, '$.sale.total')",
        ),
        (
            "on_credit as text",
            "json_set(response_json, '$.sale.on_credit', 'false')",
        ),
        (
            "on_credit of null",
            "json_set(response_json, '$.sale.on_credit', json('null'))",
        ),
        (
            "returns of null",
            "json_set(response_json, '$.sale.returns', json('null'))",
        ),
        (
            "an extra field inside an item",
            "json_insert(response_json, '$.sale.items[0].colour', 'red')",
        ),
        (
            "a missing field inside a payment",
            "json_remove(response_json, '$.sale.payments[0].amount')",
        ),
    ];
    for (shape_name, shape) in OLD_SHAPES {
        let mut shop = Shop::new();
        let soap = shop.product("Soap", &[("Bar", "10.00")])[0];
        shop.open_drawer("100.00");
        let request = sale_input(
            &Uuid::new_v4().to_string(),
            &[(soap, 2, "10.00")],
            "20.00",
            "cash",
            None,
        );
        shop.call("sale_create", request.clone()).expect("a sale");
        let mut original = String::new();
        reopen_with(&mut shop, |connection| {
            shape(connection);
            original = connection
                .query_row(
                    "SELECT response_json FROM operation_receipts WHERE command='sale_create'",
                    [],
                    |row| row.get(0),
                )
                .expect("the sale's receipt");
        });
        // Untouched, the old receipt is fine.
        assert_eq!(history(&mut shop).len(), 1, "{shape_name}");

        for (what, damaged) in damage {
            reopen_with(&mut shop, |connection| {
                connection
                    .execute(
                        "UPDATE operation_receipts SET response_json=?1 WHERE command='sale_create'",
                        [&original],
                    )
                    .expect("start again from the old receipt");
                connection
                    .execute(
                        &format!(
                            "UPDATE operation_receipts SET response_json={damaged}
                             WHERE command='sale_create'"
                        ),
                        [],
                    )
                    .expect("damage the receipt");
            });
            assert_eq!(
                shop.call("sales_list", json!({})),
                Err("storage_error".to_string()),
                "{shape_name}: the history with {what}"
            );
            assert_eq!(
                shop.lookup("sale_create", &request),
                Err("storage_error".to_string()),
                "{shape_name}: the lookup with {what}"
            );
        }
        reopen_with(&mut shop, |connection| {
            connection
                .execute(
                    "UPDATE operation_receipts SET response_json=?1 WHERE command='sale_create'",
                    [&original],
                )
                .expect("put the receipt back");
        });
        assert_eq!(history(&mut shop).len(), 1, "{shape_name}: put back");
    }
}

#[test]
fn a_damaged_drawer_or_return_receipt_is_still_refused() {
    let mut old = OldShop::new();
    let returned_request = return_input(&old.cash_sale, 1);
    old.shop
        .call("sale_return", returned_request.clone())
        .expect("sale_return");

    reopen_with(&mut old.shop, |connection| {
        common::forget_every_later_field(connection);
        common::forget_on_credit(connection);
    });
    // Untouched, the old receipts replay.
    let drawer = old
        .shop
        .call("register_open", old.drawer_request.clone())
        .expect("replay the old drawer opening");
    assert_eq!(drawer["duplicate"], true);
    let returned = old
        .shop
        .call("sale_return", returned_request.clone())
        .expect("replay the old return");
    assert_eq!(returned["duplicate"], true);

    reopen_with(&mut old.shop, |connection| {
        connection
            .execute_batch(
                "UPDATE operation_receipts SET response_json=json_insert(response_json,
                     '$.session.float_note', 'x') WHERE command='register_open';
                 UPDATE operation_receipts SET response_json=json_set(response_json,
                     '$.return_entry.total', '10') WHERE command='sale_return';",
            )
            .expect("damage the receipts");
    });
    assert_eq!(
        old.shop.call("register_open", old.drawer_request.clone()),
        Err("storage_error".to_string())
    );
    assert_eq!(
        old.shop.call("sale_return", returned_request),
        Err("storage_error".to_string())
    );
}
