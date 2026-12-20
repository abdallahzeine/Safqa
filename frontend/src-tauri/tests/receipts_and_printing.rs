//! Receipts, close-outs, statements, printed reports, and thermal printing.

mod common;

use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Duration, Utc};
use common::{OWNER, OWNER_PASSWORD, Shop, sale_input};
use rusqlite::Connection;
use safqa::printer::FakeFailure;
use serde_json::{Value, json};
use std::time::{Duration as StdDuration, Instant};
use uuid::Uuid;

fn setting_value(settings: &Value, key: &str) -> Option<String> {
    settings
        .as_array()
        .expect("settings array")
        .iter()
        .find(|s| s["key"].as_str() == Some(key))
        .and_then(|s| s["value"].as_str())
        .map(str::to_owned)
}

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

const OFFSET: i64 = 180;

fn local(utc: &Value) -> String {
    let utc = DateTime::parse_from_rfc3339(utc.as_str().expect("a stored time as text"))
        .expect("an RFC 3339 time");
    (utc + Duration::minutes(OFFSET))
        .format("%d/%m/%Y %H:%M")
        .to_string()
}

// A total-type line's value: the amount and the shop's currency. The test shops are in SYP, which
// an English document names "SYP" and an Arabic one "ل.س", with the number isolated and a
// right-to-left mark in front (see `money_with_currency`).
macro_rules! syp_en {
    ($amount:literal) => {
        concat!($amount, " SYP")
    };
}

macro_rules! syp_ar {
    ($amount:literal) => {
        concat!("\u{200F}\u{2066}", $amount, "\u{2069} ل.س")
    };
}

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

fn save(shop: &mut Shop, values: Value) {
    shop.call("settings_save", json!({ "values": values }))
        .expect("settings_save");
}

fn doc(shop: &mut Shop, input: Value) -> Value {
    shop.call("document_get", input).expect("document_get")
}

fn receipt_doc(shop: &mut Shop, sale: &Value) -> Value {
    doc(shop, json!({"kind": "receipt", "id": sale["id"]}))
}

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

fn row_tuple(label: &str, value: &str, bold: bool) -> (String, String, bool) {
    (label.to_owned(), value.to_owned(), bold)
}

fn text_line(value: &str) -> Value {
    json!({"type": "text", "text": value, "align": "center", "size": "normal", "bold": false})
}

fn item_line(value: &str) -> Value {
    json!({"type": "text", "text": value, "align": "start", "size": "normal", "bold": false})
}

fn title_line(value: &str) -> Value {
    json!({"type": "text", "text": value, "align": "center", "size": "normal", "bold": true})
}

fn shop_name_line(value: &str) -> Value {
    json!({"type": "text", "text": value, "align": "center", "size": "large", "bold": true})
}

fn row_line(label: &str, value: &str) -> Value {
    json!({"type": "row", "label": label, "value": value, "bold": false})
}

fn bold_row_line(label: &str, value: &str) -> Value {
    json!({"type": "row", "label": label, "value": value, "bold": true})
}

fn rule_line() -> Value {
    json!({"type": "rule"})
}

fn lines(doc: &Value) -> Vec<Value> {
    doc["lines"].as_array().expect("lines").clone()
}

fn find_row<'a>(doc: &'a Value, label: &str) -> Option<&'a str> {
    doc["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .find(|line| line["type"] == "row" && line["label"] == label)
        .map(|line| line["value"].as_str().expect("row value"))
}

fn shop_with_one_sale() -> (Shop, Value) {
    let mut shop = Shop::new();
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    shop.open_drawer("500.00");
    let sold = shop.sell(&[(soap, 1, "4000.00")], "4000.00", "cash", None)["sale"].clone();
    (shop, sold["id"].clone())
}

fn print_receipt(shop: &mut Shop, id: &Value) -> Result<Value, String> {
    shop.call("print_document", json!({"kind": "receipt", "id": id}))
}

#[test]
fn an_english_cash_receipt_lists_every_line_in_order() {
    let mut shop = english_shop();
    shop.add_cashier("cashier");
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    shop.open_drawer("500.00");
    shop.login("cashier", "password2");
    let sold = shop.sell_cash(&[(soap, 1, "4000.00")], "4000.00", "5000.01");
    let sale = &sold["sale"];

    let receipt = receipt_doc(&mut shop, sale);

    assert_eq!(
        receipt,
        json!({"lines": [
            {"type": "text", "text": "Test Shop", "align": "center", "size": "large", "bold": true},
            {"type": "text", "text": "Welcome", "align": "center", "size": "normal", "bold": false},
            {"type": "row", "label": "Order", "value": "#1", "bold": false},
            {"type": "row", "label": "Date", "value": local(&sale["occurred_at"]), "bold": false},
            {"type": "row", "label": "Cashier", "value": "cashier", "bold": false},
            {"type": "rule"},
            {"type": "text", "text": "Soap (Bar)", "align": "start", "size": "normal", "bold": false},
            {"type": "row", "label": "1 × 4,000.00", "value": "4,000.00", "bold": false},
            {"type": "rule"},
            {"type": "row", "label": "Total", "value": syp_en!("4,000.00"), "bold": true},
            {"type": "row", "label": "Paid in cash", "value": syp_en!("4,000.00"), "bold": false},
            {"type": "row", "label": "Cash received", "value": syp_en!("5,000.01"), "bold": false},
            {"type": "row", "label": "Change", "value": syp_en!("1,000.01"), "bold": false},
            {"type": "rule"},
            {"type": "text", "text": "Thank you", "align": "center", "size": "normal", "bold": false},
        ]})
    );
}

#[test]
fn the_same_receipt_in_an_arabic_shop_has_arabic_labels_and_the_same_numbers() {
    let mut shop = Shop::new();
    save(
        &mut shop,
        json!({
            "shop_name": "Test Shop",
            "receipt_header": "Welcome",
            "receipt_footer": "Thank you",
        }),
    );
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    shop.open_drawer("500.00");
    let sold = shop.sell_cash(&[(soap, 1, "4000.00")], "4000.00", "5000.01");

    let receipt = receipt_doc(&mut shop, &sold["sale"]);

    let rows = rows(&receipt);
    assert_eq!(rows.len(), 8);
    assert_eq!(
        rows[4..],
        [
            row_tuple("المجموع", syp_ar!("4,000.00"), true),
            row_tuple("مدفوع نقداً", syp_ar!("4,000.00"), false),
            row_tuple("المبلغ المستلم", syp_ar!("5,000.01"), false),
            row_tuple("الباقي", syp_ar!("1,000.01"), false),
        ]
    );
    assert_eq!(rows[3], row_tuple("1 × 4,000.00", "4,000.00", false));
    for (label, _, _) in &rows {
        assert!(
            !label.chars().any(|c| c.is_ascii_alphabetic()),
            "English left in the Arabic label {label:?}"
        );
    }
}

#[test]
fn the_payment_part_names_the_method_cash_received_change_and_what_is_owed() {
    let mut shop = english_shop();
    let soap = shop.product("Soap", &[("Bar", "4.00")])[0];
    shop.open_drawer("10.00");
    let payment_rows = |shop: &mut Shop, sale: &Value| -> Vec<Value> {
        let lines = lines(&doc(shop, json!({"kind": "receipt", "id": sale["sale"]["id"]})));
        let total = lines
            .iter()
            .position(|line| line["label"] == "Total")
            .expect("total");
        lines[total + 1..lines.len() - 2].to_vec()
    };

    let cash = shop.sell_cash(&[(soap, 2, "4.00")], "8.00", "10.00");
    assert_eq!(
        payment_rows(&mut shop, &cash),
        [
            row_line("Paid in cash", syp_en!("8.00")),
            row_line("Cash received", syp_en!("10.00")),
            row_line("Change", syp_en!("2.00")),
        ]
    );

    let mut deposit = sale_input(
        &Uuid::new_v4().to_string(),
        &[(soap, 1, "4.00")],
        "1.00",
        "cash",
        Some("Sara"),
    );
    deposit["cash_received"] = json!("5.00");
    let deposit = shop.call("sale_create", deposit).expect("sale_create");
    assert_eq!(
        payment_rows(&mut shop, &deposit),
        [
            row_line("Paid in cash", syp_en!("1.00")),
            row_line("Cash received", syp_en!("5.00")),
            row_line("Change", syp_en!("4.00")),
            row_line("Owed by Sara", syp_en!("3.00")),
        ]
    );

    let later = shop.sell(&[(soap, 1, "4.00")], "0.00", "cash", Some("محمد"));
    assert_eq!(
        payment_rows(&mut shop, &later),
        [row_line("Owed by محمد", syp_en!("4.00"))]
    );

    let card = shop.sell(&[(soap, 1, "4.00")], "4.00", "card", None);
    assert_eq!(
        payment_rows(&mut shop, &card),
        [row_line("Paid by card", syp_en!("4.00"))]
    );
}

