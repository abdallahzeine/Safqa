//! Debts, debt collections, and customer accounts.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, customer_payment_input, payment_input, sale_input};
use rusqlite::{Connection, params};
use safqa::error::ApiError;
use serde_json::{Value, json};
use uuid::Uuid;

fn doc_text(doc: &Value) -> String {
    doc["lines"]
        .as_array()
        .expect("doc lines")
        .iter()
        .map(|line| match line["type"].as_str() {
            Some("text") => line["text"].as_str().unwrap_or("").to_owned(),
            Some("row") => format!(
                "{} {}",
                line["label"].as_str().unwrap_or(""),
                line["value"].as_str().unwrap_or("")
            ),
            _ => String::new(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// The value of the row labelled `label`, so a total is checked on its own row and not found anywhere on the page.
fn find_row<'a>(doc: &'a Value, label: &str) -> Option<&'a str> {
    doc["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .find(|line| line["type"] == "row" && line["label"] == label)
        .map(|line| line["value"].as_str().expect("row value"))
}

// Every audit row whose details mention `text` (a reason typed by the person).
fn audit_rows_mentioning(shop: &mut Shop, text: &str) -> Vec<Value> {
    shop.rows("audit_list", json!({}))
        .expect("audit_list")
        .as_array()
        .expect("audit rows")
        .iter()
        .filter(|row| row["details"].as_str().is_some_and(|d| d.contains(text)))
        .cloned()
        .collect()
}

fn new_debt(shop: &mut Shop, customer: &str, amount: &str) -> i64 {
    shop.debt(customer, amount)["debt"]["id"]
        .as_i64()
        .expect("debt id")
}

fn debt_now(shop: &mut Shop, id: i64) -> Value {
    shop.call("debt_get", json!({"id": id})).expect("debt_get")
}

fn outstanding(shop: &mut Shop) -> Vec<Value> {
    let lines = shop
        .call("debts_outstanding", json!({}))
        .expect("debts_outstanding");
    lines.as_array().expect("a list of customers").clone()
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
    let input = json!({"kind": "statement", "customer": "أحمد"});
    assert_eq!(
        shop.document(input.clone()).unwrap(),
        json!({"lines": [
            {"type": "text", "text": "Test", "align": "center", "size": "large", "bold": true},
            {"type": "text", "text": "كشف حساب زبون", "align": "center", "size": "normal", "bold": true},
            {"type": "row", "label": "الزبون", "value": "أحمد", "bold": false},
            {"type": "rule"},
            {"type": "row", "label": "22/11/2026 13:00 دين", "value": "45.25", "bold": false},
            {"type": "row", "label": "23/11/2026 14:30 دفعة", "value": "20", "bold": false},
            {"type": "rule"},
            {"type": "row", "label": "إجمالي الديون", "value": "\u{200F}\u{2066}45.25\u{2069} ل.س", "bold": false},
            {"type": "row", "label": "إجمالي المدفوع", "value": "\u{200F}\u{2066}20\u{2069} ل.س", "bold": false},
            {"type": "row", "label": "إجمالي المرتجع", "value": "\u{200F}\u{2066}0\u{2069} ل.س", "bold": false},
            {"type": "row", "label": "المستحق الآن", "value": "\u{200F}\u{2066}25.25\u{2069} ل.س", "bold": true},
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

    // docs/level-understanding.md — "See who owes money": lowering the debt to exactly what
    // was paid (20.00) settles it.
    let settled = shop
        .call("debt_update", json!({"id": debt, "original_amount": "20.00"}))
        .unwrap();
    assert_eq!(settled["remaining_balance"], "0.00");
    assert_eq!(settled["status"], "paid");
}

#[test]
fn the_statement_prints_each_typed_header_and_footer_line_on_its_own_line() {
    let mut shop = Shop::new();
    shop.call(
        "settings_save",
        json!({"values": {
            "receipt_header": "12 Market Street\n  Tel 0999 111 222  \n\n",
            "receipt_footer": "Returns accepted within seven days with the receipt\nThank you for your visit",
        }}),
    )
    .expect("a header and a footer with several lines");
    new_debt(&mut shop, "Ali", "10.00");

    let statement = shop
        .document(json!({"kind": "statement", "customer": "Ali"}))
        .expect("the statement document");
    let texts: Vec<&str> = statement["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .filter(|line| line["type"] == "text")
        .map(|line| line["text"].as_str().expect("text"))
        .collect();
    // Each typed line stands alone and trimmed, the empty ones are dropped, and the header sits
    // under the shop name and the footer ends the document.
    assert_eq!(
        texts[..3],
        ["Test", "12 Market Street", "Tel 0999 111 222"],
        "{texts:?}"
    );
    assert_eq!(
        texts[texts.len() - 2..],
        [
            "Returns accepted within seven days with the receipt",
            "Thank you for your visit"
        ],
        "{texts:?}"
    );
}

#[test]
fn looking_up_editing_and_removing_an_unpaid_manual_debt_keeps_other_balances_and_audits() {
    let mut shop = Shop::new();
    let wrong = new_debt(&mut shop, "أحمد", "50.00");
    let kept_same = new_debt(&mut shop, "أحمد", "8.50");
    let other = new_debt(&mut shop, "محمود", "9.00");
    let other_customer = debt_now(&mut shop, other)["customer_id"].clone();

    let listed = shop
        .rows("debts_list", json!({"search": "أحمد", "status": "open"}))
        .unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 2);
    let listed_wrong = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == wrong)
        .unwrap();
    assert_eq!(listed_wrong["remaining_balance"], "50.00");
    assert_eq!(&debt_now(&mut shop, wrong), listed_wrong);

    let changed = shop
        .call(
            "debt_update",
            json!({"id": wrong, "original_amount": "45.25", "notes": "تصحيح المبلغ"}),
        )
        .unwrap();
    assert_eq!(changed["original_amount"], "45.25");
    assert_eq!(changed["remaining_balance"], "45.25");
    assert_eq!(changed["status"], "open");
    assert_eq!(changed["notes"], "تصحيح المبلغ");
    assert_eq!(changed["payments"], json!([]));

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(debt_now(&mut shop, wrong), changed);
    let owing = outstanding(&mut shop);
    assert_eq!(owing.len(), 2);
    for line in [
        json!({"customer_id": changed["customer_id"], "customer_name": "أحمد", "customer_phone": null, "total_outstanding": "53.75", "count": 2}),
        json!({"customer_id": other_customer, "customer_name": "محمود", "customer_phone": null, "total_outstanding": "9.00", "count": 1}),
    ] {
        assert!(owing.contains(&line), "{line} missing from {owing:?}");
    }
    let ledger = shop
        .call("customer_ledger", json!({"customer": "أحمد"}))
        .unwrap();
    assert_eq!(ledger["total_remaining"], "53.75");
    assert_eq!(ledger["debt_count"], 2);
    assert_eq!(ledger["payment_count"], 0);
    assert!(
        ledger["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["id"] == wrong && entry["amount"] == "45.25" && entry["notes"] == "تصحيح المبلغ")
    );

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
    let saved_same = debt_now(&mut shop, kept_same);
    assert_eq!(saved_same["remaining_balance"], "8.50");
    let remaining = outstanding(&mut shop);
    assert_eq!(remaining.len(), 2);
    for line in [
        json!({"customer_id": saved_same["customer_id"], "customer_name": "أحمد", "customer_phone": null, "total_outstanding": "8.50", "count": 1}),
        json!({"customer_id": other_customer, "customer_name": "محمود", "customer_phone": null, "total_outstanding": "9.00", "count": 1}),
    ] {
        assert!(remaining.contains(&line), "{line} missing from {remaining:?}");
    }
    let audit = shop
        .rows(
            "audit_list",
            json!({"action": "delete", "entity_type": "debt"}),
        )
        .unwrap();
    assert_eq!(audit.as_array().unwrap().len(), 1);
    assert_eq!(audit[0]["entity_id"], wrong);
    assert_eq!(audit[0]["username"], OWNER);
}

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

#[test]
fn a_cashier_can_collect_cash_on_a_manual_debt_and_it_counts_in_the_drawer() {
    let mut shop = Shop::new();
    shop.add_cashier("cashier");
    shop.open_drawer("0.00");
    let debt = new_debt(&mut shop, "أحمد", "50.00");
    shop.login("cashier", "password2");

    let received = shop.receive(debt, "20.00", "cash");

    assert_eq!(received["payment"]["amount"], "20.00");
    assert_eq!(received["payment"]["method"], "cash");
    assert_eq!(received["debt"]["remaining_balance"], "30.00");
    let saved = debt_now(&mut shop, debt);
    assert_eq!(saved["remaining_balance"], "30.00");
    assert_eq!(saved["payments"], json!([received["payment"]]));
    assert_eq!(
        shop.call("register_current", json!({}))
            .expect("register_current")["summary"],
        Value::Null
    );
    shop.login(OWNER, OWNER_PASSWORD);
    let drawer = shop
        .call("register_current", json!({}))
        .expect("register_current");
    assert_eq!(drawer["summary"]["debt_cash_total"], "20.00");
}

#[test]
fn a_cashier_cannot_create_edit_delete_or_correct_debts_and_customer_accounts() {
    let mut shop = Shop::new();
    shop.add_cashier("cashier");
    let first = shop.debt("أحمد", "50.00");
    let second = shop.debt("محمود", "20.00");
    let first_id = first["debt"]["id"].as_i64().unwrap();
    let second_id = second["debt"]["id"].as_i64().unwrap();
    let payment_id = shop.receive(first_id, "10.00", "card")["payment"]["id"].clone();
    let first_customer = first["debt"]["customer_id"].clone();
    let second_customer = second["debt"]["customer_id"].clone();

    shop.login("cashier", "password2");
    for (command, input) in [
        (
            "debt_create",
            json!({"client_reference": Uuid::new_v4().to_string(), "customer_name": "سارة", "original_amount": "5.00"}),
        ),
        (
            "debt_update",
            json!({"id": first_id, "original_amount": "60.00"}),
        ),
        ("debt_delete", json!({"id": second_id})),
        (
            "customer_update",
            json!({"id": first_customer, "name": "أحمد", "credit_limit": "100.00"}),
        ),
        (
            "customer_merge",
            json!({"source": second_customer, "target": first_customer, "reason": "Duplicate", "client_reference": Uuid::new_v4().to_string()}),
        ),
        (
            "debt_payment_move",
            json!({"id": payment_id, "debt": second_id, "reason": "Wrong account", "client_reference": Uuid::new_v4().to_string()}),
        ),
        (
            "debt_payment_reverse",
            json!({"id": payment_id, "reason": "Mistake", "client_reference": Uuid::new_v4().to_string()}),
        ),
    ] {
        assert_eq!(shop.call_err(command, input).0, "forbidden", "{command}");
    }
    assert_eq!(
        shop.rows("debts_list", json!({})).unwrap().as_array().unwrap().len(),
        2
    );
}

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

#[test]
fn paying_the_full_balance_closes_the_debt() {
    let mut shop = Shop::new();
    let debt = new_debt(&mut shop, "Ahmad", "50.00");

    shop.open_drawer("0.00");
    shop.receive(debt, "50.00", "cash");

    assert_eq!(debt_now(&mut shop, debt)["status"], "paid");
    assert!(outstanding(&mut shop).is_empty());
}

#[test]
fn a_payment_on_a_sale_debt_is_counted_once_in_the_report() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "40.00", "cash", Some("Ali"));
    let sale_id = sold["sale"]["id"].as_i64().expect("sale id");
    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let debt = debts[0]["id"].as_i64().expect("Ali's debt id");

    shop.receive(debt, "20.00", "cash");

    assert_eq!(debt_now(&mut shop, debt)["remaining_balance"], "40.00");
    let sales = shop.rows("sales_list", json!({})).expect("sales_list");
    let sale = sales
        .as_array()
        .expect("a list of sales")
        .iter()
        .find(|sale| sale["id"] == sale_id)
        .expect("Ali's sale is in the list");
    assert_eq!(sale["amount_paid"], "60.00");
    assert_eq!(sale["remaining"], "40.00");
    assert_eq!(shop.today_report()["collections"]["total"], "20.00");
}

#[test]
fn a_debt_with_a_payment_cannot_be_deleted() {
    let mut shop = Shop::new();
    let debt = new_debt(&mut shop, "Ahmad", "50.00");
    shop.receive(debt, "10.00", "card");

    let (code, _details) = shop.call_err("debt_delete", json!({"id": debt}));

    assert_eq!(code, "protected_history");
    assert_eq!(debt_now(&mut shop, debt)["remaining_balance"], "40.00");
}

#[test]
fn a_sale_linked_debt_cannot_be_deleted_or_have_its_amount_changed() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    shop.sell(&[(tea, 1, "10.00")], "0.00", "card", Some("Ali"));
    let debt = shop.rows("debts_list", json!({})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();

    assert_eq!(
        shop.call_err("debt_delete", json!({"id": debt})).0,
        "protected_history"
    );
    assert_eq!(
        shop.call_err(
            "debt_update",
            json!({"id": debt, "original_amount": "8.00"})
        )
        .0,
        "linked_amount_immutable"
    );
    assert_eq!(debt_now(&mut shop, debt)["remaining_balance"], "10.00");
}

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
    assert!(error.fields.unwrap().contains_key("amount"));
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

#[test]
fn a_closed_drawer_refuses_cash_collection_but_allows_card() {
    let mut shop = Shop::new();
    let debt = new_debt(&mut shop, "Ali", "10.00");
    let cash = json!({
        "debt": debt, "amount": "2.00", "method": "cash",
        "client_reference": Uuid::new_v4().to_string()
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

#[test]
fn a_debt_on_a_cancelled_sale_reads_as_cancelled_everywhere_and_cannot_be_collected_or_edited() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "7.00")])[0];
    let sold = shop.sell(&[(tea, 1, "7.00")], "0.00", "cash", Some("Ali"));
    let ali_manual = new_debt(&mut shop, "Ali", "3.00");
    let other_sale = shop.sell(&[(tea, 1, "7.00")], "7.00", "card", None);
    shop.cancel(&json!(other_sale["sale"]["id"]))
        .expect("sale_cancel");
    let ali_sale_debt = shop
        .rows("debts_list", json!({"search": "Ali"}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] != ali_manual)
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    // Model old-shop rows left open on cancelled sales.
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute(
            "UPDATE sales SET is_cancelled=1 WHERE id=?1",
            [sold["sale"]["id"].as_i64().expect("sale id")],
        )
        .expect("cancel the sale but leave its debt open");
    database
        .execute(
            "INSERT INTO debts (customer_name, sale_id, original_amount_cents,
                remaining_balance_cents, status, notes, created_by, created_at, updated_at)
             SELECT 'Sara', id, 700, 700, 'open', '', created_by, occurred_at, occurred_at
             FROM sales WHERE id=?1",
            params![other_sale["sale"]["id"].as_i64().expect("sale id")],
        )
        .expect("leftover debt");
    let sara_leftover = database.last_insert_rowid();
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    fn names(debts: &Value) -> Vec<&str> {
        debts
            .as_array()
            .expect("debts")
            .iter()
            .map(|debt| debt["customer_name"].as_str().expect("name"))
            .collect()
    }
    let all = shop
        .rows("debts_list", json!({"ordering": "customer_name"}))
        .unwrap();
    assert_eq!(names(&all), ["Ali", "Ali", "Sara"]);
    assert_eq!(
        names(
            &shop
                .rows(
                    "debts_list",
                    json!({"status": "open", "ordering": "customer_name"})
                )
                .unwrap()
        ),
        ["Ali"]
    );
    assert_eq!(
        names(
            &shop
                .rows(
                    "debts_list",
                    json!({"status": "cancelled", "ordering": "customer_name"})
                )
                .unwrap()
        ),
        ["Ali", "Sara"]
    );
    assert_eq!(debt_now(&mut shop, sara_leftover)["status"], "cancelled");
    assert_eq!(debt_now(&mut shop, ali_sale_debt)["status"], "cancelled");

    // Reading changed nothing in the saved row.
    let saved_status: String = Connection::open(&shop.paths.database)
        .unwrap()
        .query_row(
            "SELECT status FROM debts WHERE id=?1",
            [sara_leftover],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(saved_status, "open");

    // Neither collecting nor editing a cancelled debt is allowed.
    assert_eq!(
        shop.call_err(
            "debt_payment_create",
            payment_input(&Uuid::new_v4().to_string(), sara_leftover, "1.00", "card")
        )
        .0,
        "cancelled"
    );
    assert_eq!(
        shop.call_err(
            "debt_update",
            json!({"id": sara_leftover, "notes": "Should not save"})
        )
        .0,
        "cancelled"
    );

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
    assert_eq!(ledger["entries"][0]["status"], "cancelled");
    assert_eq!(ledger["entries"][0]["remaining_balance"], "7.00");
    assert_eq!(ledger["entries"][1]["status"], "open");

    let statement = shop
        .document(json!({"kind": "statement", "customer": "Ali"}))
        .expect("the statement document");
    assert_eq!(
        find_row(&statement, "إجمالي الديون"),
        Some("\u{200F}\u{2066}3\u{2069} ل.س")
    );
    assert_eq!(
        find_row(&statement, "المستحق الآن"),
        Some("\u{200F}\u{2066}3\u{2069} ل.س")
    );
}

#[test]
fn same_name_accounts_enforce_the_selected_limit_and_keep_separate_ledgers() {
    let mut shop = Shop::new();
    let size = shop.product("Tea", &[("Cup", "8.00")])[0];
    let mut existing = sale_input(
        &Uuid::new_v4().to_string(),
        &[(size, 1, "8.00")],
        "0.00",
        "card",
        Some("Ali"),
    );
    shop.call("sale_create", existing.clone()).unwrap();
    let debts = shop.rows("debts_list", json!({})).unwrap();
    let first = debts[0]["customer_id"]
        .as_i64()
        .expect("existing debt has a customer");
    let second = shop
        .call("customer_create", json!({"name": "Ali", "phone": "079222"}))
        .unwrap()["id"]
        .clone();
    assert_ne!(json!(first), second);
    shop.call(
        "customer_update",
        json!({"id": second, "name": "Ali", "phone": "079222", "credit_limit": "5.00"}),
    )
    .unwrap();

    // With two "Ali" accounts, selling by name alone without picking an account is refused.
    assert_eq!(
        shop.try_sell(&[(size, 1, "8.00")], "0.00", "card", Some("Ali")),
        Err("validation".into())
    );

    existing["client_reference"] = json!(Uuid::new_v4().to_string());
    existing.as_object_mut().unwrap().remove("customer_name");
    existing["customer_id"] = second.clone();
    assert_eq!(
        shop.call_err("sale_create", existing.clone()).0,
        "credit_limit"
    );
    existing["amount_paid"] = json!("3.00");
    let sold = shop.call("sale_create", existing).unwrap();
    shop.call(
        "customer_update",
        json!({"id": second, "name": "Ali Hassan", "phone": "079222", "credit_limit": "5.00"}),
    )
    .unwrap();
    let document = |shop: &mut Shop, input| shop.document(input).unwrap().to_string();
    let receipt = document(
        &mut shop,
        json!({"kind": "receipt", "id": sold["sale"]["id"]}),
    );
    assert!(receipt.contains("Ali · 079222") && !receipt.contains("Ali Hassan"));
    let statement = document(
        &mut shop,
        json!({"kind": "statement", "customer_id": second}),
    );
    assert!(statement.contains("Ali Hassan") && statement.contains("079222"));
    let found = shop
        .call("customers_list", json!({"search": "9222"}))
        .unwrap();
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["balance"], "5.00");
    let ledger = shop
        .call("customer_ledger", json!({"customer_id": first}))
        .unwrap();
    assert_eq!(ledger["total_remaining"], "8.00");
}

#[test]
fn merging_moving_and_reversing_a_payment_preserve_the_ledger_after_restart() {
    let mut shop = Shop::new();
    let from = shop.debt("Source", "12.00");
    let to = shop.debt("Destination", "10.00");
    // docs/level-understanding.md — "See who owes money" & ESSENTIALS-PLAN.md Phase 3: the account that
    // stays after a merge keeps its own phone and credit limit.
    for (customer, name, phone, limit) in [
        (&from, "Source", "111", "5.00"),
        (&to, "Destination", "222", "100.00"),
    ] {
        shop.call(
            "customer_update",
            json!({
                "id": customer["debt"]["customer_id"], "name": name, "phone": phone,
                "note": "", "credit_limit": limit,
            }),
        )
        .unwrap();
    }
    let payment = shop
        .call(
            "debt_payment_create",
            payment_input(
                &Uuid::new_v4().to_string(),
                from["debt"]["id"].as_i64().unwrap(),
                "4.00",
                "card",
            ),
        )
        .unwrap();
    let id = &payment["payment"]["id"];
    let movement = json!({
        "id": id, "debt": to["debt"]["id"], "reason": "Wrong account",
        "client_reference": Uuid::new_v4().to_string(),
    });
    shop.call("debt_payment_move", movement.clone()).unwrap();
    assert_eq!(
        shop.call("debt_payment_move", movement).unwrap()["duplicate"],
        true
    );
    assert_eq!(
        debt_now(&mut shop, from["debt"]["id"].as_i64().unwrap())["remaining_balance"],
        "12.00"
    );
    let target = debt_now(&mut shop, to["debt"]["id"].as_i64().unwrap());
    assert_eq!(target["remaining_balance"], "6.00");
    let reversal = json!({
        "id": id, "reason": "Wrong amount", "client_reference": Uuid::new_v4().to_string(),
    });
    shop.call("debt_payment_reverse", reversal.clone()).unwrap();
    assert_eq!(
        shop.call("debt_payment_reverse", reversal).unwrap()["duplicate"],
        true
    );
    let source = debt_now(&mut shop, from["debt"]["id"].as_i64().unwrap());
    let merge = json!({
        "source": source["customer_id"], "target": target["customer_id"],
        "reason": "Duplicate account", "client_reference": Uuid::new_v4().to_string(),
    });
    shop.call("customer_merge", merge.clone()).unwrap();
    assert_eq!(
        shop.call("customer_merge", merge).unwrap()["duplicate"],
        true
    );
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let ledger = shop
        .call(
            "customer_ledger",
            json!({"customer_id": target["customer_id"]}),
        )
        .unwrap();
    assert_eq!(ledger["total_remaining"], "22.00");
    assert_eq!(ledger["debt_count"], 2);
    assert!(
        ledger["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["id"] == *id && !entry["reversed_at"].is_null())
    );
    // Only the target stays, with its own phone and limit and the combined balance.
    let customers = shop.call("customers_list", json!({})).unwrap();
    assert_eq!(customers.as_array().unwrap().len(), 1);
    assert_eq!(customers[0]["id"], target["customer_id"]);
    assert_eq!(customers[0]["phone"], "222");
    assert_eq!(customers[0]["credit_limit"], "100.00");
    assert_eq!(customers[0]["balance"], "22.00");
    // docs/level-understanding.md — "What the app always does": moving a payment, reversing it and
    // merging customers are each audited once, with the reason and who did it.
    for reason in ["Wrong account", "Wrong amount", "Duplicate account"] {
        let rows = audit_rows_mentioning(&mut shop, reason);
        assert_eq!(rows.len(), 1, "{reason}: {rows:?}");
        assert_eq!(rows[0]["username"], OWNER, "{reason}");
    }
}

#[test]
fn moving_cash_to_another_sale_does_not_post_cash_and_reversing_checks_the_current_drawer() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let drawer = shop.open_drawer("0.00");
    let size = shop.product("Tea", &[("Cup", "8.00")])[0];
    let original = shop.sell(&[(size, 1, "8.00")], "0.00", "card", Some("A"));
    let destination = shop.sell(&[(size, 1, "8.00")], "0.00", "card", Some("B"));
    let get_debt = |shop: &mut Shop, name| {
        shop.rows("debts_list", json!({"search": name})).unwrap()[0]["id"]
            .as_i64()
            .unwrap()
    };
    let original_debt = get_debt(&mut shop, "A");
    let destination_debt = get_debt(&mut shop, "B");
    let payment = shop.receive(original_debt, "3.00", "cash");
    let id = payment["payment"]["id"].clone();
    let movement = json!({
        "id": id, "debt": destination_debt, "reason": "Wrong order",
        "client_reference": Uuid::new_v4().to_string(),
    });
    shop.call("debt_payment_move", movement.clone()).unwrap();
    assert_eq!(
        shop.lookup("debt_payment_move", &movement).unwrap()["state"],
        "committed"
    );
    let current = shop.call("register_current", json!({})).unwrap();
    assert_eq!(current["summary"]["expected"], "3.00");
    let sales = shop.rows("sales_list", json!({})).unwrap();
    let sale = |id: &Value| {
        sales
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == *id)
            .unwrap()
    };
    assert_eq!(sale(&original["sale"]["id"])["remaining"], "8.00");
    assert_eq!(sale(&destination["sale"]["id"])["remaining"], "5.00");

    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "3.00"}),
    )
    .unwrap();
    let reversal = json!({
        "id": id, "reason": "Payment did not happen",
        "client_reference": Uuid::new_v4().to_string(),
    });
    assert_eq!(
        shop.call_err("debt_payment_reverse", reversal.clone()).0,
        "register_required"
    );
    let next = shop.open_drawer("2.00");
    assert_eq!(
        shop.call_err("debt_payment_reverse", reversal.clone()).0,
        "insufficient_drawer_cash"
    );
    assert_eq!(
        debt_now(&mut shop, destination_debt)["remaining_balance"],
        "5.00"
    );
    shop.call(
        "cash_movement_create",
        json!({
            "session": next, "kind": "cash_in", "amount": "1.00",
            "reason": "Drawer float", "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .unwrap();
    shop.call("debt_payment_reverse", reversal.clone()).unwrap();
    assert_eq!(
        shop.call("debt_payment_reverse", reversal).unwrap()["duplicate"],
        true
    );
    assert_eq!(
        debt_now(&mut shop, destination_debt)["remaining_balance"],
        "8.00"
    );
    // The sale the payment had been moved to is a plain pay-later sale again.
    let sales = shop.rows("sales_list", json!({})).unwrap();
    let destination_sale = sales
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == destination["sale"]["id"])
        .unwrap();
    assert_eq!(destination_sale["status"], "debt");
    assert_eq!(destination_sale["remaining"], "8.00");
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "0.00"
    );
    assert_eq!(shop.today_report()["collections"]["total"], "0.00");
}

