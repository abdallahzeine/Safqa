//! Every printed and previewed document names the shop's currency on its totals, with the same
//! label the screen uses (`formatMoney` in frontend/src/utils/format.ts).

mod common;

use common::Shop;
use rusqlite::Connection;
use safqa::{
    document_format::{currency_label, money_with_currency},
    document_texts::texts,
    documents::{Align, Doc, Line, Size},
    dto::Language,
    render::{Image, Paper, render_doc},
};
use serde_json::{Value, json};
use uuid::Uuid;

// How a total reads: English puts the code after the number. Arabic isolates the number
// (U+2066 … U+2069) and starts with a right-to-left mark (U+200F), so the label always follows
// the number and is drawn at its left.
fn en(amount: &str, code: &str) -> String {
    format!("{amount} {code}")
}

fn ar(amount: &str, symbol: &str) -> String {
    format!("\u{200F}\u{2066}{amount}\u{2069} {symbol}")
}

fn save(shop: &mut Shop, values: Value) {
    shop.call("settings_save", json!({ "values": values }))
        .expect("settings_save");
}

fn doc(shop: &mut Shop, input: Value) -> Value {
    shop.call("document_get", input).expect("document_get")
}

// The value of the first row with this label.
fn row<'a>(doc: &'a Value, label: &str) -> &'a str {
    doc["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .find(|line| line["type"] == "row" && line["label"] == label)
        .unwrap_or_else(|| panic!("no row {label:?} in {doc}"))["value"]
        .as_str()
        .expect("row value")
}

fn assert_rows(doc: &Value, expected: &[(&str, String)]) {
    for (label, value) in expected {
        assert_eq!(row(doc, label), value, "row {label:?}");
    }
}

// An English shop (SYP, "Total" ...) and an Arabic one differ only in these settings.
fn english(shop: &mut Shop) {
    save(shop, json!({"language": "en"}));
}

fn shop_with_cash_sale() -> (Shop, Value) {
    let mut shop = Shop::new();
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    shop.open_drawer("500.00");
    let sold = shop.sell_cash(&[(soap, 1, "4000.00")], "4000.00", "5000.01");
    let sale = sold["sale"].clone();
    (shop, sale)
}

#[test]
fn an_arabic_syp_receipt_shows_the_arabic_label_on_every_total_line() {
    let (mut shop, sale) = shop_with_cash_sale();

    let receipt = doc(&mut shop, json!({"kind": "receipt", "id": sale["id"]}));

    assert_rows(
        &receipt,
        &[
            ("المجموع", ar("4,000.00", "ل.س")),
            ("مدفوع نقداً", ar("4,000.00", "ل.س")),
            ("المبلغ المستلم", ar("5,000.01", "ل.س")),
            ("الباقي", ar("1,000.01", "ل.س")),
            // An item line stays a bare number.
            ("1 × 4,000.00", "4,000.00".to_owned()),
        ],
    );
}

#[test]
fn an_english_syp_receipt_shows_the_english_label_on_every_total_line() {
    let (mut shop, sale) = shop_with_cash_sale();
    english(&mut shop);

    let receipt = doc(&mut shop, json!({"kind": "receipt", "id": sale["id"]}));

    assert_rows(
        &receipt,
        &[
            ("Total", en("4,000.00", "SYP")),
            ("Paid in cash", en("4,000.00", "SYP")),
            ("Cash received", en("5,000.01", "SYP")),
            ("Change", en("1,000.01", "SYP")),
            ("1 × 4,000.00", "4,000.00".to_owned()),
        ],
    );
}

#[test]
fn a_usd_shop_shows_the_usd_label_in_both_languages() {
    let (mut shop, sale) = shop_with_cash_sale();
    save(&mut shop, json!({"currency": "USD"}));

    let arabic = doc(&mut shop, json!({"kind": "receipt", "id": sale["id"]}));
    assert_eq!(row(&arabic, "المجموع"), ar("4,000.00", "$"));
    assert_eq!(row(&arabic, "الباقي"), ar("1,000.01", "$"));

    english(&mut shop);
    let english = doc(&mut shop, json!({"kind": "receipt", "id": sale["id"]}));
    assert_eq!(row(&english, "Total"), en("4,000.00", "USD"));
    assert_eq!(row(&english, "Change"), en("1,000.01", "USD"));
}