// A part payment in cash where the cashier typed no cash handed over (exact money): nothing is made up.
#[test]
fn a_part_cash_sale_with_no_cash_received_prints_no_cash_received_or_change() {
    let mut shop = english_shop();
    let soap = shop.product("Soap", &[("Bar", "4.00")])[0];
    shop.open_drawer("10.00");

    let deposit = shop.sell(&[(soap, 1, "4.00")], "1.00", "cash", Some("Sara"));

    assert_eq!(deposit["sale"]["change"], Value::Null);
    let receipt = lines(&doc(&mut shop, json!({"kind": "receipt", "id": deposit["sale"]["id"]})));
    let total = receipt
        .iter()
        .position(|line| line["label"] == "Total")
        .expect("total");
    assert_eq!(
        receipt[total + 1..receipt.len() - 2].to_vec(),
        [
            row_line("Paid in cash", syp_en!("1.00")),
            row_line("Owed by Sara", syp_en!("3.00")),
        ]
    );
    // The drawer counts the 1.00 kept, as it does when cash was handed over.
    assert_eq!(
        shop.call("register_current", json!({})).expect("drawer")["summary"]["expected"],
        "11.00"
    );
}

#[test]
fn reprints_and_return_receipts_keep_the_texts_saved_when_they_were_made() {
    let mut shop = english_shop();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    shop.add_cashier("cashier");
    let ali = shop
        .call("customer_create", json!({"name": "Ali", "phone": "0791"}))
        .expect("customer_create");
    let soap = shop.product("Soap", &[("Bar", "3.00")])[0];
    shop.login("cashier", "password2");
    let mut input = sale_input(
        &Uuid::new_v4().to_string(),
        &[(soap, 2, "3.00")],
        "2.00",
        "card",
        None,
    );
    input["customer_id"] = ali["id"].clone();
    let sold = shop.call("sale_create", input).expect("sale_create");
    let sale = sold["sale"].clone();
    shop.login(OWNER, OWNER_PASSWORD);

    save(
        &mut shop,
        json!({"shop_name": "Second Shop", "receipt_header": "Hello", "receipt_footer": "Bye"}),
    );
    shop.call(
        "customer_update",
        json!({"id": ali["id"], "name": "Ali Hassan", "phone": "0799", "credit_limit": null}),
    )
    .expect("customer_update");
    shop.freeze_clock("2026-11-22T11:00:00.000000Z");
    let returned = shop
        .call(
            "sale_return",
            json!({
                "client_reference": Uuid::new_v4().to_string(), "id": sale["id"],
                "lines": [{"item_id": sale["items"][0]["id"], "quantity": 1}],
                "reason": "Broken",
            }),
        )
        .expect("sale_return");

    save(
        &mut shop,
        json!({"shop_name": "Third Shop", "receipt_header": "Hi", "receipt_footer": "Later"}),
    );
    shop.call(
        "customer_update",
        json!({"id": ali["id"], "name": "Ali H.", "phone": "", "credit_limit": null}),
    )
    .expect("customer_update");

    assert_eq!(
        lines(&doc(&mut shop, json!({"kind": "receipt", "id": sale["id"]}))),
        [
            shop_name_line("Test Shop"),
            text_line("Welcome"),
            row_line("Order", "#1"),
            row_line("Date", "22/11/2026 13:00"),
            row_line("Cashier", "cashier"),
            rule_line(),
            item_line("Soap (Bar)"),
            row_line("2 × 3.00", "6.00"),
            rule_line(),
            bold_row_line("Total", syp_en!("6.00")),
            row_line("Paid by card", syp_en!("2.00")),
            row_line("Owed by Ali · 0791", syp_en!("4.00")),
            rule_line(),
            text_line("Thank you"),
        ]
    );
    assert_eq!(
        lines(&doc(
            &mut shop,
            json!({"kind": "return_receipt", "id": returned["return_entry"]["id"]})
        )),
        [
            shop_name_line("Second Shop"),
            text_line("Hello"),
            title_line("Return receipt"),
            row_line("Order", "#1"),
            row_line("Date", "22/11/2026 14:00"),
            row_line("Cashier", "owner"),
            row_line("Customer", "Ali Hassan · 0799"),
            text_line("Broken"),
            rule_line(),
            item_line("Soap (Bar)"),
            row_line("1 × 3.00", "3.00"),
            rule_line(),
            bold_row_line("Returned value", syp_en!("3.00")),
            row_line("Debt reduction", syp_en!("3.00")),
            rule_line(),
            text_line("Bye"),
        ]
    );
    let statement = doc(&mut shop, json!({"kind": "statement", "customer_id": ali["id"]}));
    assert_eq!(statement["lines"][0], shop_name_line("Third Shop"));
    assert_eq!(find_row(&statement, "Customer"), Some("Ali H."));
}

#[test]
fn an_older_sale_without_saved_texts_prints_with_current_values() {
    let mut shop = english_shop();
    let soap = shop.product("Soap", &[("Bar", "3.00")])[0];
    let sold = shop.sell(&[(soap, 1, "3.00")], "0.00", "cash", Some("Sara"));
    let saved: i64 = Connection::open(&shop.paths.database)
        .expect("open the test shop")
        .query_row("SELECT count(*) FROM sale_receipt_texts", [], |row| {
            row.get(0)
        })
        .expect("count saved texts");
    assert_eq!(saved, 1);
    Connection::open(&shop.paths.database)
        .expect("open the test shop")
        .execute("DELETE FROM sale_receipt_texts", [])
        .expect("forget the saved texts");
    save(&mut shop, json!({"shop_name": "Renamed"}));

    let receipt = doc(&mut shop, json!({"kind": "receipt", "id": sold["sale"]["id"]}));
    assert_eq!(receipt["lines"][0], shop_name_line("Renamed"));
    assert_eq!(find_row(&receipt, "Cashier"), Some("owner"));
    assert_eq!(find_row(&receipt, "Owed by Sara"), Some(syp_en!("3.00")));
}

#[test]
fn the_close_out_shows_the_sums_the_difference_and_who_opened_and_closed_it() {
    let mut shop = english_shop();
    shop.add_cashier("cashier");
    let cake = shop.product("Cake", &[("Whole", "21250.25")])[0];
    let drawer = shop.open_drawer("50000.00");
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
    shop.login("cashier", "password2");
    let closed = shop
        .call(
            "register_close",
            json!({"id": drawer, "counted_total": "76500.50"}),
        )
        .expect("register_close");
    let session = &closed["session"];

    let closeout = doc(&mut shop, json!({"kind": "closeout", "id": drawer}));

    let lines = closeout["lines"].as_array().expect("lines");
    assert_eq!(lines[0], shop_name_line("Test Shop"));
    assert_eq!(
        rows(&closeout),
        [
            row_tuple("Opened", &local(&session["opened_at"]), false),
            row_tuple("Opened by", "owner", false),
            row_tuple("Closed", &local(&session["closed_at"]), false),
            row_tuple("Closed by", "cashier", false),
            row_tuple("Start", syp_en!("50,000.00"), false),
            row_tuple("Cash sales", syp_en!("21,250.25"), false),
            row_tuple("Cash debt payments", syp_en!("1,250.25"), false),
            row_tuple("Cash in", syp_en!("20,000.00"), false),
            row_tuple("Cash out", syp_en!("15,000.00"), false),
            row_tuple("Should have", syp_en!("77,500.50"), false),
            row_tuple("Counted", syp_en!("76,500.50"), false),
            row_tuple("Difference", syp_en!("-1,000.00"), true),
        ]
    );
}

#[test]
fn the_close_out_of_a_drawer_still_open_says_so_and_has_no_closing_count_or_difference() {
    let mut shop = english_shop();
    let cake = shop.product("Cake", &[("Whole", "21250.25")])[0];
    let drawer = shop.open_drawer("50000.00");
    shop.sell(&[(cake, 1, "21250.25")], "21250.25", "cash", None);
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
    let current = shop
        .call("register_current", json!({"blind": false}))
        .expect("register_current");
    let opened_at = local(&current["session"]["opened_at"]);

    let open = doc(&mut shop, json!({"kind": "closeout", "id": drawer}));

    // The title says the shift is still open, so the page cannot be taken for a final report.
    assert!(
        lines(&open).contains(&title_line("Drawer report, still open")),
        "{}",
        doc_text(&open)
    );
    assert!(!lines(&open).contains(&title_line("Drawer close-out")));
    assert_eq!(
        rows(&open),
        [
            row_tuple("Opened", &opened_at, false),
            row_tuple("Opened by", "owner", false),
            row_tuple("Start", syp_en!("50,000.00"), false),
            row_tuple("Cash sales", syp_en!("21,250.25"), false),
            row_tuple("Cash debt payments", syp_en!("0.00"), false),
            row_tuple("Cash in", syp_en!("20,000.00"), false),
            row_tuple("Cash out", syp_en!("15,000.00"), false),
            row_tuple("Should have", syp_en!("76,250.25"), false),
        ]
    );

    // Closing the drawer gives back the closing title.
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "76250.25"}),
    )
    .expect("register_close");
    let closed = doc(&mut shop, json!({"kind": "closeout", "id": drawer}));
    assert!(lines(&closed).contains(&title_line("Drawer close-out")));
    assert!(!lines(&closed).contains(&title_line("Drawer report, still open")));
}

