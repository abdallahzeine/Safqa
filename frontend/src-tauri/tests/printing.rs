//! Sub-step 5.3: send a document to the printer. See FIX-PLAN.md, section 7, "5.3".
//!
//! Every test asks the way the window does: the `print_document` command with the same input
//! as `document_get`. The printer is the one thing outside the app, so every shop prints to a
//! `FakePrinter` that remembers what it was given. Nothing here can reach a real printer.

mod common;

use common::Shop;
use safqa::printer::FakeFailure;
use serde_json::{Value, json};

const OFFSET: i64 = 180;

// An Arabic shop with Soap at 4000.00 and four cash sales; returns the shop and sale #4's id.
fn shop_with_four_sales() -> (Shop, Value) {
    let mut shop = Shop::new();
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    shop.open_drawer("500.00");
    let mut last = Value::Null;
    for _ in 0..4 {
        last = shop.sell(&[(soap, 1, "4000.00")], "4000.00", "cash", None)["sale"].clone();
    }
    assert_eq!(last["order_number"], 4);
    (shop, last["id"].clone())
}

fn print_receipt(shop: &mut Shop, id: &Value) -> Result<Value, String> {
    shop.call(
        "print_document",
        json!({"kind": "receipt", "id": id, "utc_offset_minutes": OFFSET}),
    )
}

// 1. Printing receipt #4 gives the printer one image, as wide as an 80 mm roll.
#[test]
fn printing_receipt_4_sends_one_image_576_px_wide() {
    let (mut shop, id) = shop_with_four_sales();

    let reply = print_receipt(&mut shop, &id).expect("print_document");

    assert_eq!(reply, json!({"printed": true}));
    let jobs = shop.printer().jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].width, 576);
    assert!(jobs[0].height > 0);
}

// 2. With the paper set to 58 mm, the image is 384 px wide.
#[test]
fn a_58_mm_paper_setting_makes_the_image_384_px_wide() {
    let (mut shop, id) = shop_with_four_sales();
    shop.call("settings_save", json!({"values": {"paper_width": "58"}}))
        .expect("settings_save");

    print_receipt(&mut shop, &id).expect("print_document");

    let jobs = shop.printer().jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].width, 384);
}

// 3. The printer name setting is what the printer is asked for; empty means the default.
#[test]
fn the_printer_name_setting_picks_the_printer_and_empty_means_the_default() {
    let (mut shop, id) = shop_with_four_sales();

    shop.call(
        "settings_save",
        json!({"values": {"printer_name": "Receipt"}}),
    )
    .expect("settings_save");
    print_receipt(&mut shop, &id).expect("print with a named printer");

    shop.call("settings_save", json!({"values": {"printer_name": ""}}))
        .expect("settings_save");
    print_receipt(&mut shop, &id).expect("print with the default printer");

    let printers: Vec<Option<String>> = shop
        .printer()
        .jobs()
        .into_iter()
        .map(|job| job.printer)
        .collect();
    assert_eq!(printers, vec![Some("Receipt".to_owned()), None]);
}

// 4. A printer that is missing gives `printer_missing`, and the sale is exactly as it was.
#[test]
fn a_missing_printer_gives_printer_missing_and_leaves_the_sale_untouched() {
    let (mut shop, id) = shop_with_four_sales();
    let sales_before = shop.call("sales_list", json!({})).expect("sales_list");
    let drawer_before = shop
        .call("register_current", json!({}))
        .expect("register_current");
    shop.printer().fail_with(Some(FakeFailure::Missing));

    let (code, _) = shop.call_err(
        "print_document",
        json!({"kind": "receipt", "id": id, "utc_offset_minutes": OFFSET}),
    );

    assert_eq!(code, "printer_missing");
    assert!(shop.printer().jobs().is_empty());
    assert_eq!(
        shop.call("sales_list", json!({})).expect("sales_list"),
        sales_before
    );
    assert_eq!(sales_before.as_array().expect("sales").len(), 4);
    assert_eq!(
        shop.call("register_current", json!({}))
            .expect("register_current"),
        drawer_before
    );
}

#[test]
fn only_the_owner_can_check_printers_and_retry_a_failed_test_print() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    let input = json!({"kind": "test", "utc_offset_minutes": OFFSET});
    assert_eq!(shop.call_err("printers_list", json!({})).0, "forbidden");
    assert_eq!(
        shop.call_err("print_document", input.clone()).0,
        "forbidden"
    );

    shop.login(common::OWNER, common::OWNER_PASSWORD);
    assert_eq!(shop.call("printers_list", json!({})).unwrap(), json!([]));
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
    assert_eq!(shop.call("sales_list", json!({})).unwrap(), json!([]));
}

// 5. A sale that does not exist is `not_found`, and nothing is printed.
#[test]
fn printing_a_sale_that_does_not_exist_gives_not_found() {
    let (mut shop, _) = shop_with_four_sales();

    let (code, _) = shop.call_err(
        "print_document",
        json!({"kind": "receipt", "id": 9999, "utc_offset_minutes": OFFSET}),
    );

    assert_eq!(code, "not_found");
    assert!(shop.printer().jobs().is_empty());
}

