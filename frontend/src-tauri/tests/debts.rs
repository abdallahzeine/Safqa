//! Story 2.3: debts and customer payments. See IMPLEMENTATION-PLAN.md, section 2.3.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, payment_input};
use rusqlite::Connection;
use serde_json::{Value, json};
use uuid::Uuid;

// A manual debt; returns just its id.
fn new_debt(shop: &mut Shop, customer: &str, amount: &str) -> i64 {
    shop.debt(customer, amount)["debt"]["id"]
        .as_i64()
        .expect("debt id")
}

#[test]
fn correcting_a_manual_debt_preserves_the_payment_and_statement_after_restart() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let debt = new_debt(&mut shop, "أحمد", "50.00");
    shop.freeze_clock("2026-11-23T11:30:00.000000Z");
    shop.receive(debt, "20.00", "card");
    shop.freeze_clock("2026-11-24T12:00:00.000000Z");
    let before = debt_now(&mut shop, debt);
    assert_eq!(
        shop.call_err(
            "debt_update",
            json!({"id": debt, "original_amount": "19.99"})
        )
        .0,
        "below_paid"
    );
    assert_eq!(debt_now(&mut shop, debt), before);
    let updated = shop
        .call(
            "debt_update",
            json!({
                "id": debt, "original_amount": "45.25", "notes": "  تصحيح المبلغ  "
            }),
        )
        .unwrap();
    assert_eq!(updated["original_amount"], "45.25");
    assert_eq!(updated["remaining_balance"], "25.25");
    assert_eq!(updated["notes"], "تصحيح المبلغ");
    assert_eq!(updated["payments"], before["payments"]);
    assert_eq!(updated["payments"][0]["amount"], "20.00");

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(debt_now(&mut shop, debt), updated);
    let ledger = shop
        .call("customer_ledger", json!({"customer": "أحمد"}))
        .unwrap();
    assert_eq!(ledger["total_remaining"], "25.25");
    assert_eq!(ledger["debt_count"], 1);
    assert_eq!(ledger["payment_count"], 1);
    // The older plain-text `debt_statement` command: no screen calls it, but it still exists.
    // Its labels are English even in this Arabic shop; the amounts must still be right.
    let statement = shop
        .call("debt_statement", json!({"customer": "أحمد"}))
        .unwrap();
    assert_eq!(statement["width"], 32);
    assert_eq!(statement["printed"], false);
    let text = statement["receipt"].as_str().unwrap();
    for (label, value) in [
        ("Customer:", "أحمد"),
        ("Total Debts:", "45.25"),
        ("Total Paid:", "20.00"),
        ("Outstanding:", "25.25"),
    ] {
        let amount = text
            .lines()
            .find_map(|line| line.strip_prefix(label))
            .unwrap();
        assert_eq!(amount.trim(), value, "{label}");
    }
    // The statement the Debts page shows and prints (the PC is at UTC+3).
    let input = json!({"kind": "statement", "customer": "أحمد", "utc_offset_minutes": 180});
    assert_eq!(
        shop.call("document_get", input.clone()).unwrap(),
        json!({"lines": [
            {"type": "text", "text": "Test", "align": "center", "size": "large", "bold": true},
            {"type": "text", "text": "كشف حساب زبون", "align": "center", "size": "normal", "bold": true},
            {"type": "row", "label": "الزبون", "value": "أحمد", "bold": false},
            {"type": "rule"},
            {"type": "row", "label": "22/11/2026 13:00 دين", "value": "45.25", "bold": false},
            {"type": "row", "label": "23/11/2026 14:30 دفعة", "value": "20.00", "bold": false},
            {"type": "rule"},
            {"type": "row", "label": "المستحق الآن", "value": "25.25", "bold": true},
            {"type": "rule"},
            {"type": "text", "text": "شكراً لكم", "align": "center", "size": "normal", "bold": false},
        ]})
    );
    assert_eq!(
        shop.call("print_document", input).unwrap(),
        json!({"printed": true})
    );
    assert_eq!(shop.printer().jobs().len(), 1);
    assert_eq!(shop.printer().jobs()[0].width, 576);
}