#[test]
fn an_arabic_close_out_of_a_drawer_still_open_says_so_in_arabic() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("50.00");

    let open = doc(&mut shop, json!({"kind": "closeout", "id": drawer}));

    assert!(
        lines(&open).contains(&title_line("تقرير الصندوق، ما زال مفتوحاً")),
        "{}",
        doc_text(&open)
    );
    assert!(!lines(&open).contains(&title_line("تقرير إغلاق الصندوق")));
    assert_eq!(find_row(&open, "المبلغ الافتتاحي"), Some(syp_ar!("50.00")));
    assert_eq!(find_row(&open, "المعدود"), None);
    assert_eq!(find_row(&open, "الفرق"), None);
}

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

    let statement = doc(&mut shop, json!({"kind": "statement", "customer": "أحمد"}));

    assert_eq!(
        rows(&statement),
        [
            row_tuple("Customer", "أحمد", false),
            row_tuple(&format!("{} Debt", at[0]), "1,000.00", false),
            row_tuple(&format!("{} Debt", at[1]), "2,500.50", false),
            row_tuple(&format!("{} Payment", at[2]), "400.25", false),
            row_tuple(&format!("{} Payment", at[3]), "100.00", false),
            row_tuple("Total debts", syp_en!("3,500.50"), false),
            row_tuple("Total paid", syp_en!("500.25"), false),
            row_tuple("Total returned", syp_en!("0.00"), false),
            row_tuple("Owes now", syp_en!("3,000.25"), true),
        ]
    );
}

#[test]
fn the_plain_text_statement_has_one_language_and_shop_time() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-05T21:30:00.000000Z");
    shop.debt("Ali", "5.00");
    let statement = shop
        .call("debt_statement", json!({"customer": "Ali"}))
        .expect("debt_statement");
    let text = statement["receipt"].as_str().expect("text");
    assert!(!text.contains("كشف"), "{text}");
    assert!(!text.contains("UTC"), "{text}");
    assert!(text.contains("2026-12-06 00:30"), "{text}");
}

#[test]
fn the_report_shows_the_split_and_what_was_collected_from_debts() {
    let mut shop = english_shop();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    let water = shop.product("Water", &[("Bottle", "2500.00")])[0];
    shop.open_drawer("500.00");
    shop.sell(&[(soap, 1, "4000.00")], "4000.00", "cash", None);
    shop.sell(&[(soap, 1, "4000.00")], "4000.00", "card", None);
    shop.sell(&[(water, 1, "2500.00")], "0.00", "cash", Some("محمد"));
    shop.sell(&[(soap, 1, "4000.00")], "1250.25", "cash", Some("Sara"));
    let sold = shop.sell(&[(soap, 1, "4000.00")], "4000.00", "cash", None);
    shop.cancel(&json!(sold["sale"]["id"]))
        .expect("cancel sale");
    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let sara = debts
        .as_array()
        .expect("debts")
        .iter()
        .find(|debt| debt["customer_name"] == "Sara")
        .expect("Sara's debt");
    shop.receive(sara["id"].as_i64().expect("debt id"), "250.25", "cash");

    let report = doc(&mut shop, json!({"kind": "report", "preset": "today"}));

    assert_eq!(
        rows(&report),
        [
            row_tuple("From", "22/11/2026", false),
            row_tuple("To", "22/11/2026", false),
            row_tuple("Printed", "22/11/2026 13:00", false),
            row_tuple("Total sales", syp_en!("14,500.00"), true),
            row_tuple("Orders", "4", false),
            row_tuple("Items sold", "4", false),
            row_tuple("Average order", syp_en!("3,625.00"), false),
            row_tuple("Cash", syp_en!("5,250.25"), false),
            row_tuple("Card", syp_en!("4,000.00"), false),
            row_tuple("Pay later", syp_en!("5,249.75"), false),
            row_tuple("Collected from debts", syp_en!("250.25"), false),
            row_tuple("Returns and cancellations", "0", false),
            row_tuple("Returned value", syp_en!("0.00"), false),
            row_tuple("Debt reduction", syp_en!("0.00"), false),
            row_tuple("Cash refunds", syp_en!("0.00"), false),
            row_tuple("Card refunds", syp_en!("0.00"), false),
            row_tuple("Orders made and cancelled in this period", "1 (4,000.00 SYP)", false),
            row_tuple("Net sales", syp_en!("14,500.00"), true),
            row_tuple("Manual debts", "0 (0.00 SYP)", false),
            row_tuple("Sales", "4 (14,500.00 SYP)", false),
            row_tuple("Cash taken", syp_en!("5,500.50"), false),
            row_tuple("Card taken", syp_en!("4,000.00"), false),
            row_tuple("Soap (Bar) × 3", "12,000.00", false),
            row_tuple("Water (Bottle) × 1", "2,500.00", false),
        ]
    );

    let custom = doc(
        &mut shop,
        json!({"kind": "report", "from_date": "2026-11-23", "to_date": "2026-11-24"}),
    );
    assert_eq!(custom["lines"][3], text_line("Custom range"));
    assert_eq!(custom["lines"][4], row_line("From", "23/11/2026"));
    assert_eq!(custom["lines"][5], row_line("To", "24/11/2026"));
}

#[test]
fn printing_a_receipt_uses_80mm_or_58mm_paper_width() {
    let (mut shop, id) = shop_with_one_sale();

    let reply = print_receipt(&mut shop, &id).expect("print_document 80mm");
    assert_eq!(reply, json!({"printed": true}));

    save(&mut shop, json!({"paper_width": "58"}));
    print_receipt(&mut shop, &id).expect("print_document 58mm");

    let jobs = shop.printer().jobs();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].width, 576);
    assert!(jobs[0].height > 0);
    assert_eq!(jobs[1].width, 384);
    assert!(jobs[1].height > 0);
}

#[test]
fn the_printer_name_setting_picks_the_printer_and_empty_means_the_default() {
    let (mut shop, id) = shop_with_one_sale();

    save(&mut shop, json!({"printer_name": "Receipt"}));
    print_receipt(&mut shop, &id).expect("print with a named printer");

    save(&mut shop, json!({"printer_name": ""}));
    print_receipt(&mut shop, &id).expect("print with the default printer");

    let printers: Vec<Option<String>> = shop
        .printer()
        .jobs()
        .into_iter()
        .map(|job| job.printer)
        .collect();
    assert_eq!(printers, vec![Some("Receipt".to_owned()), None]);
}

#[test]
fn a_missing_printer_gives_printer_missing_and_leaves_the_sale_untouched() {
    let (mut shop, id) = shop_with_one_sale();
    let sales_before = shop.rows("sales_list", json!({})).expect("sales_list");
    let drawer_before = shop
        .call("register_current", json!({}))
        .expect("register_current");
    shop.printer().fail_with(Some(FakeFailure::Missing));

    let (code, _) = shop.call_err("print_document", json!({"kind": "receipt", "id": id}));

    assert_eq!(code, "printer_missing");
    assert!(shop.printer().jobs().is_empty());
    assert_eq!(
        shop.rows("sales_list", json!({})).expect("sales_list"),
        sales_before
    );
    assert_eq!(
        shop.call("register_current", json!({}))
            .expect("register_current"),
        drawer_before
    );
}