// By hand only: draws a small receipt and sends it through the real Windows printer to
// "Microsoft Print to PDF", which writes a file with no window. Run with:
//   cargo test --test printing -- --ignored manual_print_to_pdf --nocapture
#[cfg(windows)]
#[test]
#[ignore = "uses the real Windows printer path; run by hand"]
fn manual_print_to_pdf() {
    use safqa::{
        documents::{Align, Doc, Line, Size},
        printer::{PrinterPort, WinPrinter},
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
        .print(Some(PDF_PRINTER), &image)
        .expect("print to PDF");

    // The spooler finishes the file a moment after the last page is handed over.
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

// By hand only (hand check 5.5): builds the four printouts plus two receipts from a fresh
// shop and sends each through the real Windows printer to "Microsoft Print to PDF", which
// writes a file with no window. Run with:
//   cargo test --test printing -- --ignored manual_print_all_documents_to_pdf --nocapture
#[cfg(windows)]
#[test]
#[ignore = "uses the real Windows printer path; run by hand"]
fn manual_print_all_documents_to_pdf() {
    use std::{collections::BTreeMap, fs, thread, time::Duration};

    use chrono::Local;
    use safqa::{
        auth_commands, document_read,
        documents::Doc,
        dto::{DocumentGet, DocumentKind, Id, SettingsSave},
        printer::{PrinterPort, WinPrinter},
        render::{Paper, render_doc},
        settings,
        state::Store,
        time::{Preset, UtcMicros},
    };

    const PDF_PRINTER: &str = "Microsoft Print to PDF";

    // The PC's clock as minutes east of UTC, so every printed time is the time on the wall.
    let offset = (Local::now().offset().local_minus_utc() / 60) as i32;
    println!("utc offset used: {offset} minutes");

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

    // Cash: 1 Soap + 2 Water = 9,000.00, handed 10,000.00, change 1,000.00.
    let cash = shop.sell_cash(
        &[(soap, 1, "4000.00"), (water, 2, "2500.00")],
        "9000.00",
        "10000.00",
    );
    let cash_id = cash["sale"]["id"].as_i64().expect("cash sale id");
    assert_eq!(cash["sale"]["change"], "1000.00");

    // Pay later: Water 2,500.00 for محمد.
    let later = shop.sell(&[(water, 1, "2500.00")], "0.00", "cash", Some("محمد"));
    let later_id = later["sale"]["id"].as_i64().expect("pay-later sale id");

    // Part now: Tea 7,500.50 with 2,500.00 cash now for أحمد; the rest is his debt.
    shop.sell(&[(tea, 1, "7500.50")], "2500.00", "cash", Some("أحمد"));

    // A manual debt and a cash payment from أحمد.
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
                "client_reference": uuid::Uuid::new_v4().to_string(),
                "session": drawer,
                "kind": kind,
                "amount": amount,
                "reason": reason,
            }),
        )
        .expect("cash_movement_create");
    }

    // Should have 67,300.00; count 1,000.00 less.
    let closed = shop
        .call(
            "register_close",
            json!({"id": drawer, "counted_total": "66300.00"}),
        )
        .expect("register_close");
    assert_eq!(closed["summary"]["expected"], "67300.00");
    assert_eq!(closed["summary"]["difference"], "-1000.00");

    // Read and print from our own Store on the same temp shop, so the document goes through
    // the same `document_with` the print command uses. The fake printer stays out of it.
    let paths = shop.paths.clone();
    shop.stop();
    let mut store = Store::startup(paths);
    let session = auth_commands::auth_login(
        &mut store,
        json!({"input": {"username": common::OWNER, "password": common::OWNER_PASSWORD}}),
    )
    .expect("owner login")
    .session_id;

    let document =
        |kind: DocumentKind, id: Option<i64>, customer: Option<&str>, preset: Option<Preset>| {
            let input = DocumentGet {
                customer_id: None,
                kind,
                id: id.map(|id| Id::new(id).expect("a valid id")),
                customer: customer.map(str::to_owned),
                preset,
                from_date: None,
                to_date: None,
                utc_offset_minutes: offset,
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
            .print(Some(PDF_PRINTER), &image)
            .expect("print to PDF");

        // The spooler finishes the file a moment after the last page is handed over.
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

    // The same cash receipt in an English shop.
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

// The printer fails at the counter. The saved receipt is printed again later, after a restart
// and after part of the debt was paid: still one sale, and the same paper.
#[test]
fn a_receipt_that_failed_to_print_is_reprinted_without_a_second_sale() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    shop.open_drawer("500.00");
    let sold = shop.sell(&[(soap, 1, "4000.00")], "1500.00", "cash", Some("محمد"));
    let input = json!({"kind": "receipt", "id": sold["sale"]["id"], "utc_offset_minutes": OFFSET});
    let on_screen = json!({"lines": [
        {"type": "text", "text": "Test", "align": "center", "size": "large", "bold": true},
        {"type": "row", "label": "الطلب", "value": "#1", "bold": false},
        {"type": "row", "label": "التاريخ", "value": "22/11/2026 13:00", "bold": false},
        {"type": "row", "label": "الكاشير", "value": "owner", "bold": false},
        {"type": "rule"},
        {"type": "row", "label": "Soap (Bar) × 1", "value": "4,000.00", "bold": false},
        {"type": "rule"},
        {"type": "row", "label": "المجموع", "value": "4,000.00", "bold": true},
        {"type": "row", "label": "المدفوع", "value": "1,500.00", "bold": false},
        {"type": "row", "label": "دين على محمد", "value": "2,500.00", "bold": false},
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
    shop.login(common::OWNER, common::OWNER_PASSWORD);
    let debts = shop.call("debts_list", json!({})).unwrap();
    shop.receive(debts[0]["id"].as_i64().unwrap(), "500.00", "card");
    assert_eq!(shop.call("document_get", input.clone()).unwrap(), on_screen);
    shop.call("print_document", input).unwrap();

    let jobs = shop.printer().jobs();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].width, 576);
    assert!(jobs[0].bits.iter().any(|byte| *byte != 0));
    assert!(jobs[1] == jobs[0], "the reprint is not the same paper");
    let history = shop.call("sales_list", json!({})).unwrap();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["id"], sold["sale"]["id"]);
    assert_eq!(history[0]["amount_paid"], "2000.00");
}