#[test]
fn an_amount_owed_carries_the_currency_too() {
    let mut shop = Shop::new();
    english(&mut shop);
    let soap = shop.product("Soap", &[("Bar", "4.00")])[0];
    shop.open_drawer("10.00");
    let sold = shop.sell(&[(soap, 1, "4.00")], "1.00", "cash", Some("Sara"));

    let receipt = doc(
        &mut shop,
        json!({"kind": "receipt", "id": sold["sale"]["id"]}),
    );

    assert_eq!(row(&receipt, "Owed by Sara"), en("3.00", "SYP"));
    assert_eq!(row(&receipt, "Total"), en("4.00", "SYP"));
}

#[test]
fn a_return_receipt_shows_the_currency_on_the_returned_value_and_every_refund() {
    let mut shop = Shop::new();
    let soap = shop.product("Soap", &[("Bar", "3.00")])[0];
    shop.open_drawer("10.00");
    let cash = shop.sell(&[(soap, 2, "3.00")], "6.00", "cash", None);
    let credit = shop.sell(&[(soap, 2, "3.00")], "0.00", "cash", Some("Sara"));
    let give_back = |shop: &mut Shop, sold: &Value| {
        shop.call(
            "sale_return",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "id": sold["sale"]["id"],
                "lines": [{"item_id": sold["sale"]["items"][0]["id"], "quantity": 1}],
                "reason": "Broken",
            }),
        )
        .expect("sale_return")
    };
    let refunded = give_back(&mut shop, &cash);
    let reduced = give_back(&mut shop, &credit);

    let refund = doc(
        &mut shop,
        json!({"kind": "return_receipt", "id": refunded["return_entry"]["id"]}),
    );
    assert_rows(
        &refund,
        &[
            ("قيمة المرتجعات", ar("3.00", "ل.س")),
            ("المبالغ المستردة نقداً", ar("3.00", "ل.س")),
            // An item line stays a bare number.
            ("1 × 3.00", "3.00".to_owned()),
        ],
    );
    let reduction = doc(
        &mut shop,
        json!({"kind": "return_receipt", "id": reduced["return_entry"]["id"]}),
    );
    assert_eq!(row(&reduction, "تخفيض الدين"), ar("3.00", "ل.س"));

    english(&mut shop);
    save(&mut shop, json!({"currency": "USD"}));
    let refund = doc(
        &mut shop,
        json!({"kind": "return_receipt", "id": refunded["return_entry"]["id"]}),
    );
    assert_rows(
        &refund,
        &[
            ("Returned value", en("3.00", "USD")),
            ("Cash refunds", en("3.00", "USD")),
        ],
    );
    let reduction = doc(
        &mut shop,
        json!({"kind": "return_receipt", "id": reduced["return_entry"]["id"]}),
    );
    assert_eq!(row(&reduction, "Debt reduction"), en("3.00", "USD"));
}

// A drawer: 50,000.00 to start, 21,250.25 cash sale, 20,000.00 in, 15,000.00 out, counted 1,000.00 short.
fn shop_with_a_closed_drawer() -> (Shop, i64) {
    let mut shop = Shop::new();
    let cake = shop.product("Cake", &[("Whole", "21250.25")])[0];
    let drawer = shop.open_drawer("50000.00");
    shop.sell(&[(cake, 1, "21250.25")], "21250.25", "cash", None);
    for (kind, amount) in [("cash_in", "20000.00"), ("cash_out", "15000.00")] {
        shop.call(
            "cash_movement_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "session": drawer,
                "kind": kind,
                "amount": amount,
                "reason": "Test",
            }),
        )
        .expect("cash_movement_create");
    }
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "55250.25"}),
    )
    .expect("register_close");
    (shop, drawer)
}