// The same commands, in the same order, that the Debts page sends when the owner looks up
// a customer, corrects a debt entered wrong and then removes it.
#[test]
fn the_debt_screen_looks_up_corrects_and_removes_a_debt_and_each_step_is_saved() {
    let mut shop = Shop::new();
    let debt = new_debt(&mut shop, "أحمد", "50.00");
    let other = new_debt(&mut shop, "محمود", "9.00");
    let other_customer = debt_now(&mut shop, other)["customer_id"].clone();
    let listed = shop
        .call("debts_list", json!({"search": "أحمد", "status": "open"}))
        .unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], debt);
    assert_eq!(listed[0]["remaining_balance"], "50.00");
    assert_eq!(debt_now(&mut shop, debt), listed[0]);

    let changed = shop
        .call(
            "debt_update",
            json!({"id": debt, "original_amount": "45.25", "notes": "تصحيح المبلغ"}),
        )
        .unwrap();
    assert_eq!(changed["original_amount"], "45.25");
    assert_eq!(changed["remaining_balance"], "45.25");
    assert_eq!(changed["status"], "open");
    assert_eq!(changed["notes"], "تصحيح المبلغ");
    assert_eq!(changed["payments"], json!([]));

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(debt_now(&mut shop, debt), changed);
    let owing = outstanding(&mut shop);
    assert_eq!(owing.len(), 2);
    for line in [
        json!({"customer_id": changed["customer_id"], "customer_name": "أحمد", "customer_phone": null, "total_outstanding": "45.25", "count": 1}),
        json!({"customer_id": other_customer, "customer_name": "محمود", "customer_phone": null, "total_outstanding": "9.00", "count": 1}),
    ] {
        assert!(owing.contains(&line), "{line} missing from {owing:?}");
    }
    let ledger = shop
        .call("customer_ledger", json!({"customer": "أحمد"}))
        .unwrap();
    assert_eq!(ledger["total_remaining"], "45.25");
    assert_eq!(ledger["debt_count"], 1);
    assert_eq!(ledger["payment_count"], 0);
    assert_eq!(ledger["entries"][0]["amount"], "45.25");
    assert_eq!(ledger["entries"][0]["notes"], "تصحيح المبلغ");

    assert_eq!(
        shop.call("debt_delete", json!({"id": debt})).unwrap(),
        json!({"id": debt, "deleted": true, "deactivated": false})
    );
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call_err("debt_get", json!({"id": debt})).0,
        "not_found"
    );
    assert_eq!(
        outstanding(&mut shop),
        vec![
            json!({"customer_id": other_customer, "customer_name": "محمود", "customer_phone": null, "total_outstanding": "9.00", "count": 1})
        ]
    );
}

#[test]
fn removing_an_unpaid_manual_debt_keeps_other_customer_balances() {
    let mut shop = Shop::new();
    let wrong = new_debt(&mut shop, "Lina", "80.00");
    let right = new_debt(&mut shop, "Lina", "8.50");
    assert_eq!(
        shop.call("debt_delete", json!({"id": wrong})).unwrap(),
        json!({"id": wrong, "deleted": true, "deactivated": false})
    );
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call_err("debt_get", json!({"id": wrong})).0,
        "not_found"
    );
    let saved = debt_now(&mut shop, right);
    assert_eq!(saved["remaining_balance"], "8.50");
    assert_eq!(
        outstanding(&mut shop),
        vec![json!({
            "customer_id": saved["customer_id"], "customer_name": "Lina", "customer_phone": null, "total_outstanding": "8.50", "count": 1
        })]
    );
    let audit = shop
        .call(
            "audit_list",
            json!({"action": "delete", "entity_type": "debt"}),
        )
        .unwrap();
    assert_eq!(audit.as_array().unwrap().len(), 1);
    assert_eq!(audit[0]["entity_id"], wrong);
    assert_eq!(audit[0]["username"], OWNER);
}

// The debt as it is saved right now.
fn debt_now(shop: &mut Shop, id: i64) -> Value {
    shop.call("debt_get", json!({"id": id})).expect("debt_get")
}

// The "who owes what" list, one line per customer.
fn outstanding(shop: &mut Shop) -> Vec<Value> {
    let lines = shop
        .call("debts_outstanding", json!({}))
        .expect("debts_outstanding");
    lines.as_array().expect("a list of customers").clone()
}