#[test]
fn only_the_owner_can_check_printers_and_retry_a_failed_test_print() {
    let mut shop = english_shop();
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    let input = json!({"kind": "test"});
    assert_eq!(shop.call_err("printers_list", json!({})).0, "forbidden");
    assert_eq!(
        shop.call_err("document_get", input.clone()).0,
        "forbidden"
    );
    assert_eq!(
        shop.call_err("print_document", input.clone()).0,
        "forbidden"
    );

    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(shop.call("printers_list", json!({})).unwrap(), json!([]));
    save(&mut shop, json!({"paper_width": "58"}));
    let before = (Utc::now() + Duration::minutes(OFFSET))
        .format("%d/%m/%Y %H:%M")
        .to_string();
    let test_doc = shop.call("document_get", input.clone()).unwrap();
    let after = (Utc::now() + Duration::minutes(OFFSET))
        .format("%d/%m/%Y %H:%M")
        .to_string();
    assert!(
        [before, after].into_iter().any(|at| test_doc
            == json!({"lines": [
                shop_name_line("Test Shop"),
                title_line("Test print"),
                row_line("Date", &at),
                row_line("Paper width", "58 mm"),
            ]})),
        "unexpected test document: {test_doc}"
    );

    save(&mut shop, json!({"paper_width": "80"}));
    shop.printer().fail_with(Some(FakeFailure::Failed));
    assert_eq!(
        shop.call_err("print_document", input.clone()).0,
        "print_failed"
    );
    assert_eq!(shop.printer().jobs().len(), 0);
    shop.printer().fail_with(None);
    assert_eq!(
        shop.call("print_document", input).unwrap(),
        json!({"printed": true})
    );
    let jobs = shop.printer().jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].printer, None);
    assert_eq!(jobs[0].width, 576);
    assert_eq!(shop.rows("sales_list", json!({})).unwrap(), json!([]));
}

fn print_failures(shop: &mut Shop) -> Vec<(String, String)> {
    shop.call("failure_log_list", json!({}))
        .expect("failure_log_list")
        .as_array()
        .expect("a list")
        .iter()
        .filter(|entry| entry["kind"] == "print_failed")
        .map(|entry| {
            (
                entry["code"].as_str().expect("code").to_owned(),
                entry["detail"].as_str().expect("detail").to_owned(),
            )
        })
        .collect()
}

#[test]
fn an_offline_printer_gives_printer_offline_records_it_once_and_gets_no_job() {
    let (mut shop, id) = shop_with_one_sale();
    shop.printer().fail_with(Some(FakeFailure::Offline));

    let (code, _) = shop.call_err("print_document", json!({"kind": "receipt", "id": id}));

    assert_eq!(code, "printer_offline");
    assert!(shop.printer().jobs().is_empty());
    let failures = print_failures(&mut shop);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].0, "printer_offline");
}

#[test]
fn a_printer_out_of_paper_gives_printer_paper_out_and_records_it_once() {
    let (mut shop, id) = shop_with_one_sale();
    shop.printer().fail_with(Some(FakeFailure::PaperOut));

    let (code, _) = shop.call_err("print_document", json!({"kind": "receipt", "id": id}));

    assert_eq!(code, "printer_paper_out");
    assert!(shop.printer().jobs().is_empty());
    let failures = print_failures(&mut shop);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].0, "printer_paper_out");
}

#[test]
fn a_printer_that_never_returns_gives_printer_timeout_in_time_and_the_next_print_works_right_away()
{
    let (mut shop, id) = shop_with_one_sale();
    shop.set_print_limits(StdDuration::from_millis(200), StdDuration::from_millis(100));
    shop.printer().fail_with(Some(FakeFailure::Hang));

    let started = Instant::now();
    let (code, _) = shop.call_err("print_document", json!({"kind": "receipt", "id": id}));
    let waited = started.elapsed();

    assert_eq!(code, "printer_timeout");
    assert!(waited >= StdDuration::from_millis(200), "{waited:?}");
    assert!(waited < StdDuration::from_secs(5), "{waited:?}");
    assert!(shop.printer().jobs().is_empty());
    let failures = print_failures(&mut shop);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].0, "printer_timeout");

    shop.printer().fail_with(None);
    let started = Instant::now();
    assert_eq!(
        print_receipt(&mut shop, &id).expect("the second print"),
        json!({"printed": true})
    );
    assert!(started.elapsed() < StdDuration::from_secs(5));
    assert_eq!(shop.printer().jobs().len(), 1);
    assert_eq!(print_failures(&mut shop).len(), 1);
    shop.printer().release_hang();
    common::wait_for(|| shop.printer().stuck_calls() == 0);
    assert_eq!(shop.printer().jobs().len(), 1);
}

#[test]
fn a_stuck_print_that_comes_back_late_prints_nothing_and_logs_nothing_more() {
    let (mut shop, id) = shop_with_one_sale();
    shop.set_print_limits(StdDuration::from_millis(200), StdDuration::from_millis(100));
    shop.printer().fail_with(Some(FakeFailure::Hang));
    assert_eq!(
        shop.call_err("print_document", json!({"kind": "receipt", "id": id}))
            .0,
        "printer_timeout"
    );
    common::wait_for(|| shop.printer().stuck_calls() == 1);

    shop.printer().release_hang();
    common::wait_for(|| shop.printer().stuck_calls() == 0);

    assert!(shop.printer().jobs().is_empty());
    assert_eq!(print_failures(&mut shop).len(), 1);
}

#[test]
fn a_print_that_returns_before_the_limit_is_a_success_even_if_it_was_slow() {
    let (mut shop, id) = shop_with_one_sale();
    shop.set_print_limits(StdDuration::from_secs(20), StdDuration::from_secs(10));
    shop.printer().fail_with(Some(FakeFailure::Hang));
    let printer = shop.shared_printer();
    let release = std::thread::spawn(move || {
        common::wait_for(|| printer.stuck_calls() == 1);
        std::thread::sleep(StdDuration::from_millis(100));
        printer.release_hang();
    });

    assert_eq!(
        print_receipt(&mut shop, &id).expect("a slow print"),
        json!({"printed": true})
    );
    release.join().expect("the release thread");
    assert_eq!(shop.printer().jobs().len(), 1);
    assert!(print_failures(&mut shop).is_empty());
}

#[test]
fn a_working_printer_replies_printed_gets_one_job_and_logs_nothing() {
    let (mut shop, id) = shop_with_one_sale();

    assert_eq!(
        print_receipt(&mut shop, &id).expect("print_document"),
        json!({"printed": true})
    );

    assert_eq!(shop.printer().jobs().len(), 1);
    assert!(print_failures(&mut shop).is_empty());
}

#[test]
fn the_print_limits_survive_a_restart_of_the_shop() {
    let (mut shop, id) = shop_with_one_sale();
    shop.set_print_limits(StdDuration::from_millis(200), StdDuration::from_millis(100));
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    shop.printer().fail_with(Some(FakeFailure::Hang));

    let started = Instant::now();
    let (code, _) = shop.call_err("print_document", json!({"kind": "receipt", "id": id}));

    assert_eq!(code, "printer_timeout");
    assert!(started.elapsed() < StdDuration::from_secs(5));
    shop.printer().release_hang();
    common::wait_for(|| shop.printer().stuck_calls() == 0);
}

#[test]
fn missing_documents_give_not_found_and_print_nothing() {
    let (mut shop, _) = shop_with_one_sale();

    for kind in ["receipt", "return_receipt", "closeout"] {
        assert_eq!(
            shop.call_err("print_document", json!({"kind": kind, "id": 9999}))
                .0,
            "not_found",
            "{kind}"
        );
    }
    assert!(shop.printer().jobs().is_empty());
}

#[test]
fn a_receipt_that_failed_to_print_is_reprinted_without_a_second_sale() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    shop.open_drawer("500.00");
    let sold = shop.sell(&[(soap, 1, "4000.00")], "1500.00", "cash", Some("محمد"));
    let input = json!({"kind": "receipt", "id": sold["sale"]["id"]});
    let on_screen = json!({"lines": [
        {"type": "text", "text": "Test", "align": "center", "size": "large", "bold": true},
        {"type": "row", "label": "الطلب", "value": "#1", "bold": false},
        {"type": "row", "label": "التاريخ", "value": "22/11/2026 13:00", "bold": false},
        {"type": "row", "label": "الكاشير", "value": "owner", "bold": false},
        {"type": "rule"},
        {"type": "text", "text": "Soap (Bar)", "align": "start", "size": "normal", "bold": false},
        {"type": "row", "label": "1 × 4,000.00", "value": "4,000.00", "bold": false},
        {"type": "rule"},
        {"type": "row", "label": "المجموع", "value": syp_ar!("4,000.00"), "bold": true},
        {"type": "row", "label": "مدفوع نقداً", "value": syp_ar!("1,500.00"), "bold": false},
        {"type": "row", "label": "دين على محمد", "value": syp_ar!("2,500.00"), "bold": false},
        {"type": "rule"},
        {"type": "text", "text": "شكراً لكم", "align": "center", "size": "normal", "bold": false},
    ]});
    assert_eq!(shop.call("document_get", input.clone()).unwrap(), on_screen);

    shop.printer().fail_with(Some(FakeFailure::Failed));
    assert_eq!(
        shop.call_err("print_document", input.clone()).0,
        "print_failed"
    );
    assert!(shop.printer().jobs().is_empty());
    shop.printer().fail_with(None);
    assert_eq!(
        shop.call("print_document", input.clone()).unwrap(),
        json!({"printed": true})
    );

    shop.freeze_clock("2026-11-25T08:00:00.000000Z");
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let debts = shop.rows("debts_list", json!({})).unwrap();
    shop.receive(debts[0]["id"].as_i64().unwrap(), "500.00", "card");
    assert_eq!(shop.call("document_get", input.clone()).unwrap(), on_screen);
    shop.call("print_document", input).unwrap();

    let jobs = shop.printer().jobs();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].width, 576);
    assert!(jobs[0].bits.iter().any(|byte| *byte != 0));
    assert!(jobs[1] == jobs[0], "the reprint is not the same paper");
    let history = shop.rows("sales_list", json!({})).unwrap();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["id"], sold["sale"]["id"]);
    assert_eq!(history[0]["amount_paid"], "2000.00");
}