#[test]
fn a_close_out_shows_the_currency_on_every_sum_including_a_negative_difference() {
    let (mut shop, drawer) = shop_with_a_closed_drawer();

    let closeout = doc(&mut shop, json!({"kind": "closeout", "id": drawer}));
    assert_rows(
        &closeout,
        &[
            ("المبلغ الافتتاحي", ar("50,000.00", "ل.س")),
            ("مبيعات نقدية", ar("21,250.25", "ل.س")),
            ("إدخال نقدي", ar("20,000.00", "ل.س")),
            ("إخراج نقدي", ar("15,000.00", "ل.س")),
            ("المفروض أن يكون في الصندوق", ar("76,250.25", "ل.س")),
            ("المعدود", ar("55,250.25", "ل.س")),
            ("الفرق", ar("-21,000.00", "ل.س")),
        ],
    );

    english(&mut shop);
    save(&mut shop, json!({"currency": "USD"}));
    let closeout = doc(&mut shop, json!({"kind": "closeout", "id": drawer}));
    assert_rows(
        &closeout,
        &[
            ("Start", en("50,000.00", "USD")),
            ("Cash sales", en("21,250.25", "USD")),
            ("Should have", en("76,250.25", "USD")),
            ("Counted", en("55,250.25", "USD")),
            ("Difference", en("-21,000.00", "USD")),
        ],
    );
}

fn shop_with_a_customer_who_owes() -> Shop {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let mug = shop.product("Mug", &[("Standard", "20.00")])[0];
    shop.open_drawer("10.00");
    let sold = shop.sell(&[(mug, 5, "20.00")], "0.00", "cash", Some("Ali"));
    shop.call(
        "sale_return",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "id": sold["sale"]["id"],
            "lines": [{"item_id": sold["sale"]["items"][0]["id"], "quantity": 2}],
            "reason": "Wrong size",
        }),
    )
    .expect("sale_return");
    shop
}

#[test]
fn a_debt_statement_shows_the_currency_on_its_totals_and_owes_now() {
    let mut shop = shop_with_a_customer_who_owes();

    let statement = doc(&mut shop, json!({"kind": "statement", "customer": "Ali"}));
    assert_rows(
        &statement,
        &[
            ("إجمالي الديون", ar("100.00", "ل.س")),
            ("إجمالي المدفوع", ar("0.00", "ل.س")),
            ("إجمالي المرتجع", ar("40.00", "ل.س")),
            ("المستحق الآن", ar("60.00", "ل.س")),
        ],
    );

    english(&mut shop);
    save(&mut shop, json!({"currency": "USD"}));
    let statement = doc(&mut shop, json!({"kind": "statement", "customer": "Ali"}));
    assert_rows(
        &statement,
        &[
            ("Total debts", en("100.00", "USD")),
            ("Total paid", en("0.00", "USD")),
            ("Total returned", en("40.00", "USD")),
            ("Owes now", en("60.00", "USD")),
        ],
    );
}

#[test]
fn a_debt_statement_leaves_the_entry_lines_as_bare_numbers() {
    let mut shop = shop_with_a_customer_who_owes();
    english(&mut shop);

    let statement = doc(&mut shop, json!({"kind": "statement", "customer": "Ali"}));
    let values: Vec<&str> = statement["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .filter(|line| {
            line["type"] == "row"
                && line["label"]
                    .as_str()
                    .is_some_and(|label| label.contains("Debt #") || label.contains("Return #"))
        })
        .map(|line| line["value"].as_str().expect("value"))
        .collect();
    assert_eq!(values, ["100.00", "-40.00"]);
}

#[test]
fn a_printed_report_shows_the_currency_on_its_totals_and_counts_with_amounts() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    shop.open_drawer("500.00");
    shop.sell(&[(soap, 1, "4000.00")], "4000.00", "cash", None);
    shop.sell(&[(soap, 1, "4000.00")], "4000.00", "card", None);
    let sold = shop.sell(&[(soap, 1, "4000.00")], "4000.00", "cash", None);
    shop.cancel(&sold["sale"]["id"]).expect("cancel");

    let report = doc(&mut shop, json!({"kind": "report", "preset": "today"}));
    assert_rows(
        &report,
        &[
            ("إجمالي المبيعات", ar("8,000.00", "ل.س")),
            ("متوسط الطلب", ar("4,000.00", "ل.س")),
            ("نقدي", ar("4,000.00", "ل.س")),
            ("بطاقة", ar("4,000.00", "ل.س")),
            ("دفع لاحقاً", ar("0.00", "ل.س")),
            ("المحصّل من الديون", ar("0.00", "ل.س")),
            ("قيمة المرتجعات", ar("0.00", "ل.س")),
            ("صافي المبيعات", ar("8,000.00", "ل.س")),
            ("طلبات أُنشئت وأُلغيت في هذه الفترة", format!("1 ({})", ar("4,000.00", "ل.س"))),
            ("ديون مضافة يدوياً", format!("0 ({})", ar("0.00", "ل.س"))),
            // A best seller is an item line: a bare number.
            ("Soap (Bar) × 2", "8,000.00".to_owned()),
        ],
    );

    english(&mut shop);
    let report = doc(&mut shop, json!({"kind": "report", "preset": "today"}));
    assert_rows(
        &report,
        &[
            ("Total sales", en("8,000.00", "SYP")),
            ("Average order", en("4,000.00", "SYP")),
            ("Cash", en("4,000.00", "SYP")),
            ("Card", en("4,000.00", "SYP")),
            ("Pay later", en("0.00", "SYP")),
            ("Collected from debts", en("0.00", "SYP")),
            ("Returned value", en("0.00", "SYP")),
            ("Net sales", en("8,000.00", "SYP")),
            ("Orders made and cancelled in this period", format!("1 ({})", en("4,000.00", "SYP"))),
            ("Manual debts", format!("0 ({})", en("0.00", "SYP"))),
            ("Orders", "2".to_owned()),
            ("Soap (Bar) × 2", "8,000.00".to_owned()),
        ],
    );
}

