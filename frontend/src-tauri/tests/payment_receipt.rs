//! The receipt for one payment from a customer: what it says in each language, who may print
//! it, how it is found again, and that it fits on 58mm and 80mm paper.

mod common;

use common::{Shop, customer_payment_input};
use safqa::{
    document_format::{currency_label, money_with_currency},
    document_texts::texts,
    documents::{Doc, PaymentReceipt, ShopText, payment_receipt_doc},
    dto::{CustomerPaymentCreated, CustomerPaymentLine, Id, Language, Method},
    money::Money,
    render::{Image, Paper, render_doc},
    time::UtcMicros,
};
use serde_json::{Value, json};
use uuid::Uuid;

fn ar(amount: &str) -> String {
    format!("\u{200F}\u{2066}{amount}\u{2069} ل.س")
}

fn en(amount: &str) -> String {
    format!("{amount} SYP")
}

fn text(text: &str, size: &str, bold: bool) -> Value {
    json!({"type": "text", "text": text, "align": "center", "size": size, "bold": bold})
}

fn row(label: &str, value: &str, bold: bool) -> Value {
    json!({"type": "row", "label": label, "value": value, "bold": bold})
}

/// A shop where Ahmad owes 60.00 on order #1 and 25.00 as a manual debt, and a cashier is signed
/// in at 24/11/2026 14:30. Returns the shop and Ahmad's id.
fn shop_with_debts() -> (Shop, Value) {
    let mut shop = Shop::new();
    shop.add_cashier("cashier");
    shop.call(
        "settings_save",
        json!({"values": {"receipt_header": "Main street", "receipt_footer": "See you soon"}}),
    )
    .expect("settings_save");
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let ahmad = shop
        .call(
            "customer_create",
            json!({"name": "Ahmad", "phone": "0933 111 222"}),
        )
        .expect("customer_create")["id"]
        .clone();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.open_drawer("0.00");
    let mut sale = common::sale_input(
        &Uuid::new_v4().to_string(),
        &[(tea, 1, "100.00")],
        "40.00",
        "cash",
        None,
    );
    sale["customer_id"] = ahmad.clone();
    shop.call("sale_create", sale).expect("sale_create");
    shop.freeze_clock("2026-11-23T10:00:00.000000Z");
    shop.call(
        "debt_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "customer_id": ahmad,
            "original_amount": "25.00",
        }),
    )
    .expect("debt_create");
    shop.freeze_clock("2026-11-24T11:30:00.000000Z");
    shop.login("cashier", "password2");
    (shop, ahmad)
}

/// A shop where a cashier took 70.00 in cash from Ahmad, who owed 60.00 on order #1 and 25.00
/// as a manual debt. Returns the shop and the reference of that payment.
fn shop_with_a_payment() -> (Shop, String, Value) {
    let (mut shop, ahmad) = shop_with_debts();
    let reference = Uuid::new_v4().to_string();
    shop.call(
        "customer_payment_create",
        customer_payment_input(&reference, &ahmad, "70.00", "cash"),
    )
    .expect("customer_payment_create");
    (shop, reference, ahmad)
}

fn receipt_input(reference: &str) -> Value {
    json!({"kind": "payment_receipt", "client_reference": reference})
}

/// The same receipt asked for by a payment's own id, as the customer's ledger does.
fn receipt_of_payment(id: i64) -> Value {
    json!({"kind": "payment_receipt", "id": id})
}

