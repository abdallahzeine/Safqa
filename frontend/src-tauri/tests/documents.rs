//! Sub-step 5.1: documents built in Rust. See FIX-PLAN.md, section 7, "5.1 Documents in Rust".
//!
//! Every test asks for a document the way the window does: the `document_get` command with
//! the kind, the record and the PC's `utc_offset_minutes` (+180 here). The shop is English,
//! "Test Shop", header "Welcome", footer "Thank you", unless a test says otherwise.
//!
//! Where a test leaves the clock running, a time such as "23/11/2026 15:54" is worked out
//! here, on its own, from the time the sale or drawer stored plus the 180 minutes the window
//! sends.

mod common;

use chrono::{DateTime, Duration, Utc};
use common::Shop;
use serde_json::{Value, json};
use uuid::Uuid;

const OFFSET: i64 = 180;

// A stored UTC time like "2026-11-23T12:54:10.123456Z" as the shop's local "23/11/2026 15:54".
fn local(utc: &Value) -> String {
    let utc = DateTime::parse_from_rfc3339(utc.as_str().expect("a stored time as text"))
        .expect("an RFC 3339 time");
    (utc + Duration::minutes(OFFSET))
        .format("%d/%m/%Y %H:%M")
        .to_string()
}

// The standard English shop of this file, owner logged in.
fn english_shop() -> Shop {
    let mut shop = Shop::new();
    shop.call(
        "settings_save",
        json!({"values": {
            "shop_name": "Test Shop",
            "language": "en",
            "receipt_header": "Welcome",
            "receipt_footer": "Thank you",
        }}),
    )
    .expect("settings_save");
    shop
}

// The document the window gets for one receipt.
fn receipt_doc(shop: &mut Shop, sale: &Value) -> Value {
    shop.call(
        "document_get",
        json!({"kind": "receipt", "id": sale["id"], "utc_offset_minutes": OFFSET}),
    )
    .expect("document_get receipt")
}

// Every Row line as (label, value, bold), in order. Text, rules and gaps are left out.
fn rows(doc: &Value) -> Vec<(String, String, bool)> {
    doc["lines"]
        .as_array()
        .expect("a document has lines")
        .iter()
        .filter(|line| line["type"] == "row")
        .map(|line| {
            (
                line["label"].as_str().expect("row label").to_owned(),
                line["value"].as_str().expect("row value").to_owned(),
                line["bold"].as_bool().expect("row bold"),
            )
        })
        .collect()
}

// One expected row, as `rows` returns it.
fn row(label: &str, value: &str, bold: bool) -> (String, String, bool) {
    (label.to_owned(), value.to_owned(), bold)
}

// 1. The receipt for sale #4, sold by the cashier: every line, in order, in the wire shape.
#[test]
fn the_receipt_for_sale_4_lists_every_line_in_order() {
    let mut shop = english_shop();
    shop.add_cashier("cashier");
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    shop.open_drawer("500.00");
    for _ in 0..3 {
        shop.sell(&[(soap, 1, "4000.00")], "4000.00", "cash", None); // #1 #2 #3
    }
    shop.login("cashier", "password2");
    let sold = shop.sell_cash(&[(soap, 1, "4000.00")], "4000.00", "5000.01"); // #4
    let sale = &sold["sale"];
    assert_eq!(sale["order_number"], 4);

    let doc = receipt_doc(&mut shop, sale);

    assert_eq!(
        doc,
        json!({"lines": [
            {"type": "text", "text": "Test Shop", "align": "center", "size": "large", "bold": true},
            {"type": "text", "text": "Welcome", "align": "center", "size": "normal", "bold": false},
            {"type": "row", "label": "Order", "value": "#4", "bold": false},
            {"type": "row", "label": "Date", "value": local(&sale["occurred_at"]), "bold": false},
            {"type": "row", "label": "Cashier", "value": "cashier", "bold": false},
            {"type": "rule"},
            {"type": "row", "label": "Soap (Bar) × 1", "value": "4,000.00", "bold": false},
            {"type": "rule"},
            {"type": "row", "label": "Total", "value": "4,000.00", "bold": true},
            {"type": "row", "label": "Cash received", "value": "5,000.01", "bold": false},
            {"type": "row", "label": "Change", "value": "1,000.01", "bold": false},
            {"type": "rule"},
            {"type": "text", "text": "Thank you", "align": "center", "size": "normal", "bold": false},
        ]})
    );
}