#[test]
fn an_empty_or_unknown_currency_is_labelled_the_way_the_screen_labels_it() {
    let (mut shop, sale) = shop_with_cash_sale();
    let input = json!({"kind": "receipt", "id": sale["id"]});

    // No currency saved: the screen falls back to SYP.
    Connection::open(&shop.paths.database)
        .expect("open the test shop")
        .execute("DELETE FROM settings WHERE key='currency'", [])
        .expect("forget the currency");
    assert_eq!(
        row(&doc(&mut shop, input.clone()), "المجموع"),
        ar("4,000.00", "ل.س")
    );
    english(&mut shop);
    assert_eq!(
        row(&doc(&mut shop, input.clone()), "Total"),
        en("4,000.00", "SYP")
    );

    // A currency with no Arabic symbol prints its code, in Arabic too.
    save(&mut shop, json!({"currency": "xof", "language": "ar"}));
    assert_eq!(
        row(&doc(&mut shop, input.clone()), "المجموع"),
        ar("4,000.00", "XOF")
    );
    english(&mut shop);
    assert_eq!(row(&doc(&mut shop, input), "Total"), en("4,000.00", "XOF"));
}

#[test]
fn a_reprint_uses_the_currency_as_it_is_when_printing_and_never_rewrites_the_saved_texts() {
    let (mut shop, sale) = shop_with_cash_sale();
    let input = json!({"kind": "receipt", "id": sale["id"]});
    let saved_texts = |shop: &Shop| -> Vec<(String, String, String, Option<String>)> {
        let connection = Connection::open(&shop.paths.database).expect("open the test shop");
        let mut statement = connection
            .prepare(
                "SELECT shop_name, receipt_header, receipt_footer, cashier_name FROM sale_receipt_texts",
            )
            .expect("prepare");
        statement
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .expect("query")
            .map(|row| row.expect("row"))
            .collect()
    };
    let before = saved_texts(&shop);
    assert_eq!(before.len(), 1);
    assert_eq!(
        row(&doc(&mut shop, input.clone()), "المجموع"),
        ar("4,000.00", "ل.س")
    );

    save(&mut shop, json!({"currency": "USD"}));

    assert_eq!(
        row(&doc(&mut shop, input.clone()), "المجموع"),
        ar("4,000.00", "$")
    );
    shop.call("print_document", input).expect("print_document");
    assert_eq!(saved_texts(&shop), before);
}

// ---- The same labels as the screen -----------------------------------------------------------

fn language(name: &str) -> Language {
    match name {
        "ar" => Language::Ar,
        "en" => Language::En,
        other => panic!("unknown language {other:?}"),
    }
}

fn label_cases() -> Vec<Value> {
    let list: Value = serde_json::from_str(include_str!("fixtures/currency-labels.json"))
        .expect("the shared label list");
    list["cases"].as_array().expect("cases").clone()
}