/// The ids of the customer's payments in their ledger, and of their debts, in ledger order.
fn ledger_ids(shop: &mut Shop, customer: &Value) -> (Vec<i64>, Vec<i64>) {
    let ledger = shop
        .call("customer_ledger", json!({"customer_id": customer}))
        .expect("customer_ledger");
    let ids = |kind: &str| -> Vec<i64> {
        let mut ids: Vec<i64> = ledger["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .filter(|entry| entry["kind"] == kind)
            .map(|entry| entry["id"].as_i64().expect("id"))
            .collect();
        ids.sort_unstable();
        ids
    };
    (ids("payment"), ids("debt"))
}

#[test]
fn a_cashier_gets_the_payment_receipt_in_english_with_every_line_and_the_currency() {
    let (mut shop, reference, _) = shop_with_a_payment();
    shop.login(common::OWNER, common::OWNER_PASSWORD);
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .unwrap();
    shop.login("cashier", "password2");

    let doc = shop
        .call("document_get", receipt_input(&reference))
        .expect("a cashier may read the payment receipt");

    assert_eq!(
        doc,
        json!({"lines": [
            text("Test", "large", true),
            text("Main street", "normal", false),
            text("Payment receipt", "normal", true),
            row("Date", "24/11/2026 14:30", false),
            row("Cashier", "cashier", false),
            row("Customer", "Ahmad", false),
            row("Phone", "0933 111 222", false),
            {"type": "rule"},
            row("Order #1", "60.00", false),
            row("Manual debt", "10.00", false),
            {"type": "rule"},
            row("Amount paid", &en("70.00"), true),
            row("Payment method", "Cash", false),
            row("Balance before", &en("85.00"), false),
            row("Balance after", &en("15.00"), true),
            {"type": "rule"},
            text("See you soon", "normal", false),
        ]})
    );
}

#[test]
fn a_cashier_gets_the_payment_receipt_in_arabic_with_the_order_number_kept_left_to_right() {
    let (mut shop, reference, _) = shop_with_a_payment();

    let doc = shop
        .call("document_get", receipt_input(&reference))
        .expect("a cashier may read the payment receipt");

    assert_eq!(
        doc,
        json!({"lines": [
            text("Test", "large", true),
            text("Main street", "normal", false),
            text("إيصال دفعة", "normal", true),
            row("التاريخ", "24/11/2026 14:30", false),
            row("الكاشير", "cashier", false),
            row("الزبون", "Ahmad", false),
            row("الهاتف", "0933 111 222", false),
            {"type": "rule"},
            row("الطلب \u{2066}#1\u{2069}", "60.00", false),
            row("دين يدوي", "10.00", false),
            {"type": "rule"},
            row("المبلغ المدفوع", &ar("70.00"), true),
            row("طريقة الدفع", "نقدي", false),
            row("الرصيد قبل الدفعة", &ar("85.00"), false),
            row("الرصيد بعد الدفعة", &ar("15.00"), true),
            {"type": "rule"},
            text("See you soon", "normal", false),
        ]})
    );
}

#[test]
fn the_receipt_shows_the_time_in_the_shop_time_zone_and_reads_the_same_when_printed_again() {
    let (mut shop, reference, _) = shop_with_a_payment();
    shop.login(common::OWNER, common::OWNER_PASSWORD);
    shop.call(
        "settings_save",
        json!({"values": {"time_zone": "Asia/Riyadh"}}),
    )
    .expect("settings_save");
    let first = shop.call("document_get", receipt_input(&reference)).unwrap();
    assert!(
        first["lines"]
            .as_array()
            .unwrap()
            .contains(&row("التاريخ", "24/11/2026 14:30", false)),
        "{first}"
    );

    // Later, after a restart, and by the owner: the same payment, the same cashier.
    shop.freeze_clock("2026-12-30T08:00:00.000000Z");
    shop.restart();
    shop.login(common::OWNER, common::OWNER_PASSWORD);
    let later = shop.call("document_get", receipt_input(&reference)).unwrap();
    assert_eq!(later, first);
}

#[test]
fn a_cashier_can_print_the_payment_receipt() {
    let (mut shop, reference, _) = shop_with_a_payment();

    assert_eq!(
        shop.call("print_document", receipt_input(&reference))
            .expect("a cashier prints the payment receipt"),
        json!({"printed": true})
    );

    assert_eq!(shop.printer().jobs().len(), 1);
    let preview = shop
        .call("document_image", receipt_input(&reference))
        .expect("the preview");
    assert!(preview["height"].as_u64().unwrap() > 0);
}

#[test]
fn a_receipt_is_found_only_for_a_customer_payment_made_with_that_reference() {
    let (mut shop, reference, ahmad) = shop_with_a_payment();

    // A reference nobody saved.
    assert_eq!(
        shop.call_err(
            "document_get",
            receipt_input(&Uuid::new_v4().to_string())
        )
        .0,
        "not_found"
    );
    // No reference at all, or one that is not a reference.
    assert_eq!(
        shop.call_err("document_get", json!({"kind": "payment_receipt"}))
            .0,
        "validation"
    );
    assert_eq!(
        shop.call_err("document_get", receipt_input("not-a-reference"))
            .0,
        "validation"
    );
    // A reference saved for something else is not a payment receipt.
    let debt = shop
        .call("debt_create", json!({
            "client_reference": Uuid::new_v4().to_string(),
            "customer_id": ahmad,
            "original_amount": "5.00",
        }));
    assert_eq!(debt.unwrap_err(), "forbidden", "a cashier cannot add a debt");
    shop.login(common::OWNER, common::OWNER_PASSWORD);
    let other = Uuid::new_v4().to_string();
    shop.call(
        "debt_create",
        json!({"client_reference": other, "customer_id": ahmad, "original_amount": "5.00"}),
    )
    .expect("debt_create");
    assert_eq!(
        shop.call_err("document_get", receipt_input(&other)).0,
        "not_found"
    );
    // The right one still reads.
    assert!(shop.call("document_get", receipt_input(&reference)).is_ok());
}

#[test]
fn the_customer_statement_is_still_for_the_owner_only() {
    let (mut shop, _, ahmad) = shop_with_a_payment();

    assert_eq!(
        shop.call_err("document_get", json!({"kind": "statement", "customer_id": ahmad}))
            .0,
        "forbidden"
    );
}

// ---- Printing a payment again from the customer's ledger ---------------------------------------

/// Switch the shop to English, then come back to the cashier.
fn in_english(shop: &mut Shop) {
    shop.login(common::OWNER, common::OWNER_PASSWORD);
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("settings_save");
    shop.login("cashier", "password2");
}

/// What every receipt of these tests starts with, in English.
fn english_head(date: &str, cashier: &str) -> Vec<Value> {
    vec![
        text("Test", "large", true),
        text("Main street", "normal", false),
        text("Payment receipt", "normal", true),
        row("Date", date, false),
        row("Cashier", cashier, false),
        row("Customer", "Ahmad", false),
        row("Phone", "0933 111 222", false),
        json!({"type": "rule"}),
    ]
}

fn english_foot() -> Vec<Value> {
    vec![json!({"type": "rule"}), text("See you soon", "normal", false)]
}

#[test]
fn every_payment_in_the_ledger_prints_the_receipt_of_its_whole_payment_again_from_its_own_id() {
    let (mut shop, reference, ahmad) = shop_with_a_payment();
    in_english(&mut shop);
    let (payments, _) = ledger_ids(&mut shop, &ahmad);
    assert_eq!(payments.len(), 2, "the 70.00 went to two debts");
    let from_banner = shop
        .call("document_get", receipt_input(&reference))
        .expect("by reference");

    for id in &payments {
        let first = shop
            .call("document_get", receipt_of_payment(*id))
            .expect("a payment in the ledger has a receipt");
        assert_eq!(first, from_banner, "payment {id}: the same document as the banner's");
        let second = shop
            .call("document_get", receipt_of_payment(*id))
            .expect("again");
        assert_eq!(second, first, "payment {id}: the same text every time");
    }
    // Both parts of the one payment print the one receipt for 70.00.
    let mut lines = english_head("24/11/2026 14:30", "cashier");
    lines.extend([
        row("Order #1", "60.00", false),
        row("Manual debt", "10.00", false),
        json!({"type": "rule"}),
        row("Amount paid", &en("70.00"), true),
        row("Payment method", "Cash", false),
        row("Balance before", &en("85.00"), false),
        row("Balance after", &en("15.00"), true),
    ]);
    lines.extend(english_foot());
    assert_eq!(from_banner, json!({"lines": lines}));
}

#[test]
fn a_payment_saved_again_with_the_same_reference_still_prints_from_the_ledger() {
    // The window lost the answer, or the app stopped: the saved payment is found again by its
    // reference and nothing is written twice. Its receipt stays the same in the ledger.
    let (mut shop, reference, ahmad) = shop_with_a_payment();
    let (payments, _) = ledger_ids(&mut shop, &ahmad);
    let before = shop
        .call("document_get", receipt_of_payment(payments[0]))
        .unwrap();

    let again = shop
        .call(
            "customer_payment_create",
            customer_payment_input(&reference, &ahmad, "70.00", "cash"),
        )
        .expect("the same payment again");
    assert_eq!(again["duplicate"], true);
    shop.restart();
    shop.login("cashier", "password2");

    assert_eq!(ledger_ids(&mut shop, &ahmad).0, payments);
    for id in payments {
        assert_eq!(
            shop.call("document_get", receipt_of_payment(id)).unwrap(),
            before
        );
    }
}

#[test]
fn a_payment_on_one_debt_prints_a_receipt_with_its_debt_amount_and_what_is_left() {
    let (mut shop, ahmad) = shop_with_debts();
    in_english(&mut shop);
    let (_, debts) = ledger_ids(&mut shop, &ahmad);
    let reference = Uuid::new_v4().to_string();
    shop.call(
        "debt_payment_create",
        common::payment_input(&reference, debts[0], "20.00", "card"),
    )
    .expect("debt_payment_create");
    let (payments, _) = ledger_ids(&mut shop, &ahmad);
    assert_eq!(payments.len(), 1);

    let mut lines = english_head("24/11/2026 14:30", "cashier");
    lines.extend([
        row("Order #1", "20.00", false),
        json!({"type": "rule"}),
        row("Amount paid", &en("20.00"), true),
        row("Payment method", "Card", false),
        row("Left on this debt", &en("40.00"), true),
    ]);
    lines.extend(english_foot());
    let wanted = json!({"lines": lines});

    let from_ledger = shop
        .call("document_get", receipt_of_payment(payments[0]))
        .expect("a payment on one debt has a receipt");
    assert_eq!(from_ledger, wanted);
    // The reference of the payment finds the same receipt, and it reads the same later.
    assert_eq!(
        shop.call("document_get", receipt_input(&reference)).unwrap(),
        wanted
    );
    shop.restart();
    shop.login("cashier", "password2");
    assert_eq!(
        shop.call("document_get", receipt_of_payment(payments[0]))
            .unwrap(),
        wanted
    );
}

#[test]
fn a_payment_on_one_debt_prints_in_arabic_with_the_order_number_kept_left_to_right() {
    let (mut shop, ahmad) = shop_with_debts();
    let (_, debts) = ledger_ids(&mut shop, &ahmad);
    shop.call(
        "debt_payment_create",
        common::payment_input(&Uuid::new_v4().to_string(), debts[0], "20.00", "card"),
    )
    .expect("debt_payment_create");
    let (payments, _) = ledger_ids(&mut shop, &ahmad);

    let doc = shop
        .call("document_get", receipt_of_payment(payments[0]))
        .unwrap();

    let lines = doc["lines"].as_array().unwrap();
    for wanted in [
        row("الطلب \u{2066}#1\u{2069}", "20.00", false),
        row("المبلغ المدفوع", &ar("20.00"), true),
        row("المتبقي على هذا الدين", &ar("40.00"), true),
    ] {
        assert!(lines.contains(&wanted), "{wanted} in {doc}");
    }
}

#[test]
fn an_old_payment_with_no_saved_receipt_prints_without_a_balance_line() {
    let (mut shop, ahmad) = shop_with_debts();
    in_english(&mut shop);
    let (_, debts) = ledger_ids(&mut shop, &ahmad);
    // A payment imported from the old shop: no reference, nothing saved about it.
    shop.stop();
    let connection = rusqlite::Connection::open(&shop.paths.database).expect("open db");
    let at = UtcMicros::parse("2026-11-20T09:00:00.000000Z").unwrap().value();
    connection
        .execute(
            "INSERT INTO debt_payments(debt_id, amount_cents, method, occurred_at, recorded_by, client_reference)
             VALUES(?1, 1500, 'cash', ?2, 1, NULL)",
            rusqlite::params![debts[0], at],
        )
        .expect("insert the imported payment");
    connection.close().expect("close db");
    shop.start();
    shop.login("cashier", "password2");
    let (payments, _) = ledger_ids(&mut shop, &ahmad);

    let doc = shop
        .call("document_get", receipt_of_payment(payments[0]))
        .expect("an imported payment prints too");

    let mut lines = english_head("20/11/2026 12:00", common::OWNER);
    lines.extend([
        row("Order #1", "15.00", false),
        json!({"type": "rule"}),
        row("Amount paid", &en("15.00"), true),
        row("Payment method", "Cash", false),
    ]);
    lines.extend(english_foot());
    assert_eq!(doc, json!({"lines": lines}));
}

#[test]
fn a_reversed_payment_has_no_receipt_and_the_parts_still_in_force_print_on_their_own() {
    let (mut shop, reference, ahmad) = shop_with_a_payment();
    let (payments, _) = ledger_ids(&mut shop, &ahmad);
    in_english(&mut shop);
    shop.login(common::OWNER, common::OWNER_PASSWORD);
    shop.call(
        "debt_payment_reverse",
        json!({"id": payments[0], "reason": "Wrong debt", "client_reference": Uuid::new_v4().to_string()}),
    )
    .expect("debt_payment_reverse");
    shop.login("cashier", "password2");

    // The reversed 60.00 is not a payment any more, so it prints nothing, however it is asked for.
    assert_eq!(
        shop.call_err("document_get", receipt_of_payment(payments[0])).0,
        "payment_changed"
    );
    assert_eq!(
        shop.call_err("print_document", receipt_of_payment(payments[0])).0,
        "payment_changed"
    );
    assert!(shop.printer().jobs().is_empty());
    // The receipt of the whole 70.00 would say 60.00 went to order #1, so it is refused too.
    assert_eq!(
        shop.call_err("document_get", receipt_input(&reference)).0,
        "payment_changed"
    );
    // The 10.00 that still stands prints as a payment of its own.
    let mut lines = english_head("24/11/2026 14:30", "cashier");
    lines.extend([
        row("Manual debt", "10.00", false),
        json!({"type": "rule"}),
        row("Amount paid", &en("10.00"), true),
        row("Payment method", "Cash", false),
        row("Left on this debt", &en("15.00"), true),
    ]);
    lines.extend(english_foot());
    assert_eq!(
        shop.call("document_get", receipt_of_payment(payments[1])).unwrap(),
        json!({"lines": lines})
    );
}

#[test]
fn a_payment_moved_to_another_debt_prints_for_the_debt_it_is_on_now() {
    let (mut shop, reference, ahmad) = shop_with_a_payment();
    let (payments, _) = ledger_ids(&mut shop, &ahmad);
    in_english(&mut shop);
    shop.login(common::OWNER, common::OWNER_PASSWORD);
    let bigger = shop
        .call(
            "debt_create",
            json!({"client_reference": Uuid::new_v4().to_string(), "customer_id": ahmad, "original_amount": "100.00"}),
        )
        .expect("debt_create")["debt"]["id"]
        .clone();
    shop.call(
        "debt_payment_move",
        json!({"id": payments[0], "debt": bigger, "reason": "Wrong debt", "client_reference": Uuid::new_v4().to_string()}),
    )
    .expect("debt_payment_move");
    shop.login("cashier", "password2");

    // The saved 70.00 receipt still says order #1, which is no longer true.
    assert_eq!(
        shop.call_err("document_get", receipt_input(&reference)).0,
        "payment_changed"
    );
    // The moved 60.00 prints for where it is now, with no "left" line (it is not known any more).
    let mut lines = english_head("24/11/2026 14:30", "cashier");
    lines.extend([
        row("Manual debt", "60.00", false),
        json!({"type": "rule"}),
        row("Amount paid", &en("60.00"), true),
        row("Payment method", "Cash", false),
    ]);
    lines.extend(english_foot());
    assert_eq!(
        shop.call("document_get", receipt_of_payment(payments[0])).unwrap(),
        json!({"lines": lines})
    );
    // The part that never moved still knows what its debt had left.
    let other = shop
        .call("document_get", receipt_of_payment(payments[1]))
        .unwrap();
    assert!(
        other["lines"]
            .as_array()
            .unwrap()
            .contains(&row("Left on this debt", &en("15.00"), true)),
        "{other}"
    );
}

#[test]
fn a_cashier_can_print_a_payment_again_from_the_ledger() {
    let (mut shop, _, ahmad) = shop_with_a_payment();
    let (payments, _) = ledger_ids(&mut shop, &ahmad);

    assert_eq!(
        shop.call("print_document", receipt_of_payment(payments[1]))
            .expect("a cashier prints the payment again"),
        json!({"printed": true})
    );
    assert_eq!(shop.printer().jobs().len(), 1);
    assert!(
        shop.call("document_image", receipt_of_payment(payments[0]))
            .expect("the preview")["height"]
            .as_u64()
            .unwrap()
            > 0
    );
}

#[test]
fn a_payment_receipt_is_found_by_an_id_or_a_reference_and_not_by_both_or_a_wrong_one() {
    let (mut shop, reference, ahmad) = shop_with_a_payment();
    let (payments, debts) = ledger_ids(&mut shop, &ahmad);

    assert_eq!(
        shop.call_err("document_get", receipt_of_payment(999_999)).0,
        "not_found"
    );
    // A debt's id is not a payment's id: the id names a payment, whatever else shares the number.
    let unused = payments.iter().chain(&debts).max().unwrap() + 1;
    assert_eq!(
        shop.call_err("document_get", receipt_of_payment(unused)).0,
        "not_found"
    );
    assert_eq!(
        shop.call_err(
            "document_get",
            json!({"kind": "payment_receipt", "id": payments[0], "client_reference": reference})
        )
        .0,
        "validation"
    );
}

// ---- Fitting on paper ------------------------------------------------------------------------

fn biggest_payment() -> CustomerPaymentCreated {
    let big = Money::from_cents(999_999_999_999).expect("the biggest amount");
    let line = |debt: i64, order: Option<u64>| CustomerPaymentLine {
        id: Id::new(debt).unwrap(),
        debt: Id::new(debt).unwrap(),
        sale: order.map(|_| Id::new(debt).unwrap()),
        order_number: order,
        amount: big,
        remaining: Money::ZERO,
    };
    CustomerPaymentCreated {
        customer_id: Id::new(1).unwrap(),
        customer_name: "A customer with a long name for narrow paper".to_owned(),
        customer_phone: Some("+963 933 111 222 333".to_owned()),
        amount: big,
        method: Method::Other,
        balance_before: "9999999999.99".to_owned(),
        balance_after: "9999999999.99".to_owned(),
        occurred_at: UtcMicros::parse("2026-11-24T11:30:00.000000Z").unwrap(),
        recorded_by: Id::new(1).unwrap(),
        cash_attached: None,
        payments: vec![line(1, Some(999_999_999)), line(2, None)],
        duplicate: false,
    }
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

fn built(language: Language, currency: &str) -> Doc {
    let payment = biggest_payment();
    let shop = ShopText {
        name: "A shop".to_owned(),
        header: "A shop".to_owned(),
        footer: "Thank you".to_owned(),
    };
    payment_receipt_doc(
        &PaymentReceipt::of_customer_payment(&payment, Some("a-long-cashier-name".to_owned())),
        &shop,
        language,
        currency,
        chrono_tz::Asia::Damascus,
    )
    .expect("the receipt")
}

#[test]
fn the_payment_receipt_fits_on_58mm_and_80mm_paper_with_the_biggest_amounts() {
    for narrow in [true, false] {
        let side = if narrow { 16 } else { 24 };
        for language in [Language::Ar, Language::En] {
            let rtl = matches!(language, Language::Ar);
            for currency in ["SYP", "USD", "JOD", "XOF"] {
                let doc = built(language, currency);
                let paper = if narrow { Paper::Mm58 } else { Paper::Mm80 };
                let image = render_doc(&doc, paper, rtl);
                let (low, high) = ink_columns(&image).expect("ink");
                assert!(
                    low >= side && high < image.width - side,
                    "{language:?} {currency} narrow={narrow}: ink {low}..{high} of {}",
                    image.width
                );
                // Each total keeps its amount and currency together on one line.
                let label = currency_label(currency, language);
                let total = money_with_currency("9999999999.99", &label, language);
                let t = texts(language);
                for wanted in [t.amount_paid, t.balance_before, t.balance_after] {
                    assert!(
                        doc.lines.iter().any(|line| matches!(line,
                            safqa::documents::Line::Row { label, value, .. }
                                if label == wanted && *value == total)),
                        "{wanted:?} {total:?}"
                    );
                }
            }
        }
    }
}

// Every label of the payment receipt has its words in both languages.
#[test]
fn every_label_of_the_payment_receipt_is_written_in_both_languages() {
    for language in [Language::Ar, Language::En] {
        let t = texts(language);
        for word in [
            t.payment_receipt,
            t.manual_debt,
            t.amount_paid,
            t.payment_method,
            t.balance_before,
            t.balance_after,
            t.debt_left,
        ] {
            assert!(!word.trim().is_empty(), "{language:?}");
        }
    }
    assert_ne!(
        texts(Language::Ar).payment_receipt,
        texts(Language::En).payment_receipt
    );
}