// 1. The same customer typed two ways (case, trailing space) is one line.
#[test]
fn the_same_customer_typed_two_ways_is_one_line() {
    let mut shop = Shop::new();
    new_debt(&mut shop, "Ahmad", "50.00");
    new_debt(&mut shop, "ahmad ", "30.00");

    let lines = outstanding(&mut shop);

    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["customer_name"], "Ahmad");
    assert_eq!(lines[0]["total_outstanding"], "80.00");
    assert_eq!(lines[0]["count"], 2);
}

// 2. A cash payment lowers the debt and shows up in the drawer's debt cash.
#[test]
fn a_cash_payment_lowers_the_debt_and_counts_in_the_drawer() {
    let mut shop = Shop::new();
    shop.open_drawer("0.00");
    let debt = new_debt(&mut shop, "Ahmad", "50.00");

    shop.receive(debt, "20.00", "cash");

    assert_eq!(debt_now(&mut shop, debt)["remaining_balance"], "30.00");
    let drawer = shop
        .call("register_current", json!({}))
        .expect("register_current");
    assert_eq!(drawer["summary"]["debt_cash_total"], "20.00");
}

// 3. Nobody can pay back more than they owe.
#[test]
fn paying_more_than_the_balance_is_refused() {
    let mut shop = Shop::new();
    let debt = new_debt(&mut shop, "Ahmad", "30.00");
    let reference = Uuid::new_v4().to_string();

    let (code, _details) = shop.call_err(
        "debt_payment_create",
        payment_input(&reference, debt, "40.00", "cash"),
    );

    assert_eq!(code, "overpayment");
    assert_eq!(debt_now(&mut shop, debt)["remaining_balance"], "30.00");
}

// 4. Paying everything closes the debt, and the customer leaves the "owes" list.
#[test]
fn paying_the_full_balance_closes_the_debt() {
    let mut shop = Shop::new();
    let debt = new_debt(&mut shop, "Ahmad", "50.00");

    shop.open_drawer("0.00");
    shop.receive(debt, "50.00", "cash");

    assert_eq!(debt_now(&mut shop, debt)["status"], "paid");
    assert!(outstanding(&mut shop).is_empty());
}

// 5. A debt from a sale: the payment shows on the debt and on the sale, but the report
//    counts that money once.
#[test]
fn a_payment_on_a_sale_debt_is_counted_once_in_the_report() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.open_drawer("0.00");
    // Ali pays 40.00 now and owes 60.00.
    let sold = shop.sell(&[(tea, 1, "100.00")], "40.00", "cash", Some("Ali"));
    let sale_id = sold["sale"]["id"].as_i64().expect("sale id");
    let debts = shop.call("debts_list", json!({})).expect("debts_list");
    let debt = debts[0]["id"].as_i64().expect("Ali's debt id");

    // Ali pays 20.00 more.
    shop.receive(debt, "20.00", "cash");

    assert_eq!(debt_now(&mut shop, debt)["remaining_balance"], "40.00");
    let sales = shop.call("sales_list", json!({})).expect("sales_list");
    let sale = sales
        .as_array()
        .expect("a list of sales")
        .iter()
        .find(|sale| sale["id"] == sale_id)
        .expect("Ali's sale is in the list");
    assert_eq!(sale["amount_paid"], "60.00");
    assert_eq!(sale["remaining"], "40.00");
    // Only the 20.00 collected from the debt. The 40.00 paid at checkout is a sale, not a
    // collection. Not 40.00: the 20.00 is saved twice inside, reported once.
    assert_eq!(shop.today_report()["collections"]["total"], "20.00");
}

// 6. A debt that has a payment is part of the history and cannot be deleted.
#[test]
fn a_debt_with_a_payment_cannot_be_deleted() {
    let mut shop = Shop::new();
    let debt = new_debt(&mut shop, "Ahmad", "50.00");
    shop.receive(debt, "10.00", "card");

    let (code, _details) = shop.call_err("debt_delete", json!({"id": debt}));

    assert_eq!(code, "protected_history");
    assert_eq!(debt_now(&mut shop, debt)["remaining_balance"], "40.00");
}