#[test]
fn the_rust_labels_are_the_ones_the_shared_list_says_the_screen_shows() {
    let cases = label_cases();
    assert!(cases.len() > 20);
    for case in &cases {
        let (stored, name) = (
            case["stored"].as_str().unwrap(),
            case["language"].as_str().unwrap(),
        );
        assert_eq!(
            currency_label(stored, language(name)),
            case["paper"].as_str().unwrap(),
            "{stored:?} in {name}"
        );
    }
}

// The Arabic symbols Rust prints, read from its own source: each one must be in the shared list
// the screen is tested against, so a symbol added on this side only fails here.
#[test]
fn every_arabic_symbol_rust_knows_is_in_the_shared_list() {
    let source = include_str!("../src/document_format.rs");
    let table = source
        .split("const ARABIC_SYMBOLS")
        .nth(1)
        .and_then(|rest| rest.split("];").next())
        .expect("the symbol table");
    let symbols: Vec<(String, String)> = table
        .lines()
        .filter_map(|line| {
            let (code, symbol) = line
                .trim()
                .strip_prefix('(')?
                .strip_suffix("),")?
                .split_once(", ")?;
            Some((
                code.trim_matches('"').to_owned(),
                symbol.trim_matches('"').to_owned(),
            ))
        })
        .collect();
    assert_eq!(symbols.len(), 9);
    let cases = label_cases();
    for (code, symbol) in symbols {
        assert!(
            cases.iter().any(|case| case["stored"] == code.as_str()
                && case["language"] == "ar"
                && case["screen"] == symbol.as_str()
                && case["paper"] == symbol.as_str()),
            "{code} {symbol} is not in the shared list"
        );
    }
}

// ---- Fitting on paper ------------------------------------------------------------------------

fn row_line(label: &str, value: &str, bold: bool) -> Line {
    Line::Row {
        label: label.to_owned(),
        value: value.to_owned(),
        bold,
    }
}

fn one_row(label: &str, value: &str, bold: bool, narrow: bool, rtl: bool) -> Image {
    let paper = if narrow { Paper::Mm58 } else { Paper::Mm80 };
    render_doc(
        &Doc {
            lines: vec![row_line(label, value, bold)],
        },
        paper,
        rtl,
    )
}

fn ink_columns(image: &Image) -> Option<(u32, u32)> {
    let mut found: Option<(u32, u32)> = None;
    for y in 0..image.height {
        for x in 0..image.width {
            if image.is_black(x, y) {
                found = Some(found.map_or((x, x), |(low, high)| (low.min(x), high.max(x))));
            }
        }
    }
    found
}

// Every label a total-type line can have, as one language words it.
fn total_labels(language: Language) -> Vec<&'static str> {
    let t = texts(language);
    vec![
        t.total,
        t.paid_cash,
        t.paid_card,
        t.paid_other,
        t.cash_received,
        t.change,
        t.owed_by,
        t.cash,
        t.card,
        t.other,
        t.start,
        t.opening_difference,
        t.cash_sales,
        t.cash_debt_payments,
        t.cash_in,
        t.cash_out,
        t.should_have,
        t.counted,
        t.difference,
        t.total_debts,
        t.total_paid,
        t.total_returned,
        t.owes_now,
        t.return_value,
        t.debt_reduced,
        t.refund_cash,
        t.refund_card,
        t.refund_other,
        t.net_sales,
        t.cancelled_orders,
        t.total_sales,
        t.average_order,
        t.pay_later,
        t.collected_from_debts,
        t.manual_debts,
        t.sales,
        t.cash_taken,
        t.card_taken,
    ]
}

// The row's height above the paper's blank padding, in whole lines of that paper.
fn lines_of(image: &Image, narrow: bool, rtl: bool) -> u32 {
    let blank = render_doc(
        &Doc { lines: vec![] },
        if narrow { Paper::Mm58 } else { Paper::Mm80 },
        rtl,
    );
    let one = one_row("", "1", false, narrow, rtl).height - blank.height;
    (image.height - blank.height).div_ceil(one)
}