// By hand only: draws a small receipt and sends it through the real Windows printer to
// "Microsoft Print to PDF", which writes a file with no window. Run with:
//   cargo test --test receipts_and_printing -- --ignored manual_print_to_pdf --nocapture
#[cfg(windows)]
#[test]
#[ignore = "uses the real Windows printer path; run by hand"]
fn manual_print_to_pdf() {
    use safqa::{
        documents::{Align, Doc, Line, Size},
        printer::{JOB_WATCH_LIMIT, PrintRun, PrinterPort, WinPrinter},
        render::{Paper, render_doc},
    };

    const PDF_PRINTER: &str = "Microsoft Print to PDF";
    let printers = WinPrinter.list().expect("list the printers");
    println!("printers: {printers:?}");
    if !printers.iter().any(|printer| printer.name == PDF_PRINTER) {
        println!("{PDF_PRINTER} is not installed: skipped");
        return;
    }

    let folder = std::env::temp_dir().join("safqa-print");
    std::fs::create_dir_all(&folder).expect("print folder");
    let file = folder.join("receipt.pdf");
    let _ = std::fs::remove_file(&file);
    // SAFETY: this test is run alone (`--ignored manual_print_to_pdf`), so no other thread
    // reads the environment while it is changed.
    unsafe { std::env::set_var("SAFQA_PRINT_FILE", &file) };

    let text = |text: &str, align, size, bold| Line::Text {
        text: text.to_owned(),
        align,
        size,
        bold,
    };
    let row = |label: &str, value: &str, bold| Line::Row {
        label: label.to_owned(),
        value: value.to_owned(),
        bold,
    };
    let doc = Doc {
        lines: vec![
            text("متجر صفقة", Align::Center, Size::Large, true),
            text("أهلاً بكم", Align::Center, Size::Normal, false),
            row("الطلب", "#4", false),
            row("التاريخ", "24/11/2026 15:54", false),
            Line::Rule,
            row("صابون (قطعة) × 1", "4,000.00", false),
            Line::Rule,
            row("المجموع", "4,000.00", true),
            row("المبلغ المستلم", "5,000.01", false),
            row("الباقي", "1,000.01", false),
            Line::Rule,
            text("شكراً لكم", Align::Center, Size::Normal, false),
        ],
    };
    let image = render_doc(&doc, Paper::Mm80, true);
    WinPrinter
        .print(Some(PDF_PRINTER), &image, &PrintRun::new(JOB_WATCH_LIMIT))
        .expect("print to PDF");

    let mut size = 0;
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let now = std::fs::metadata(&file).map_or(0, |meta| meta.len());
        if now > 0 && now == size {
            break;
        }
        size = now;
    }
    println!("PDF written: {} ({size} bytes)", file.display());
    assert!(size > 0, "the PDF was not written");
}

// By hand only: builds the printouts from a fresh shop and sends each through the real Windows
// printer to "Microsoft Print to PDF", which writes a file with no window. Run with:
//   cargo test --test receipts_and_printing -- --ignored manual_print_all_documents_to_pdf --nocapture
#[cfg(windows)]
#[test]
#[ignore = "uses the real Windows printer path; run by hand"]
fn manual_print_all_documents_to_pdf() {
    use std::{collections::BTreeMap, fs, thread, time::Duration};

    use safqa::{
        auth_commands, document_read,
        documents::Doc,
        dto::{DocumentGet, DocumentKind, Id, SettingsSave},
        printer::{JOB_WATCH_LIMIT, PrintRun, PrinterPort, WinPrinter},
        render::{Paper, render_doc},
        settings,
        state::Store,
        time::{Preset, UtcMicros},
    };

    const PDF_PRINTER: &str = "Microsoft Print to PDF";

    let printers = WinPrinter.list().expect("list the printers");
    println!("printers: {printers:?}");
    assert!(
        printers.iter().any(|printer| printer.name == PDF_PRINTER),
        "{PDF_PRINTER} is not installed"
    );

    let folder = std::env::temp_dir().join("safqa-print");
    fs::create_dir_all(&folder).expect("print folder");

    let mut shop = Shop::new();
    shop.call(
        "settings_save",
        json!({"values": {
            "shop_name": "متجر صفقة",
            "language": "ar",
            "receipt_header": "أهلاً بكم",
            "receipt_footer": "شكراً لكم",
            "paper_width": "80",
            "printer_name": PDF_PRINTER,
        }}),
    )
    .expect("settings_save");

    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    let water = shop.product("Water", &[("Bottle", "2500.00")])[0];
    let tea = shop.product("Tea", &[("small", "7500.50")])[0];

    let drawer = shop.open_drawer("50000.00");

    let cash = shop.sell_cash(
        &[(soap, 1, "4000.00"), (water, 2, "2500.00")],
        "9000.00",
        "10000.00",
    );
    let cash_id = cash["sale"]["id"].as_i64().expect("cash sale id");
    assert_eq!(cash["sale"]["change"], "1000.00");

    let later = shop.sell(&[(water, 1, "2500.00")], "0.00", "cash", Some("محمد"));
    let later_id = later["sale"]["id"].as_i64().expect("pay-later sale id");

    shop.sell(&[(tea, 1, "7500.50")], "2500.00", "cash", Some("أحمد"));

    let manual = shop.debt("أحمد", "1500.00");
    let manual_id = manual["debt"]["id"].as_i64().expect("manual debt id");
    shop.receive(manual_id, "800.00", "cash");

    for (kind, amount, reason) in [
        ("cash_in", "20000.00", "إضافة نقدية"),
        ("cash_out", "15000.00", "شراء لوازم"),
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

    let closed = shop
        .call(
            "register_close",
            json!({"id": drawer, "counted_total": "66300.00"}),
        )
        .expect("register_close");
    assert_eq!(closed["summary"]["expected"], "67300.00");
    assert_eq!(closed["summary"]["difference"], "-1000.00");

    let paths = shop.paths.clone();
    shop.stop();
    let mut store = Store::startup(paths);
    let session = auth_commands::auth_login(
        &mut store,
        json!({"input": {"username": OWNER, "password": OWNER_PASSWORD}}),
    )
    .expect("owner login")
    .session_id;

    let document =
        |kind: DocumentKind, id: Option<i64>, customer: Option<&str>, preset: Option<Preset>| {
            let input = DocumentGet {
                customer_id: None,
                kind,
                id: id.map(|id| Id::new(id).expect("a valid id")),
                client_reference: None,
                customer: customer.map(str::to_owned),
                preset,
                from_date: None,
                to_date: None,
                cashier_id: None,
                shift_id: None,
            };
            document_read::document_with(&store, &session, &input, UtcMicros::now(), |_, _| Ok(()))
                .expect("build document")
                .0
        };

    let print_pdf = |doc: &Doc, rtl: bool, name: &str| {
        let file = folder.join(name);
        let _ = fs::remove_file(&file);
        // SAFETY: this ignored test is run alone (`--ignored manual_print_all_documents_to_pdf`),
        // so no other thread reads the environment while it is changed.
        unsafe { std::env::set_var("SAFQA_PRINT_FILE", &file) };
        let image = render_doc(doc, Paper::Mm80, rtl);
        WinPrinter
            .print(Some(PDF_PRINTER), &image, &PrintRun::new(JOB_WATCH_LIMIT))
            .expect("print to PDF");

        let mut size = 0;
        for _ in 0..80 {
            thread::sleep(Duration::from_millis(250));
            let now = fs::metadata(&file).map_or(0, |meta| meta.len());
            if now > 0 && now == size {
                break;
            }
            size = now;
        }
        assert!(size > 0, "{} was not written", file.display());
        assert!(
            fs::read(&file).expect("read PDF").starts_with(b"%PDF"),
            "{} is not a PDF",
            file.display()
        );
        println!("PDF written: {} ({size} bytes)", file.display());
    };

    let cash_receipt = document(DocumentKind::Receipt, Some(cash_id), None, None);
    print_pdf(&cash_receipt, true, "receipt-cash.pdf");
    let later_receipt = document(DocumentKind::Receipt, Some(later_id), None, None);
    print_pdf(&later_receipt, true, "receipt-later.pdf");
    let closeout = document(DocumentKind::Closeout, Some(drawer), None, None);
    print_pdf(&closeout, true, "closeout.pdf");
    let statement = document(DocumentKind::Statement, None, Some("أحمد"), None);
    print_pdf(&statement, true, "statement.pdf");
    let report = document(DocumentKind::Report, None, None, Some(Preset::Today));
    print_pdf(&report, true, "report.pdf");

    let values: BTreeMap<String, String> = [("language".to_owned(), "en".to_owned())]
        .into_iter()
        .collect();
    settings::save(&store, &session, &SettingsSave { values }).expect("switch to English");
    let cash_receipt_en = document(DocumentKind::Receipt, Some(cash_id), None, None);
    print_pdf(&cash_receipt_en, false, "receipt-cash-en.pdf");

    let names = [
        "receipt-cash.pdf",
        "receipt-later.pdf",
        "closeout.pdf",
        "statement.pdf",
        "report.pdf",
        "receipt-cash-en.pdf",
    ];
    for name in names {
        let size = fs::metadata(folder.join(name)).expect("PDF exists").len();
        assert!(size > 0, "{name} is empty");
        println!("{name}: {size} bytes");
    }
}

// docs/level-understanding.md — "Shop settings" & "The very first time the app opens" (Arabic and English shops)
#[test]
fn switching_language_between_arabic_and_english_updates_documents_and_fresh_english_shop_uses_english_defaults() {
    // 1. Fresh English shop via first-run setup.
    let mut en_shop = Shop::empty();
    en_shop
        .call(
            "setup_create",
            json!({
                "username": OWNER,
                "password": OWNER_PASSWORD,
                "shop_name": "Corner Deli",
                "language": "en",
                "currency": "USD",
            }),
        )
        .expect("english setup");
    en_shop.login(OWNER, OWNER_PASSWORD);
    let en_settings = en_shop.call("settings_get", json!({})).expect("en settings");
    assert_eq!(setting_value(&en_settings, "language").as_deref(), Some("en"));
    assert_eq!(setting_value(&en_settings, "currency").as_deref(), Some("USD"));
    assert_eq!(setting_value(&en_settings, "shop_name").as_deref(), Some("Corner Deli"));
    let item = en_shop.product("Juice", &[("Bottle", "3.00")])[0];
    let en_sale = en_shop.sell(&[(item, 1, "3.00")], "3.00", "card", None);
    let en_doc = doc_text(
        &en_shop
            .call("document_get", json!({"kind": "receipt", "id": en_sale["sale"]["id"]}))
            .expect("en receipt"),
    );
    assert!(en_doc.contains("Order"), "English receipt should have English labels:\n{en_doc}");
    assert!(en_doc.contains("Paid by card"), "English receipt missing card label:\n{en_doc}");

    // 2. Arabic shop switched to English changes generated documents and survives restart.
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "2.00")])[0];
    let sale = shop.sell(&[(tea, 1, "2.00")], "2.00", "card", None);

    let ar_doc = doc_text(
        &shop
            .call("document_get", json!({"kind": "receipt", "id": sale["sale"]["id"]}))
            .expect("ar receipt"),
    );
    assert!(ar_doc.contains("الطلب"), "Arabic receipt should have Arabic labels:\n{ar_doc}");

    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("switch to en");
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);

    let switched_doc = doc_text(
        &shop
            .call("document_get", json!({"kind": "receipt", "id": sale["sale"]["id"]}))
            .expect("switched receipt"),
    );
    assert!(switched_doc.contains("Order"), "Switched receipt should use English labels:\n{switched_doc}");
}