// 2. The same sale in an Arabic shop: Arabic labels, the same numbers.
#[test]
fn the_same_receipt_in_an_arabic_shop_has_arabic_labels_and_the_same_numbers() {
    let mut shop = Shop::new(); // the standard test shop is Arabic
    shop.call(
        "settings_save",
        json!({"values": {
            "shop_name": "Test Shop",
            "receipt_header": "Welcome",
            "receipt_footer": "Thank you",
        }}),
    )
    .expect("settings_save");
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    shop.open_drawer("500.00");
    let sold = shop.sell_cash(&[(soap, 1, "4000.00")], "4000.00", "5000.01");

    let doc = receipt_doc(&mut shop, &sold["sale"]);

    let rows = rows(&doc);
    // Order, Date, Cashier, the item, then Total, Cash received, Change.
    assert_eq!(rows.len(), 7);
    assert_eq!(
        rows[4..],
        [
            row("المجموع", "4,000.00", true),
            row("المبلغ المستلم", "5,000.01", false),
            row("الباقي", "1,000.01", false),
        ]
    );
    assert_eq!(rows[3], row("Soap (Bar) × 1", "4,000.00", false));
    // Every other label is real Arabic: no English letter is left in it.
    for (label, _, _) in rows.iter().filter(|(label, ..)| label != "Soap (Bar) × 1") {
        assert!(
            !label.chars().any(|c| c.is_ascii_alphabetic()),
            "English left in the Arabic label {label:?}"
        );
    }
}

// 3. A pay-later sale for محمد: paid 0.00 and owed 2,500.00, with no cash rows.
#[test]
fn a_pay_later_receipt_shows_what_is_owed_and_no_cash_rows() {
    let mut shop = english_shop();
    shop.call("settings_save", json!({"values": {"paper_width": "58"}}))
        .expect("save paper width");
    let test_input = json!({"kind": "test", "utc_offset_minutes": OFFSET});
    let before = (Utc::now() + Duration::minutes(OFFSET))
        .format("%d/%m/%Y %H:%M")
        .to_string();
    let test_doc = shop.call("document_get", test_input.clone());
    let after = (Utc::now() + Duration::minutes(OFFSET))
        .format("%d/%m/%Y %H:%M")
        .to_string();
    let printed = shop.call("print_document", test_input);
    assert!(
        [before, after].into_iter().any(|at| test_doc.as_ref().is_ok_and(|doc| *doc == json!({"lines": [
            {"type": "text", "text": "Test Shop", "align": "center", "size": "large", "bold": true},
            {"type": "text", "text": "Test print", "align": "center", "size": "normal", "bold": true},
            {"type": "row", "label": "Date", "value": at, "bold": false},
            {"type": "row", "label": "Paper width", "value": "58 mm", "bold": false},
        ]}))) && printed == Ok(json!({"printed": true})),
        "test document: {test_doc:?}; fake printer reply: {printed:?}",
    );

    let water = shop.product("Water", &[("Bottle", "2500.00")])[0];
    shop.open_drawer("500.00");
    let sold = shop.sell(&[(water, 1, "2500.00")], "0.00", "cash", Some("محمد"));

    let doc = receipt_doc(&mut shop, &sold["sale"]);

    let rows = rows(&doc);
    // Order, Date, Cashier, the item, then Total and the two payment rows.
    assert_eq!(rows.len(), 7);
    assert_eq!(
        rows[4..],
        [
            row("Total", "2,500.00", true),
            row("Paid", "0.00", false),
            row("Owed by محمد", "2,500.00", false),
        ]
    );
}

// 4. The close-out: start 50,000.00 + cash sales 21,250.25 + cash debt payments 1,250.25
//    + cash in 20,000.00 - cash out 15,000.00 = should have 77,500.50; counted 76,500.50.
#[test]
fn the_close_out_shows_the_sums_the_difference_and_who_opened_and_closed_it() {
    let mut shop = english_shop();
    shop.add_cashier("cashier");
    let cake = shop.product("Cake", &[("Whole", "21250.25")])[0];
    let drawer = shop.open_drawer("50000.00"); // opened by the owner
    shop.sell(&[(cake, 1, "21250.25")], "21250.25", "cash", None);
    let sara = shop.debt("Sara", "5000.00");
    shop.receive(
        sara["debt"]["id"].as_i64().expect("debt id"),
        "1250.25",
        "cash",
    );
    for (kind, amount, reason) in [
        ("cash_in", "20000.00", "Top-up"),
        ("cash_out", "15000.00", "Supplier"),
    ] {
        shop.call(
            "cash_movement_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "session": drawer,
                "kind": kind,
                "amount": amount,
                "reason": reason,
            }),
        )
        .expect("cash_movement_create");
    }
    shop.login("cashier", "password2"); // closed by the cashier
    let closed = shop
        .call(
            "register_close",
            json!({"id": drawer, "counted_total": "76500.50"}),
        )
        .expect("register_close");
    let session = &closed["session"];

    let doc = shop
        .call(
            "document_get",
            json!({"kind": "closeout", "id": drawer, "utc_offset_minutes": OFFSET}),
        )
        .expect("document_get closeout");

    let lines = doc["lines"].as_array().expect("lines");
    assert_eq!(
        lines[0],
        json!({"type": "text", "text": "Test Shop", "align": "center", "size": "large", "bold": true})
    );
    assert_eq!(
        rows(&doc),
        [
            row("Opened", &local(&session["opened_at"]), false),
            row("Opened by", "owner", false),
            row("Closed", &local(&session["closed_at"]), false),
            row("Closed by", "cashier", false),
            row("Start", "50,000.00", false),
            row("Cash sales", "21,250.25", false),
            row("Cash debt payments", "1,250.25", false),
            row("Cash in", "20,000.00", false),
            row("Cash out", "15,000.00", false),
            row("Should have", "77,500.50", false),
            row("Counted", "76,500.50", false),
            row("Difference", "-1,000.00", true),
        ]
    );
}

