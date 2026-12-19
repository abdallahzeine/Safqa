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

/// A shop where a cashier took 70.00 in cash from Ahmad, who owed 60.00 on order #1 and 25.00
/// as a manual debt. Returns the shop and the reference of that payment.
fn shop_with_a_payment() -> (Shop, String, Value) {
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
        &PaymentReceipt {
            payment: &payment,
            cashier: Some("a-long-cashier-name"),
        },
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
        ] {
            assert!(!word.trim().is_empty(), "{language:?}");
        }
    }
    assert_ne!(
        texts(Language::Ar).payment_receipt,
        texts(Language::En).payment_receipt
    );
}