// Every (label, value) pair must be one row of the document: the figure sits on its own label's line.
fn assert_rows(doc: &Value, expected: &[(&str, &str)]) {
    for (label, value) in expected {
        assert_eq!(
            find_row(doc, label),
            Some(*value),
            "row {label:?} in:\n{}",
            doc_text(doc)
        );
    }
}

// ESSENTIALS-PLAN.md Phase 6 — "Printed reports are complete" & "Reports by cashier and by shift"
#[test]
fn printed_sales_report_shows_real_dates_all_figures_and_honors_cashier_and_shift_filters() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    shop.call(
        "settings_save",
        json!({"values": {"shop_name": "Harbor Cafe", "language": "en", "receipt_header": "Pier 4"}}),
    )
    .expect("settings");
    shop.add_cashier("maya");
    let maya_id = shop
        .call("users_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["username"] == "maya")
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let tea = shop.product("Tea", &[("Cup", "2.00")])[0];
    let zaid_id = shop
        .call("customer_create", json!({"name": "Zaid"}))
        .expect("zaid")["id"]
        .as_i64()
        .unwrap();

    // The owner sells 2.00 on card at 12:00 (09:00 UTC), before maya's shift opens.
    shop.sell(&[(tea, 1, "2.00")], "2.00", "card", None);

    // Maya opens her shift at 12:30; everything else happens at 12:45.
    shop.freeze_clock("2026-06-15T09:30:00.000000Z");
    shop.login("maya", "password2");
    let shift_id = shop.open_drawer("50.00");
    shop.freeze_clock("2026-06-15T09:45:00.000000Z");

    // Maya sells 12.00 cash and 10.00 pay-later, and collects 4.00 cash on the pay-later debt.
    let cash_sale = shop.sell(&[(tea, 6, "2.00")], "12.00", "cash", None);
    let tea_item = cash_sale["sale"]["items"][0]["id"].as_i64().unwrap();
    shop.call(
        "sale_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "lines": [{"variant": tea, "quantity": 5, "expected_unit_price": "2.00"}],
            "method": "cash",
            "amount_paid": "0.00",
            "customer_id": zaid_id,
        }),
    )
    .expect("pay later");
    let zaid_debt = shop.rows("debts_list", json!({})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    shop.receive(zaid_debt, "4.00", "cash");

    // The owner sells 8.00 on card and cancels it, adds a 6.00 manual debt, and returns 2.00 in cash
    // on maya's sale.
    shop.login(OWNER, OWNER_PASSWORD);
    let card_sale = shop.sell(&[(tea, 4, "2.00")], "8.00", "card", None);
    shop.call(
        "debt_create",
        json!({"client_reference": Uuid::new_v4().to_string(), "customer_id": zaid_id, "original_amount": "6.00"}),
    )
    .expect("manual debt");
    shop.call(
        "sale_return",
        json!({
            "id": cash_sale["sale"]["id"],
            "lines": [{"item_id": tea_item, "quantity": 1}],
            "reason": "Spilled",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return 2.00");
    shop.cancel(&card_sale["sale"]["id"]).expect("cancel 8.00 card");

    // The whole day: three orders (2.00 + 12.00 + 10.00 = 24.00), 12 cups sold and one returned
    // (2.00). The cancelled 8.00 sale is no order and no return: it is only a cancelled order.
    let full = doc(&mut shop, json!({"kind": "report", "preset": "today"}));
    let text = doc_text(&full);
    for expected in ["Harbor Cafe", "Pier 4", "maya", OWNER] {
        assert!(text.contains(expected), "report missing {expected:?}:\n{text}");
    }
    assert_rows(
        &full,
        &[
            ("From", "15/06/2026"),
            ("To", "15/06/2026"),
            ("Printed", "15/06/2026 12:45"),
            ("Total sales", syp_en!("24.00")),
            ("Orders", "3"),
            ("Items sold", "11"),
            ("Average order", syp_en!("8.00")),
            ("Cash", syp_en!("12.00")),
            ("Card", syp_en!("2.00")),
            ("Pay later", syp_en!("10.00")),
            ("Collected from debts", syp_en!("4.00")),
            ("Returns and cancellations", "1"),
            ("Returned value", syp_en!("2.00")),
            ("Debt reduction", syp_en!("0.00")),
            ("Cash refunds", syp_en!("2.00")),
            ("Card refunds", syp_en!("0.00")),
            ("Orders made and cancelled in this period", "1 (8.00 SYP)"),
            ("Net sales", syp_en!("22.00")),
            ("Manual debts", "1 (6.00 SYP)"),
            ("Tea (Cup) × 11", "22.00"),
        ],
    );

    // Maya's report holds only her two orders (22.00), not the whole day's 32.00.
    let maya = doc(
        &mut shop,
        json!({"kind": "report", "preset": "today", "cashier_id": maya_id}),
    );
    assert_rows(
        &maya,
        &[
            ("Cashier", "maya"),
            ("Total sales", syp_en!("22.00")),
            ("Orders", "2"),
            ("Items sold", "11"),
            ("Average order", syp_en!("11.00")),
            ("Cash", syp_en!("12.00")),
            ("Card", syp_en!("0.00")),
            ("Pay later", syp_en!("10.00")),
            ("Collected from debts", syp_en!("4.00")),
            ("Returns and cancellations", "0"),
            ("Returned value", syp_en!("0.00")),
            ("Orders made and cancelled in this period", "0 (0.00 SYP)"),
            ("Net sales", syp_en!("22.00")),
            ("Manual debts", "0 (0.00 SYP)"),
        ],
    );
    assert_ne!(find_row(&maya, "Total sales"), find_row(&full, "Total sales"));

    // Maya's shift starts at 12:30, so the early 2.00 card sale is left out: 22.00 in two orders
    // (the cancelled 8.00 sale of the shift is only a cancelled order).
    let shift = doc(&mut shop, json!({"kind": "report", "shift_id": shift_id}));
    assert_rows(
        &shift,
        &[
            ("Shift", &format!("#{shift_id} · maya")),
            ("From", "15/06/2026 12:30"),
            ("Printed", "15/06/2026 12:45"),
            ("Total sales", syp_en!("22.00")),
            ("Orders", "2"),
            ("Items sold", "10"),
            ("Average order", syp_en!("11.00")),
            ("Cash", syp_en!("12.00")),
            ("Card", syp_en!("0.00")),
            ("Pay later", syp_en!("10.00")),
            ("Collected from debts", syp_en!("4.00")),
            ("Returns and cancellations", "1"),
            ("Returned value", syp_en!("2.00")),
            ("Cash refunds", syp_en!("2.00")),
            ("Card refunds", syp_en!("0.00")),
            ("Orders made and cancelled in this period", "1 (8.00 SYP)"),
            ("Net sales", syp_en!("20.00")),
            ("Manual debts", "1 (6.00 SYP)"),
        ],
    );
    assert_eq!(find_row(&shift, "To"), None, "the shift is still open");
    assert_ne!(find_row(&shift, "Total sales"), find_row(&full, "Total sales"));

    // Printing the report succeeds through the fake printer.
    let printed = shop
        .call("print_document", json!({"kind": "report", "preset": "today"}))
        .expect("print report");
    assert_eq!(printed["printed"], true);
}

// docs/level-understanding.md — "Shop settings" & ESSENTIALS-PLAN.md Phase 6 "Text and format clean-up" (Arabic shop all 5 documents)
#[test]
fn arabic_shop_renders_and_prints_all_five_document_kinds_with_exact_numbers_and_clean_arabic() {
    let mut shop = Shop::empty();
    shop.freeze_clock("2026-06-15T09:30:00.000000Z"); // 12:30 in Asia/Damascus (UTC+3)
    shop.call(
        "setup_create",
        json!({
            "username": OWNER,
            "password": OWNER_PASSWORD,
            "shop_name": "مقهى الشام",
            "language": "ar",
            "currency": "SYP",
        }),
    )
    .expect("arabic setup");
    shop.login(OWNER, OWNER_PASSWORD);

    let coffee = shop.product("قهوة عربية", &[("كبير", "3.50")])[0];
    let cust_id = shop
        .call("customer_create", json!({"name": "سامي منصور", "phone": "0933112233"}))
        .expect("customer")["id"]
        .as_i64()
        .unwrap();

    let drawer_id = shop.open_drawer("50.00");
    // 2 * 3.50 = 7.00: paid 3.00 cash (received 5.00, change 2.00), debt 4.00.
    let sale = shop
        .call(
            "sale_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "lines": [{"variant": coffee, "quantity": 2, "expected_unit_price": "3.50"}],
                "method": "cash",
                "amount_paid": "3.00",
                "cash_received": "5.00",
                "customer_id": cust_id,
            }),
        )
        .expect("sale");
    let sale_id = sale["sale"]["id"].clone();
    let item_id = sale["sale"]["items"][0]["id"].as_i64().unwrap();

    // Return 1 cup (3.50) -> lowers debt from 4.00 to 0.50.
    let ret = shop
        .call(
            "sale_return",
            json!({
                "id": sale_id,
                "lines": [{"item_id": item_id, "quantity": 1}],
                "reason": "بارد",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("return");
    let return_id = ret["return_entry"]["id"].clone();

    shop.call("register_close", json!({"id": drawer_id, "counted_total": "53.00"}))
        .expect("close");

    // Each figure is checked on its own Arabic label, not just somewhere in the text.
    let cases: Vec<(&str, Value, Vec<(&str, &str)>)> = vec![
        (
            "receipt",
            json!({"kind": "receipt", "id": sale_id}),
            vec![
                ("التاريخ", "15/06/2026 12:30"),
                ("2 × 3.50", "7.00"),
                ("المجموع", syp_ar!("7.00")),
                ("مدفوع نقداً", syp_ar!("3.00")),
                ("المبلغ المستلم", syp_ar!("5.00")),
                ("الباقي", syp_ar!("2.00")),
                ("دين على سامي منصور · 0933112233", syp_ar!("4.00")),
            ],
        ),
        (
            "return_receipt",
            json!({"kind": "return_receipt", "id": return_id}),
            vec![
                ("التاريخ", "15/06/2026 12:30"),
                ("الزبون", "سامي منصور · 0933112233"),
                ("1 × 3.50", "3.50"),
                ("قيمة المرتجعات", syp_ar!("3.50")),
                ("تخفيض الدين", syp_ar!("3.50")),
            ],
        ),
        (
            "closeout",
            json!({"kind": "closeout", "id": drawer_id}),
            vec![
                ("المبلغ الافتتاحي", syp_ar!("50.00")),
                ("مبيعات نقدية", syp_ar!("3.00")),
                ("المفروض أن يكون في الصندوق", syp_ar!("53.00")),
                ("المعدود", syp_ar!("53.00")),
                ("الفرق", syp_ar!("0.00")),
            ],
        ),
        (
            "statement",
            json!({"kind": "statement", "customer_id": cust_id}),
            vec![
                ("الزبون", "سامي منصور"),
                ("الهاتف", "0933112233"),
                ("المستحق الآن", syp_ar!("0.50")),
            ],
        ),
        (
            "report",
            json!({"kind": "report", "preset": "today"}),
            vec![
                ("من", "15/06/2026"),
                ("إلى", "15/06/2026"),
                ("وقت الطباعة", "15/06/2026 12:30"),
                ("إجمالي المبيعات", syp_ar!("7.00")),
                ("نقدي", syp_ar!("3.00")),
                ("بطاقة", syp_ar!("0.00")),
                ("دفع لاحقاً", syp_ar!("4.00")),
                ("قيمة المرتجعات", syp_ar!("3.50")),
                ("تخفيض الدين", syp_ar!("3.50")),
                ("صافي المبيعات", syp_ar!("3.50")),
            ],
        ),
    ];

    for (label, input, expected) in cases {
        let document = shop
            .call("document_get", input.clone())
            .unwrap_or_else(|e| panic!("document_get {label} failed: {e}"));
        let text = doc_text(&document);
        assert!(
            !text.contains('?') && !text.contains('\u{FFFD}'),
            "{label} contains corrupted characters:\n{text}"
        );
        assert!(text.contains("مقهى الشام"), "{label} lost the shop name:\n{text}");
        assert_rows(&document, &expected);
        let printed = shop
            .call("print_document", input)
            .unwrap_or_else(|e| panic!("print_document {label} failed: {e}"));
        assert_eq!(printed["printed"], true);
    }

    // The return receipt also carries the reason that was typed, as its own line.
    let return_receipt = doc(&mut shop, json!({"kind": "return_receipt", "id": return_id}));
    assert!(
        return_receipt["lines"]
            .as_array()
            .unwrap()
            .contains(&text_line("بارد")),
        "return receipt missing its reason:\n{}",
        doc_text(&return_receipt)
    );
}

fn decode_bits(text: &str) -> Vec<u8> {
    let mut out = vec![0; text.len()];
    let written = STANDARD
        .decode_slice(text.as_bytes(), &mut out)
        .expect("standard base64 bits");
    out.truncate(written);
    out
}

#[test]
fn document_image_matches_printed_receipt_on_80mm_paper() {
    let (mut shop, id) = shop_with_one_sale();
    let input = json!({"kind": "receipt", "id": id});

    let image = shop
        .call("document_image", input.clone())
        .expect("document_image 80mm");
    shop.call("print_document", input)
        .expect("print_document 80mm");

    let jobs = shop.printer().jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].width, 576);
    assert_eq!(image["width"], 576);
    assert_eq!(image["height"], jobs[0].height);
    assert_eq!(
        decode_bits(image["bits"].as_str().expect("base64 bits")),
        jobs[0].bits
    );
}

#[test]
fn document_image_on_58mm_paper_has_width_384() {
    let (mut shop, id) = shop_with_one_sale();
    save(&mut shop, json!({"paper_width": "58"}));
    let input = json!({"kind": "receipt", "id": id});

    let image = shop
        .call("document_image", input.clone())
        .expect("document_image 58mm");
    shop.call("print_document", input)
        .expect("print_document 58mm");

    let jobs = shop.printer().jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(image["width"], 384);
    assert_eq!(image["height"], jobs[0].height);
    assert_eq!(
        decode_bits(image["bits"].as_str().expect("base64 bits")),
        jobs[0].bits
    );
}

#[test]
fn document_image_refuses_a_cashier_with_the_same_error_as_document_get() {
    let mut shop = english_shop();
    let drawer = shop.open_drawer("100.00");
    let customer = shop
        .call("customer_create", json!({"name": "Ali", "phone": "0791"}))
        .expect("customer_create");
    shop.add_cashier("sara");
    shop.login("sara", "password2");

    for input in [
        json!({"kind": "report", "preset": "today"}),
        json!({"kind": "statement", "customer_id": customer["id"]}),
        json!({"kind": "test"}),
        json!({"kind": "closeout", "id": drawer}),
    ] {
        let expected = shop.call_err("document_get", input.clone());
        let actual = shop.call_err("document_image", input);
        assert_eq!(actual, expected);
        assert_eq!(actual.0, "forbidden");
    }
}

// ---- Statements of a customer who made returns or had a sale cancelled ----------------------

// 5 mugs at 20.00 on credit for Ali: a 100.00 debt (a frozen clock, 10:00 UTC = 13:00 local).
fn ali_owes_100_for_five_mugs(shop: &mut Shop) -> Value {
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let mug = shop.product("Mug", &[("Standard", "20.00")])[0];
    shop.sell(&[(mug, 5, "20.00")], "0.00", "cash", Some("Ali"))
}

fn give_back(shop: &mut Shop, sold: &Value, quantity: i64) {
    shop.call(
        "sale_return",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "id": sold["sale"]["id"],
            "lines": [{"item_id": sold["sale"]["items"][0]["id"], "quantity": quantity}],
            "reason": "Wrong size",
        }),
    )
    .expect("sale_return");
}