// 7. Pressing "Receive payment" twice (same reference, same request) takes the money once.
#[test]
fn the_same_payment_sent_twice_is_taken_once() {
    let mut shop = Shop::new();
    let debt = new_debt(&mut shop, "Ahmad", "50.00");
    let reference = Uuid::new_v4().to_string();
    let request = payment_input(&reference, debt, "20.00", "cash");
    shop.open_drawer("0.00");

    let first = shop
        .call("debt_payment_create", request.clone())
        .expect("first send");
    let second = shop
        .call("debt_payment_create", request)
        .expect("second send");

    assert_eq!(first["duplicate"], false);
    assert_eq!(second["duplicate"], true);
    let saved = debt_now(&mut shop, debt);
    assert_eq!(saved["remaining_balance"], "30.00");
    assert_eq!(saved["payments"].as_array().expect("payments").len(), 1);
}

#[test]
fn a_full_drawer_refuses_a_cash_collection_without_changing_the_debt() {
    let mut shop = Shop::new();
    let debt = new_debt(&mut shop, "Customer", "1.00");
    let before = debt_now(&mut shop, debt);
    let drawer = shop.open_drawer("9999999999.99");
    let reference = Uuid::new_v4().to_string();
    let input = payment_input(&reference, debt, "0.01", "cash");
    let error = shop.run("debt_payment_create", input.clone()).unwrap_err();
    assert_eq!(error.code, "validation");
    assert_eq!(
        error.fields.unwrap()["amount"],
        ["The cash drawer total would be out of range."]
    );
    assert_eq!(debt_now(&mut shop, debt), before);
    assert_eq!(
        shop.call("register_movements", json!({"session": drawer}))
            .unwrap(),
        json!([])
    );
    assert_eq!(
        shop.lookup("debt_payment_create", &input).unwrap(),
        json!({"state": "absent"})
    );
}

// The old shop could leave a debt open on a cancelled sale. It stays in the customer's history,
// but it is not money anyone can collect, so no total includes it.
#[test]
fn a_debt_on_a_cancelled_sale_stays_in_history_but_is_not_owed() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "7.00")])[0];
    let sold = shop.sell(&[(tea, 1, "7.00")], "0.00", "cash", Some("Ali"));
    new_debt(&mut shop, "Ali", "3.00");
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute(
            "UPDATE sales SET is_cancelled=1 WHERE id=?1",
            [sold["sale"]["id"].as_i64().expect("sale id")],
        )
        .expect("cancel the sale but leave its debt open");
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let lines = outstanding(&mut shop);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["customer_name"], "Ali");
    assert_eq!(lines[0]["total_outstanding"], "3.00");
    assert_eq!(lines[0]["count"], 1);

    let ledger = shop
        .call("customer_ledger", json!({"customer": "Ali"}))
        .expect("customer_ledger");
    assert_eq!(ledger["debt_count"], 2);
    assert_eq!(ledger["total_remaining"], "3.00");
    // The Debts screen pays only "open" entries, so this one must not read as open.
    assert_eq!(ledger["entries"][0]["status"], "cancelled");
    assert_eq!(ledger["entries"][0]["remaining_balance"], "7.00");
    assert_eq!(ledger["entries"][1]["status"], "open");

    let statement = shop
        .call("debt_statement", json!({"customer": "Ali"}))
        .expect("debt_statement");
    let text = statement["receipt"].as_str().expect("statement text");
    let total = |label: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(label))
            .map(str::trim)
    };
    assert_eq!(total("Total Debts:"), Some("3.00"));
    assert_eq!(total("Outstanding:"), Some("3.00"));
}

#[test]
fn a_closed_drawer_refuses_cash_collection_but_allows_card() {
    let mut shop = Shop::new();
    let debt = new_debt(&mut shop, "Ali", "10.00");
    let cash = json!({
        "debt": debt, "amount": "2.00", "method": "cash",
        "client_reference": uuid::Uuid::new_v4().to_string()
    });
    assert_eq!(
        shop.call_err("debt_payment_create", cash.clone()).0,
        "register_required"
    );
    assert_eq!(debt_now(&mut shop, debt)["remaining_balance"], "10.00");

    shop.receive(debt, "3.00", "card");
    let drawer = shop.open_drawer("0.00");
    assert_eq!(
        shop.call("debt_payment_create", cash.clone()).unwrap()["payment"]["cash_attached"],
        true
    );
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "2.00"}),
    )
    .unwrap();
    assert_eq!(
        shop.call("debt_payment_create", cash).unwrap()["duplicate"],
        true
    );
    assert_eq!(debt_now(&mut shop, debt)["remaining_balance"], "5.00");
}