#[test]
fn the_longest_total_lines_still_fit_on_58mm_and_80mm_paper() {
    for narrow in [true, false] {
        let side = if narrow { 16 } else { 24 };
        for language in [Language::Ar, Language::En] {
            let rtl = matches!(language, Language::Ar);
            for currency in ["SYP", "USD", "EUR", "JOD", "XOF"] {
                let label = currency_label(currency, language);
                // The biggest figure the app allows, with a minus sign.
                let value = money_with_currency("-9999999999.99", &label, language);
                for text in total_labels(language) {
                    let bare = one_row(text, "-9,999,999,999.99", true, narrow, rtl);
                    let row = one_row(text, &value, true, narrow, rtl);
                    let what = format!("{text:?} {value:?} narrow={narrow}");

                    // The amount and its currency stay together on one line.
                    assert_eq!(
                        lines_of(&one_row("", &value, true, narrow, rtl), narrow, rtl),
                        1,
                        "{what}"
                    );
                    // Nothing is drawn into the blank margins.
                    let (low, high) = ink_columns(&row).expect("ink");
                    assert!(
                        low >= side && high < row.width - side,
                        "{what}: ink {low}..{high}"
                    );
                    // The currency costs a label at most one more line.
                    assert!(
                        lines_of(&row, narrow, rtl) <= lines_of(&bare, narrow, rtl) + 1,
                        "{what}"
                    );
                }
            }
        }
    }
}

#[test]
fn even_the_longest_currency_code_keeps_its_amount_on_one_line_inside_the_paper() {
    for narrow in [true, false] {
        let side = if narrow { 16 } else { 24 };
        for language in [Language::Ar, Language::En] {
            let rtl = matches!(language, Language::Ar);
            let label = currency_label("WWWWWWWWWWWW", language);
            let value = money_with_currency("-9999999999.99", &label, language);
            let row = one_row("", &value, true, narrow, rtl);
            let (low, high) = ink_columns(&row).expect("ink");
            assert!(
                low >= side && high < row.width - side,
                "{value:?} narrow={narrow}: ink {low}..{high}"
            );
        }
    }
}

// The label follows the number: at its right in English, at its left in Arabic (which reads
// right to left), with the number first in both. Each line starts at its language's start side,
// so the number-only line shows where the number begins.
#[test]
fn the_label_sits_on_the_correct_side_of_the_number_in_each_language() {
    let drawn = |text: &str, rtl: bool| -> (u32, u32) {
        let line = Line::Text {
            text: text.to_owned(),
            align: Align::Start,
            size: Size::Normal,
            bold: false,
        };
        ink_columns(&render_doc(&Doc { lines: vec![line] }, Paper::Mm80, rtl)).expect("ink")
    };
    for currency in ["SYP", "USD", "XOF"] {
        let english = money_with_currency(
            "4000.00",
            &currency_label(currency, Language::En),
            Language::En,
        );
        let number = drawn("4,000.00", false);
        let both = drawn(&english, false);
        assert_eq!(
            both.0, number.0,
            "English {currency}: the number starts the line"
        );
        assert!(
            both.1 > number.1,
            "English {currency}: the label is to its right"
        );

        let label = currency_label(currency, Language::Ar);
        let number = drawn(&money_with_currency("4000.00", "", Language::Ar), true);
        let both = drawn(&money_with_currency("4000.00", &label, Language::Ar), true);
        assert_eq!(
            both.1, number.1,
            "Arabic {currency}: the number starts the line, at the right"
        );
        assert!(
            both.0 < number.0,
            "Arabic {currency}: the label is to its left"
        );
    }
}

// The bundled receipt font must draw every label a document prints. A label it cannot draw
// would come out as an empty box, which is why TRY prints as its code.
#[test]
fn the_receipt_font_draws_every_label_a_document_prints() {
    let drawn = |text: &str| -> Option<Vec<u8>> {
        let image = render_doc(
            &Doc {
                lines: vec![row_line("", text, false)],
            },
            Paper::Mm80,
            true,
        );
        ink_columns(&image).map(|_| image.bits)
    };
    let missing = drawn("\u{E000}").expect("the font draws something for a missing glyph");
    // This is why the paper label of TRY in Arabic is its code and not the screen's "₺". If the
    // font ever gets the glyph, give TRY its symbol in `ARABIC_SYMBOLS` and in the shared list.
    assert_eq!(
        drawn("\u{20BA}"),
        Some(missing.clone()),
        "the receipt font now draws the lira sign"
    );
    for case in label_cases() {
        let label = case["paper"].as_str().unwrap();
        let bits = drawn(label).unwrap_or_else(|| panic!("{label:?} has no ink"));
        assert_ne!(bits, missing, "{label:?} is drawn as a missing glyph");
    }
}