fn plain_statement(shop: &mut Shop, customer: &str) -> String {
    shop.call("debt_statement", json!({"customer": customer}))
        .expect("debt_statement")["receipt"]
        .as_str()
        .expect("text")
        .to_owned()
}

// The value on the line that starts with `label`, as the plain-text statement prints it.
fn plain_value<'a>(text: &'a str, label: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|line| line.strip_prefix(label))
        .map(str::trim)
}

// The lines under a heading up to the next dashed line, each with its spaces squeezed.
fn plain_section(text: &str, heading: &str) -> Vec<String> {
    text.lines()
        .skip_while(|line| line.trim() != heading)
        .skip(1)
        .take_while(|line| !line.starts_with("---"))
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn a_return_on_credit_is_printed_on_both_statements_and_the_totals_add_up() {
    let mut shop = english_shop();
    let sold = ali_owes_100_for_five_mugs(&mut shop);
    shop.freeze_clock("2026-11-22T11:00:00.000000Z");
    give_back(&mut shop, &sold, 2);
    let order = sold["sale"]["order_number"].as_u64().expect("order number");

    let statement = doc(&mut shop, json!({"kind": "statement", "customer": "Ali"}));
    assert_eq!(
        rows(&statement),
        [
            row_tuple("Customer", "Ali", false),
            row_tuple(&format!("22/11/2026 13:00 Debt #{order}"), "100.00", false),
            row_tuple(&format!("22/11/2026 14:00 Return #{order}"), "-40.00", false),
            row_tuple("Total debts", syp_en!("100.00"), false),
            row_tuple("Total paid", syp_en!("0.00"), false),
            row_tuple("Total returned", syp_en!("40.00"), false),
            row_tuple("Owes now", syp_en!("60.00"), true),
        ]
    );

    let text = plain_statement(&mut shop, "Ali");
    assert_eq!(
        plain_section(&text, "RETURNS"),
        [format!("2026-11-22 14:00 #{order} -40.00")]
    );
    assert_eq!(plain_value(&text, "Total Debts:"), Some("100.00"));
    assert_eq!(plain_value(&text, "Total Paid:"), Some("0.00"));
    assert_eq!(plain_value(&text, "Total Returned:"), Some("40.00"));
    assert_eq!(plain_value(&text, "Outstanding:"), Some("60.00"));
    // The order of the three totals and what is owed.
    let at = |label: &str| text.find(label).unwrap_or_else(|| panic!("{label} in\n{text}"));
    assert!(at("Total Debts:") < at("Total Paid:"), "{text}");
    assert!(at("Total Paid:") < at("Total Returned:"), "{text}");
    assert!(at("Total Returned:") < at("Outstanding:"), "{text}");
}

#[test]
fn a_cancelled_credit_sale_with_a_payment_prints_all_lines_and_counts_none_on_both_statements() {
    let mut shop = english_shop();
    let sold = ali_owes_100_for_five_mugs(&mut shop);
    let debt = shop
        .call("customer_ledger", json!({"customer": "Ali"}))
        .expect("customer_ledger")["entries"][0]["id"]
        .as_i64()
        .expect("debt id");
    shop.freeze_clock("2026-11-22T11:00:00.000000Z");
    shop.receive(debt, "30.00", "card");
    shop.freeze_clock("2026-11-22T12:00:00.000000Z");
    shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");
    let order = sold["sale"]["order_number"].as_u64().expect("order number");

    let statement = doc(&mut shop, json!({"kind": "statement", "customer": "Ali"}));
    assert_eq!(
        rows(&statement),
        [
            row_tuple("Customer", "Ali", false),
            row_tuple(
                &format!("22/11/2026 13:00 Debt (cancelled) #{order}"),
                "100.00",
                false
            ),
            row_tuple("22/11/2026 14:00 Payment", "30.00", false),
            row_tuple(
                &format!("22/11/2026 15:00 Cancelled sale #{order}"),
                "-70.00",
                false
            ),
            row_tuple("Total debts", syp_en!("0.00"), false),
            row_tuple("Total paid", syp_en!("0.00"), false),
            row_tuple("Total returned", syp_en!("0.00"), false),
            row_tuple("Owes now", syp_en!("0.00"), true),
        ]
    );

    let text = plain_statement(&mut shop, "Ali");
    assert_eq!(
        plain_section(&text, "DEBTS"),
        [
            format!("2026-11-22 #{order} 100.00"),
            "Remaining (cancelled): 0.00".to_owned(),
        ]
    );
    assert_eq!(
        plain_section(&text, "PAYMENTS"),
        ["2026-11-22 14:00 30.00", "Method: Card"]
    );
    assert_eq!(
        plain_section(&text, "RETURNS"),
        [format!("2026-11-22 15:00 #{order} -70.00"), "Cancelled sale".to_owned()]
    );
    assert_eq!(plain_value(&text, "Total Debts:"), Some("0.00"));
    assert_eq!(plain_value(&text, "Total Paid:"), Some("0.00"));
    assert_eq!(plain_value(&text, "Total Returned:"), Some("0.00"));
    assert_eq!(plain_value(&text, "Outstanding:"), Some("0.00"));
}

#[test]
fn an_arabic_statement_names_the_return_and_keeps_its_order_number_left_to_right() {
    let mut shop = Shop::new();
    let sold = ali_owes_100_for_five_mugs(&mut shop);
    shop.freeze_clock("2026-11-22T11:00:00.000000Z");
    give_back(&mut shop, &sold, 2);
    let order = sold["sale"]["order_number"].as_u64().expect("order number");

    let statement = doc(&mut shop, json!({"kind": "statement", "customer": "Ali"}));
    assert_eq!(
        rows(&statement),
        [
            row_tuple("الزبون", "Ali", false),
            row_tuple(
                &format!("22/11/2026 13:00 دين \u{2066}#{order}\u{2069}"),
                "100.00",
                false
            ),
            row_tuple(
                &format!("22/11/2026 14:00 مرتجع \u{2066}#{order}\u{2069}"),
                "-40.00",
                false
            ),
            row_tuple("إجمالي الديون", syp_ar!("100.00"), false),
            row_tuple("إجمالي المدفوع", syp_ar!("0.00"), false),
            row_tuple("إجمالي المرتجع", syp_ar!("40.00"), false),
            row_tuple("المستحق الآن", syp_ar!("60.00"), true),
        ]
    );
}