#[test]
fn invalid_customer_merges_and_payment_corrections_are_refused() {
    let mut shop = Shop::new();
    let from = shop.debt("Ali", "10.00");
    let small = shop.debt("Sara", "3.00");
    let from_id = from["debt"]["id"].as_i64().unwrap();
    let small_id = small["debt"]["id"].as_i64().unwrap();
    let customer = from["debt"]["customer_id"].clone();
    let payment = shop.receive(from_id, "5.00", "card")["payment"]["id"].clone();

    assert_eq!(
        shop.call_err(
            "customer_merge",
            json!({
                "source": customer, "target": customer,
                "reason": "Same", "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );
    assert_eq!(
        shop.call_err(
            "debt_payment_move",
            json!({
                "id": payment, "debt": from_id,
                "reason": "Same debt", "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );
    assert_eq!(
        shop.call_err(
            "debt_payment_move",
            json!({
                "id": payment, "debt": small_id,
                "reason": "Too big", "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "overpayment"
    );

    shop.call(
        "debt_payment_reverse",
        json!({
            "id": payment, "reason": "Mistake",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .unwrap();
    assert_eq!(
        shop.call_err(
            "debt_payment_reverse",
            json!({
                "id": payment, "reason": "Again",
                "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );
    assert_eq!(
        shop.call_err(
            "debt_payment_move",
            json!({
                "id": payment, "debt": small_id,
                "reason": "Already reversed", "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );
}

#[test]
fn existing_debts_payments_and_balances_survive_customer_account_upgrade() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    for migration in safqa::migrations::MIGRATIONS.iter().take(4) {
        db.execute_batch(migration.sql).unwrap();
    }
    db.execute_batch(
        "INSERT INTO debts(id,customer_name,original_amount_cents,remaining_balance_cents,status,created_at,updated_at)
         VALUES (10,' Ali ',1200,700,'open',1,1),(11,'ali',300,300,'open',1,1),(12,'Sara',100,0,'paid',1,1);
         INSERT INTO debt_payments(id,debt_id,amount_cents,method,occurred_at)
         VALUES (20,10,500,'card',2),(21,12,100,'cash',2);",
    )
    .unwrap();
    let rows = |sql: &str| -> Vec<(i64, i64, i64)> {
        db.prepare(sql)
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let debts = "SELECT id,original_amount_cents,remaining_balance_cents FROM debts ORDER BY id";
    let payments = "SELECT id,debt_id,amount_cents FROM debt_payments ORDER BY id";
    let before = (rows(debts), rows(payments));
    for migration in safqa::migrations::MIGRATIONS.iter().skip(4) {
        db.execute_batch(migration.sql).unwrap();
    }
    assert_eq!((rows(debts), rows(payments)), before);
    assert_eq!(
        rows(
            "SELECT d.customer_id,COUNT(*),SUM(d.remaining_balance_cents) FROM debts d GROUP BY d.customer_id ORDER BY COUNT(*) DESC"
        ),
        [(1, 2, 1000), (2, 1, 0)]
    );
}

// docs/level-understanding.md — "Take payment" (credit limit boundary and unlimited when empty)
#[test]
fn credit_limit_allows_exact_limit_refuses_one_cent_over_and_allows_unlimited_when_cleared() {
    let mut shop = Shop::new();
    let item = shop.product("Snack", &[("Unit", "0.01")])[0];
    let box_item = shop.product("Box", &[("Unit", "10.00")])[0];
    shop.open_drawer("0.00");

    let hala = shop
        .call("customer_create", json!({"name": "Hala", "phone": "079123"}))
        .expect("create hala");
    let hala_id = hala["id"].as_i64().unwrap();
    shop.call(
        "customer_update",
        json!({
            "id": hala_id,
            "name": "Hala",
            "phone": "079123",
            "note": "",
            "credit_limit": "20.00",
        }),
    )
    .expect("set credit limit");

    // Existing manual debt of 12.50 leaves 7.50 of headroom.
    shop.call(
        "debt_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "customer_id": hala_id,
            "original_amount": "12.50",
        }),
    )
    .expect("manual debt");

    // 7.51 pay-later -> 20.01 > 20.00 -> refused with credit_limit details.
    let (code, details) = shop.call_err(
        "sale_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "lines": [{"variant": item, "quantity": 751, "expected_unit_price": "0.01"}],
            "method": "cash",
            "amount_paid": "0.00",
            "customer_id": hala_id,
        }),
    );
    assert_eq!(code, "credit_limit");
    assert_eq!(details["limit"], "20.00");
    assert_eq!(details["balance"], "12.50");

    // Exact 7.50 pay-later -> 20.00 == 20.00 -> succeeds.
    shop.call(
        "sale_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "lines": [{"variant": item, "quantity": 750, "expected_unit_price": "0.01"}],
            "method": "cash",
            "amount_paid": "0.00",
            "customer_id": hala_id,
        }),
    )
    .expect("exact limit succeeds");

    // At 20.00 balance, part-payment leaving 0.01 owed is refused and does not touch drawer.
    let (code2, details2) = shop.call_err(
        "sale_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "lines": [{"variant": box_item, "quantity": 1, "expected_unit_price": "10.00"}],
            "method": "cash",
            "amount_paid": "9.99",
            "customer_id": hala_id,
        }),
    );
    assert_eq!(code2, "credit_limit");
    assert_eq!(details2["limit"], "20.00");
    assert_eq!(details2["balance"], "20.00");
    assert_eq!(
        shop.call("register_current", json!({})).expect("drawer")["summary"]["expected"],
        "0.00"
    );

    // Clearing the limit (null) removes the cap.
    shop.call(
        "customer_update",
        json!({
            "id": hala_id,
            "name": "Hala",
            "phone": "079123",
            "note": "",
            "credit_limit": Value::Null,
        }),
    )
    .expect("clear credit limit");
    shop.call(
        "sale_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "lines": [{"variant": box_item, "quantity": 5, "expected_unit_price": "10.00"}],
            "method": "cash",
            "amount_paid": "0.00",
            "customer_id": hala_id,
        }),
    )
    .expect("unlimited sale succeeds");
    assert_eq!(
        shop.call("customer_ledger", json!({"customer_id": hala_id})).expect("ledger")["total_remaining"],
        "70.00"
    );
}

// docs/level-understanding.md — "Take payment" & "See who owes money" (duplicate names distinguished by phone)
#[test]
fn two_customers_with_same_name_are_distinguished_by_phone_and_keep_separate_balances_and_statements() {
    let mut shop = Shop::new();
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("en");
    let item = shop.product("Bread", &[("Loaf", "5.00")])[0];

    let ahmad1 = shop
        .call("customer_create", json!({"name": "Ahmad", "phone": "079111111"}))
        .expect("ahmad 1")["id"]
        .as_i64()
        .unwrap();
    let ahmad2 = shop
        .call("customer_create", json!({"name": "Ahmad", "phone": "079222222"}))
        .expect("ahmad 2")["id"]
        .as_i64()
        .unwrap();
    assert_ne!(ahmad1, ahmad2);

    // Ahmad #1 owes 10.00; Ahmad #2 owes 25.00.
    shop.call(
        "sale_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "lines": [{"variant": item, "quantity": 2, "expected_unit_price": "5.00"}],
            "method": "cash",
            "amount_paid": "0.00",
            "customer_id": ahmad1,
        }),
    )
    .expect("sale ahmad 1");
    shop.call(
        "sale_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "lines": [{"variant": item, "quantity": 5, "expected_unit_price": "5.00"}],
            "method": "cash",
            "amount_paid": "0.00",
            "customer_id": ahmad2,
        }),
    )
    .expect("sale ahmad 2");

    // Searching by phone finds only the matching Ahmad with their exact balance.
    let by_phone = shop
        .call("customers_list", json!({"search": "079222"}))
        .expect("search by phone");
    assert_eq!(by_phone.as_array().unwrap().len(), 1);
    assert_eq!(by_phone[0]["id"], ahmad2);
    assert_eq!(by_phone[0]["balance"], "25.00");

    // Searching by name lists both separately, each with its own phone.
    let by_name = shop
        .call("customers_list", json!({"search": "Ahmad"}))
        .expect("search by name");
    assert_eq!(by_name.as_array().unwrap().len(), 2);
    for (id, phone) in [(ahmad1, "079111111"), (ahmad2, "079222222")] {
        let entry = by_name
            .as_array()
            .unwrap()
            .iter()
            .find(|customer| customer["id"] == id)
            .unwrap_or_else(|| panic!("customer {id} missing in {by_name}"));
        assert_eq!(entry["phone"], phone);
    }

    // Outstanding debts keep them separate by customer ID.
    let outstanding = shop.call("debts_outstanding", json!({})).expect("outstanding");
    assert_eq!(outstanding.as_array().unwrap().len(), 2);

    // Statement for Ahmad #2 shows Ahmad #2's phone and balance, not Ahmad #1's.
    let statement2 = shop
        .document(json!({"kind": "statement", "customer_id": ahmad2}))
        .expect("statement ahmad 2");
    let stmt2 = doc_text(&statement2);
    assert_eq!(find_row(&statement2, "Phone"), Some("079222222"), "{stmt2}");
    // The 25 debt line alone would also show "25": the total is read from its own row.
    assert_eq!(find_row(&statement2, "Owes now"), Some("25 SYP"), "{stmt2}");
    assert!(
        !stmt2.lines().any(|line| line.ends_with(" 10") || line.ends_with(" 10 SYP")),
        "statement shows the other customer's 10 debt:\n{stmt2}"
    );
    assert!(!stmt2.contains("079111111"), "statement leaked other customer's phone:\n{stmt2}");
}

// docs/level-understanding.md — "See who owes money" & ESSENTIALS-PLAN.md Phase 3 & Phase 6
#[test]
fn editing_customer_updates_debts_and_statements_without_rewriting_old_sale_receipts() {
    let mut shop = Shop::new();
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("en");
    let tea = shop.product("Tea", &[("Box", "12.00")])[0];

    let sami_id = shop
        .call("customer_create", json!({"name": "Sami", "phone": "079000111"}))
        .expect("create sami")["id"]
        .as_i64()
        .unwrap();
    let sale = shop
        .call(
            "sale_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "lines": [{"variant": tea, "quantity": 1, "expected_unit_price": "12.00"}],
                "method": "cash",
                "amount_paid": "0.00",
                "customer_id": sami_id,
            }),
        )
        .expect("sale");
    shop.call(
        "debt_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "customer_id": sami_id,
            "original_amount": "8.00",
        }),
    )
    .expect("manual debt");

    // Owner updates customer name, phone, note, and credit limit.
    let updated = shop
        .call(
            "customer_update",
            json!({
                "id": sami_id,
                "name": "Sami Haddad",
                "phone": "079999888",
                "note": "VIP regular",
                "credit_limit": "50.00",
            }),
        )
        .expect("update sami");
    assert_eq!(updated["name"], "Sami Haddad");
    assert_eq!(updated["phone"], "079999888");
    assert_eq!(updated["note"], "VIP regular");
    assert_eq!(updated["credit_limit"], "50.00");

    // docs/level-understanding.md — "What the app always does": the edit is audited with who made it
    // and what changed (old and new details).
    let edits = audit_rows_mentioning(&mut shop, "VIP regular");
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(edits[0]["username"], OWNER);
    let edit_details = edits[0]["details"].as_str().unwrap();
    for text in ["079000111", "079999888", "Sami Haddad"] {
        assert!(edit_details.contains(text), "{text} missing in {edit_details}");
    }

    // All debts and live statement reflect the new details.
    let debts = shop.rows("debts_list", json!({})).expect("debts");
    assert!(debts.as_array().unwrap().iter().all(|d| d["customer_name"] == "Sami Haddad"));
    let statement = shop
        .document(json!({"kind": "statement", "customer_id": sami_id}))
        .expect("statement");
    let stmt = doc_text(&statement);
    assert!(stmt.contains("Sami Haddad"), "statement missing updated name:\n{stmt}");
    assert!(stmt.contains("079999888"), "statement missing updated phone:\n{stmt}");
    // 12.00 sale debt + 8.00 manual debt; the total is read from its own row.
    assert_eq!(find_row(&statement, "Owes now"), Some("20 SYP"), "{stmt}");

    // Old sale receipt keeps the customer name and phone frozen at sale time.
    let old_receipt = doc_text(
        &shop
            .document(json!({"kind": "receipt", "id": sale["sale"]["id"]}))
            .expect("old receipt"),
    );
    assert!(old_receipt.contains("Sami"), "old receipt missing original name:\n{old_receipt}");
    assert!(old_receipt.contains("079000111"), "old receipt missing original phone:\n{old_receipt}");
    assert!(
        !old_receipt.contains("Sami Haddad") && !old_receipt.contains("079999888"),
        "old receipt must not rewrite saved customer details:\n{old_receipt}"
    );

    // Clearing optional fields resets them to null.
    let cleared = shop
        .call(
            "customer_update",
            json!({
                "id": sami_id,
                "name": "Sami Haddad",
                "phone": "",
                "note": "",
                "credit_limit": Value::Null,
            }),
        )
        .expect("clear optional fields");
    assert_eq!(cleared["phone"], Value::Null);
    assert_eq!(cleared["note"], Value::Null);
    assert_eq!(cleared["credit_limit"], Value::Null);
}

// docs/level-understanding.md — "See who owes money" (card reversal with closed drawer, stays visible in history)
#[test]
fn reversing_a_card_payment_works_with_closed_drawer_keeps_entry_in_ledger_and_corrects_report() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T10:00:00.000000Z");

    let cust_id = shop
        .call("customer_create", json!({"name": "Fadi"}))
        .expect("fadi")["id"]
        .as_i64()
        .unwrap();
    let debt_id = shop
        .call(
            "debt_create",
            json!({"client_reference": Uuid::new_v4().to_string(), "customer_id": cust_id, "original_amount": "20.00"}),
        )
        .expect("debt")["debt"]["id"]
        .as_i64()
        .unwrap();

    // Drawer is closed: card payment and card reversal both work.
    let payment_id = shop.receive(debt_id, "8.00", "card")["payment"]["id"]
        .as_i64()
        .unwrap();
    assert_eq!(shop.today_report()["collections"]["debt_payments"], "8.00");

    let rev_ref = Uuid::new_v4().to_string();
    let rev_req = json!({
        "id": payment_id,
        "reason": "Card charge bounced",
        "client_reference": rev_ref,
    });
    let reversed = shop
        .run("debt_payment_reverse", rev_req.clone())
        .unwrap_or_else(|e| panic!("reverse card payment failed: {e:?}"));
    assert_eq!(reversed["id"], payment_id);
    assert_eq!(reversed["duplicate"], false);

    // Replaying the same reference succeeds as duplicate without double-reversing.
    let replay = shop
        .call("debt_payment_reverse", rev_req)
        .expect("replay reversal");
    assert_eq!(replay["duplicate"], true);

    // A second reversal with a new reference is refused.
    let (err_code, _) = shop.call_err(
        "debt_payment_reverse",
        json!({
            "id": payment_id,
            "reason": "Try again",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    );
    assert_eq!(err_code, "validation");

    // Balance is restored to 20.00, report collections drop back to 0.00, and reversed entry stays in ledger.
    assert_eq!(shop.today_report()["collections"]["debt_payments"], "0.00");
    let ledger = shop
        .call("customer_ledger", json!({"customer_id": cust_id}))
        .expect("ledger");
    assert_eq!(ledger["total_remaining"], "20.00");
    let payment_entry = ledger["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "payment" && e["id"] == payment_id)
        .expect("reversed payment must remain visible in account history");
    assert!(
        payment_entry["reversed_at"].is_string(),
        "reversed payment should carry reversed_at: {payment_entry}"
    );
}

// ESSENTIALS-PLAN.md Phase 3 — "debt_payment_move, debt_payment_reverse" (overpayment & uncovering earlier refund)
#[test]
fn moving_or_reversing_a_payment_refuses_destination_overpayment_and_uncovering_a_refund() {
    let mut shop = Shop::new();
    let item = shop.product("Soap", &[("Bar", "2.00")])[0];
    let cust_id = shop
        .call("customer_create", json!({"name": "Rana"}))
        .expect("rana")["id"]
        .as_i64()
        .unwrap();

    // 1. Moving an 8.00 payment onto a 5.00 debt returns overpayment and changes neither debt.
    let debt_a = shop
        .call(
            "debt_create",
            json!({"client_reference": Uuid::new_v4().to_string(), "customer_id": cust_id, "original_amount": "10.00"}),
        )
        .expect("debt A")["debt"]["id"]
        .as_i64()
        .unwrap();
    let debt_b = shop
        .call(
            "debt_create",
            json!({"client_reference": Uuid::new_v4().to_string(), "customer_id": cust_id, "original_amount": "5.00"}),
        )
        .expect("debt B")["debt"]["id"]
        .as_i64()
        .unwrap();
    let pay_a = shop.receive(debt_a, "8.00", "card")["payment"]["id"]
        .as_i64()
        .unwrap();

    let move_err = shop
        .run(
            "debt_payment_move",
            json!({
                "id": pay_a,
                "debt": debt_b,
                "reason": "Wrong debt",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect_err("should fail overpayment");
    assert_eq!(move_err.code, "overpayment", "unexpected error: {move_err:?}");
    assert_eq!(
        shop.call("debt_get", json!({"id": debt_a})).unwrap()["remaining_balance"],
        "2.00"
    );
    assert_eq!(
        shop.call("debt_get", json!({"id": debt_b})).unwrap()["remaining_balance"],
        "5.00"
    );

    // 2. Reversing or moving a sale debt payment that funded an earlier card refund is refused.
    let sale = shop
        .call(
            "sale_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "lines": [{"variant": item, "quantity": 5, "expected_unit_price": "2.00"}],
                "method": "cash",
                "amount_paid": "0.00",
                "customer_id": cust_id,
            }),
        )
        .expect("credit sale");
    let item_id = sale["sale"]["items"][0]["id"].as_i64().unwrap();
    let sale_debt = shop
        .rows("debts_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["sale"] == sale["sale"]["id"])
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let sale_pay = shop.receive(sale_debt, "10.00", "card")["payment"]["id"]
        .as_i64()
        .unwrap();

    // Return 3 bars (6.00 card refund).
    shop.call(
        "sale_return",
        json!({
            "id": sale["sale"]["id"],
            "lines": [{"item_id": item_id, "quantity": 3}],
            "reason": "Defective",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("card refund");

    assert_eq!(
        shop.call_err(
            "debt_payment_reverse",
            json!({
                "id": sale_pay,
                "reason": "Try undo funded refund",
                "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );
    assert_eq!(
        shop.call("debt_get", json!({"id": sale_debt})).unwrap()["remaining_balance"],
        "0.00"
    );

    // Moving that same payment to another debt that could take all of it would uncover the refund
    // just the same, so it is refused too (ESSENTIALS-PLAN.md: a correction that would uncover an
    // earlier refund returns `validation`) and neither debt changes.
    let debt_c = shop
        .call(
            "debt_create",
            json!({"client_reference": Uuid::new_v4().to_string(), "customer_id": cust_id, "original_amount": "20.00"}),
        )
        .expect("debt C")["debt"]["id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        shop.call_err(
            "debt_payment_move",
            json!({
                "id": sale_pay,
                "debt": debt_c,
                "reason": "Try move funded refund",
                "client_reference": Uuid::new_v4().to_string(),
            })
        )
        .0,
        "validation"
    );
    assert_eq!(
        shop.call("debt_get", json!({"id": sale_debt})).unwrap()["remaining_balance"],
        "0.00"
    );
    assert_eq!(
        shop.call("debt_get", json!({"id": debt_c})).unwrap()["remaining_balance"],
        "20.00"
    );
}

// docs/level-understanding.md: "2. See who owes money": the customer panel shows what was bought
// on each credit sale, so the ledger carries those items itself.
#[test]
fn a_ledger_debt_carries_the_items_of_its_sale_in_item_order_and_a_manual_debt_has_none() {
    let mut shop = Shop::new();
    let sizes = shop.product("Tea", &[("Cup", "8.00"), ("Pot", "20.00")]);
    let soap = shop.product("Soap", &[("Bar", "3.50")])[0];
    let ali = shop
        .call("customer_create", json!({"name": "Ali", "phone": "079111"}))
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let credit = |lines: &[(i64, i64, &str)], paid: &str| {
        let mut input = sale_input(&Uuid::new_v4().to_string(), lines, paid, "card", None);
        input["customer_id"] = json!(ali);
        input
    };
    // Two credit sales, one with three lines, and a hand-written debt for the same person.
    let first = shop
        .call(
            "sale_create",
            credit(&[(sizes[0], 2, "8.00"), (soap, 1, "3.50"), (sizes[1], 1, "20.00")], "0.00"),
        )
        .unwrap();
    let second = shop
        .call("sale_create", credit(&[(soap, 4, "3.50")], "4.00"))
        .unwrap();
    let manual = shop
        .call(
            "debt_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "customer_id": ali,
                "original_amount": "9.00",
            }),
        )
        .unwrap();
    // One payment, so the ledger also holds a payment entry.
    shop.open_drawer("0.00");
    shop.receive(manual["debt"]["id"].as_i64().unwrap(), "1.00", "cash");

    let ledger = shop
        .call("customer_ledger", json!({"customer_id": ali}))
        .unwrap();
    let entries = ledger["entries"].as_array().unwrap();
    let debt_for = |sale: &Value| {
        entries
            .iter()
            .find(|entry| entry["kind"] == "debt" && entry["sale_id"] == sale["sale"]["id"])
            .expect("the debt of that sale")
    };

    // The goods are what the sale's own row lists, in the same order, with nothing returned.
    let goods = |sale: &Value| {
        sale["sale"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                json!({
                    "id": item["id"], "product_name": item["product_name"],
                    "variant_name": item["variant_name"], "unit_price": item["unit_price"],
                    "quantity": item["quantity"], "returned_quantity": 0,
                    "line_total": item["line_total"],
                })
            })
            .collect::<Value>()
    };
    assert_eq!(debt_for(&first)["items"], goods(&first));
    assert_eq!(debt_for(&first)["items"].as_array().unwrap().len(), 3);
    assert_eq!(debt_for(&second)["items"], goods(&second));

    // A debt with no sale has an empty list. A payment entry has no `items` at all.
    let manual_entry = entries
        .iter()
        .find(|entry| entry["kind"] == "debt" && entry["sale_id"].is_null())
        .expect("the manual debt");
    assert_eq!(manual_entry["items"], json!([]));
    let payment = entries.iter().find(|entry| entry["kind"] == "payment").unwrap();
    assert!(payment.get("items").is_none());
    assert_eq!(ledger["debt_count"], 3);
    assert_eq!(ledger["payment_count"], 1);
}

#[test]
fn the_ledger_of_a_customer_found_by_name_with_no_sale_debts_has_empty_item_lists() {
    let mut shop = Shop::new();
    shop.debt("Ahmad", "50.00");

    let ledger = shop
        .call("customer_ledger", json!({"customer": "Ahmad"}))
        .unwrap();

    assert_eq!(ledger["entries"][0]["kind"], "debt");
    assert_eq!(ledger["entries"][0]["items"], json!([]));
}

// ---- Paging: `limit`, `offset` and `next_offset` on the debts list --------------------------

/// The ids of a page of debts, in the order they came.
fn debt_ids(rows: &Value) -> Vec<i64> {
    rows.as_array()
        .expect("debts")
        .iter()
        .map(|debt| debt["id"].as_i64().expect("debt id"))
        .collect()
}

/// A shop with `count` manual debts of 1.00, a minute apart: debt `n` (id `n`) was made at 09:0n.
fn shop_with_debts(count: u32) -> Shop {
    let mut shop = Shop::new();
    for number in 1..=count {
        shop.freeze_clock(&format!("2026-06-15T09:{number:02}:00.000000Z"));
        new_debt(&mut shop, &format!("Customer {number}"), "1.00");
    }
    shop
}

#[test]
fn a_debts_limit_outside_1_to_200_or_an_offset_that_is_not_a_whole_number_is_refused_by_name() {
    let mut shop = shop_with_debts(1);
    let refusal = |shop: &mut Shop, input: Value| {
        let error = shop.run("debts_list", input).unwrap_err();
        (error.code.to_owned(), error.fields.expect("a field error"))
    };
    let field = |name: &str, message: &str| {
        std::collections::BTreeMap::from([(name.to_owned(), vec![message.to_owned()])])
    };

    for bad in [json!(0), json!(201), json!(-1), json!(1.5), json!("ten"), json!(null)] {
        assert_eq!(
            refusal(&mut shop, json!({"limit": bad})),
            ("validation".to_owned(), field("limit", "Use a limit from 1 to 200.")),
            "limit {bad}"
        );
    }
    for bad in [json!(-1), json!(1.5), json!("ten"), json!(null)] {
        assert_eq!(
            refusal(&mut shop, json!({"offset": bad})),
            ("validation".to_owned(), field("offset", "Use a whole number from 0 up.")),
            "offset {bad}"
        );
    }
    // A bad limit is refused whatever else is asked, and the edges are fine.
    assert_eq!(refusal(&mut shop, json!({"status": "open", "limit": 0})).1, field("limit", "Use a limit from 1 to 200."));
    for limit in [1, 50, 200] {
        let page = shop.call("debts_list", json!({"limit": limit, "offset": 0})).unwrap();
        assert_eq!(page["rows"].as_array().unwrap().len(), 1, "limit {limit}");
    }
}

#[test]
fn debt_pages_walk_the_list_newest_first_and_the_last_one_has_no_next_offset() {
    let mut shop = shop_with_debts(7);
    let page = |shop: &mut Shop, input: Value| shop.call("debts_list", input).unwrap();

    let first = page(&mut shop, json!({"limit": 3}));
    assert_eq!(debt_ids(&first["rows"]), vec![7, 6, 5]);
    assert_eq!(first["next_offset"], 3);

    let middle = page(&mut shop, json!({"limit": 3, "offset": 3}));
    assert_eq!(debt_ids(&middle["rows"]), vec![4, 3, 2]);
    assert_eq!(middle["next_offset"], 6);

    let last = page(&mut shop, json!({"limit": 3, "offset": 6}));
    assert_eq!(debt_ids(&last["rows"]), vec![1]);
    assert!(last["next_offset"].is_null());

    // Exactly the rows that are left: no empty extra page follows.
    let exact = page(&mut shop, json!({"limit": 3, "offset": 4}));
    assert_eq!(debt_ids(&exact["rows"]), vec![3, 2, 1]);
    assert!(exact["next_offset"].is_null());

    // The default limit is 50, so seven debts are one page. The reply has nothing but the two fields.
    let all = page(&mut shop, json!({}));
    assert_eq!(debt_ids(&all["rows"]), vec![7, 6, 5, 4, 3, 2, 1]);
    assert_eq!(all.as_object().unwrap().len(), 2);
    assert!(all["next_offset"].is_null());

    // Past the end: an empty page.
    for offset in [7, 8, 1000] {
        assert_eq!(
            page(&mut shop, json!({"limit": 3, "offset": offset})),
            json!({"rows": [], "next_offset": null}),
            "offset {offset}"
        );
    }
}

#[test]
fn a_count_that_is_a_multiple_of_the_limit_ends_on_a_full_debt_page_and_not_an_empty_one() {
    let mut shop = shop_with_debts(6);

    let second = shop.call("debts_list", json!({"limit": 3, "offset": 3})).unwrap();
    assert_eq!(debt_ids(&second["rows"]), vec![3, 2, 1]);
    assert!(second["next_offset"].is_null());
    let whole = shop.call("debts_list", json!({"limit": 6})).unwrap();
    assert_eq!(whole["rows"].as_array().unwrap().len(), 6);
    assert!(whole["next_offset"].is_null());
}

#[test]
fn every_debt_ordering_gives_the_same_sequence_page_by_page_as_in_one_piece() {
    let mut shop = Shop::new();
    // Nine debts, with repeated names, amounts and times, so every ordering has ties
    // (equal rows come in the order they were made).
    let made = [
        ("Bashar", "3.00", "09:00"), // 1
        ("Amal", "1.00", "09:00"),   // 2
        ("Bashar", "3.00", "09:01"), // 3
        ("Carla", "2.00", "09:01"),  // 4
        ("Amal", "1.00", "09:01"),   // 5
        ("Carla", "3.00", "09:02"),  // 6
        ("Amal", "2.00", "09:02"),   // 7
        ("Bashar", "1.00", "09:02"), // 8
        ("Carla", "2.00", "09:02"),  // 9
    ];
    for (name, amount, time) in made {
        shop.freeze_clock(&format!("2026-06-15T{time}:00.000000Z"));
        new_debt(&mut shop, name, amount);
    }
    // Debt 6 is part paid, so what is left differs from what was lent: 0.50.
    shop.receive(6, "2.50", "card");

    let expected = [
        ("created_at", vec![1, 2, 3, 4, 5, 6, 7, 8, 9]),
        ("-created_at", vec![6, 7, 8, 9, 3, 4, 5, 1, 2]),
        ("original_amount", vec![2, 5, 8, 4, 7, 9, 1, 3, 6]),
        ("-original_amount", vec![1, 3, 6, 4, 7, 9, 2, 5, 8]),
        ("remaining_balance", vec![6, 2, 5, 8, 4, 7, 9, 1, 3]),
        ("-remaining_balance", vec![1, 3, 4, 7, 9, 2, 5, 8, 6]),
        ("customer_name", vec![2, 5, 7, 1, 3, 8, 4, 6, 9]),
        ("-customer_name", vec![4, 6, 9, 1, 3, 8, 2, 5, 7]),
    ];
    for (ordering, sequence) in expected {
        let whole = shop.call("debts_list", json!({"ordering": ordering, "limit": 200})).unwrap();
        assert_eq!(debt_ids(&whole["rows"]), sequence, "{ordering} in one piece");

        let mut walked = Vec::new();
        let mut offset = 0;
        loop {
            let page = shop
                .call("debts_list", json!({"ordering": ordering, "limit": 2, "offset": offset}))
                .unwrap();
            walked.extend(debt_ids(&page["rows"]));
            let Some(next) = page["next_offset"].as_u64() else { break };
            assert_eq!(next, offset + 2, "{ordering}");
            offset = next;
        }
        assert_eq!(walked, sequence, "{ordering} two at a time");
    }
    // No ordering given is the newest first.
    let default = shop.call("debts_list", json!({})).unwrap();
    assert_eq!(debt_ids(&default["rows"]), vec![6, 7, 8, 9, 3, 4, 5, 1, 2]);
}

#[test]
fn a_debt_page_holds_the_same_debts_as_debt_get_and_search_and_status_apply_before_the_cut() {
    let mut shop = Shop::new();
    for (minute, name) in ["Amal", "Basma", "Amal Haddad", "Carla", "Amal"].iter().enumerate() {
        shop.freeze_clock(&format!("2026-06-15T09:0{minute}:00.000000Z"));
        new_debt(&mut shop, name, "5.00");
    }
    // Debt 3 is paid in full, so it is no longer open. Debt 1 has a payment on it.
    shop.receive(3, "5.00", "card");
    shop.receive(1, "2.00", "card");

    // The rows are the debts `debt_get` returns, payments included.
    let all = shop.call("debts_list", json!({})).unwrap();
    for debt in all["rows"].as_array().unwrap() {
        assert_eq!(*debt, debt_now(&mut shop, debt["id"].as_i64().unwrap()));
    }
    assert_eq!(all["rows"][4]["payments"].as_array().unwrap().len(), 1);

    // A search finds the customers whose name holds it, then the page is cut from what is found.
    let first = shop.call("debts_list", json!({"search": "amal", "limit": 2})).unwrap();
    assert_eq!(debt_ids(&first["rows"]), vec![5, 3]);
    assert_eq!(first["next_offset"], 2);
    let second = shop.call("debts_list", json!({"search": "amal", "limit": 2, "offset": 2})).unwrap();
    assert_eq!(debt_ids(&second["rows"]), vec![1]);
    assert!(second["next_offset"].is_null());

    // A status leaves out the paid debt, and the page fills up from the open ones.
    let open = shop
        .call("debts_list", json!({"search": "amal", "status": "open", "limit": 2}))
        .unwrap();
    assert_eq!(debt_ids(&open["rows"]), vec![5, 1]);
    assert!(open["next_offset"].is_null());
    let paid = shop.call("debts_list", json!({"status": "paid"})).unwrap();
    assert_eq!(debt_ids(&paid["rows"]), vec![3]);

    // Nothing found: an empty page.
    assert_eq!(
        shop.call("debts_list", json!({"search": "no-such-customer"})).unwrap(),
        json!({"rows": [], "next_offset": null})
    );
}

#[test]
fn a_new_shop_has_the_debts_created_index() {
    let mut shop = Shop::new();
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    let index: String = database
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type='index' AND name='debts_created'",
            [],
            |row| row.get(0),
        )
        .expect("the debts_created index");
    assert_eq!(index, "CREATE INDEX debts_created ON debts(created_at, id)");
}

// ESSENTIALS-PLAN.md Phase 7 — "customers_list: same rows and balances, from one query". Every kind of
// entry that moves a balance, and each customer's balance read the other way (the account that
// `customer_update` replies with, and the ledger) must equal the one on the list.
#[test]
fn the_customer_list_balances_match_each_customers_own_balance_for_every_kind_of_entry() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let customer_of = |reply: &Value| reply["debt"]["customer_id"].as_i64().expect("customer id");
    let by_id = |shop: &mut Shop, customer: i64, amount: &str| {
        shop.call(
            "debt_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "customer_id": customer,
                "original_amount": amount,
            }),
        )
        .expect("debt_create")
    };
    let pay = |shop: &mut Shop, debt: &Value, amount: &str| {
        shop.receive(debt["debt"]["id"].as_i64().unwrap(), amount, "card")
    };

    // Ali owes on a credit sale and a hand-added debt, part paid. A second Ali has another phone.
    shop.sell(&[(tea, 2, "10.00")], "0.00", "card", Some("Ali"));
    let ali = shop.rows("debts_list", json!({"search": "Ali"})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    shop.receive(ali, "6.00", "card");
    let second_ali = shop
        .call("customer_create", json!({"name": "Ali", "phone": "079222"}))
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    by_id(&mut shop, second_ali, "2.50");
    shop.call(
        "customer_update",
        json!({"id": second_ali, "name": "Ali", "phone": "079222", "note": "", "credit_limit": "100.00"}),
    )
    .unwrap();

    // Hala paid a debt in full. Sami has no debt at all.
    let hala = shop.debt("Hala", "9.00");
    pay(&mut shop, &hala, "9.00");
    shop.call("customer_create", json!({"name": "Sami"})).unwrap();

    // Omar: one credit sale cancelled, one an old shop left open on a cancelled sale, one debt by hand.
    let cancelled = shop.sell(&[(tea, 1, "10.00")], "0.00", "card", Some("Omar"));
    shop.cancel(&cancelled["sale"]["id"]).expect("cancel");
    let left_open = shop.sell(&[(tea, 3, "10.00")], "0.00", "card", Some("Omar"));
    shop.debt("Omar", "3.00");

    // Dana has a credit sale of 40.00 with one cup returned (10.00 off her debt).
    let dana_sale = shop.sell(&[(tea, 4, "10.00")], "0.00", "card", Some("Dana"));
    shop.call(
        "sale_return",
        json!({
            "id": dana_sale["sale"]["id"],
            "lines": [{"item_id": dana_sale["sale"]["items"][0]["id"], "quantity": 1}],
            "reason": "One cup back",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return");

    // Kareem's payment moves to Lina's debt; Maha's payment is reversed.
    let kareem = shop.debt("Kareem", "10.00");
    let lina = shop.debt("Lina", "8.00");
    let moved = pay(&mut shop, &kareem, "4.00")["payment"]["id"].clone();
    shop.call(
        "debt_payment_move",
        json!({"id": moved, "debt": lina["debt"]["id"], "reason": "Wrong account", "client_reference": Uuid::new_v4().to_string()}),
    )
    .expect("move");
    let maha = shop.debt("Maha", "9.00");
    let reversed = pay(&mut shop, &maha, "3.00")["payment"]["id"].clone();
    shop.call(
        "debt_payment_reverse",
        json!({"id": reversed, "reason": "Wrong amount", "client_reference": Uuid::new_v4().to_string()}),
    )
    .expect("reverse");

    // Nour is merged into Rami.
    let nour = shop.debt("Nour", "6.00");
    let rami = shop.debt("Rami", "5.00");
    shop.call(
        "customer_merge",
        json!({"source": customer_of(&nour), "target": customer_of(&rami), "reason": "Same person", "client_reference": Uuid::new_v4().to_string()}),
    )
    .expect("merge");

    // Rows an old shop can hold that the till never writes: a debt still open on a cancelled sale,
    // and debts marked cancelled or paid with money left on them.
    let pia = shop.debt("Pia", "5.00")["debt"]["id"].as_i64().unwrap();
    let qais = shop.debt("Qais", "4.00")["debt"]["id"].as_i64().unwrap();
    shop.debt("Qais", "1.00");
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute(
            "UPDATE sales SET is_cancelled=1 WHERE id=?1",
            [left_open["sale"]["id"].as_i64().unwrap()],
        )
        .expect("cancel the sale but leave its debt open");
    for (debt, status) in [(pia, "cancelled"), (qais, "paid")] {
        database
            .execute("UPDATE debts SET status=?2 WHERE id=?1", params![debt, status])
            .expect("mark the debt");
    }
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let list = shop.call("customers_list", json!({})).expect("customers_list");
    let rows = list.as_array().expect("a list");
    let balance_of = |name: &str, phone: Option<&str>| {
        let row = rows
            .iter()
            .find(|row| row["name"] == name && phone.is_none_or(|phone| row["phone"] == phone))
            .unwrap_or_else(|| panic!("{name} is not on the list"));
        row["balance"].as_str().unwrap().to_owned()
    };
    // What each customer truly owes.
    for (name, owes) in [
        ("Ali", "14.00"),
        ("Hala", "0.00"),
        ("Sami", "0.00"),
        ("Omar", "3.00"),
        ("Dana", "30.00"),
        ("Kareem", "10.00"),
        ("Lina", "4.00"),
        ("Maha", "9.00"),
        ("Rami", "11.00"),
        ("Pia", "0.00"),
        ("Qais", "1.00"),
    ] {
        assert_eq!(balance_of(name, None), owes, "{name}");
    }
    assert_eq!(balance_of("Ali", Some("079222")), "2.50");
    assert_eq!(rows.len(), 12, "Nour is gone; both Alis are there");
    assert!(rows.iter().all(|row| row["name"] != "Nour"));

    // The same balance from the account `customer_update` replies with and from the ledger.
    for row in rows {
        let own = shop
            .call(
                "customer_update",
                json!({"id": row["id"], "name": row["name"], "phone": row["phone"],
                       "note": row["note"], "credit_limit": row["credit_limit"]}),
            )
            .expect("customer_update");
        assert_eq!(own["balance"], row["balance"], "{row}");
        let ledger = shop
            .call("customer_ledger", json!({"customer_id": row["id"]}))
            .expect("customer_ledger");
        assert_eq!(ledger["total_remaining"], row["balance"], "{row}");
    }

    // A search keeps the rows and balances of the customers it finds, in the same order.
    let found = shop.call("customers_list", json!({"search": "ali"})).unwrap();
    let wanted: Vec<&Value> = rows.iter().filter(|row| row["name"] == "Ali").collect();
    assert_eq!(found.as_array().unwrap().iter().collect::<Vec<_>>(), wanted);
}

#[test]
fn reversing_an_unattached_imported_cash_payment_needs_no_drawer_and_adds_no_movement() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T10:00:00.000000Z");

    let debt_a = shop.debt("Fadi", "20.00")["debt"]["id"].as_i64().unwrap();
    let debt_b = shop.debt("Rami", "20.00")["debt"]["id"].as_i64().unwrap();

    // Insert two imported-style cash payments (NULL client_reference, no register_movements row).
    shop.stop();
    let connection = Connection::open(&shop.paths.database).expect("open db");
    let (imp_a, imp_b): (i64, i64) = {
        let now_us: i64 = 1_781_517_600_000_000;
        let p1: i64 = connection
            .query_row(
                "INSERT INTO debt_payments(debt_id, amount_cents, method, occurred_at, recorded_by, client_reference)
                 VALUES(?1, 800, 'cash', ?2, 1, NULL) RETURNING id",
                params![debt_a, now_us],
                |row| row.get(0),
            )
            .expect("insert imported payment a");
        connection
            .execute(
                "UPDATE debts SET remaining_balance_cents = 1200 WHERE id = ?1",
                [debt_a],
            )
            .expect("update debt a");
        let p2: i64 = connection
            .query_row(
                "INSERT INTO debt_payments(debt_id, amount_cents, method, occurred_at, recorded_by, client_reference)
                 VALUES(?1, 500, 'cash', ?2, 1, NULL) RETURNING id",
                params![debt_b, now_us],
                |row| row.get(0),
            )
            .expect("insert imported payment b");
        connection
            .execute(
                "UPDATE debts SET remaining_balance_cents = 1500 WHERE id = ?1",
                [debt_b],
            )
            .expect("update debt b");
        (p1, p2)
    };
    connection.close().expect("close db");

    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let before = shop.call("debt_get", json!({"id": debt_a})).expect("debt_get");
    assert_eq!(before["payments"][0]["method"], "cash");
    assert_eq!(before["payments"][0]["cash_attached"], Value::Null);

    // 1. No drawer open: unattached imported cash payment reverses and adds no register movement.
    let rev_a = shop
        .call(
            "debt_payment_reverse",
            json!({
                "id": imp_a,
                "reason": "Imported mistake",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("reverse unattached imported cash with closed drawer");
    assert_eq!(rev_a["id"], imp_a);
    let after_a = shop.call("debt_get", json!({"id": debt_a})).expect("debt_get a");
    assert_eq!(after_a["remaining_balance"], "20.00");
    assert!(after_a["payments"][0]["reversed_at"].is_string());
    assert!(
        shop.call("register_movements", json!({}))
            .expect("movements")
            .as_array()
            .unwrap()
            .is_empty()
    );

    // 2. With an open drawer, reversing an unattached imported cash payment still adds no movement.
    let drawer = shop.open_drawer("50.00");
    shop.call(
        "debt_payment_reverse",
        json!({
            "id": imp_b,
            "reason": "Imported mistake 2",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("reverse unattached imported cash with open drawer");
    assert_eq!(
        shop.call("debt_get", json!({"id": debt_b})).unwrap()["remaining_balance"],
        "20.00"
    );
    assert!(
        shop.call("register_movements", json!({"session": drawer}))
            .expect("drawer movements")
            .as_array()
            .unwrap()
            .is_empty()
    );

    // 3. Attached cash payment still needs an open drawer and adds a cash_out movement.
    let attached = shop.receive(debt_a, "10.00", "cash")["payment"]["id"]
        .as_i64()
        .unwrap();
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "60.00"}),
    )
    .expect("close drawer");
    assert_eq!(
        shop.call_err(
            "debt_payment_reverse",
            json!({
                "id": attached,
                "reason": "No drawer",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .0,
        "register_required"
    );
    let drawer2 = shop.open_drawer("20.00");
    shop.call(
        "debt_payment_reverse",
        json!({
            "id": attached,
            "reason": "Wrong entry",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("reverse attached cash with open drawer");
    let movements = shop
        .call("register_movements", json!({"session": drawer2}))
        .expect("drawer2 movements");
    let rows = movements.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["kind"], "cash_out");
    assert_eq!(rows[0]["amount"], "10.00");
}

#[test]
fn customer_update_refuses_missing_credit_limit_and_keeps_the_customer_unchanged() {
    let mut shop = Shop::new();
    let created = shop
        .call(
            "customer_create",
            json!({"name": "Nadia", "phone": "079111222", "note": "Regular"}),
        )
        .expect("customer_create");
    let id = created["id"].as_i64().unwrap();

    let set = shop
        .call(
            "customer_update",
            json!({
                "id": id,
                "name": "Nadia",
                "phone": "079111222",
                "note": "Regular",
                "credit_limit": "50.00",
            }),
        )
        .expect("set credit limit");
    assert_eq!(set["credit_limit"], "50.00");

    let err = shop
        .run(
            "customer_update",
            json!({
                "id": id,
                "name": "Nadia Changed",
                "phone": "079999999",
                "note": "Changed",
            }),
        )
        .expect_err("missing credit_limit must be refused");
    assert_eq!(err.code, "validation");
    assert_eq!(
        err.fields
            .as_ref()
            .and_then(|fields| fields.get("input"))
            .map(Vec::as_slice),
        Some(&["Invalid command input.".to_string()][..])
    );

    let list = shop.call("customers_list", json!({})).expect("customers_list");
    let nadia = list
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .expect("nadia still exists");
    assert_eq!(nadia["name"], "Nadia");
    assert_eq!(nadia["phone"], "079111222");
    assert_eq!(nadia["note"], "Regular");
    assert_eq!(nadia["credit_limit"], "50.00");

    let cleared = shop
        .call(
            "customer_update",
            json!({
                "id": id,
                "name": "Nadia",
                "phone": "079111222",
                "note": "Regular",
                "credit_limit": Value::Null,
            }),
        )
        .expect("clear credit limit");
    assert_eq!(cleared["credit_limit"], Value::Null);

    let set_again = shop
        .call(
            "customer_update",
            json!({
                "id": id,
                "name": "Nadia",
                "phone": "079111222",
                "note": "Regular",
                "credit_limit": "50.00",
            }),
        )
        .expect("set credit limit again");
    assert_eq!(set_again["credit_limit"], "50.00");
}

#[test]
fn checkout_debt_audit_entry_records_resolved_customer_id_when_only_name_is_given() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];

    // First sale creates "Rami"; second reuses him by name, both without customer_id.
    shop.sell(&[(tea, 1, "10.00")], "0.00", "cash", Some("Rami"));
    shop.sell(&[(tea, 1, "10.00")], "0.00", "cash", Some("Rami"));

    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let debts = debts.as_array().expect("debt rows");
    assert_eq!(debts.len(), 2);

    let audits = shop
        .rows(
            "audit_list",
            json!({"action": "create", "entity_type": "debt"}),
        )
        .expect("audit_list");
    let audits = audits.as_array().expect("audit rows");

    for debt in debts {
        let customer_id = debt["customer_id"].as_i64().expect("debt customer_id");
        let entry = audits
            .iter()
            .find(|row| row["entity_id"] == debt["id"])
            .expect("debt create audit entry");
        let details: Value =
            serde_json::from_str(entry["details"].as_str().expect("audit details json"))
                .expect("valid audit details");
        assert_eq!(details["customer_id"], json!(customer_id));
    }
}

#[test]
fn manual_debt_for_unknown_customer_makes_no_daily_copy() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    assert_eq!(shop.call("daily_copies_list", json!({})).unwrap(), json!([]));

    let error = shop
        .run(
            "debt_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "customer_id": 9999,
                "original_amount": "10.00",
            }),
        )
        .expect_err("unknown customer is refused");
    assert_eq!(error.code, "not_found");
    assert_eq!(error.message, "Customer was not found.");
    assert_eq!(shop.call("daily_copies_list", json!({})).unwrap(), json!([]));
}

#[test]
fn manual_debt_retry_replays_after_customer_is_merged_away() {
    let mut shop = Shop::new();
    let rami = shop
        .call("customer_create", json!({"name": "Rami"}))
        .expect("create Rami")["id"]
        .as_i64()
        .expect("Rami id");
    let sami = shop
        .call("customer_create", json!({"name": "Sami"}))
        .expect("create Sami")["id"]
        .as_i64()
        .expect("Sami id");

    let reference = Uuid::new_v4().to_string();
    let input = json!({
        "client_reference": reference,
        "customer_id": rami,
        "original_amount": "15.00",
    });
    let created = shop.call("debt_create", input.clone()).expect("debt_create");
    shop.call(
        "customer_merge",
        json!({
            "source": rami,
            "target": sami,
            "reason": "Duplicate",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("customer_merge");
    assert_eq!(
        shop.call_err(
            "debt_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "customer_id": rami,
                "original_amount": "5.00",
            }),
        )
        .0,
        "not_found"
    );

    let replayed = shop.call("debt_create", input).expect("debt_create retry");
    let mut expected = created;
    expected["duplicate"] = json!(true);
    assert_eq!(replayed, expected);
}

#[test]
fn arabic_spelling_variants_match_customers_list_debts_list_and_manual_debt_name_lookup() {
    let mut shop = Shop::new();
    let fatima = shop
        .call(
            "customer_create",
            json!({"name": "فاطمة", "phone": "079111"}),
        )
        .expect("create fatima")["id"]
        .as_i64()
        .unwrap();
    let ahmad = shop
        .call(
            "customer_create",
            json!({"name": "أحمد", "phone": "079222"}),
        )
        .expect("create ahmad")["id"]
        .as_i64()
        .unwrap();

    // customers_list folds customer names and keeps phone search raw.
    let found_fatima = shop
        .call("customers_list", json!({"search": "فاطمه"}))
        .expect("customers_list fatima");
    assert_eq!(found_fatima.as_array().unwrap().len(), 1);
    assert_eq!(found_fatima[0]["id"], fatima);
    let found_by_phone = shop
        .call("customers_list", json!({"search": "079111"}))
        .expect("customers_list phone");
    assert_eq!(found_by_phone.as_array().unwrap().len(), 1);
    assert_eq!(found_by_phone[0]["id"], fatima);

    // debt_create with name only folds to the existing account without creating a new customer.
    let created = shop.debt("احمد", "25.00");
    assert_eq!(created["debt"]["customer_id"], ahmad);
    assert_eq!(created["debt"]["customer_name"], "أحمد");
    assert_eq!(
        shop.call("customers_list", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // debts_list folds customer_name and keeps phone search raw.
    let found_debts = shop
        .rows("debts_list", json!({"search": "احمد"}))
        .expect("debts_list folded");
    assert_eq!(found_debts.as_array().unwrap().len(), 1);
    assert_eq!(found_debts[0]["id"], created["debt"]["id"]);
    let found_debts_phone = shop
        .rows("debts_list", json!({"search": "079222"}))
        .expect("debts_list phone");
    assert_eq!(found_debts_phone.as_array().unwrap().len(), 1);
    assert_eq!(found_debts_phone[0]["id"], created["debt"]["id"]);

    // Two accounts folding to the same name refuse name-only debt_create.
    shop.call("customer_create", json!({"name": "فاطمه"}))
        .expect("create second fatima");
    let err = shop
        .run(
            "debt_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "customer_name": "فاطمه",
                "original_amount": "10.00",
            }),
        )
        .expect_err("ambiguous customer name");
    assert_eq!(err.code, "validation");
    assert_eq!(
        err.fields.unwrap().get("customer_id"),
        Some(&vec!["Select the customer by account.".to_owned()])
    );
    assert_eq!(
        shop.rows("debts_list", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

// ---- The customer ledger with returns and cancellations ----------------------------------
//
// Every view of an account (the panel, the statement) rests on one rule: total debts - total paid - total returned = owed now. Debts on a cancelled sale
// are listed but not counted, and neither are the payments and returns on them.

fn cents(wire: &Value) -> i64 {
    wire.as_str()
        .expect("a money string")
        .replace('.', "")
        .parse()
        .expect("whole cents")
}

fn kinds_and_amounts(ledger: &Value) -> Vec<(String, String)> {
    ledger["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|entry| {
            (
                entry["kind"].as_str().expect("kind").to_owned(),
                entry["amount"].as_str().expect("amount").to_owned(),
            )
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(kind, amount)| ((*kind).to_owned(), (*amount).to_owned()))
        .collect()
}

fn assert_adds_up(ledger: &Value, debts: &str, paid: &str, returned: &str, owed: &str) {
    assert_eq!(ledger["total_debts"], debts, "{ledger}");
    assert_eq!(ledger["total_paid"], paid, "{ledger}");
    assert_eq!(ledger["total_returned"], returned, "{ledger}");
    assert_eq!(ledger["total_remaining"], owed, "{ledger}");
    assert_eq!(
        cents(&ledger["total_debts"])
            - cents(&ledger["total_paid"])
            - cents(&ledger["total_returned"]),
        cents(&ledger["total_remaining"]),
        "debts - paid - returned must equal what is owed: {ledger}"
    );
}

fn ledger_of(shop: &mut Shop, customer: &str) -> Value {
    shop.call("customer_ledger", json!({"customer": customer}))
        .expect("customer_ledger")
}

// 5 mugs at 20.00 on credit for Ali: a 100.00 debt.
fn credit_sale_of_five_mugs(shop: &mut Shop) -> Value {
    let mug = shop.product("Mug", &[("Standard", "20.00")])[0];
    shop.sell(&[(mug, 5, "20.00")], "0.00", "cash", Some("Ali"))
}

fn return_mugs(shop: &mut Shop, sold: &Value, quantity: i64) -> Value {
    shop.call(
        "sale_return",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "id": sold["sale"]["id"],
            "lines": [{"item_id": sold["sale"]["items"][0]["id"], "quantity": quantity}],
            "reason": "Wrong size",
        }),
    )
    .expect("sale_return")
}

fn first_debt_of(ledger: &Value) -> i64 {
    ledger["entries"][0]["id"].as_i64().expect("debt id")
}

#[test]
fn a_credit_sale_then_a_partial_return_lists_the_return_and_the_totals_add_up() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let sold = credit_sale_of_five_mugs(&mut shop);
    shop.freeze_clock("2026-11-22T11:00:00.000000Z");
    let returned = return_mugs(&mut shop, &sold, 2);
    assert_eq!(returned["return_entry"]["debt_reduced"], "40.00");

    let ledger = ledger_of(&mut shop, "Ali");
    assert_eq!(
        kinds_and_amounts(&ledger),
        pairs(&[("debt", "100.00"), ("return", "40.00")])
    );
    assert_eq!(
        ledger["entries"][1],
        json!({
            "kind": "return",
            "id": returned["return_entry"]["id"],
            "amount": "40.00",
            "occurred_at": "2026-11-22T11:00:00.000000Z",
            "debt_id": ledger["entries"][0]["id"],
            "sale_id": sold["sale"]["id"],
            "order_number": sold["sale"]["order_number"],
            "is_cancel": false,
        })
    );
    assert_eq!(ledger["entries"][0]["remaining_balance"], "60.00");
    assert_eq!(ledger["debt_count"], 1);
    assert_eq!(ledger["payment_count"], 0);
    assert_eq!(ledger["return_count"], 1);
    assert_adds_up(&ledger, "100.00", "0.00", "40.00", "60.00");
}

#[test]
fn a_credit_sale_a_payment_then_a_partial_return_keep_the_order_debt_payment_return_when_times_tie() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let sold = credit_sale_of_five_mugs(&mut shop);
    let debt = first_debt_of(&ledger_of(&mut shop, "Ali"));
    shop.receive(debt, "30.00", "card");
    let returned = return_mugs(&mut shop, &sold, 2);
    assert_eq!(returned["return_entry"]["debt_reduced"], "40.00");

    // The debt, the payment and the return all carry the same stopped time.
    let ledger = ledger_of(&mut shop, "Ali");
    assert_eq!(
        kinds_and_amounts(&ledger),
        pairs(&[("debt", "100.00"), ("payment", "30.00"), ("return", "40.00")])
    );
    assert_eq!(ledger["entries"][0]["remaining_balance"], "30.00");
    assert_eq!(ledger["payment_count"], 1);
    assert_eq!(ledger["return_count"], 1);
    assert_adds_up(&ledger, "100.00", "30.00", "40.00", "30.00");
}

#[test]
fn cancelling_a_credit_sale_after_a_payment_lists_everything_and_counts_none_of_it() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let sold = credit_sale_of_five_mugs(&mut shop);
    let debt = first_debt_of(&ledger_of(&mut shop, "Ali"));
    shop.freeze_clock("2026-11-22T11:00:00.000000Z");
    shop.receive(debt, "30.00", "card");
    shop.freeze_clock("2026-11-22T12:00:00.000000Z");
    let cancelled = shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");
    assert_eq!(cancelled["return_entry"]["is_cancel"], true);
    assert_eq!(cancelled["return_entry"]["debt_reduced"], "70.00");

    let ledger = ledger_of(&mut shop, "Ali");
    assert_eq!(
        kinds_and_amounts(&ledger),
        pairs(&[("debt", "100.00"), ("payment", "30.00"), ("return", "70.00")])
    );
    assert_eq!(ledger["entries"][0]["status"], "cancelled");
    assert_eq!(ledger["entries"][2]["is_cancel"], true);
    assert_eq!(ledger["debt_count"], 1);
    assert_eq!(ledger["payment_count"], 1);
    assert_eq!(ledger["return_count"], 1);
    assert_adds_up(&ledger, "0.00", "0.00", "0.00", "0.00");
}

#[test]
fn a_reversed_payment_is_listed_but_not_counted_as_paid() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    credit_sale_of_five_mugs(&mut shop);
    let debt = first_debt_of(&ledger_of(&mut shop, "Ali"));
    let payment = shop.receive(debt, "30.00", "card");
    shop.call(
        "debt_payment_reverse",
        json!({
            "id": payment["payment"]["id"], "reason": "Wrong amount",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("debt_payment_reverse");

    let ledger = ledger_of(&mut shop, "Ali");
    assert_eq!(
        kinds_and_amounts(&ledger),
        pairs(&[("debt", "100.00"), ("payment", "30.00")])
    );
    assert!(ledger["entries"][1]["reversed_at"].is_string(), "{ledger}");
    assert_eq!(ledger["payment_count"], 1);
    assert_adds_up(&ledger, "100.00", "0.00", "0.00", "100.00");
}

#[test]
fn a_moved_payment_counts_once_for_the_debt_it_was_moved_to() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let first = new_debt(&mut shop, "Ali", "50.00");
    let second = new_debt(&mut shop, "Ali", "30.00");
    let other = new_debt(&mut shop, "Sara", "40.00");
    let payment = shop.receive(first, "20.00", "card");
    let elsewhere = shop.receive(other, "15.00", "card");
    let move_to = |shop: &mut Shop, payment: &Value, debt: i64| {
        shop.call(
            "debt_payment_move",
            json!({
                "id": payment["payment"]["id"], "debt": debt, "reason": "Wrong account",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("debt_payment_move");
    };

    // Moved to another debt of the same customer.
    move_to(&mut shop, &payment, second);
    let ali = ledger_of(&mut shop, "Ali");
    assert_eq!(
        kinds_and_amounts(&ali),
        pairs(&[("debt", "50.00"), ("debt", "30.00"), ("payment", "20.00")])
    );
    assert_adds_up(&ali, "80.00", "20.00", "0.00", "60.00");

    // Moved from Sara's debt to Ali's: it leaves Sara's account and counts on Ali's.
    move_to(&mut shop, &elsewhere, first);
    let ali = ledger_of(&mut shop, "Ali");
    assert_eq!(ali["payment_count"], 2);
    assert_adds_up(&ali, "80.00", "35.00", "0.00", "45.00");
    let sara = ledger_of(&mut shop, "Sara");
    assert_eq!(kinds_and_amounts(&sara), pairs(&[("debt", "40.00")]));
    assert_adds_up(&sara, "40.00", "0.00", "0.00", "40.00");
}

#[test]
fn a_manual_debt_with_no_sale_adds_up_with_a_payment() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let debt = new_debt(&mut shop, "أحمد", "45.25");
    shop.receive(debt, "20.00", "card");

    let ledger = ledger_of(&mut shop, "أحمد");
    assert_eq!(
        kinds_and_amounts(&ledger),
        pairs(&[("debt", "45.25"), ("payment", "20.00")])
    );
    assert_eq!(ledger["entries"][0]["sale_id"], Value::Null);
    assert_eq!(ledger["return_count"], 0);
    assert_adds_up(&ledger, "45.25", "20.00", "0.00", "25.25");
}

// ---- The credit limit holds on manual debts and debt edits -------------------------------
//
// Checkout refuses a credit sale that would take a customer past their limit. A manual debt, and
// an edit that raises a debt or moves it to another customer, grow a balance the same way, so
// the same limit stops them with the same `credit_limit` refusal.

fn set_credit_limit(shop: &mut Shop, customer: i64, name: &str, limit: Value) {
    shop.call(
        "customer_update",
        json!({"id": customer, "name": name, "note": "", "credit_limit": limit}),
    )
    .expect("set the credit limit");
}

fn manual_debt_for(
    shop: &mut Shop,
    customer: i64,
    amount: &str,
) -> Result<Value, ApiError> {
    shop.run(
        "debt_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "customer_id": customer,
            "original_amount": amount,
        }),
    )
}

// A customer with a credit limit who already owes `owed` through one manual debt: (customer, debt).
fn limited_customer(shop: &mut Shop, name: &str, limit: &str, owed: &str) -> (i64, i64) {
    let customer = shop
        .call("customer_create", json!({"name": name}))
        .expect("customer_create")["id"]
        .as_i64()
        .expect("customer id");
    set_credit_limit(shop, customer, name, json!(limit));
    let debt = manual_debt_for(shop, customer, owed).expect("the first debt fits")["debt"]["id"]
        .as_i64()
        .expect("debt id");
    (customer, debt)
}

fn owed_by(shop: &mut Shop, customer: i64) -> String {
    shop.call("customers_list", json!({}))
        .expect("customers_list")
        .as_array()
        .expect("customers")
        .iter()
        .find(|row| row["id"] == customer)
        .expect("the customer")["balance"]
        .as_str()
        .expect("balance")
        .to_owned()
}

fn debt_count(shop: &mut Shop) -> usize {
    shop.rows("debts_list", json!({}))
        .expect("debts_list")
        .as_array()
        .expect("debts")
        .len()
}

#[test]
fn a_manual_debt_over_the_credit_limit_is_refused_and_nothing_changes() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let (hala, _) = limited_customer(&mut shop, "Hala", "500.00", "450.00");
    shop.freeze_clock("2026-11-23T06:00:00.000000Z");
    let copies = shop.call("daily_copies_list", json!({})).unwrap();

    let error = manual_debt_for(&mut shop, hala, "200.00").expect_err("450 + 200 is over 500");
    assert_eq!(error.code, "credit_limit");
    assert_eq!(
        error.details,
        Some(json!({"limit": "500.00", "balance": "450.00"}))
    );
    assert!(
        !error.message.to_lowercase().contains("sale"),
        "a debt is not a sale: {}",
        error.message
    );
    assert_eq!(owed_by(&mut shop, hala), "450.00");
    assert_eq!(debt_count(&mut shop), 1);
    // A refused request makes no daily copy.
    assert_eq!(shop.call("daily_copies_list", json!({})).unwrap(), copies);

    // The same refusal when the debt names the customer instead of picking the account.
    let by_name = shop
        .run(
            "debt_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "customer_name": "Hala",
                "original_amount": "200.00",
            }),
        )
        .expect_err("a debt by name is limited too");
    assert_eq!(by_name.code, "credit_limit");
    assert_eq!(owed_by(&mut shop, hala), "450.00");
    assert_eq!(debt_count(&mut shop), 1);
}

#[test]
fn a_manual_debt_up_to_exactly_the_credit_limit_is_accepted() {
    let mut shop = Shop::new();
    let (hala, _) = limited_customer(&mut shop, "Hala", "500.00", "450.00");

    let created = manual_debt_for(&mut shop, hala, "50.00").expect("450 + 50 is exactly 500");
    assert_eq!(created["debt"]["remaining_balance"], "50.00");
    assert_eq!(owed_by(&mut shop, hala), "500.00");

    let error = manual_debt_for(&mut shop, hala, "0.01").expect_err("one cent over");
    assert_eq!(error.code, "credit_limit");
    assert_eq!(
        error.details,
        Some(json!({"limit": "500.00", "balance": "500.00"}))
    );
    assert_eq!(owed_by(&mut shop, hala), "500.00");
}

#[test]
fn a_customer_without_a_credit_limit_can_owe_any_amount() {
    let mut shop = Shop::new();
    let rami = shop
        .call("customer_create", json!({"name": "Rami"}))
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let debt = manual_debt_for(&mut shop, rami, "900000.00").expect("no limit")["debt"]["id"]
        .as_i64()
        .unwrap();
    manual_debt_for(&mut shop, rami, "900000.00").expect("no limit, a second debt");
    shop.call(
        "debt_update",
        json!({"id": debt, "original_amount": "950000.00"}),
    )
    .expect("no limit, a raise");
    assert_eq!(owed_by(&mut shop, rami), "1850000.00");

    // A limit that was cleared is no limit.
    set_credit_limit(&mut shop, rami, "Rami", json!("100.00"));
    assert_eq!(
        manual_debt_for(&mut shop, rami, "1.00")
            .expect_err("over the new limit")
            .code,
        "credit_limit"
    );
    set_credit_limit(&mut shop, rami, "Rami", Value::Null);
    manual_debt_for(&mut shop, rami, "1.00").expect("the limit is gone");
}

#[test]
fn raising_a_manual_debt_over_the_credit_limit_is_refused_and_lowering_it_never_is() {
    let mut shop = Shop::new();
    let (hala, debt) = limited_customer(&mut shop, "Hala", "500.00", "450.00");

    // Only the increase counts: the old 450.00 is already in the balance.
    let error = shop
        .run(
            "debt_update",
            json!({"id": debt, "original_amount": "500.01"}),
        )
        .expect_err("raised past the limit");
    assert_eq!(error.code, "credit_limit");
    assert_eq!(
        error.details,
        Some(json!({"limit": "500.00", "balance": "450.00"}))
    );
    assert!(
        !error.message.to_lowercase().contains("sale"),
        "a debt is not a sale: {}",
        error.message
    );
    assert_eq!(debt_now(&mut shop, debt)["original_amount"], "450.00");
    assert_eq!(owed_by(&mut shop, hala), "450.00");

    shop.call(
        "debt_update",
        json!({"id": debt, "original_amount": "500.00"}),
    )
    .expect("raised to exactly the limit");
    assert_eq!(owed_by(&mut shop, hala), "500.00");

    // The limit is lowered later, so the customer is over it. Lowering and other edits still work.
    set_credit_limit(&mut shop, hala, "Hala", json!("100.00"));
    let lowered = shop
        .call(
            "debt_update",
            json!({"id": debt, "original_amount": "300.00"}),
        )
        .expect("lowering is never refused for the limit");
    assert_eq!(lowered["remaining_balance"], "300.00");
    let noted = shop
        .call("debt_update", json!({"id": debt, "notes": "Rent"}))
        .expect("a note is never refused for the limit");
    assert_eq!(noted["notes"], "Rent");
    assert_eq!(owed_by(&mut shop, hala), "300.00");

    // Raising while over the limit is refused, even by one cent.
    assert_eq!(
        shop.call_err(
            "debt_update",
            json!({"id": debt, "original_amount": "300.01"})
        )
        .0,
        "credit_limit"
    );
    assert_eq!(owed_by(&mut shop, hala), "300.00");
}

#[test]
fn raising_a_part_paid_debt_counts_only_what_it_adds_to_the_balance() {
    let mut shop = Shop::new();
    let (hala, debt) = limited_customer(&mut shop, "Hala", "500.00", "450.00");
    shop.receive(debt, "100.00", "card");
    assert_eq!(owed_by(&mut shop, hala), "350.00");

    // 350.00 owed + 150.00 more = exactly the limit; one cent more is refused.
    assert_eq!(
        shop.call_err(
            "debt_update",
            json!({"id": debt, "original_amount": "600.01"})
        )
        .0,
        "credit_limit"
    );
    let raised = shop
        .call(
            "debt_update",
            json!({"id": debt, "original_amount": "600.00"}),
        )
        .expect("raised to exactly the limit");
    assert_eq!(raised["remaining_balance"], "500.00");
    assert_eq!(owed_by(&mut shop, hala), "500.00");
}

#[test]
fn moving_a_debt_to_a_customer_whose_limit_it_would_exceed_is_refused() {
    let mut shop = Shop::new();
    let (hala, _) = limited_customer(&mut shop, "Hala", "500.00", "450.00");
    let big = new_debt(&mut shop, "Sami", "100.00");
    let small = new_debt(&mut shop, "Sami", "50.00");
    let sami = debt_now(&mut shop, big)["customer_id"].clone();

    // The whole 100.00 is new to Hala's balance.
    let error = shop
        .run("debt_update", json!({"id": big, "customer_name": "Hala"}))
        .expect_err("450 + 100 is over 500");
    assert_eq!(error.code, "credit_limit");
    assert_eq!(
        error.details,
        Some(json!({"limit": "500.00", "balance": "450.00"}))
    );
    let still_sami = debt_now(&mut shop, big);
    assert_eq!(still_sami["customer_name"], "Sami");
    assert_eq!(still_sami["customer_id"], sami);
    assert_eq!(owed_by(&mut shop, hala), "450.00");

    // Moving and changing the amount in one edit: the new amount is what is checked.
    assert_eq!(
        shop.call_err(
            "debt_update",
            json!({"id": big, "customer_name": "Hala", "original_amount": "50.01"})
        )
        .0,
        "credit_limit"
    );
    assert_eq!(debt_now(&mut shop, big)["customer_name"], "Sami");

    // 50.00 fits exactly.
    let moved = shop
        .call(
            "debt_update",
            json!({"id": small, "customer_name": "Hala"}),
        )
        .expect("450 + 50 is exactly 500");
    assert_eq!(moved["customer_id"], json!(hala));
    assert_eq!(owed_by(&mut shop, hala), "500.00");

    // A customer with no limit takes any debt.
    shop.call("debt_update", json!({"id": big, "customer_name": "Rami"}))
        .expect("a new customer has no limit");
    assert_eq!(debt_now(&mut shop, big)["customer_name"], "Rami");
}

#[test]
fn moving_a_paid_off_debt_adds_nothing_so_the_limit_does_not_refuse_it() {
    let mut shop = Shop::new();
    let (hala, _) = limited_customer(&mut shop, "Hala", "500.00", "500.00");
    let paid = new_debt(&mut shop, "Sami", "40.00");
    shop.receive(paid, "40.00", "card");

    let moved = shop
        .call("debt_update", json!({"id": paid, "customer_name": "Hala"}))
        .expect("nothing is owed on it, so nothing is added");
    assert_eq!(moved["customer_id"], json!(hala));
    assert_eq!(owed_by(&mut shop, hala), "500.00");
}

#[test]
fn merging_customers_and_reversing_a_payment_may_take_a_customer_over_the_limit() {
    let mut shop = Shop::new();
    let (hala, debt) = limited_customer(&mut shop, "Hala", "500.00", "450.00");
    let payment = shop.receive(debt, "100.00", "card")["payment"]["id"].clone();
    manual_debt_for(&mut shop, hala, "150.00").expect("350 + 150 is exactly 500");

    // Putting back a payment that was a mistake restores what is really owed.
    shop.call(
        "debt_payment_reverse",
        json!({
            "id": payment,
            "reason": "Entered twice",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("a correction is not a new debt");
    assert_eq!(owed_by(&mut shop, hala), "600.00");

    // Two accounts of one person become one account, whatever the limit says.
    let sami_debt = new_debt(&mut shop, "Sami", "70.00");
    let sami = debt_now(&mut shop, sami_debt)["customer_id"].clone();
    shop.call(
        "customer_merge",
        json!({
            "source": sami,
            "target": hala,
            "reason": "Same person",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("a merge is not a new debt");
    assert_eq!(owed_by(&mut shop, hala), "670.00");

    // From here on, nothing new can be added.
    assert_eq!(
        manual_debt_for(&mut shop, hala, "0.01")
            .expect_err("already over")
            .code,
        "credit_limit"
    );
}

// ---- One payment from a customer, spread over their open debts --------------------------------

fn customer_of(shop: &mut Shop, debt: i64) -> Value {
    debt_now(shop, debt)["customer_id"].clone()
}

/// A customer who owes 40.00 and then 60.00 as two manual debts, the older one first.
/// Returns the customer id and the two debt ids.
fn owes_forty_then_sixty(shop: &mut Shop) -> (Value, i64, i64) {
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let first = new_debt(shop, "أحمد", "40.00");
    shop.freeze_clock("2026-11-23T10:00:00.000000Z");
    let second = new_debt(shop, "أحمد", "60.00");
    shop.freeze_clock("2026-11-24T11:30:00.000000Z");
    (customer_of(shop, first), first, second)
}

fn payment_audit_entity_ids(shop: &mut Shop) -> Vec<i64> {
    let mut ids: Vec<i64> = shop
        .rows("audit_list", json!({}))
        .expect("audit_list")
        .as_array()
        .expect("audit rows")
        .iter()
        .filter(|row| row["action"] == "payment" && row["entity_type"] == "debt")
        .map(|row| row["entity_id"].as_i64().expect("debt id"))
        .collect();
    ids.sort_unstable();
    ids
}

fn payment_count(shop: &mut Shop, debt: i64) -> usize {
    debt_now(shop, debt)["payments"]
        .as_array()
        .expect("payments")
        .len()
}

#[test]
fn one_payment_over_two_debts_pays_the_oldest_first_and_saves_everything_together() {
    let mut shop = Shop::new();
    let (customer, first, second) = owes_forty_then_sixty(&mut shop);
    let drawer = shop.open_drawer("0.00");

    let paid = shop.pay_customer(&customer, "80.00", "cash");

    assert_eq!(paid["duplicate"], false);
    assert_eq!(paid["amount"], "80.00");
    assert_eq!(paid["method"], "cash");
    assert_eq!(paid["balance_before"], "100.00");
    assert_eq!(paid["balance_after"], "20.00");
    assert_eq!(paid["cash_attached"], true);
    let lines = paid["payments"].as_array().expect("payments");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["debt"], first);
    assert_eq!(lines[0]["amount"], "40.00");
    assert_eq!(lines[0]["remaining"], "0.00");
    assert_eq!(lines[1]["debt"], second);
    assert_eq!(lines[1]["amount"], "40.00");
    assert_eq!(lines[1]["remaining"], "20.00");

    // The first debt is paid off, the second has 20.00 left.
    let first_now = debt_now(&mut shop, first);
    assert_eq!(first_now["status"], "paid");
    assert_eq!(first_now["remaining_balance"], "0.00");
    let second_now = debt_now(&mut shop, second);
    assert_eq!(second_now["status"], "open");
    assert_eq!(second_now["remaining_balance"], "20.00");
    assert_eq!(
        shop.call("customer_ledger", json!({"customer_id": customer}))
            .unwrap()["total_remaining"],
        "20.00"
    );

    // The drawer got 80.00, one movement for each debt.
    let current = shop.call("register_current", json!({})).unwrap();
    assert_eq!(current["summary"]["debt_cash_total"], "80.00");
    assert_eq!(current["summary"]["debt_cash_count"], 2);
    assert_eq!(
        shop.call("register_movements", json!({"session": drawer}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // The audit has both.
    assert_eq!(payment_audit_entity_ids(&mut shop), [first, second]);
}

#[test]
fn a_card_payment_over_a_sale_debt_and_a_manual_debt_updates_the_sale_and_leaves_the_drawer_alone() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "40.00", "cash", Some("Ali"));
    let sale_id = sold["sale"]["id"].clone();
    shop.freeze_clock("2026-11-23T10:00:00.000000Z");
    let manual = new_debt(&mut shop, "Ali", "25.00");
    let customer = customer_of(&mut shop, manual);
    shop.freeze_clock("2026-11-24T10:00:00.000000Z");

    let paid = shop.pay_customer(&customer, "70.00", "card");

    assert_eq!(paid["balance_before"], "85.00");
    assert_eq!(paid["balance_after"], "15.00");
    assert_eq!(paid["cash_attached"], Value::Null);
    let lines = paid["payments"].as_array().expect("payments");
    assert_eq!(lines.len(), 2);
    // The older debt is the one from the sale.
    assert_eq!(lines[0]["sale"], sale_id);
    assert_eq!(lines[0]["order_number"], sold["sale"]["order_number"]);
    assert_eq!(lines[0]["amount"], "60.00");
    assert_eq!(lines[0]["remaining"], "0.00");
    assert_eq!(lines[1]["debt"], manual);
    assert_eq!(lines[1]["sale"], Value::Null);
    assert_eq!(lines[1]["order_number"], Value::Null);
    assert_eq!(lines[1]["amount"], "10.00");
    assert_eq!(lines[1]["remaining"], "15.00");

    let sales = shop.rows("sales_list", json!({})).expect("sales_list");
    let sale = sales
        .as_array()
        .unwrap()
        .iter()
        .find(|sale| sale["id"] == sale_id)
        .expect("the sale");
    assert_eq!(sale["amount_paid"], "100.00");
    assert_eq!(sale["remaining"], "0.00");
    assert_eq!(sale["status"], "paid");
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["debt_cash_total"],
        "0.00"
    );
}

#[test]
fn a_customer_payment_above_the_whole_balance_is_refused_and_nothing_is_saved() {
    let mut shop = Shop::new();
    let (customer, first, second) = owes_forty_then_sixty(&mut shop);
    let drawer = shop.open_drawer("0.00");
    let input = customer_payment_input(&Uuid::new_v4().to_string(), &customer, "120.00", "cash");

    let (code, _details) = shop.call_err("customer_payment_create", input.clone());

    assert_eq!(code, "overpayment");
    assert_eq!(debt_now(&mut shop, first)["remaining_balance"], "40.00");
    assert_eq!(debt_now(&mut shop, second)["remaining_balance"], "60.00");
    assert_eq!(payment_count(&mut shop, first) + payment_count(&mut shop, second), 0);
    assert_eq!(
        shop.call("register_movements", json!({"session": drawer}))
            .unwrap(),
        json!([])
    );
    assert!(payment_audit_entity_ids(&mut shop).is_empty());
    assert_eq!(
        shop.lookup("customer_payment_create", &input).unwrap(),
        json!({"state": "absent"})
    );
}

#[test]
fn a_failure_on_the_second_debt_takes_back_the_first() {
    let mut shop = Shop::new();
    let (customer, first, second) = owes_forty_then_sixty(&mut shop);
    // The drawer has room for the 40.00 of the first debt and not for the 40.00 of the second,
    // so the second part of the payment fails after the first part was already written.
    let drawer = shop.open_drawer("9999999959.99");
    let input = customer_payment_input(&Uuid::new_v4().to_string(), &customer, "80.00", "cash");

    let error = shop
        .run("customer_payment_create", input.clone())
        .unwrap_err();

    assert_eq!(error.code, "validation");
    assert!(error.fields.unwrap().contains_key("amount"));
    let first_now = debt_now(&mut shop, first);
    assert_eq!(first_now["remaining_balance"], "40.00");
    assert_eq!(first_now["status"], "open");
    assert_eq!(debt_now(&mut shop, second)["remaining_balance"], "60.00");
    assert_eq!(payment_count(&mut shop, first) + payment_count(&mut shop, second), 0);
    assert_eq!(
        shop.call("register_movements", json!({"session": drawer}))
            .unwrap(),
        json!([])
    );
    assert!(payment_audit_entity_ids(&mut shop).is_empty());
    assert_eq!(
        shop.call("customer_ledger", json!({"customer_id": customer}))
            .unwrap()["total_remaining"],
        "100.00"
    );
    assert_eq!(
        shop.lookup("customer_payment_create", &input).unwrap(),
        json!({"state": "absent"})
    );
}

#[test]
fn the_same_customer_payment_sent_twice_is_taken_once() {
    let mut shop = Shop::new();
    let (customer, first, second) = owes_forty_then_sixty(&mut shop);
    shop.open_drawer("0.00");
    let reference = Uuid::new_v4().to_string();
    let request = customer_payment_input(&reference, &customer, "80.00", "cash");

    let saved = shop
        .call("customer_payment_create", request.clone())
        .expect("first send");
    let again = shop
        .call("customer_payment_create", request.clone())
        .expect("second send");

    assert_eq!(saved["duplicate"], false);
    let mut same = saved.clone();
    same["duplicate"] = json!(true);
    assert_eq!(again, same);
    assert_eq!(payment_count(&mut shop, first), 1);
    assert_eq!(payment_count(&mut shop, second), 1);
    assert_eq!(debt_now(&mut shop, second)["remaining_balance"], "20.00");
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["debt_cash_total"],
        "80.00"
    );
    assert_eq!(payment_audit_entity_ids(&mut shop), [first, second]);

    // After a lost reply the window asks, and gets the saved result.
    assert_eq!(
        shop.lookup("customer_payment_create", &request).unwrap(),
        json!({"state": "committed", "command": "customer_payment_create", "result": same})
    );
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("customer_payment_create", request).unwrap(),
        same
    );

    // The reference belongs to this request: another amount, or another command, is refused.
    assert_eq!(
        shop.call_err(
            "customer_payment_create",
            customer_payment_input(&reference, &customer, "10.00", "cash")
        )
        .0,
        "reference_conflict"
    );
    assert_eq!(
        shop.call_err(
            "debt_payment_create",
            payment_input(&reference, second, "10.00", "cash")
        )
        .0,
        "reference_conflict"
    );
    assert_eq!(payment_count(&mut shop, second), 1);
}

#[test]
fn a_customer_payment_that_cannot_be_taken_changes_nothing() {
    let mut shop = Shop::new();
    let (customer, first, second) = owes_forty_then_sixty(&mut shop);
    let reference = || Uuid::new_v4().to_string();

    // Nothing to pay.
    let zero = customer_payment_input(&reference(), &customer, "0.00", "card");
    let error = shop.run("customer_payment_create", zero).unwrap_err();
    assert_eq!(error.code, "validation");
    assert!(error.fields.unwrap().contains_key("amount"));

    // Cash needs an open drawer, as a payment on one debt does.
    let cash = customer_payment_input(&reference(), &customer, "50.00", "cash");
    assert_eq!(
        shop.call_err("customer_payment_create", cash).0,
        "register_required"
    );
    assert_eq!(payment_count(&mut shop, first) + payment_count(&mut shop, second), 0);

    // A customer with nothing open owes nothing, so any amount is too much.
    let paid_up = new_debt(&mut shop, "سارة", "10.00");
    shop.receive(paid_up, "10.00", "card");
    let sara = customer_of(&mut shop, paid_up);
    let none = customer_payment_input(&reference(), &sara, "1.00", "card");
    assert_eq!(
        shop.call_err("customer_payment_create", none).0,
        "overpayment"
    );
    assert_eq!(payment_count(&mut shop, paid_up), 1);

    // A customer that does not exist.
    let nobody = customer_payment_input(&reference(), &json!(999_999), "1.00", "card");
    assert_eq!(
        shop.call_err("customer_payment_create", nobody).0,
        "not_found"
    );
    assert_eq!(debt_now(&mut shop, first)["remaining_balance"], "40.00");
    assert_eq!(debt_now(&mut shop, second)["remaining_balance"], "60.00");
    assert_eq!(payment_audit_entity_ids(&mut shop), [paid_up]);
}

#[test]
fn a_cashier_can_take_one_payment_over_several_debts() {
    let mut shop = Shop::new();
    shop.add_cashier("cashier");
    let (customer, first, second) = owes_forty_then_sixty(&mut shop);
    shop.open_drawer("0.00");
    shop.login("cashier", "password2");

    let paid = shop.pay_customer(&customer, "100.00", "cash");

    assert_eq!(paid["balance_after"], "0.00");
    assert_eq!(paid["payments"].as_array().unwrap().len(), 2);
    assert_eq!(debt_now(&mut shop, first)["status"], "paid");
    assert_eq!(debt_now(&mut shop, second)["status"], "paid");
    let payments = debt_now(&mut shop, second)["payments"].clone();
    assert_eq!(payments[0]["recorded_by"], paid["recorded_by"]);
}

#[test]
fn paying_one_debt_by_itself_still_works_as_before() {
    let mut shop = Shop::new();
    let (_customer, first, second) = owes_forty_then_sixty(&mut shop);
    shop.open_drawer("0.00");

    let single = shop.receive(second, "10.00", "cash");

    assert_eq!(single["payment"]["cash_attached"], true);
    assert_eq!(debt_now(&mut shop, second)["remaining_balance"], "50.00");
    assert_eq!(debt_now(&mut shop, first)["remaining_balance"], "40.00");
}

#[test]
fn a_hand_added_debt_keeps_the_note_it_was_created_with() {
    let mut shop = Shop::new();
    let created = shop
        .call(
            "debt_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "customer_name": "Ahmad",
                "original_amount": "25.00",
                "notes": "  Pays on Friday  ",
            }),
        )
        .expect("debt_create with a note");
    let debt = created["debt"]["id"].as_i64().expect("debt id");

    assert_eq!(created["debt"]["notes"], "Pays on Friday");
    assert_eq!(debt_now(&mut shop, debt)["notes"], "Pays on Friday");
    let ledger = ledger_of(&mut shop, "Ahmad");
    assert_eq!(ledger["entries"][0]["notes"], "Pays on Friday");
}

// ---- The goods of the customer's account: on the screen and on the statement ----------------

/// An English shop where Ali took 3 cups of tea and 1 soap on credit, then brought 2 cups back.
fn ali_with_goods() -> (Shop, Value) {
    let mut shop = Shop::new();
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("en");
    let tea = shop.product("Tea", &[("Cup", "5.00")])[0];
    let soap = shop.product("Soap", &[("Bar", "2.50")])[0];
    shop.open_drawer("10.00");
    let sold = shop.sell(
        &[(tea, 3, "5.00"), (soap, 1, "2.50")],
        "0.00",
        "card",
        Some("Ali"),
    );
    shop.call(
        "sale_return",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "id": sold["sale"]["id"],
            "lines": [{"item_id": sold["sale"]["items"][0]["id"], "quantity": 2}],
            "reason": "Too many",
        }),
    )
    .expect("sale_return");
    (shop, sold)
}

/// (name, quantity, returned, line total) of every item of every debt, in ledger order.
fn goods_of(ledger: &Value) -> Vec<(String, i64, i64, String)> {
    ledger["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "debt")
        .flat_map(|entry| entry["items"].as_array().unwrap())
        .map(|item| {
            (
                item["product_name"].as_str().unwrap().to_owned(),
                item["quantity"].as_i64().unwrap(),
                item["returned_quantity"].as_i64().unwrap(),
                item["line_total"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn the_ledger_says_how_many_of_each_item_came_back() {
    let (mut shop, sold) = ali_with_goods();

    let ledger = shop
        .call("customer_ledger", json!({"customer": "Ali"}))
        .unwrap();
    assert_eq!(
        goods_of(&ledger),
        [
            ("Tea".into(), 3, 2, "15.00".into()),
            ("Soap".into(), 1, 0, "2.50".into())
        ]
    );

    // A second return adds to the first; cancelling the rest returns everything.
    shop.cancel(&sold["sale"]["id"]).expect("cancel");
    let ledger = shop
        .call("customer_ledger", json!({"customer": "Ali"}))
        .unwrap();
    assert_eq!(
        goods_of(&ledger),
        [
            ("Tea".into(), 3, 3, "15.00".into()),
            ("Soap".into(), 1, 1, "2.50".into())
        ]
    );
}

#[test]
fn a_sale_the_old_shop_cancelled_without_return_lines_reads_as_all_returned() {
    let (mut shop, sold) = ali_with_goods();
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute(
            "UPDATE sales SET is_cancelled=1 WHERE id=?1",
            [sold["sale"]["id"].as_i64().unwrap()],
        )
        .expect("an old cancellation");
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let ledger = shop
        .call("customer_ledger", json!({"customer": "Ali"}))
        .unwrap();
    assert_eq!(
        goods_of(&ledger),
        [
            ("Tea".into(), 3, 3, "15.00".into()),
            ("Soap".into(), 1, 1, "2.50".into())
        ]
    );
}

/// The lines of the statement's first debt entry, between its own row and the next entry.
fn goods_lines_of(statement: &Value) -> Vec<String> {
    let lines = statement["lines"].as_array().unwrap();
    let debt = lines
        .iter()
        .position(|line| {
            line["label"]
                .as_str()
                .is_some_and(|label| label.contains(" Debt"))
        })
        .expect("the debt row");
    lines[debt + 1..]
        .iter()
        .take_while(|line| {
            line["type"] != "rule"
                && !line["label"]
                    .as_str()
                    .is_some_and(|label| label.contains('/'))
        })
        .map(|line| match line["type"].as_str() {
            Some("text") => line["text"].as_str().unwrap().to_owned(),
            _ => format!(
                "{} | {}",
                line["label"].as_str().unwrap(),
                line["value"].as_str().unwrap()
            ),
        })
        .collect()
}

#[test]
fn the_statement_lists_the_goods_under_each_debt_and_keeps_its_totals() {
    let (mut shop, _) = ali_with_goods();

    let statement = shop
        .document(json!({"kind": "statement", "customer": "Ali"}))
        .expect("the statement document");

    assert_eq!(
        goods_lines_of(&statement),
        [
            "Tea (Cup)",
            "3 × 5 | Returned: 2",
            "Soap (Bar)",
            "1 × 2.50"
        ]
    );
    assert_eq!(find_row(&statement, "Total debts"), Some("17.50 SYP"));
    assert_eq!(find_row(&statement, "Total returned"), Some("10 SYP"));
    assert_eq!(find_row(&statement, "Owes now"), Some("7.50 SYP"));
}

#[test]
fn an_arabic_statement_marks_the_returned_goods_in_arabic() {
    let (mut shop, _) = ali_with_goods();
    shop.call("settings_save", json!({"values": {"language": "ar"}}))
        .expect("ar");

    let statement = shop
        .document(json!({"kind": "statement", "customer": "Ali"}))
        .expect("the statement document");

    assert_eq!(find_row(&statement, "3 × 5"), Some("المرتجع: 2"));
}