// 5. A customer statement: two debts and two payments, in time order, then what is owed now.
#[test]
fn the_statement_lists_every_debt_and_payment_then_what_the_customer_owes_now() {
    let mut shop = english_shop();
    shop.open_drawer("500.00");
    let first = shop.debt("أحمد", "1000.00");
    let second = shop.debt("أحمد", "2500.50");
    shop.receive(
        first["debt"]["id"].as_i64().expect("debt id"),
        "400.25",
        "cash",
    );
    shop.receive(
        second["debt"]["id"].as_i64().expect("debt id"),
        "100.00",
        "card",
    );
    // The times the shop stored for the four entries, oldest first.
    let ledger = shop
        .call("customer_ledger", json!({"customer": "أحمد"}))
        .expect("customer_ledger");
    let at: Vec<String> = ledger["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .map(|entry| local(&entry["occurred_at"]))
        .collect();
    assert_eq!(at.len(), 4);

    let doc = shop
        .call(
            "document_get",
            json!({"kind": "statement", "customer": "أحمد", "utc_offset_minutes": OFFSET}),
        )
        .expect("document_get statement");

    // 1,000.00 - 400.25 + 2,500.50 - 100.00 = 3,000.25
    assert_eq!(
        rows(&doc),
        [
            row("Customer", "أحمد", false),
            row(&format!("{} Debt", at[0]), "1,000.00", false),
            row(&format!("{} Debt", at[1]), "2,500.50", false),
            row(&format!("{} Payment", at[2]), "400.25", false),
            row(&format!("{} Payment", at[3]), "100.00", false),
            row("Owes now", "3,000.25", true),
        ]
    );
}

// 6. The report for the 1.2 example day: cash, card, pay later and collected from debts.
#[test]
fn the_report_shows_the_split_and_what_was_collected_from_debts() {
    let mut shop = english_shop();
    // Frozen, so "today" cannot change between the sales and the report.
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    let water = shop.product("Water", &[("Bottle", "2500.00")])[0];
    shop.open_drawer("500.00");
    shop.sell(&[(soap, 1, "4000.00")], "4000.00", "cash", None); // A
    shop.sell(&[(soap, 1, "4000.00")], "4000.00", "card", None); // B
    shop.sell(&[(water, 1, "2500.00")], "0.00", "cash", Some("محمد")); // C
    shop.sell(&[(soap, 1, "4000.00")], "1250.25", "cash", Some("Sara")); // D
    let sold = shop.sell(&[(soap, 1, "4000.00")], "4000.00", "cash", None); // E
    shop.cancel(&json!(sold["sale"]["id"]))
        .expect("cancel sale E");
    let debts = shop.call("debts_list", json!({})).expect("debts_list");
    let sara = debts
        .as_array()
        .expect("debts")
        .iter()
        .find(|debt| debt["customer_name"] == "Sara")
        .expect("Sara's debt");
    shop.receive(sara["id"].as_i64().expect("debt id"), "250.25", "cash");

    let doc = shop
        .call(
            "document_get",
            json!({"kind": "report", "preset": "today", "utc_offset_minutes": OFFSET}),
        )
        .expect("document_get report");

    // Gross includes sale E. The return section accounts for its refund.
    assert_eq!(
        rows(&doc),
        [
            row("Total sales", "18,500.00", true),
            row("Orders", "5", false),
            row("Average order", "3,700.00", false),
            row("Cash", "9,250.25", false),
            row("Card", "4,000.00", false),
            row("Pay later", "5,249.75", false),
            row("Collected from debts", "250.25", false),
            row("Returns", "1", false),
            row("Returned value", "4,000.00", false),
            row("Debt reduction", "0.00", false),
            row("Cash refunds", "4,000.00", false),
            row("Card refunds", "0.00", false),
            row("Cancelled orders", "1 (4,000.00)", false),
            row("Net sales", "14,500.00", true),
            row("Soap (Bar) × 3", "12,000.00", false),
            row("Water (Bottle) × 1", "2,500.00", false),
        ]
    );

    let custom = shop.call(
        "document_get",
        json!({"kind": "report", "from_date": "2026-11-23", "to_date": "2026-11-24", "utc_offset_minutes": OFFSET}),
    ).expect("document_get custom report");
    assert_eq!(
        custom["lines"][3],
        json!({
            "type": "text", "text": "From 23/11/2026 to 24/11/2026",
            "align": "center", "size": "normal", "bold": false,
        })
    );
}
