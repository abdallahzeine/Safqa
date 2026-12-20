//! Sales reports, period and day-end boundaries, payment history, and cashier/shift filters.
//!
//! The shop clock is frozen, so no test can straddle a real midnight. The default shop
//! time zone is Asia/Damascus (UTC+3 all year).

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use rusqlite::Connection;
use serde_json::{Value, json};
use uuid::Uuid;

fn find_by_str<'a>(rows: &'a [Value], key: &str, expected: &str) -> &'a Value {
    rows.iter()
        .find(|row| row[key].as_str() == Some(expected))
        .unwrap_or_else(|| panic!("missing row with {key}={expected:?} in {rows:?}"))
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

const NOON: &str = "2026-11-22T10:00:00.000000Z";

fn shop_with_two_products() -> (Shop, i64, i64) {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let cake = shop.product("Cake", &[("Standard", "50.00")])[0];
    shop.open_drawer("0.00");
    (shop, tea, cake)
}

fn cents(money: &Value) -> i64 {
    let text = money.as_str().expect("money is a string");
    let (whole, fraction) = text.split_once('.').expect("two decimals");
    whole.parse::<i64>().expect("whole part") * 100 + fraction.parse::<i64>().expect("fraction")
}

fn day_report(shop: &mut Shop, day: &str) -> Value {
    shop.call("sales_report", json!({"from_date": day, "to_date": day}))
        .expect("sales_report")
}

fn orders_on(shop: &mut Shop, day: &str) -> Vec<i64> {
    shop.rows("sales_list", json!({"from_date": day, "to_date": day}))
        .expect("sales_list")
        .as_array()
        .expect("a list of sales")
        .iter()
        .map(|sale| sale["order_number"].as_i64().expect("order number"))
        .collect()
}

fn find_row<'a>(doc: &'a Value, label: &str) -> Option<&'a str> {
    doc["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .find(|line| line["type"] == "row" && line["label"] == label)
        .map(|line| line["value"].as_str().expect("row value"))
}

#[test]
fn sales_report_splits_sales_by_method_and_keeps_debt_collections_separate() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let soap = shop.product("Soap", &[("Bar", "4000.00")])[0];
    let water = shop.product("Water", &[("Bottle", "2500.00")])[0];
    shop.open_drawer("500.00");

    shop.sell(&[(soap, 1, "4000.00")], "4000.00", "cash", None);
    shop.sell(&[(soap, 1, "4000.00")], "4000.00", "card", None);
    shop.sell(&[(water, 1, "2500.00")], "0.00", "cash", Some("محمد"));
    shop.sell(&[(soap, 1, "4000.00")], "1250.25", "cash", Some("Sara"));
    shop.sell(&[(water, 1, "2500.00")], "2500.00", "other", None);

    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let sara = debts
        .as_array()
        .expect("a list of debts")
        .iter()
        .find(|debt| debt["customer_name"] == "Sara")
        .expect("Sara's debt");
    shop.receive(
        sara["id"].as_i64().expect("Sara's debt id"),
        "250.25",
        "cash",
    );

    let today = shop.today_report();
    let custom_same_day = day_report(&mut shop, "2026-11-22");
    for report in [&today, &custom_same_day] {
        assert_eq!(report["summary"]["total_sales"], "17000.00");
        assert_eq!(report["summary"]["order_count"], 5);
        assert_eq!(report["summary"]["average_order"], "3400.00");
        assert_eq!(report["split"]["cash"], "5250.25");
        assert_eq!(report["split"]["card"], "4000.00");
        assert_eq!(report["split"]["other"], "2500.00");
        assert_eq!(report["split"]["pay_later"], "5249.75");
        assert_eq!(report["collections"]["total"], "250.25");

        let split = &report["split"];
        let sum = cents(&split["cash"])
            + cents(&split["card"])
            + cents(&split["other"])
            + cents(&split["pay_later"]);
        assert_eq!(sum, cents(&report["summary"]["total_sales"]));
    }
}

#[test]
fn a_cancelled_sale_is_left_out_of_gross_and_net_sales_and_counted_as_cancelled() {
    let (mut shop, tea, cake) = shop_with_two_products();
    let juice = shop.product("Juice", &[("Standard", "30.00")])[0];
    shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.sell(&[(cake, 1, "50.00")], "50.00", "card", None);
    let sold = shop.sell(&[(juice, 1, "30.00")], "30.00", "cash", None);
    shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");

    let report = shop.today_report();

    assert_eq!(report["summary"]["total_sales"], "150.00");
    assert_eq!(report["summary"]["order_count"], 2);
    assert_eq!(report["summary"]["average_order"], "75.00");
    assert_eq!(report["split"]["cash"], "100.00");
    assert_eq!(report["split"]["card"], "50.00");
    assert_eq!(report["net_sales"], "150.00");
    assert_eq!(report["returns"]["cash"], "0.00");
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "30.00"}));
}

#[test]
fn a_day_with_no_sales_reports_zeros() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);

    let report = shop.today_report();

    assert_eq!(report["summary"]["total_sales"], "0.00");
    assert_eq!(report["summary"]["order_count"], 0);
    assert_eq!(report["summary"]["average_order"], "0.00");
    assert_eq!(report["summary"]["total_paid"], "0.00");
    assert_eq!(report["summary"]["total_remaining"], "0.00");
    assert_eq!(report["cancelled"]["count"], 0);
    assert_eq!(report["cancelled"]["total"], "0.00");
    assert_eq!(report["collections"]["sale_payments"], "0.00");
    assert_eq!(report["collections"]["debt_payments"], "0.00");
    assert_eq!(report["collections"]["total"], "0.00");
    assert_eq!(report["manual_debts"]["total"], "0.00");
}

#[test]
fn the_payment_list_shows_each_payment_once() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.open_drawer("0.00");
    shop.sell(&[(tea, 1, "100.00")], "40.00", "cash", Some("Ali"));
    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let debt = debts[0]["id"].as_i64().expect("Ali's debt id");
    shop.receive(debt, "20.00", "cash");

    let payments = shop
        .rows("payments_history", json!({}))
        .expect("payments_history");

    let mut amounts: Vec<&str> = payments
        .as_array()
        .expect("a list of payments")
        .iter()
        .map(|payment| payment["amount"].as_str().expect("amount"))
        .collect();
    amounts.sort();
    assert_eq!(amounts, ["20.00", "40.00"]);
}

#[test]
fn the_payment_list_marks_the_payments_of_cancelled_sales_and_debts() {
    let (mut shop, tea, cake) = shop_with_two_products();
    let undone = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.sell(&[(cake, 1, "50.00")], "50.00", "cash", None);
    let kept = shop.debt("Ali", "20.00")["debt"]["id"]
        .as_i64()
        .expect("debt id");
    let dropped = shop.debt("Omar", "30.00")["debt"]["id"]
        .as_i64()
        .expect("debt id");
    shop.receive(kept, "5.00", "cash");
    shop.receive(dropped, "6.00", "cash");
    shop.cancel(&json!(undone["sale"]["id"]))
        .expect("sale_cancel");
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute("UPDATE debts SET status='cancelled' WHERE id=?1", [dropped])
        .expect("cancel a debt written by hand");
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let payments = shop
        .rows("payments_history", json!({}))
        .expect("payments_history");

    let mut marks: Vec<(&str, bool)> = payments
        .as_array()
        .expect("a list of payments")
        .iter()
        .map(|payment| {
            (
                payment["amount"].as_str().expect("amount"),
                payment["cancelled"].as_bool().expect("cancelled"),
            )
        })
        .collect();
    marks.sort();
    assert_eq!(
        marks,
        [
            ("100.00", true),
            ("5.00", false),
            ("50.00", false),
            ("6.00", true),
        ]
    );
}

#[test]
fn a_reversed_custom_date_range_is_refused_and_payments_filter_by_method() {
    let (mut shop, tea, cake) = shop_with_two_products();
    shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.sell(&[(cake, 1, "50.00")], "50.00", "card", None);

    let reversed = json!({"from_date": "2026-11-23", "to_date": "2026-11-22"});
    assert_eq!(
        shop.call_err("sales_report", reversed.clone()).0,
        "validation"
    );
    assert_eq!(
        shop.call_err("payments_history", reversed).0,
        "validation"
    );

    let cash = shop
        .rows("payments_history", json!({"method": "cash"}))
        .unwrap();
    let card = shop
        .rows("payments_history", json!({"method": "card"}))
        .unwrap();
    assert_eq!(cash.as_array().unwrap().len(), 1);
    assert_eq!(cash[0]["amount"], "100.00");
    assert_eq!(card.as_array().unwrap().len(), 1);
    assert_eq!(card[0]["amount"], "50.00");
}

fn assert_each_sale_stays_on_its_own_day(shop: &mut Shop) {
    let first = day_report(shop, "2026-11-22");
    assert_eq!(first["from_date"], "2026-11-21T21:00:00.000000Z");
    assert_eq!(first["to_date"], "2026-11-22T20:59:59.999999Z");
    assert_eq!(first["summary"]["total_sales"], "100.00");
    assert_eq!(first["summary"]["order_count"], 1);
    assert_eq!(first["split"]["cash"], "100.00");
    assert_eq!(first["split"]["card"], "0.00");

    let second = day_report(shop, "2026-11-23");
    assert_eq!(second["from_date"], "2026-11-22T21:00:00.000000Z");
    assert_eq!(second["to_date"], "2026-11-23T20:59:59.999999Z");
    assert_eq!(second["summary"]["total_sales"], "50.00");
    assert_eq!(second["summary"]["order_count"], 1);
    assert_eq!(second["split"]["cash"], "0.00");
    assert_eq!(second["split"]["card"], "50.00");

    assert_eq!(orders_on(shop, "2026-11-22"), [1]);
    assert_eq!(orders_on(shop, "2026-11-23"), [2]);
}

#[test]
fn two_sales_one_microsecond_apart_across_local_midnight_stay_on_their_own_days() {
    const LAST_INSTANT: &str = "2026-11-22T20:59:59.999999Z";
    const MIDNIGHT: &str = "2026-11-22T21:00:00.000000Z";
    let (mut shop, tea, cake) = shop_with_two_products();

    shop.freeze_clock(LAST_INSTANT);
    let before = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    assert_eq!(before["sale"]["occurred_at"], LAST_INSTANT);
    assert_eq!(shop.today_report()["summary"]["total_sales"], "100.00");

    shop.freeze_clock(MIDNIGHT);
    assert_eq!(shop.today_report()["summary"]["total_sales"], "0.00");
    let after = shop.sell(&[(cake, 1, "50.00")], "50.00", "card", None);
    assert_eq!(after["sale"]["occurred_at"], MIDNIGHT);
    assert_eq!(shop.today_report()["summary"]["total_sales"], "50.00");
    assert_each_sale_stays_on_its_own_day(&mut shop);

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_each_sale_stays_on_its_own_day(&mut shop);
}

#[test]
fn a_sale_near_midnight_has_one_date_everywhere_in_the_shop_zone() {
    let mut shop = Shop::new();
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("settings_save");
    let soap = shop.product("Soap", &[("Bar", "4.00")])[0];
    shop.freeze_clock("2026-12-05T21:30:00.000000Z"); // 00:30 on 6 December in Damascus
    let sold = shop.sell(&[(soap, 1, "4.00")], "4.00", "card", None);
    let id = sold["sale"]["id"].clone();
    let count = |shop: &mut Shop, period: Value| {
        shop.call("sales_report", period).expect("sales_report")["summary"]["order_count"]
            .as_u64()
            .expect("order count")
    };

    let receipt = shop
        .call("document_get", json!({"kind": "receipt", "id": id}))
        .unwrap();
    assert_eq!(find_row(&receipt, "Date"), Some("06/12/2026 00:30"));
    let today = shop.today_report();
    assert_eq!(today["summary"]["order_count"], 1);
    assert_eq!(today["from_date"], "2026-12-05T21:00:00.000000Z");
    assert_eq!(
        count(&mut shop, json!({"from_date": "2026-12-06", "to_date": "2026-12-06"})),
        1
    );
    assert_eq!(
        count(&mut shop, json!({"from_date": "2026-12-05", "to_date": "2026-12-05"})),
        0
    );
    assert_eq!(orders_on(&mut shop, "2026-12-06").len(), 1);
    assert_eq!(orders_on(&mut shop, "2026-12-05").len(), 0);

    assert_eq!(
        shop.call_err("settings_save", json!({"values": {"time_zone": "Mars/Base"}}))
            .0,
        "validation"
    );
    shop.call(
        "settings_save",
        json!({"values": {"time_zone": "Europe/London"}}),
    )
    .unwrap();
    let receipt = shop
        .call("document_get", json!({"kind": "receipt", "id": id}))
        .unwrap();
    assert_eq!(find_row(&receipt, "Date"), Some("05/12/2026 21:30"));
    let today = shop.today_report();
    assert_eq!(today["summary"]["order_count"], 1);
    assert_eq!(today["from_date"], "2026-12-05T00:00:00.000000Z");
    assert_eq!(
        count(&mut shop, json!({"from_date": "2026-12-05", "to_date": "2026-12-05"})),
        1
    );
    assert_eq!(
        count(&mut shop, json!({"from_date": "2026-12-06", "to_date": "2026-12-06"})),
        0
    );
    assert_eq!(orders_on(&mut shop, "2026-12-05").len(), 1);

    assert_eq!(
        shop.call_err(
            "document_get",
            json!({"kind": "receipt", "id": id, "utc_offset_minutes": 180})
        )
        .0,
        "validation"
    );
}

#[test]
fn the_day_end_keeps_a_late_night_in_the_same_report_day() {
    let mut shop = Shop::new();
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("settings_save");
    let soap = shop.product("Soap", &[("Bar", "4.00")])[0];
    for wrong in ["06:30", "6:00", "07:00", "24:00", "02:60", ""] {
        assert_eq!(
            shop.call_err("settings_save", json!({"values": {"day_ends_at": wrong}}))
                .0,
            "validation",
            "{wrong:?}"
        );
    }
    shop.call("settings_save", json!({"values": {"day_ends_at": "06:00"}}))
        .unwrap();
    shop.call("settings_save", json!({"values": {"day_ends_at": "02:00"}}))
        .unwrap();
    shop.freeze_clock("2026-12-05T22:30:00.000000Z"); // 01:30 on 6 December: still the 5th
    shop.sell(&[(soap, 1, "4.00")], "4.00", "card", None);
    shop.freeze_clock("2026-12-05T23:30:00.000000Z"); // 02:30: the 6th has begun
    shop.sell(&[(soap, 1, "4.00")], "4.00", "card", None);

    let today = shop.today_report();
    assert_eq!(today["summary"]["order_count"], 1);
    assert_eq!(today["from_date"], "2026-12-05T23:00:00.000000Z");
    let printed = shop
        .call("document_get", json!({"kind": "report", "preset": "today"}))
        .unwrap();
    assert_eq!(find_row(&printed, "From"), Some("06/12/2026 02:00"));
    assert_eq!(find_row(&printed, "To"), Some("07/12/2026 01:59"));

    shop.freeze_clock("2026-12-05T22:45:00.000000Z"); // 01:45: the night of the 5th
    let night = shop.today_report();
    assert_eq!(night["summary"]["order_count"], 1);
    assert_eq!(night["from_date"], "2026-12-04T23:00:00.000000Z");
    assert_eq!(night["to_date"], "2026-12-05T22:59:59.999999Z");

    // A picked date is a business day too: the 01:30 sale is on the 5th, the 02:30 sale on the 6th.
    let fifth = day_report(&mut shop, "2026-12-05");
    assert_eq!(fifth["summary"]["order_count"], 1);
    assert_eq!(fifth["from_date"], "2026-12-04T23:00:00.000000Z");
    let sixth = day_report(&mut shop, "2026-12-06");
    assert_eq!(sixth["summary"]["order_count"], 1);
    assert_eq!(sixth["from_date"], "2026-12-05T23:00:00.000000Z");
}

#[test]
fn a_picked_date_ends_at_the_day_end_so_a_night_sale_stays_on_the_day_before() {
    let mut shop = Shop::new();
    shop.call(
        "settings_save",
        json!({"values": {"language": "en", "day_ends_at": "04:00"}}),
    )
    .expect("settings_save");
    let cake = shop.product("Cake", &[("Slice", "50.00")])[0];
    let tea = shop.product("Tea", &[("Cup", "20.00")])[0];
    let mint = shop.product("Mint", &[("Tin", "7.00")])[0];
    shop.freeze_clock("2026-12-18T09:00:00.000000Z"); // 12:00 on 18 December in Damascus
    shop.sell(&[(tea, 1, "20.00")], "20.00", "card", None);
    shop.freeze_clock("2026-12-18T22:30:00.000000Z"); // 01:30 on 19 December: still the 18th's day
    shop.sell(&[(cake, 1, "50.00")], "50.00", "card", None);

    // That night, "Today" and the picked 18th show the same thing.
    let today = shop.today_report();
    let night_of_18th = day_report(&mut shop, "2026-12-18");
    assert_eq!(today["summary"]["total_sales"], "70.00");
    assert_eq!(night_of_18th["summary"]["total_sales"], "70.00");
    assert_eq!(night_of_18th["from_date"], today["from_date"]);
    assert_eq!(night_of_18th["to_date"], today["to_date"]);

    shop.freeze_clock("2026-12-19T02:00:00.000000Z"); // 05:00 on 19 December: the 19th has begun
    shop.sell(&[(mint, 1, "7.00")], "7.00", "card", None);

    // The next afternoon the owner reviews the 18th: the 01:30 sale is still on it.
    shop.freeze_clock("2026-12-19T12:00:00.000000Z");
    let eighteenth = day_report(&mut shop, "2026-12-18");
    assert_eq!(eighteenth["summary"]["order_count"], 2);
    assert_eq!(eighteenth["summary"]["total_sales"], "70.00");
    assert_eq!(eighteenth["from_date"], "2026-12-18T01:00:00.000000Z");
    assert_eq!(eighteenth["to_date"], "2026-12-19T00:59:59.999999Z");
    assert_eq!(orders_on(&mut shop, "2026-12-18").len(), 2);

    let nineteenth = day_report(&mut shop, "2026-12-19");
    assert_eq!(nineteenth["summary"]["total_sales"], "7.00");
    assert_eq!(orders_on(&mut shop, "2026-12-19").len(), 1);
    let today = shop.today_report();
    assert_eq!(today["summary"]["total_sales"], "7.00");
    assert_eq!(nineteenth["from_date"], today["from_date"]);
    assert_eq!(nineteenth["to_date"], today["to_date"]);

    // Two picked days are two business days back to back.
    let both = shop
        .call("sales_report", json!({"from_date": "2026-12-18", "to_date": "2026-12-19"}))
        .expect("sales_report");
    assert_eq!(both["summary"]["total_sales"], "77.00");

    // The printed report names the same window.
    let printed = shop
        .call(
            "document_get",
            json!({"kind": "report", "from_date": "2026-12-18", "to_date": "2026-12-18"}),
        )
        .unwrap();
    assert_eq!(find_row(&printed, "From"), Some("18/12/2026 04:00"));
    assert_eq!(find_row(&printed, "To"), Some("19/12/2026 03:59"));
}

#[test]
fn reports_filter_by_cashier_and_shift_and_break_down_each_cashier() {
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
    shop.add_cashier("sara");
    let owner_id = shop.call("auth_me", json!({})).expect("auth_me")["user"]["id"].clone();
    let soap = shop.product("Soap", &[("Bar", "2.00")])[0];
    shop.freeze_clock("2026-11-22T08:00:00.000000Z");
    let drawer = shop.open_drawer("10.00");
    shop.freeze_clock("2026-11-22T08:10:00.000000Z");
    shop.sell(&[(soap, 2, "2.00")], "4.00", "cash", None);
    shop.login("sara", "password2");
    let sara_id = shop.call("auth_me", json!({})).expect("auth_me")["user"]["id"].clone();
    shop.freeze_clock("2026-11-22T08:20:00.000000Z");
    shop.sell(&[(soap, 3, "2.00")], "6.00", "card", None);
    shop.freeze_clock("2026-11-22T08:30:00.000000Z");
    shop.sell(&[(soap, 1, "2.00")], "2.00", "cash", None);
    shop.freeze_clock("2026-11-22T08:40:00.000000Z");
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "16.00"}),
    )
    .expect("register_close");
    shop.login(OWNER, OWNER_PASSWORD);
    shop.freeze_clock("2026-11-22T09:00:00.000000Z");
    let late = shop.sell(&[(soap, 2, "2.00")], "4.00", "card", None);
    shop.cancel(&late["sale"]["id"]).expect("cancel");

    // The owner's second sale (4.00 by card) was cancelled: it is no sale, so the owner has one
    // order and took no card money, and no refund or return is theirs.
    let report = shop.today_report();
    assert_eq!(report["summary"]["total_sales"], "12.00");
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "4.00"}));
    assert_eq!(report["cashier"], Value::Null);
    assert_eq!(report["shift"], Value::Null);
    assert_eq!(
        report["cashiers"],
        json!([{"id": owner_id, "username": "owner"}, {"id": sara_id, "username": "sara"}])
    );
    assert_eq!(
        report["by_cashier"],
        json!([
            {"user_id": owner_id, "username": "owner", "order_count": 1, "total_sales": "4.00",
             "return_count": 0, "returns_total": "0.00", "cash_taken": "4.00", "card_taken": "0.00",
             "cash_refunded": "0.00", "card_refunded": "0.00"},
            {"user_id": sara_id, "username": "sara", "order_count": 2, "total_sales": "8.00",
             "return_count": 0, "returns_total": "0.00", "cash_taken": "2.00", "card_taken": "6.00",
             "cash_refunded": "0.00", "card_refunded": "0.00"},
        ])
    );

    let sara = shop
        .call(
            "sales_report",
            json!({"preset": "today", "cashier_id": sara_id}),
        )
        .expect("sales_report for sara");
    assert_eq!(sara["cashier"], json!({"id": sara_id, "username": "sara"}));
    assert_eq!(sara["summary"]["total_sales"], "8.00");
    assert_eq!(sara["summary"]["order_count"], 2);
    assert_eq!(sara["split"]["cash"], "2.00");
    assert_eq!(sara["split"]["card"], "6.00");
    assert_eq!(sara["returns"]["count"], 0);
    assert_eq!(sara["by_cashier"].as_array().expect("rows").len(), 1);

    let shift = shop
        .call("sales_report", json!({"shift_id": drawer}))
        .expect("sales_report for the shift");
    assert_eq!(
        shift["shift"],
        json!({"id": drawer, "opened_at": "2026-11-22T08:00:00.000000Z",
               "closed_at": "2026-11-22T08:40:00.000000Z", "opened_by_username": "owner"})
    );
    assert_eq!(shift["period_label"], "shift");
    assert_eq!(shift["summary"]["total_sales"], "12.00");
    assert_eq!(shift["summary"]["order_count"], 3);
    assert_eq!(shift["returns"]["count"], 0);
    let both = shop
        .call(
            "sales_report",
            json!({"shift_id": drawer, "cashier_id": sara_id}),
        )
        .expect("sara in the shift");
    assert_eq!(both["summary"]["total_sales"], "8.00");

    for (input, code) in [
        (json!({"shift_id": drawer, "preset": "today"}), "validation"),
        (
            json!({"shift_id": drawer, "from_date": "2026-11-22"}),
            "validation",
        ),
        (json!({"shift_id": 999}), "not_found"),
        (json!({"cashier_id": 999}), "not_found"),
    ] {
        assert_eq!(
            shop.call_err("sales_report", input.clone()).0,
            code,
            "{input}"
        );
    }

    let printed = shop
        .call(
            "document_get",
            json!({"kind": "report", "shift_id": drawer, "cashier_id": sara_id}),
        )
        .unwrap();
    let lines = printed["lines"].as_array().unwrap();
    assert_eq!(
        lines[..10],
        [
            json!({"type": "text", "text": "Test Shop", "align": "center", "size": "large", "bold": true}),
            json!({"type": "text", "text": "Welcome", "align": "center", "size": "normal", "bold": false}),
            json!({"type": "text", "text": "Sales report", "align": "center", "size": "normal", "bold": true}),
            json!({"type": "text", "text": "Shift", "align": "center", "size": "normal", "bold": false}),
            json!({"type": "row", "label": "From", "value": "22/11/2026 11:00", "bold": false}),
            json!({"type": "row", "label": "To", "value": "22/11/2026 11:40", "bold": false}),
            json!({"type": "row", "label": "Printed", "value": "22/11/2026 12:00", "bold": false}),
            json!({"type": "row", "label": "Cashier", "value": "sara", "bold": false}),
            json!({"type": "row", "label": "Shift", "value": format!("#{drawer} · owner"), "bold": false}),
            json!({"type": "rule"}),
        ]
    );
    assert!(lines.contains(&json!({"type": "text", "text": "By cashier", "align": "center", "size": "normal", "bold": true})));
    assert!(lines.contains(&json!({"type": "text", "text": "sara", "align": "start", "size": "normal", "bold": true})));
    assert_eq!(find_row(&printed, "Cash taken"), Some("2.00 SYP"));
    assert_eq!(find_row(&printed, "Card taken"), Some("6.00 SYP"));
}

// docs/level-understanding.md — "What the owner does -> 4. See sales" (returns & collections on the day they happen)
#[test]
fn next_day_return_and_debt_collection_stay_on_their_own_days_and_leave_day_one_unchanged() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");

    let tea = shop.product("Tea", &[("Cup", "4.00")])[0];
    let cake = shop.product("Cake", &[("Slice", "5.00")])[0];
    let lina_id = shop
        .call("customer_create", json!({"name": "Lina"}))
        .expect("create Lina")["id"]
        .as_i64()
        .unwrap();

    // Day 1: open drawer, cash sale 13.00, pay-later sale 15.00, close drawer at 53.00.
    let d1 = shop.open_drawer("40.00");
    let sale1 = shop.sell(&[(tea, 2, "4.00"), (cake, 1, "5.00")], "13.00", "cash", None);
    let tea_item_id = sale1["sale"]["items"][0]["id"].as_i64().unwrap();
    let sale2 = shop
        .call(
            "sale_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "lines": [{"variant": cake, "quantity": 3, "expected_unit_price": "5.00"}],
                "method": "cash",
                "amount_paid": "0.00",
                "customer_id": lina_id,
            }),
        )
        .expect("sale 2");
    let lina_debt_id = shop.rows("debts_list", json!({})).expect("debts")[0]["id"]
        .as_i64()
        .unwrap();
    assert_eq!(sale2["sale"]["total"], "15.00");
    shop.call("register_close", json!({"id": d1, "counted_total": "53.00"}))
        .expect("close day 1");

    // Day 2: open drawer matching Day 1 count, return 1 Tea (4.00 cash), collect 6.00 cash on Lina's debt.
    shop.freeze_clock("2026-06-16T09:00:00.000000Z");
    let d2_open = shop
        .call(
            "register_open",
            json!({"client_reference": Uuid::new_v4().to_string(), "opening_float": "53.00"}),
        )
        .expect("open day 2");
    assert_eq!(d2_open["session"]["opening_difference"], "0.00");
    let d2 = d2_open["session"]["id"].as_i64().unwrap();

    shop.call(
        "sale_return",
        json!({
            "id": sale1["sale"]["id"],
            "lines": [{"item_id": tea_item_id, "quantity": 1}],
            "reason": "Next day return",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("day 2 return");
    shop.receive(lina_debt_id, "6.00", "cash");

    let d2_close = shop
        .call("register_close", json!({"id": d2, "counted_total": "55.00"}))
        .expect("close day 2");
    assert_eq!(d2_close["summary"]["expected"], "55.00");
    assert_eq!(d2_close["summary"]["difference"], "0.00");

    // Day 1 report still holds its original figures with zero returns and zero collections.
    let r1 = shop
        .call(
            "sales_report",
            json!({"from_date": "2026-06-15", "to_date": "2026-06-15"}),
        )
        .expect("day 1 report");
    assert_eq!(r1["summary"]["total_sales"], "28.00");
    assert_eq!(r1["returns"]["count"], 0);
    assert_eq!(r1["returns"]["total"], "0.00");
    assert_eq!(r1["net_sales"], "28.00");
    assert_eq!(r1["collections"]["total"], "0.00");

    // Day 2 report records the return (-4.00 net sales) and the 6.00 collection.
    let r2 = shop
        .call(
            "sales_report",
            json!({"from_date": "2026-06-16", "to_date": "2026-06-16"}),
        )
        .expect("day 2 report");
    assert_eq!(r2["summary"]["total_sales"], "0.00");
    assert_eq!(r2["returns"]["count"], 1);
    assert_eq!(r2["returns"]["total"], "4.00");
    assert_eq!(r2["returns"]["cash"], "4.00");
    assert_eq!(r2["net_sales"], "-4.00");
    assert_eq!(r2["collections"]["sale_payments"], "6.00");
    assert_eq!(r2["collections"]["total"], "6.00");

    // Combined two-day report reconciles net sales (28 - 4 = 24) and net Tea quantity (2 - 1 = 1).
    let combined = shop
        .call(
            "sales_report",
            json!({"from_date": "2026-06-15", "to_date": "2026-06-16"}),
        )
        .expect("combined report");
    assert_eq!(combined["summary"]["total_sales"], "28.00");
    assert_eq!(combined["returns"]["total"], "4.00");
    assert_eq!(combined["net_sales"], "24.00");
    assert_eq!(combined["collections"]["total"], "6.00");
    let best = combined["best_sellers"].as_array().unwrap();
    let tea_best = find_by_str(best, "product_name", "Tea");
    assert_eq!(tea_best["quantity_sold"], 1);
    assert_eq!(tea_best["revenue"], "4.00");

    // Day 1 closed session remains untouched.
    let sessions = shop.call("register_sessions", json!({})).expect("sessions");
    let day1_session = sessions
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"].as_i64() == Some(d1))
        .unwrap();
    assert_eq!(day1_session["expected_total"], "53.00");
    assert_eq!(day1_session["closing_count"], "53.00");
}

// docs/level-understanding.md — "4. See sales" (Today, This week, This month) & ESSENTIALS-PLAN.md Phase 6 "Day end for late shops"
#[test]
fn report_presets_separate_today_this_week_this_month_and_late_night_month_boundary() {
    let mut shop = Shop::new();
    let item = shop.product("Item", &[("Unit", "1.00")])[0];

    // Last month (May 31): 100.00
    shop.freeze_clock("2026-05-31T09:00:00.000000Z");
    shop.sell(&[(item, 100, "1.00")], "100.00", "card", None);

    // Earlier this month, outside this week (June 5): 50.00
    shop.freeze_clock("2026-06-05T09:00:00.000000Z");
    shop.sell(&[(item, 50, "1.00")], "50.00", "card", None);

    // Yesterday, inside this week (Tuesday June 16): 20.00
    shop.freeze_clock("2026-06-16T09:00:00.000000Z");
    shop.sell(&[(item, 20, "1.00")], "20.00", "card", None);

    // Today (Wednesday June 17): 10.00
    shop.freeze_clock("2026-06-17T09:00:00.000000Z");
    shop.sell(&[(item, 10, "1.00")], "10.00", "card", None);

    assert_eq!(
        shop.call("sales_report", json!({"preset": "today"})).unwrap()["summary"]["total_sales"],
        "10.00"
    );
    assert_eq!(
        shop.call("sales_report", json!({"preset": "this_week"})).unwrap()["summary"]["total_sales"],
        "30.00"
    );
    assert_eq!(
        shop.call("sales_report", json!({"preset": "this_month"})).unwrap()["summary"]["total_sales"],
        "80.00"
    );
    assert_eq!(
        shop.call("sales_report", json!({"preset": "allTime"})).unwrap()["summary"]["total_sales"],
        "180.00"
    );

    // Late-night month boundary with day_ends_at = 03:00 in Asia/Damascus (UTC+3):
    // 2026-06-30 22:30 UTC == 2026-07-01 01:30 Damascus, still before 03:00 -> still June!
    shop.call("settings_save", json!({"values": {"day_ends_at": "03:00"}}))
        .expect("day_ends_at 03:00");
    shop.freeze_clock("2026-06-30T22:30:00.000000Z");
    shop.sell(&[(item, 7, "1.00")], "7.00", "card", None);
    assert_eq!(
        shop.call("sales_report", json!({"preset": "this_month"})).unwrap()["summary"]["total_sales"],
        "87.00"
    );

    // At 2026-07-01 00:00 UTC == 2026-07-01 03:00 Damascus, the new business month starts.
    shop.freeze_clock("2026-07-01T00:00:00.000000Z");
    assert_eq!(
        shop.call("sales_report", json!({"preset": "this_month"})).unwrap()["summary"]["total_sales"],
        "0.00"
    );
}

// docs/level-understanding.md — "4. See sales" ("the top ten items by quantity sold less quantity returned")
#[test]
fn top_ten_best_sellers_caps_at_ten_ranks_by_net_quantity() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T10:00:00.000000Z");

    let mut variant_ids = Vec::new();
    for i in 1..=12 {
        let name = format!("Item{i:02}");
        variant_ids.push(shop.product(&name, &[("Unit", "1.00")])[0]);
    }

    // Sell Item01 qty 1, Item02 qty 2, ..., Item12 qty 12.
    let mut sale_id_11 = None;
    let mut item_id_11 = None;
    let mut sale_id_12 = None;
    let mut item_id_12 = None;
    for (idx, &variant) in variant_ids.iter().enumerate() {
        let qty = (idx + 1) as i64;
        let total = format!("{qty}.00");
        let sale = shop.sell(&[(variant, qty, "1.00")], &total, "card", None);
        if qty == 11 {
            sale_id_11 = Some(sale["sale"]["id"].clone());
            item_id_11 = Some(sale["sale"]["items"][0]["id"].as_i64().unwrap());
        }
        if qty == 12 {
            sale_id_12 = Some(sale["sale"]["id"].clone());
            item_id_12 = Some(sale["sale"]["items"][0]["id"].as_i64().unwrap());
        }
    }

    // Return all 11 of Item11 (net 0) and 10 of Item12 (net 2).
    shop.call(
        "sale_return",
        json!({
            "id": sale_id_11.unwrap(),
            "lines": [{"item_id": item_id_11.unwrap(), "quantity": 11}],
            "reason": "Full return",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return item11");
    shop.call(
        "sale_return",
        json!({
            "id": sale_id_12.unwrap(),
            "lines": [{"item_id": item_id_12.unwrap(), "quantity": 10}],
            "reason": "Partial return",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return item12");

    let report = shop.today_report();
    let best = report["best_sellers"].as_array().unwrap();
    assert_eq!(best.len(), 10, "best_sellers must cap at top 10");
    assert_eq!(best[0]["product_name"], "Item10");
    assert_eq!(best[0]["quantity_sold"], 10);

    let names: Vec<&str> = best
        .iter()
        .map(|b| b["product_name"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&"Item01"), "lowest net qty Item01 should fall outside top 10");
    let item12 = best
        .iter()
        .find(|b| b["product_name"] == "Item12")
        .expect("Item12 with net qty 2 should appear in top 10");
    assert_eq!(item12["quantity_sold"], 2);
    assert_eq!(item12["revenue"], "2.00");
}

#[test]
fn returned_only_period_has_no_best_sellers_and_keeps_negative_net_items() {
    let mut shop = Shop::new();
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("settings_save");
    let jacket = shop.product("Jacket", &[("Large", "50.00")])[0];

    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let sold = shop.sell(&[(jacket, 2, "50.00")], "100.00", "card", None);
    let jacket_line = sold["sale"]["items"][0]["id"].as_i64().unwrap();

    shop.freeze_clock("2026-11-23T10:00:00.000000Z");
    shop.call(
        "sale_return",
        json!({
            "id": sold["sale"]["id"],
            "lines": [{"item_id": jacket_line, "quantity": 2}],
            "reason": "Wrong size",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return jackets");

    let report = shop.today_report();
    assert_eq!(report["best_sellers"], json!([]));
    assert_eq!(report["summary"]["total_items_sold"], -2);
    assert_eq!(report["returns"]["total"], "100.00");
    assert_eq!(report["net_sales"], "-100.00");

    let printed = shop
        .call("document_get", json!({"kind": "report", "preset": "today"}))
        .expect("printed report");
    let text = doc_text(&printed);
    assert!(!text.contains("Top items"), "unexpected Top items in:\n{text}");
    assert!(!text.contains("Jacket"), "unexpected Jacket in:\n{text}");
}

#[test]
fn best_sellers_lists_coffee_and_omits_returned_jacket_from_yesterday() {
    let mut shop = Shop::new();
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("settings_save");
    let jacket = shop.product("Jacket", &[("Large", "50.00")])[0];
    let coffee = shop.product("Coffee", &[("Cup", "5.00")])[0];

    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let sold = shop.sell(&[(jacket, 2, "50.00")], "100.00", "card", None);
    let jacket_line = sold["sale"]["items"][0]["id"].as_i64().unwrap();

    shop.freeze_clock("2026-11-23T10:00:00.000000Z");
    shop.call(
        "sale_return",
        json!({
            "id": sold["sale"]["id"],
            "lines": [{"item_id": jacket_line, "quantity": 2}],
            "reason": "Wrong size",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return jackets");
    shop.sell(&[(coffee, 3, "5.00")], "15.00", "card", None);

    let report = shop.today_report();
    let best = report["best_sellers"].as_array().unwrap();
    assert_eq!(best.len(), 1, "expected only Coffee in best_sellers: {best:?}");
    assert_eq!(best[0]["product_name"], "Coffee");
    assert_eq!(best[0]["quantity_sold"], 3);
    assert_eq!(best[0]["revenue"], "15.00");
    assert_eq!(report["summary"]["total_items_sold"], 1);
    assert_eq!(report["summary"]["total_sales"], "15.00");
    assert_eq!(report["returns"]["total"], "100.00");
    assert_eq!(report["net_sales"], "-85.00");

    let printed = shop
        .call("document_get", json!({"kind": "report", "preset": "today"}))
        .expect("printed report");
    let text = doc_text(&printed);
    assert!(text.contains("Top items"), "missing Top items in:\n{text}");
    assert!(text.contains("Coffee"), "missing Coffee in:\n{text}");
    assert!(!text.contains("Jacket"), "unexpected Jacket in:\n{text}");
}

#[test]
fn best_sellers_shows_net_quantity_when_sold_and_partially_returned_in_same_period() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-23T10:00:00.000000Z");
    let coffee = shop.product("Coffee", &[("Cup", "5.00")])[0];

    let sold = shop.sell(&[(coffee, 5, "5.00")], "25.00", "card", None);
    let coffee_line = sold["sale"]["items"][0]["id"].as_i64().unwrap();
    shop.call(
        "sale_return",
        json!({
            "id": sold["sale"]["id"],
            "lines": [{"item_id": coffee_line, "quantity": 2}],
            "reason": "Too many",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return coffees");

    let report = shop.today_report();
    let best = report["best_sellers"].as_array().unwrap();
    assert_eq!(best.len(), 1, "expected Coffee in best_sellers: {best:?}");
    assert_eq!(best[0]["product_name"], "Coffee");
    assert_eq!(best[0]["quantity_sold"], 3);
    assert_eq!(best[0]["revenue"], "15.00");
    assert_eq!(report["summary"]["total_items_sold"], 3);
}

// ESSENTIALS-PLAN.md Phase 6 — "sales_report" (cashier_id isolates sales, returns, collections, and manual debts)
#[test]
fn cashier_filtered_report_isolates_sales_returns_collections_and_manual_debts_per_actor() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T10:00:00.000000Z");
    shop.add_cashier("maya");

    let users = shop.call("users_list", json!({})).expect("users");
    let id_of = |name: &str| -> i64 {
        users
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["username"] == name)
            .unwrap()["id"]
            .as_i64()
            .unwrap()
    };
    let owner_id = id_of(OWNER);
    let maya_id = id_of("maya");

    let item = shop.product("Meal", &[("Plate", "1.00")])[0];
    let zaid_id = shop
        .call("customer_create", json!({"name": "Zaid"}))
        .expect("zaid")["id"]
        .as_i64()
        .unwrap();

    // Maya opens drawer, sells 10.00 cash + 20.00 pay-later, collects 5.00 cash.
    shop.login("maya", "password2");
    shop.open_drawer("50.00");
    let sale1 = shop.sell(&[(item, 10, "1.00")], "10.00", "cash", None);
    let s1_item = sale1["sale"]["items"][0]["id"].as_i64().unwrap();
    shop.call(
        "sale_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "lines": [{"variant": item, "quantity": 20, "expected_unit_price": "1.00"}],
            "method": "cash",
            "amount_paid": "0.00",
            "customer_id": zaid_id,
        }),
    )
    .expect("maya pay later");
    let zaid_debt = shop.rows("debts_list", json!({})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    shop.receive(zaid_debt, "5.00", "cash");

    // Owner sells 15.00 card, adds 8.00 manual debt, collects 4.00 card, returns 3.00 cash on maya's Sale 1.
    shop.login(OWNER, OWNER_PASSWORD);
    shop.sell(&[(item, 15, "1.00")], "15.00", "card", None);
    shop.call(
        "debt_create",
        json!({"client_reference": Uuid::new_v4().to_string(), "customer_id": zaid_id, "original_amount": "8.00"}),
    )
    .expect("owner manual debt");
    shop.receive(zaid_debt, "4.00", "card");
    shop.call(
        "sale_return",
        json!({
            "id": sale1["sale"]["id"],
            "lines": [{"item_id": s1_item, "quantity": 3}],
            "reason": "Partial refund",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("owner return");

    let maya_report = shop
        .call("sales_report", json!({"preset": "today", "cashier_id": maya_id}))
        .expect("maya report");
    assert_eq!(maya_report["cashier"]["username"], "maya");
    assert_eq!(maya_report["summary"]["order_count"], 2);
    assert_eq!(maya_report["summary"]["total_sales"], "30.00");
    assert_eq!(maya_report["collections"]["total"], "5.00");
    assert_eq!(maya_report["returns"]["total"], "0.00");
    assert_eq!(maya_report["net_sales"], "30.00");
    assert_eq!(maya_report["manual_debts"]["total"], "0.00");

    let owner_report = shop
        .call("sales_report", json!({"preset": "today", "cashier_id": owner_id}))
        .expect("owner report");
    assert_eq!(owner_report["cashier"]["username"], OWNER);
    assert_eq!(owner_report["summary"]["order_count"], 1);
    assert_eq!(owner_report["summary"]["total_sales"], "15.00");
    assert_eq!(owner_report["collections"]["total"], "4.00");
    assert_eq!(owner_report["returns"]["total"], "3.00");
    assert_eq!(owner_report["returns"]["cash"], "3.00");
    assert_eq!(owner_report["net_sales"], "12.00");
    assert_eq!(owner_report["manual_debts"]["count"], 1);
    assert_eq!(owner_report["manual_debts"]["total"], "8.00");

    let all_report = shop.today_report();
    assert_eq!(all_report["summary"]["total_sales"], "45.00");
    assert_eq!(all_report["collections"]["total"], "9.00");
    assert_eq!(all_report["returns"]["total"], "3.00");
    assert_eq!(all_report["net_sales"], "42.00");
    assert_eq!(all_report["manual_debts"]["total"], "8.00");
}

// ESSENTIALS-PLAN.md Phase 7 — "Reports read only the period asked for. The figures do not change."
// A report with no period (All time) and one with a period are written differently in SQL. They
// must still agree: a period that holds every sale, or only one open end, gives the same figures.
#[test]
fn a_report_gives_the_same_figures_with_no_period_a_wide_period_or_one_open_end() {
    // Everything but the period's own label and dates, which differ by design.
    fn figures(report: &Value) -> Value {
        let mut report = report.clone();
        for field in ["period_label", "from_date", "to_date"] {
            report.as_object_mut().unwrap().remove(field);
        }
        report
    }
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let users = shop.call("users_list", json!({})).expect("users");
    let id_of = |name: &str| users.as_array().unwrap().iter().find(|u| u["username"] == name).unwrap()["id"].clone();
    let (owner_id, sara_id) = (id_of(OWNER), id_of("sara"));

    // Day one: the owner sells for cash, by card and on credit, and adds a debt by hand.
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    shop.open_drawer("50.00");
    let cash_sale = shop.sell(&[(tea, 3, "10.00")], "30.00", "cash", None);
    shop.sell(&[(tea, 2, "10.00")], "20.00", "card", None);
    shop.sell(&[(tea, 4, "10.00")], "10.00", "cash", Some("Zaid"));
    let hala_debt = shop.debt("Hala", "12.00")["debt"]["id"].as_i64().unwrap();
    // Sara sells one more and collects on the credit sale.
    shop.login("sara", "password2");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "card", None);
    let zaid_debt = shop.rows("debts_list", json!({"search": "Zaid"})).unwrap()[0]["id"].as_i64().unwrap();
    shop.receive(zaid_debt, "7.00", "cash");

    // Day two: Sara collects on both debts, the owner returns one cup, cancels a sale and
    // reverses one of the collections.
    shop.freeze_clock("2026-06-16T09:00:00.000000Z");
    shop.receive(zaid_debt, "5.00", "cash");
    let on_hala = shop.receive(hala_debt, "4.00", "card")["payment"]["id"].clone();
    shop.login(OWNER, OWNER_PASSWORD);
    let item = cash_sale["sale"]["items"][0]["id"].as_i64().unwrap();
    shop.call(
        "sale_return",
        json!({
            "id": cash_sale["sale"]["id"], "lines": [{"item_id": item, "quantity": 1}],
            "reason": "One cup back", "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return");
    let late = shop.sell(&[(tea, 5, "10.00")], "50.00", "card", None);
    shop.cancel(&late["sale"]["id"]).expect("cancel");
    shop.call(
        "debt_payment_reverse",
        json!({"id": on_hala, "reason": "Wrong amount", "client_reference": Uuid::new_v4().to_string()}),
    )
    .expect("reverse");

    for cashier in [None, Some(owner_id), Some(sara_id)] {
        let ask = |mut period: Value| {
            if let Some(id) = &cashier {
                period["cashier_id"] = id.clone();
            }
            period
        };
        let mut shop_report = |period: Value| shop.call("sales_report", ask(period)).expect("sales_report");
        let all_time = shop_report(json!({}));
        for period in [
            json!({"from_date": "2026-01-01", "to_date": "2026-12-31"}),
            json!({"from_date": "2026-01-01"}),
            json!({"to_date": "2026-12-31"}),
            json!({"preset": "allTime"}),
        ] {
            assert_eq!(
                figures(&shop_report(period.clone())),
                figures(&all_time),
                "cashier {cashier:?}, period {period}"
            );
        }
        if cashier.is_none() {
            // The figures are real, not an empty report that is equal to itself. Of the five sales,
            // the one cancelled is not an order, and neither is it one of the returns.
            assert_eq!(all_time["summary"]["order_count"], 4);
            assert_eq!(all_time["cancelled"]["count"], 1);
            assert_eq!(all_time["returns"]["count"], 1);
            assert_eq!(all_time["manual_debts"]["total"], "12.00");
            assert_eq!(all_time["collections"]["total"], "12.00");
            assert_eq!(all_time["by_cashier"].as_array().unwrap().len(), 2);
        }
    }
}

// ESSENTIALS-PLAN.md Phase 6 — "One shop time" & "Day end for late shops"
// Bad day-end values, the 02:00 window with its printed From/To rows, picked dates, a bad time
// zone and the refused `utc_offset_minutes` are checked in `the_day_end_keeps_a_late_night_in_the_same_report_day`
// and `a_sale_near_midnight_has_one_date_everywhere_in_the_shop_zone`; this test keeps what they do not.
#[test]
fn daily_copies_use_calendar_dates_and_resetting_the_day_end_or_switching_to_utc_moves_the_sale() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T10:00:00.000000Z"); // 13:00 on 2026-06-15 in Asia/Damascus (UTC+3)

    // The shop day now ends at 02:00. This first write of 2026-06-15 makes that day's copy.
    shop.call(
        "settings_save",
        json!({"values": {"day_ends_at": "02:00", "language": "en"}}),
    )
    .expect("set day_ends_at 02:00");

    // 2026-06-15 22:30 UTC is 2026-06-16 01:30 in Asia/Damascus: a new calendar day, but still
    // before the 02:00 day end. This is the first write of that calendar day.
    shop.freeze_clock("2026-06-15T22:30:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "4.00")])[0];
    let sale = shop.sell(&[(tea, 1, "4.00")], "4.00", "card", None);

    // The daily copy is named by the calendar date, ignoring day_ends_at: there is a second copy for
    // 2026-06-16 even though the shop day is still 2026-06-15.
    let copies = shop.call("daily_copies_list", json!({})).expect("daily copies");
    let copies = copies.as_array().unwrap();
    assert_eq!(copies.len(), 2, "{copies:?}");
    assert!(
        copies[0]["name"].as_str().unwrap().contains("20260616"),
        "newest daily copy should use calendar date 20260616: {copies:?}"
    );
    assert!(
        copies[1]["name"].as_str().unwrap().contains("20260615"),
        "older daily copy should use calendar date 20260615: {copies:?}"
    );

    // With the default 00:00 day end, 01:30 on 16 June is already the 16th's business day.
    shop.call("settings_save", json!({"values": {"day_ends_at": "00:00"}}))
        .expect("set day_ends_at 00:00");
    let today = shop.today_report();
    assert_eq!(today["from_date"], "2026-06-15T21:00:00.000000Z"); // 16 June 00:00 in Damascus
    assert_eq!(today["summary"]["total_sales"], "4.00");

    // Switching shop time_zone to UTC places the 22:30 UTC sale on 2026-06-15 (and off 2026-06-16).
    let report_of = |shop: &mut Shop, day: &str| {
        shop.call("sales_report", json!({"from_date": day, "to_date": day}))
            .unwrap_or_else(|error| panic!("report for {day}: {error}"))
    };
    shop.call("settings_save", json!({"values": {"time_zone": "UTC"}}))
        .expect("switch to UTC");
    assert_eq!(report_of(&mut shop, "2026-06-15")["summary"]["total_sales"], "4.00");
    assert_eq!(report_of(&mut shop, "2026-06-16")["summary"]["total_sales"], "0.00");

    // Document receipt shows UTC time 15/06/2026 22:30.
    let doc = doc_text(
        &shop
            .call("document_get", json!({"kind": "receipt", "id": sale["sale"]["id"]}))
            .expect("utc receipt"),
    );
    assert!(doc.contains("15/06/2026 22:30"), "receipt should show UTC time:\n{doc}");
}

// ---- Paging the payment list: `limit`, `offset` and `next_offset` ---------------------------

/// A shop whose payment list holds 8 payments across 5 minutes, and one more from the day before:
///   minute 0: sale of 10.00      minute 1: debt payment 1.00, sale of 20.00
///   minute 2: debt payment 2.00, sale of 30.00      minute 3: debt payment 3.00, sale of 40.00
///   minute 4: sale of 50.00
/// Sales are paid by card and the debt payments are "other", so the method filter splits them.
/// A debt payment and a sale payment of the same minute are a tie: the debt one comes first.
/// The older payment, a part payment of 5.00 by card, is at 2026-11-21T10:00 (the day before).
fn shop_with_nine_payments() -> Shop {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    shop.freeze_clock("2026-11-21T10:00:00.000000Z");
    shop.sell(&[(tea, 1, "10.00")], "5.00", "card", Some("Early"));
    let debts: Vec<i64> = ["Ali", "Omar", "Sami"]
        .iter()
        .map(|name| shop.debt(name, "10.00")["debt"]["id"].as_i64().unwrap())
        .collect();
    for minute in 0..5i64 {
        shop.freeze_clock(&format!("2026-11-22T10:{minute:02}:00.000000Z"));
        if (1..=3).contains(&minute) {
            shop.receive(debts[minute as usize - 1], &format!("{minute}.00"), "other");
        }
        let quantity = minute + 1;
        shop.sell(
            &[(tea, quantity, "10.00")],
            &format!("{}.00", quantity * 10),
            "card",
            None,
        );
    }
    shop
}

fn amounts(page: &Value) -> Vec<String> {
    page["rows"]
        .as_array()
        .expect("a page of payments")
        .iter()
        .map(|payment| payment["amount"].as_str().expect("amount").to_owned())
        .collect()
}

#[test]
fn a_payments_limit_outside_1_to_200_or_an_offset_that_is_not_a_whole_number_is_refused_by_name() {
    let mut shop = Shop::new();
    let refusal = |shop: &mut Shop, input: Value| {
        let error = shop.run("payments_history", input).unwrap_err();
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
    for limit in [1, 50, 200] {
        let page = shop.call("payments_history", json!({"limit": limit, "offset": 0})).unwrap();
        assert_eq!(page, json!({"rows": [], "next_offset": null}), "limit {limit}");
    }
}

#[test]
fn payment_pages_merge_sale_payments_and_hand_added_debt_payments_newest_first() {
    let mut shop = shop_with_nine_payments();
    let page = |shop: &mut Shop, limit: i64, offset: i64| {
        shop.call("payments_history", json!({"preset": "today", "limit": limit, "offset": offset}))
            .unwrap()
    };
    // Today holds the 8 payments of the five minutes: newest first, a debt payment ahead of
    // the sale payment of its own minute.
    let newest_first = ["50.00", "3.00", "40.00", "2.00", "30.00", "1.00", "20.00", "10.00"];

    let first = page(&mut shop, 3, 0);
    assert_eq!(amounts(&first), newest_first[0..3]);
    assert_eq!(first["next_offset"], 3);
    let middle = page(&mut shop, 3, 3);
    assert_eq!(amounts(&middle), newest_first[3..6]);
    assert_eq!(middle["next_offset"], 6);
    let last = page(&mut shop, 3, 6);
    assert_eq!(amounts(&last), newest_first[6..8]);
    assert!(last["next_offset"].is_null());

    // Exactly the rows that are left: no empty extra page follows.
    let exact = page(&mut shop, 3, 5);
    assert_eq!(amounts(&exact), newest_first[5..8]);
    assert!(exact["next_offset"].is_null());
    let whole = page(&mut shop, 8, 0);
    assert_eq!(amounts(&whole), newest_first);
    assert!(whole["next_offset"].is_null());

    // Past the end: an empty page.
    for offset in [8, 9, 1000] {
        assert_eq!(page(&mut shop, 3, offset), json!({"rows": [], "next_offset": null}), "offset {offset}");
    }
    // Rows are the rows the list always had.
    let kinds: Vec<&str> = whole["rows"].as_array().unwrap().iter().map(|p| p["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["sale", "debt", "sale", "debt", "sale", "debt", "sale", "sale"]);
    assert!(whole["rows"][1]["customer_name"] == "Sami" && whole["rows"][1]["sale_id"].is_null());
}

#[test]
fn walking_the_payment_list_in_pages_of_any_size_gives_the_whole_list_once() {
    let mut shop = shop_with_nine_payments();
    let whole = shop.call("payments_history", json!({"limit": 200})).unwrap();
    assert_eq!(whole["rows"].as_array().unwrap().len(), 9);
    assert!(whole["next_offset"].is_null());
    // The same order as a plain read of the database: time, then debt before sale, then id.
    let database: Vec<String> = Connection::open(&shop.paths.database)
        .unwrap()
        .prepare(
            "SELECT kind || '-' || id FROM (
                 SELECT 'sale' AS kind, p.id, p.occurred_at FROM sale_payments p
                 UNION ALL
                 SELECT 'debt', p.id, p.occurred_at FROM debt_payments p
                 JOIN debts d ON d.id=p.debt_id WHERE d.sale_id IS NULL)
             ORDER BY occurred_at DESC, kind ASC, id ASC",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let ids = |page: &Value| -> Vec<String> {
        page["rows"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(ids(&whole), database);

    for limit in 1..=9i64 {
        let mut walked = Vec::new();
        let mut offset = 0;
        loop {
            let page = shop
                .call("payments_history", json!({"limit": limit, "offset": offset}))
                .unwrap();
            walked.extend(ids(&page));
            let Some(next) = page["next_offset"].as_i64() else { break };
            assert_eq!(next, offset + limit, "limit {limit}");
            offset = next;
        }
        assert_eq!(walked, database, "limit {limit}");
    }
}

#[test]
fn payment_pages_apply_the_period_and_the_method_before_the_cut() {
    let mut shop = shop_with_nine_payments();
    let page = |shop: &mut Shop, filter: Value| shop.call("payments_history", filter).unwrap();

    // Today, with no filter, leaves out the sale made the day before.
    let today = page(&mut shop, json!({"preset": "today", "limit": 200}));
    assert_eq!(today["rows"].as_array().unwrap().len(), 8);
    let yesterday = page(&mut shop, json!({"from_date": "2026-11-21", "to_date": "2026-11-21"}));
    assert_eq!(amounts(&yesterday), ["5.00"]);
    assert!(yesterday["next_offset"].is_null());
    let all = page(&mut shop, json!({"limit": 200}));
    assert_eq!(all["rows"].as_array().unwrap().len(), 9);
    // A page of the whole history ends with the old payment.
    let tail = page(&mut shop, json!({"limit": 2, "offset": 7}));
    assert_eq!(amounts(&tail), ["10.00", "5.00"]);
    assert!(tail["next_offset"].is_null());

    // A method: the debt payments are "other", the sales are card. Each is paged from its own list.
    let other = page(&mut shop, json!({"method": "other", "limit": 2}));
    assert_eq!(amounts(&other), ["3.00", "2.00"]);
    assert_eq!(other["next_offset"], 2);
    let other_rest = page(&mut shop, json!({"method": "other", "limit": 2, "offset": 2}));
    assert_eq!(amounts(&other_rest), ["1.00"]);
    assert!(other_rest["next_offset"].is_null());
    let card = page(&mut shop, json!({"method": "card", "preset": "today", "limit": 2, "offset": 1}));
    assert_eq!(amounts(&card), ["40.00", "30.00"]);
    assert_eq!(card["next_offset"], 3);
    let cash = page(&mut shop, json!({"method": "cash"}));
    assert_eq!(cash, json!({"rows": [], "next_offset": null}));
    // "all" is no filter at all.
    assert_eq!(page(&mut shop, json!({"method": "all", "limit": 200})), all);
}

#[test]
fn a_payments_range_reversed_or_given_twice_is_still_refused_when_paging() {
    let mut shop = Shop::new();
    assert_eq!(
        shop.call_err("payments_history", json!({"from_date": "2026-11-23", "to_date": "2026-11-22", "limit": 5})).0,
        "validation"
    );
}

// ---- A cancelled sale is not a sale -----------------------------------------------------------
//
// The rules every screen follows (Reports, the printed report and History):
//  1. A sale made and cancelled inside the period (an old cancelled sale, with no record of when,
//     is taken as cancelled when it was made) is left out of the order count, the revenue, the
//     average order, the items sold, what was paid, what is still owed, the checkout split and
//     the status shares. Neither it nor any return made on it counts as a return. It is only
//     counted under "cancelled orders" (how many, and what they came to). A sale cancelled after
//     the period was a sale of it.
//  2. Revenue stays gross (the sales that were kept). Net sales is revenue less the returns.
//     Items sold is net: the units sold less the units returned.
//  3. What is still owed on a sale is what it was left owing, less what its returns took off the
//     debt. It matches the Debts screen.
//  4. For the same dates, the strip above History says what the report says (orders, sales,
//     returns and cancels, net sales, cancelled orders). See the last tests of this file.

fn no_sales_summary() -> Value {
    json!({
        "total_sales": "0.00", "order_count": 0, "average_order": "0.00",
        "total_items_sold": 0, "total_paid": "0.00", "total_remaining": "0.00"
    })
}

// What every customer still owes on the Debts screen, in cents.
fn owed_on_the_debts_screen(shop: &mut Shop) -> i64 {
    shop.call("debts_outstanding", json!({}))
        .expect("debts_outstanding")
        .as_array()
        .expect("customers")
        .iter()
        .map(|customer| cents(&customer["total_outstanding"]))
        .sum()
}

fn user_id(shop: &mut Shop, name: &str) -> Value {
    shop.call("users_list", json!({}))
        .expect("users")
        .as_array()
        .expect("users")
        .iter()
        .find(|user| user["username"] == name)
        .unwrap_or_else(|| panic!("no user {name}"))["id"]
        .clone()
}

#[test]
fn a_sale_cancelled_at_once_is_no_sale_in_the_report_or_in_history() {
    let (mut shop, _tea, _cake) = shop_with_two_products();
    let water = shop.product("Water", &[("Bottle", "10.00")])[0];
    let sold = shop.sell(&[(water, 5, "10.00")], "50.00", "cash", None);
    shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");

    let report = shop.today_report();
    assert_eq!(report["summary"], no_sales_summary());
    assert_eq!(report["net_sales"], "0.00");
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "50.00"}));
    assert_eq!(report["returns"]["count"], 0);
    assert_eq!(report["returns"]["total"], "0.00");
    assert_eq!(report["returns"]["cash"], "0.00");
    assert_eq!(
        report["split"],
        json!({"cash": "0.00", "card": "0.00", "other": "0.00", "pay_later": "0.00"})
    );
    assert_eq!(report["by_status"], json!({}));
    assert_eq!(report["best_sellers"], json!([]));
    assert_eq!(report["by_cashier"], json!([]));

    // History still lists the sale, marked cancelled, and adds nothing up for it. It says how many
    // sales were cancelled, as the report does.
    let no_revenue = json!({
        "order_count": 0, "total_sales": "0.00", "returned_total": "0.00", "net_sales": "0.00",
        "cancelled": {"count": 1, "total": "50.00"}
    });
    let everything = shop.call("sales_list", json!({"preset": "today"})).expect("sales_list");
    assert_eq!(everything["rows"].as_array().unwrap().len(), 1);
    assert_eq!(everything["summary"], no_revenue);
    let cancelled = shop
        .call("sales_list", json!({"preset": "today", "is_cancelled": true}))
        .expect("sales_list cancelled");
    assert_eq!(cancelled["rows"].as_array().unwrap().len(), 1);
    assert_eq!(cancelled["summary"], no_revenue);
    let kept = shop
        .call("sales_list", json!({"preset": "today", "is_cancelled": false}))
        .expect("sales_list not cancelled");
    assert_eq!(kept["rows"], json!([]));
    assert_eq!(
        kept["summary"],
        json!({
            "order_count": 0, "total_sales": "0.00", "returned_total": "0.00", "net_sales": "0.00",
            "cancelled": {"count": 0, "total": "0.00"}
        })
    );
}

#[test]
fn with_a_kept_sale_and_a_cancelled_one_on_a_day_both_screens_count_only_the_kept_one() {
    let (mut shop, tea, cake) = shop_with_two_products();
    let juice = shop.product("Juice", &[("Standard", "30.00")])[0];
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("language");
    shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.sell(&[(cake, 1, "50.00")], "50.00", "card", None);
    let mistake = shop.sell(&[(juice, 1, "30.00")], "30.00", "cash", None);
    shop.cancel(&mistake["sale"]["id"]).expect("sale_cancel");

    let day = json!({"from_date": "2026-11-22", "to_date": "2026-11-22"});
    let report = shop.call("sales_report", day.clone()).expect("sales_report");
    assert_eq!(
        report["summary"],
        json!({
            "total_sales": "150.00", "order_count": 2, "average_order": "75.00",
            "total_items_sold": 2, "total_paid": "150.00", "total_remaining": "0.00"
        })
    );
    assert_eq!(report["net_sales"], "150.00");
    assert_eq!(report["split"]["cash"], "100.00");
    assert_eq!(report["split"]["card"], "50.00");
    assert_eq!(report["by_status"], json!({"paid": "150.00"}));
    assert_eq!(report["returns"]["count"], 0);
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "30.00"}));
    assert_eq!(report["best_sellers"].as_array().unwrap().len(), 2);

    let history = shop.call("sales_list", day).expect("sales_list");
    assert_eq!(history["rows"].as_array().unwrap().len(), 3);
    assert_eq!(history["summary"]["order_count"], report["summary"]["order_count"]);
    assert_eq!(history["summary"]["total_sales"], report["summary"]["total_sales"]);
    assert_eq!(history["summary"]["cancelled"], report["cancelled"]);

    // The printed report reads the same figures (money may carry the currency after it).
    let printed = shop
        .call("document_get", json!({"kind": "report", "preset": "today"}))
        .expect("printed report");
    let printed_row = |label: &str| find_row(&printed, label).unwrap_or_else(|| panic!("no {label} row"));
    assert!(printed_row("Total sales").starts_with("150.00"));
    assert_eq!(printed_row("Orders"), "2");
    assert_eq!(printed_row("Items sold"), "2");
    assert!(printed_row("Average order").starts_with("75.00"));
    assert_eq!(printed_row("Returns and cancellations"), "0");
    assert!(printed_row("Orders made and cancelled in this period").starts_with("1 (30.00"));
    assert!(printed_row("Net sales").starts_with("150.00"));
}

#[test]
fn a_partial_return_on_a_credit_sale_takes_the_debt_it_reduced_off_what_is_owed() {
    let (mut shop, _tea, _cake) = shop_with_two_products();
    let cup = shop.product("Cup", &[("Standard", "10.00")])[0];
    let sold = shop.sell(&[(cup, 4, "10.00")], "15.00", "cash", Some("Ali"));
    let cup_line = sold["sale"]["items"][0]["id"].clone();

    let before = shop.today_report();
    assert_eq!(before["summary"]["total_sales"], "40.00");
    assert_eq!(before["summary"]["total_items_sold"], 4);
    assert_eq!(before["summary"]["total_paid"], "15.00");
    assert_eq!(before["summary"]["total_remaining"], "25.00");
    assert_eq!(owed_on_the_debts_screen(&mut shop), 2500);

    // One cup comes back: its 10.00 comes off the debt, so nothing is refunded.
    let returned = shop
        .call(
            "sale_return",
            json!({
                "id": sold["sale"]["id"], "lines": [{"item_id": cup_line, "quantity": 1}],
                "reason": "Wrong size", "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("sale_return");
    assert_eq!(returned["return_entry"]["debt_reduced"], "10.00");

    let report = shop.today_report();
    // Revenue stays gross. Items sold is net. Owing goes down by the debt reduced.
    assert_eq!(report["summary"]["total_sales"], "40.00");
    assert_eq!(report["summary"]["order_count"], 1);
    assert_eq!(report["summary"]["total_items_sold"], 3);
    assert_eq!(report["summary"]["total_paid"], "15.00");
    assert_eq!(report["summary"]["total_remaining"], "15.00");
    assert_eq!(report["returns"]["debt_reduced"], "10.00");
    assert_eq!(report["net_sales"], "30.00");
    assert_eq!(report["best_sellers"][0]["quantity_sold"], 3);
    assert_eq!(owed_on_the_debts_screen(&mut shop), 1500);

    // A collection on what is left lowers it again, in the report and on the Debts screen.
    let debt = shop.rows("debts_list", json!({})).expect("debts_list")[0]["id"]
        .as_i64()
        .expect("debt id");
    shop.receive(debt, "5.00", "cash");
    let paid = shop.today_report();
    assert_eq!(paid["summary"]["total_paid"], "20.00");
    assert_eq!(paid["summary"]["total_remaining"], "10.00");
    assert_eq!(owed_on_the_debts_screen(&mut shop), 1000);
}

#[test]
fn a_cancelled_credit_sale_owes_nothing_and_the_kept_one_still_does() {
    let (mut shop, _tea, _cake) = shop_with_two_products();
    let cup = shop.product("Cup", &[("Standard", "10.00")])[0];
    let mistake = shop.sell(&[(cup, 3, "10.00")], "5.00", "cash", Some("Ali"));
    shop.sell(&[(cup, 2, "10.00")], "0.00", "cash", Some("Omar"));
    shop.cancel(&mistake["sale"]["id"]).expect("sale_cancel");

    let report = shop.today_report();
    assert_eq!(report["summary"]["order_count"], 1);
    assert_eq!(report["summary"]["total_sales"], "20.00");
    assert_eq!(report["summary"]["total_paid"], "0.00");
    assert_eq!(report["summary"]["total_remaining"], "20.00");
    assert_eq!(report["split"]["pay_later"], "20.00");
    assert_eq!(report["by_status"], json!({"debt": "20.00"}));
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "30.00"}));
    assert_eq!(owed_on_the_debts_screen(&mut shop), 2000);
}

#[test]
fn a_return_made_on_a_sale_that_was_cancelled_later_does_not_count() {
    let (mut shop, _tea, _cake) = shop_with_two_products();
    let cup = shop.product("Cup", &[("Standard", "10.00")])[0];
    let sold = shop.sell(&[(cup, 4, "10.00")], "40.00", "cash", None);
    let cup_line = sold["sale"]["items"][0]["id"].clone();
    shop.call(
        "sale_return",
        json!({
            "id": sold["sale"]["id"], "lines": [{"item_id": cup_line, "quantity": 1}],
            "reason": "One back", "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("sale_return");
    assert_eq!(shop.today_report()["net_sales"], "30.00");
    shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");

    let report = shop.today_report();
    assert_eq!(report["summary"], no_sales_summary());
    assert_eq!(report["returns"]["count"], 0);
    assert_eq!(report["returns"]["total"], "0.00");
    assert_eq!(report["returns"]["cash"], "0.00");
    assert_eq!(report["net_sales"], "0.00");
    assert_eq!(report["best_sellers"], json!([]));
    assert_eq!(report["by_cashier"], json!([]));
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "40.00"}));
}

#[test]
fn a_cashier_filter_gives_the_same_totals_in_the_report_and_in_history() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    shop.add_cashier("maya");
    let plate = shop.product("Meal", &[("Plate", "10.00")])[0];
    shop.open_drawer("100.00");
    let owner_id = user_id(&mut shop, OWNER);
    let maya_id = user_id(&mut shop, "maya");

    shop.sell(&[(plate, 3, "10.00")], "30.00", "cash", None);
    let owner_mistake = shop.sell(&[(plate, 2, "10.00")], "20.00", "cash", None);
    shop.login("maya", "password2");
    let maya_kept = shop.sell(&[(plate, 5, "10.00")], "50.00", "card", None);
    let maya_mistake = shop.sell(&[(plate, 1, "10.00")], "10.00", "card", None);
    shop.login(OWNER, OWNER_PASSWORD);
    shop.cancel(&owner_mistake["sale"]["id"]).expect("cancel owner's");
    shop.cancel(&maya_mistake["sale"]["id"]).expect("cancel maya's");
    // The owner takes one plate back from Maya's sale: the sale is Maya's, the return is the owner's.
    shop.call(
        "sale_return",
        json!({
            "id": maya_kept["sale"]["id"],
            "lines": [{"item_id": maya_kept["sale"]["items"][0]["id"], "quantity": 1}],
            "reason": "Cold", "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return on Maya's sale");

    let everyone = shop.today_report();
    assert_eq!(everyone["summary"]["order_count"], 2);
    assert_eq!(everyone["summary"]["total_sales"], "80.00");
    assert_eq!(everyone["summary"]["total_items_sold"], 7);
    assert_eq!(everyone["returns"]["total"], "10.00");
    assert_eq!(everyone["net_sales"], "70.00");
    assert_eq!(everyone["cancelled"], json!({"count": 2, "total": "30.00"}));

    // Everyone, in History: the same figures with no search.
    let history = shop.call("sales_list", json!({"preset": "today"})).expect("sales_list");
    assert_eq!(
        history["summary"],
        history_summary_of(2, "80.00", "10.00", "70.00", (2, "30.00"))
    );

    for (name, id, orders, total, items, returned, net, cancelled) in [
        // Maya made the sale, the owner took the plate back: it is the owner's return.
        ("maya", &maya_id, 1, "50.00", 5, "0.00", "50.00", json!({"count": 1, "total": "10.00"})),
        (OWNER, &owner_id, 1, "30.00", 2, "10.00", "20.00", json!({"count": 1, "total": "20.00"})),
    ] {
        let report = shop
            .call("sales_report", json!({"preset": "today", "cashier_id": id}))
            .expect("cashier report");
        assert_eq!(report["summary"]["order_count"], orders, "{name}");
        assert_eq!(report["summary"]["total_sales"], total, "{name}");
        assert_eq!(report["summary"]["total_items_sold"], items, "{name}");
        assert_eq!(report["returns"]["total"], returned, "{name}");
        assert_eq!(report["net_sales"], net, "{name}");
        assert_eq!(report["cancelled"], cancelled, "{name}");
        // The cashier's line in the everyone report says the same.
        let line = find_by_str(everyone["by_cashier"].as_array().unwrap(), "username", name);
        assert_eq!(line["order_count"], orders, "{name}");
        assert_eq!(line["total_sales"], total, "{name}");
        assert_eq!(line["returns_total"], returned, "{name}");
        // And History, searched by that cashier, adds up the same: a sale goes to the person who
        // made it and a return to the person who did it.
        let history = shop
            .call("sales_list", json!({"preset": "today", "search": name}))
            .expect("sales_list");
        assert_eq!(history["rows"].as_array().unwrap().len(), 2, "{name}: both sales are listed");
        assert_eq!(
            history["summary"],
            json!({
                "order_count": orders, "total_sales": total, "returned_total": returned,
                "net_sales": net, "cancelled": cancelled
            }),
            "{name}"
        );
    }
}

#[test]
fn an_old_cancelled_sale_and_a_new_one_count_the_same_everywhere() {
    let (mut shop, tea, cake) = shop_with_two_products();
    let juice = shop.product("Juice", &[("Standard", "30.00")])[0];
    shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None); // #1 kept
    let new = shop.sell(&[(cake, 1, "50.00")], "50.00", "card", None); // #2 cancelled now
    shop.cancel(&new["sale"]["id"]).expect("sale_cancel");
    let old = shop.sell(&[(juice, 1, "30.00")], "30.00", "cash", None)["sale"]["id"]
        .as_i64()
        .expect("sale id"); // #3 becomes a cancelled sale with no cancel record, as an old shop has

    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute("UPDATE sales SET is_cancelled=1 WHERE id=?1", [old])
        .expect("cancel the sale without a cancel record");
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let report = shop.today_report();
    assert_eq!(
        report["summary"],
        json!({
            "total_sales": "100.00", "order_count": 1, "average_order": "100.00",
            "total_items_sold": 1, "total_paid": "100.00", "total_remaining": "0.00"
        })
    );
    assert_eq!(report["net_sales"], "100.00");
    assert_eq!(report["split"]["cash"], "100.00");
    assert_eq!(report["split"]["card"], "0.00");
    assert_eq!(report["returns"]["count"], 0);
    assert_eq!(report["best_sellers"].as_array().unwrap().len(), 1);
    // Both are cancelled orders, whichever way they were cancelled.
    assert_eq!(report["cancelled"], json!({"count": 2, "total": "80.00"}));

    let history = shop.call("sales_list", json!({"preset": "today"})).expect("sales_list");
    assert_eq!(
        history["summary"],
        json!({
            "order_count": 1, "total_sales": "100.00", "returned_total": "0.00", "net_sales": "100.00",
            "cancelled": {"count": 2, "total": "80.00"}
        })
    );
    let cancelled = shop
        .call("sales_list", json!({"preset": "today", "is_cancelled": true}))
        .expect("sales_list cancelled");
    assert_eq!(
        cancelled["summary"],
        json!({
            "order_count": 0, "total_sales": "0.00", "returned_total": "0.00", "net_sales": "0.00",
            "cancelled": {"count": 2, "total": "80.00"}
        })
    );
}

// The report is made of what happened inside its period. A sale belongs to the period it was made
// in. A return or a cancel belongs to the period it happened in. A debt payment belongs to the
// period it was made in and its reversal to the period it was reversed in. A sale made and
// cancelled inside one period is no sale of that period: it is only a cancelled order.

const MONDAY: &str = "2026-11-22";
const TUESDAY: &str = "2026-11-23";
const WEDNESDAY: &str = "2026-11-24";
const TUESDAY_NOON: &str = "2026-11-23T10:00:00.000000Z";
const WEDNESDAY_NOON: &str = "2026-11-24T10:00:00.000000Z";

fn period_report(shop: &mut Shop, from: &str, to: &str) -> Value {
    shop.call("sales_report", json!({"from_date": from, "to_date": to}))
        .expect("sales_report")
}

fn returns_of(count: u64, total: &str, debt_reduced: &str, cash: &str, card: &str) -> Value {
    json!({
        "count": count, "total": total, "debt_reduced": debt_reduced,
        "cash": cash, "card": card, "other": "0.00"
    })
}

fn collections_of(debt_payments: &str, sale_payments: &str, total: &str) -> Value {
    json!({"debt_payments": debt_payments, "sale_payments": sale_payments, "total": total})
}

// Close the drawer on the cash it holds, move to Tuesday noon and open Tuesday's drawer on it.
fn open_tuesday_drawer(shop: &mut Shop, monday_drawer: i64, cash: &str) -> i64 {
    shop.call(
        "register_close",
        json!({"id": monday_drawer, "counted_total": cash}),
    )
    .expect("close Monday's drawer");
    shop.freeze_clock(TUESDAY_NOON);
    shop.open_drawer(cash)
}

fn reverse_payment(shop: &mut Shop, payment_id: i64) {
    shop.call(
        "debt_payment_reverse",
        json!({
            "id": payment_id, "reason": "Entered twice",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("debt_payment_reverse");
}

fn debt_of_sale(shop: &mut Shop, sale: &Value) -> i64 {
    shop.rows("debts_list", json!({}))
        .expect("debts_list")
        .as_array()
        .expect("a list of debts")
        .iter()
        .find(|debt| debt["sale"] == *sale)
        .expect("the debt of the sale")["id"]
        .as_i64()
        .expect("debt id")
}

fn the_cashier_line<'a>(report: &'a Value, name: &str) -> &'a Value {
    find_by_str(report["by_cashier"].as_array().expect("by_cashier"), "username", name)
}

#[test]
fn a_sale_cancelled_the_next_day_stays_on_its_own_day_and_is_a_deduction_on_the_cancel_day() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let monday_drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    let monday_before = day_report(&mut shop, MONDAY);
    assert_eq!(monday_before["summary"]["total_sales"], "100.00");

    open_tuesday_drawer(&mut shop, monday_drawer, "100.00");
    shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");

    // Monday is the report it was: the sale is a sale, with nothing taken back.
    let monday = day_report(&mut shop, MONDAY);
    assert_eq!(monday, monday_before);
    assert_eq!(monday["summary"]["order_count"], 1);
    assert_eq!(monday["summary"]["total_items_sold"], 1);
    assert_eq!(monday["net_sales"], "100.00");
    assert_eq!(monday["returns"]["count"], 0);
    assert_eq!(monday["cancelled"], json!({"count": 0, "total": "0.00"}));
    assert_eq!(monday["split"]["cash"], "100.00");

    // Tuesday shows the cancel as a deduction: nothing was sold and 100.00 went back.
    let tuesday = day_report(&mut shop, TUESDAY);
    assert_eq!(
        tuesday["summary"],
        json!({
            "total_sales": "0.00", "order_count": 0, "average_order": "0.00",
            "total_items_sold": -1, "total_paid": "0.00", "total_remaining": "0.00"
        })
    );
    assert_eq!(tuesday["returns"], returns_of(1, "100.00", "0.00", "100.00", "0.00"));
    assert_eq!(tuesday["net_sales"], "-100.00");
    assert_eq!(tuesday["cancelled"], json!({"count": 0, "total": "0.00"}));
    assert_eq!(tuesday["best_sellers"], json!([]));
    let owner = the_cashier_line(&tuesday, OWNER);
    assert_eq!(owner["order_count"], 0);
    assert_eq!(owner["return_count"], 1);
    assert_eq!(owner["returns_total"], "100.00");
    assert_eq!(owner["cash_refunded"], "100.00");
    assert_eq!(owner["card_refunded"], "0.00");

    // Monday to Tuesday holds both days: the sale was made and cancelled inside, so it is only a
    // cancelled order, with no gross sales and no return.
    let both = period_report(&mut shop, MONDAY, TUESDAY);
    assert_eq!(both["summary"], no_sales_summary());
    assert_eq!(both["net_sales"], "0.00");
    assert_eq!(both["returns"], returns_of(0, "0.00", "0.00", "0.00", "0.00"));
    assert_eq!(both["cancelled"], json!({"count": 1, "total": "100.00"}));
    assert_eq!(
        both["split"],
        json!({"cash": "0.00", "card": "0.00", "other": "0.00", "pay_later": "0.00"})
    );
    assert_eq!(both["by_status"], json!({}));
    assert_eq!(both["best_sellers"], json!([]));
    assert_eq!(both["by_cashier"], json!([]));
}

#[test]
fn a_sale_cancelled_on_the_day_it_was_made_is_only_a_cancelled_order_and_the_next_day_is_empty() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");
    shop.freeze_clock(TUESDAY_NOON);

    let monday = day_report(&mut shop, MONDAY);
    assert_eq!(monday["summary"], no_sales_summary());
    assert_eq!(monday["net_sales"], "0.00");
    assert_eq!(monday["returns"], returns_of(0, "0.00", "0.00", "0.00", "0.00"));
    assert_eq!(monday["cancelled"], json!({"count": 1, "total": "100.00"}));
    assert_eq!(monday["by_cashier"], json!([]));

    let tuesday = day_report(&mut shop, TUESDAY);
    assert_eq!(tuesday["summary"], no_sales_summary());
    assert_eq!(tuesday["net_sales"], "0.00");
    assert_eq!(tuesday["returns"], returns_of(0, "0.00", "0.00", "0.00", "0.00"));
    assert_eq!(tuesday["cancelled"], json!({"count": 0, "total": "0.00"}));
}

#[test]
fn a_part_returned_on_monday_and_the_rest_cancelled_on_tuesday_show_on_their_own_days() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let cup = shop.product("Cup", &[("Standard", "10.00")])[0];
    let monday_drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(cup, 4, "10.00")], "40.00", "cash", None);
    shop.call(
        "sale_return",
        json!({
            "id": sold["sale"]["id"],
            "lines": [{"item_id": sold["sale"]["items"][0]["id"], "quantity": 1}],
            "reason": "One back", "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("sale_return");
    let monday_before = day_report(&mut shop, MONDAY);

    open_tuesday_drawer(&mut shop, monday_drawer, "30.00");
    shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");

    // Monday keeps the sale and the one cup that came back that day.
    let monday = day_report(&mut shop, MONDAY);
    assert_eq!(monday, monday_before);
    assert_eq!(monday["summary"]["total_sales"], "40.00");
    assert_eq!(monday["summary"]["total_items_sold"], 3);
    assert_eq!(monday["returns"], returns_of(1, "10.00", "0.00", "10.00", "0.00"));
    assert_eq!(monday["net_sales"], "30.00");
    assert_eq!(monday["cancelled"], json!({"count": 0, "total": "0.00"}));

    // Tuesday takes the rest back: the cancel is worth the three cups left.
    let tuesday = day_report(&mut shop, TUESDAY);
    assert_eq!(tuesday["summary"]["total_sales"], "0.00");
    assert_eq!(tuesday["summary"]["total_items_sold"], -3);
    assert_eq!(tuesday["returns"], returns_of(1, "30.00", "0.00", "30.00", "0.00"));
    assert_eq!(tuesday["net_sales"], "-30.00");
    assert_eq!(tuesday["cancelled"], json!({"count": 0, "total": "0.00"}));

    // The two days together: the sale was made and cancelled inside them, so it is only cancelled.
    let both = period_report(&mut shop, MONDAY, TUESDAY);
    assert_eq!(both["summary"], no_sales_summary());
    assert_eq!(both["returns"], returns_of(0, "0.00", "0.00", "0.00", "0.00"));
    assert_eq!(both["net_sales"], "0.00");
    assert_eq!(both["cancelled"], json!({"count": 1, "total": "40.00"}));
    assert_eq!(both["best_sellers"], json!([]));
}

#[test]
fn a_credit_sale_cancelled_the_next_day_keeps_what_it_left_owing_on_its_own_day() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let cup = shop.product("Cup", &[("Standard", "10.00")])[0];
    let monday_drawer = shop.open_drawer("0.00");
    shop.sell(&[(cup, 4, "10.00")], "10.00", "cash", Some("Ali"));
    let monday_before = day_report(&mut shop, MONDAY);
    assert_eq!(monday_before["summary"]["total_remaining"], "30.00");
    assert_eq!(monday_before["by_status"], json!({"partial": "40.00"}));
    let sold = shop.rows("sales_list", json!({})).expect("sales_list")[0]["id"].clone();

    open_tuesday_drawer(&mut shop, monday_drawer, "10.00");
    shop.cancel(&sold).expect("sale_cancel");

    assert_eq!(day_report(&mut shop, MONDAY), monday_before);
    // The cancel took the 30.00 of debt off and handed back the 10.00 that was paid.
    let tuesday = day_report(&mut shop, TUESDAY);
    assert_eq!(tuesday["returns"], returns_of(1, "40.00", "30.00", "10.00", "0.00"));
    assert_eq!(tuesday["net_sales"], "-40.00");
    assert_eq!(tuesday["summary"]["total_remaining"], "0.00");
    assert_eq!(owed_on_the_debts_screen(&mut shop), 0);
}

#[test]
fn a_debt_payment_reversed_the_next_day_is_a_collection_on_its_day_and_a_negative_one_on_the_reversal_day() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let cup = shop.product("Cup", &[("Standard", "10.00")])[0];
    let monday_drawer = shop.open_drawer("0.00");
    // A hand-added debt paid 20.00 in cash, and a credit sale paid 15.00 by card on its debt.
    let hand_debt = shop.debt("Ahmad", "50.00")["debt"]["id"].as_i64().expect("debt id");
    let cash_payment = shop.receive(hand_debt, "20.00", "cash")["payment"]["id"]
        .as_i64()
        .expect("payment id");
    let sold = shop.sell(&[(cup, 4, "10.00")], "10.00", "cash", Some("Ali"));
    let sale_debt = debt_of_sale(&mut shop, &sold["sale"]["id"]);
    let card_payment = shop.receive(sale_debt, "15.00", "card")["payment"]["id"]
        .as_i64()
        .expect("payment id");
    let monday_before = day_report(&mut shop, MONDAY);
    assert_eq!(monday_before["collections"], collections_of("20.00", "15.00", "35.00"));

    open_tuesday_drawer(&mut shop, monday_drawer, "30.00");
    reverse_payment(&mut shop, cash_payment);
    reverse_payment(&mut shop, card_payment);

    // Monday still shows the money that was collected that day.
    let monday = day_report(&mut shop, MONDAY);
    assert_eq!(monday["collections"], collections_of("20.00", "15.00", "35.00"));
    let owner = the_cashier_line(&monday, OWNER);
    assert_eq!(owner["cash_taken"], "30.00");
    assert_eq!(owner["card_taken"], "15.00");

    // Tuesday takes it back, under the method each payment was made with.
    let tuesday = day_report(&mut shop, TUESDAY);
    assert_eq!(tuesday["collections"], collections_of("-20.00", "-15.00", "-35.00"));
    assert_eq!(tuesday["summary"]["order_count"], 0);
    assert_eq!(tuesday["net_sales"], "0.00");
    let owner = the_cashier_line(&tuesday, OWNER);
    assert_eq!(owner["cash_taken"], "-20.00");
    assert_eq!(owner["card_taken"], "-15.00");

    // Together the two days show neither: the payments were made and reversed inside them.
    let both = period_report(&mut shop, MONDAY, TUESDAY);
    assert_eq!(both["collections"], collections_of("0.00", "0.00", "0.00"));
    let owner = the_cashier_line(&both, OWNER);
    assert_eq!(owner["cash_taken"], "10.00");
    assert_eq!(owner["card_taken"], "0.00");
}

#[test]
fn a_payment_reversed_the_day_it_was_made_is_left_out_and_one_reversed_later_still_counts_on_its_day() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    shop.open_drawer("0.00");
    let hand_debt = shop.debt("Ahmad", "50.00")["debt"]["id"].as_i64().expect("debt id");
    let mistaken = shop.receive(hand_debt, "5.00", "cash")["payment"]["id"]
        .as_i64()
        .expect("payment id");
    let kept = shop.receive(hand_debt, "20.00", "cash")["payment"]["id"]
        .as_i64()
        .expect("payment id");
    reverse_payment(&mut shop, mistaken);

    // Made and reversed on Monday: only the 20.00 is left.
    assert_eq!(
        day_report(&mut shop, MONDAY)["collections"],
        collections_of("20.00", "0.00", "20.00")
    );

    shop.freeze_clock(WEDNESDAY_NOON);
    reverse_payment(&mut shop, kept);
    assert_eq!(
        day_report(&mut shop, MONDAY)["collections"],
        collections_of("20.00", "0.00", "20.00")
    );
    assert_eq!(
        day_report(&mut shop, TUESDAY)["collections"],
        collections_of("0.00", "0.00", "0.00")
    );
    assert_eq!(
        day_report(&mut shop, WEDNESDAY)["collections"],
        collections_of("-20.00", "0.00", "-20.00")
    );
    assert_eq!(
        period_report(&mut shop, MONDAY, WEDNESDAY)["collections"],
        collections_of("0.00", "0.00", "0.00")
    );
}

#[test]
fn the_report_of_one_cashier_counts_a_cancel_and_a_reversal_under_the_person_who_did_it() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    shop.add_cashier("ali");
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let monday_drawer = shop.open_drawer("0.00");
    let owner_id = user_id(&mut shop, OWNER);
    let ali_id = user_id(&mut shop, "ali");
    let hand_debt = shop.debt("Ahmad", "50.00")["debt"]["id"].as_i64().expect("debt id");

    // Ali sells 100.00 and collects 20.00 on a debt.
    shop.login("ali", "password2");
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    let payment = shop.receive(hand_debt, "20.00", "cash")["payment"]["id"]
        .as_i64()
        .expect("payment id");

    // The next day the owner cancels Ali's sale and reverses Ali's payment.
    shop.login(OWNER, OWNER_PASSWORD);
    open_tuesday_drawer(&mut shop, monday_drawer, "120.00");
    shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");
    reverse_payment(&mut shop, payment);

    let for_cashier = |shop: &mut Shop, id: &Value, from: &str, to: &str| {
        shop.call(
            "sales_report",
            json!({"from_date": from, "to_date": to, "cashier_id": id}),
        )
        .expect("cashier report")
    };

    // Tuesday filtered to the owner: the deduction and the negative collection are the owner's.
    let owner_tuesday = for_cashier(&mut shop, &owner_id, TUESDAY, TUESDAY);
    assert_eq!(owner_tuesday["returns"], returns_of(1, "100.00", "0.00", "100.00", "0.00"));
    assert_eq!(owner_tuesday["net_sales"], "-100.00");
    assert_eq!(owner_tuesday["collections"], collections_of("-20.00", "0.00", "-20.00"));
    let line = the_cashier_line(&owner_tuesday, OWNER);
    assert_eq!(line["return_count"], 1);
    assert_eq!(line["cash_refunded"], "100.00");
    assert_eq!(line["cash_taken"], "-20.00");
    assert_eq!(owner_tuesday["by_cashier"].as_array().unwrap().len(), 1);

    // Tuesday filtered to Ali: nothing, he did neither.
    let ali_tuesday = for_cashier(&mut shop, &ali_id, TUESDAY, TUESDAY);
    assert_eq!(ali_tuesday["returns"], returns_of(0, "0.00", "0.00", "0.00", "0.00"));
    assert_eq!(ali_tuesday["net_sales"], "0.00");
    assert_eq!(ali_tuesday["collections"], collections_of("0.00", "0.00", "0.00"));
    assert_eq!(ali_tuesday["by_cashier"], json!([]));

    // Monday is Ali's: his sale and his collection, and nothing of the owner's.
    let ali_monday = for_cashier(&mut shop, &ali_id, MONDAY, MONDAY);
    assert_eq!(ali_monday["summary"]["total_sales"], "100.00");
    assert_eq!(ali_monday["net_sales"], "100.00");
    assert_eq!(ali_monday["collections"], collections_of("20.00", "0.00", "20.00"));
    let owner_monday = for_cashier(&mut shop, &owner_id, MONDAY, MONDAY);
    assert_eq!(owner_monday["summary"], no_sales_summary());
    assert_eq!(owner_monday["collections"], collections_of("0.00", "0.00", "0.00"));

    // Both days: Ali's sale was made and cancelled inside them, so it is Ali's cancelled order and
    // nothing of the owner's. His payment was made and reversed inside them too.
    let ali_both = for_cashier(&mut shop, &ali_id, MONDAY, TUESDAY);
    assert_eq!(ali_both["summary"], no_sales_summary());
    assert_eq!(ali_both["cancelled"], json!({"count": 1, "total": "100.00"}));
    assert_eq!(ali_both["collections"], collections_of("0.00", "0.00", "0.00"));
    let owner_both = for_cashier(&mut shop, &owner_id, MONDAY, TUESDAY);
    assert_eq!(owner_both["returns"], returns_of(0, "0.00", "0.00", "0.00", "0.00"));
    assert_eq!(owner_both["cancelled"], json!({"count": 0, "total": "0.00"}));
    assert_eq!(owner_both["collections"], collections_of("0.00", "0.00", "0.00"));
}

#[test]
fn the_cash_a_report_says_went_back_is_the_cash_the_drawer_paid_out_that_day() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let monday_drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    let hand_debt = shop.debt("Ahmad", "50.00")["debt"]["id"].as_i64().expect("debt id");
    let payment = shop.receive(hand_debt, "20.00", "cash")["payment"]["id"]
        .as_i64()
        .expect("payment id");

    // The shift is closed on 120.00. The next day the owner cancels the sale and reverses the
    // payment: 120.00 goes out of Tuesday's drawer.
    let tuesday_drawer = open_tuesday_drawer(&mut shop, monday_drawer, "120.00");
    shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");
    reverse_payment(&mut shop, payment);

    let drawer_paid_out: i64 = shop
        .call("register_movements", json!({"session": tuesday_drawer}))
        .expect("register_movements")
        .as_array()
        .expect("movements")
        .iter()
        .filter(|movement| movement["kind"] == "cash_out")
        .map(|movement| cents(&movement["amount"]))
        .sum();
    assert_eq!(drawer_paid_out, 12_000);

    // Tuesday's report says the same cash went back: 100.00 refunded and 20.00 reversed.
    let tuesday = day_report(&mut shop, TUESDAY);
    let refunded = cents(&tuesday["returns"]["cash"]);
    let reversed = -cents(&tuesday["collections"]["total"]);
    assert_eq!((refunded, reversed), (10_000, 2_000));
    assert_eq!(refunded + reversed, drawer_paid_out);

    // So does the report of Tuesday's shift, and the close-out of that shift.
    let shift = shop
        .call("sales_report", json!({"shift_id": tuesday_drawer}))
        .expect("shift report");
    assert_eq!(shift["returns"], tuesday["returns"]);
    assert_eq!(shift["collections"], tuesday["collections"]);
    assert_eq!(shift["net_sales"], "-100.00");
    let closed = shop
        .call("register_close", json!({"id": tuesday_drawer, "counted_total": "0.00"}))
        .expect("close Tuesday's drawer");
    assert_eq!(closed["summary"]["cash_out_total"], "120.00");

    // Monday's shift is the sale and the payment, and nothing of what came back the next day.
    let monday_shift = shop
        .call("sales_report", json!({"shift_id": monday_drawer}))
        .expect("Monday's shift report");
    assert_eq!(monday_shift["summary"]["total_sales"], "100.00");
    assert_eq!(monday_shift["net_sales"], "100.00");
    assert_eq!(monday_shift["returns"]["count"], 0);
    assert_eq!(monday_shift["collections"]["total"], "20.00");
}

#[test]
fn the_printed_report_of_the_day_after_shows_the_cancel_as_a_return_and_the_money_taken_back() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("language");
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let monday_drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    let hand_debt = shop.debt("Ahmad", "50.00")["debt"]["id"].as_i64().expect("debt id");
    let payment = shop.receive(hand_debt, "20.00", "cash")["payment"]["id"]
        .as_i64()
        .expect("payment id");
    open_tuesday_drawer(&mut shop, monday_drawer, "120.00");
    shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");
    reverse_payment(&mut shop, payment);

    let printed = |shop: &mut Shop, day: &str| {
        shop.call(
            "document_get",
            json!({"kind": "report", "from_date": day, "to_date": day}),
        )
        .expect("printed report")
    };
    let row = |doc: &Value, label: &str| -> String {
        find_row(doc, label)
            .unwrap_or_else(|| panic!("no {label} row in:\n{}", doc_text(doc)))
            .to_owned()
    };

    // Tuesday: the cancel is one of the returns, worth 100.00 in cash, and 20.00 was taken back.
    let tuesday = printed(&mut shop, TUESDAY);
    assert_eq!(row(&tuesday, "Returns and cancellations"), "1");
    assert!(row(&tuesday, "Returned value").starts_with("100.00"));
    assert!(row(&tuesday, "Cash refunds").starts_with("100.00"));
    assert!(row(&tuesday, "Net sales").starts_with("-100.00"));
    assert!(row(&tuesday, "Collected from debts").starts_with("-20.00"));
    assert!(row(&tuesday, "Orders made and cancelled in this period").starts_with("0 (0.00"));

    // Monday still prints the sale and the payment, with nothing taken back.
    let monday = printed(&mut shop, MONDAY);
    assert_eq!(row(&monday, "Returns and cancellations"), "0");
    assert!(row(&monday, "Total sales").starts_with("100.00"));
    assert!(row(&monday, "Net sales").starts_with("100.00"));
    assert!(row(&monday, "Collected from debts").starts_with("20.00"));
    assert!(row(&monday, "Orders made and cancelled in this period").starts_with("0 (0.00"));

    // Both days: the sale is only a cancelled order.
    let both = shop
        .call(
            "document_get",
            json!({"kind": "report", "from_date": MONDAY, "to_date": TUESDAY}),
        )
        .expect("printed report");
    assert!(row(&both, "Orders made and cancelled in this period").starts_with("1 (100.00"));
    assert!(row(&both, "Total sales").starts_with("0.00"));
    assert!(row(&both, "Collected from debts").starts_with("0.00"));
}

// ---- History's summary counts like the report ---------------------------------------------------
// For one period the strip above History and the sales report must say the same. A sale belongs to
// the day it was made on. A return, or a cancel of a sale made on an earlier day, belongs to the day
// it happened on. A sale made and cancelled inside the period is no sale of it: it is only a
// cancelled order. Both screens read that rule from `period_rule`.

fn history_summary_of(
    orders: u64,
    total_sales: &str,
    returned: &str,
    net: &str,
    cancelled: (u64, &str),
) -> Value {
    json!({
        "order_count": orders, "total_sales": total_sales, "returned_total": returned,
        "net_sales": net, "cancelled": {"count": cancelled.0, "total": cancelled.1}
    })
}

// What History's strip says for the period `input`.
fn history_strip(shop: &mut Shop, input: &Value) -> Value {
    shop.call("sales_list", input.clone()).expect("sales_list")["summary"].clone()
}

// The same five figures, read from the sales report of that period.
fn report_strip(shop: &mut Shop, input: &Value) -> Value {
    let report = shop.call("sales_report", input.clone()).expect("sales_report");
    json!({
        "order_count": report["summary"]["order_count"],
        "total_sales": report["summary"]["total_sales"],
        "returned_total": report["returns"]["total"],
        "net_sales": report["net_sales"],
        "cancelled": report["cancelled"],
    })
}

fn days(from: &str, to: &str) -> Value {
    json!({"from_date": from, "to_date": to})
}

// Both screens say `expected` for the period.
fn assert_both_screens_say(shop: &mut Shop, period: &Value, expected: Value, what: &str) {
    assert_eq!(report_strip(shop, period), expected, "the report, {what}");
    assert_eq!(history_strip(shop, period), expected, "History, {what}");
}

// `cups` cups of a sale come back, as the owner returns them.
fn take_cups_back(shop: &mut Shop, sale: &Value, cups: i64) {
    shop.call(
        "sale_return",
        json!({
            "id": sale["id"], "lines": [{"item_id": sale["items"][0]["id"], "quantity": cups}],
            "reason": "Taken back", "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("sale_return");
}

// Monday: five cups at 20.00 sold for cash, in a shop with a drawer open. Tuesday's drawer is open on
// the cash it held, so a refund in cash can be paid out.
fn monday_sale_of_five_cups() -> (Shop, Value) {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let cup = shop.product("Cup", &[("Standard", "20.00")])[0];
    let monday_drawer = shop.open_drawer("0.00");
    let sold = shop.sell(&[(cup, 5, "20.00")], "100.00", "cash", None);
    open_tuesday_drawer(&mut shop, monday_drawer, "100.00");
    (shop, sold["sale"].clone())
}

#[test]
fn history_counts_a_return_made_the_next_day_on_that_day_as_the_report_does() {
    let (mut shop, sale) = monday_sale_of_five_cups();
    take_cups_back(&mut shop, &sale, 2);

    // Monday keeps its sale whole. Tuesday sold nothing and took 40.00 back, so its net is below zero.
    let monday = history_summary_of(1, "100.00", "0.00", "100.00", (0, "0.00"));
    let tuesday = history_summary_of(0, "0.00", "40.00", "-40.00", (0, "0.00"));
    let both = history_summary_of(1, "100.00", "40.00", "60.00", (0, "0.00"));
    assert_both_screens_say(&mut shop, &days(MONDAY, MONDAY), monday.clone(), "Monday");
    assert_both_screens_say(&mut shop, &days(TUESDAY, TUESDAY), tuesday.clone(), "Tuesday");
    assert_both_screens_say(&mut shop, &days(MONDAY, TUESDAY), both.clone(), "Monday to Tuesday");
    // The open ends and "All time" say the same as the days they cover.
    assert_both_screens_say(&mut shop, &json!({"to_date": MONDAY}), monday, "up to Monday");
    assert_both_screens_say(&mut shop, &json!({"from_date": TUESDAY}), tuesday, "from Tuesday");
    assert_both_screens_say(&mut shop, &json!({"preset": "allTime"}), both.clone(), "All time");
    assert_both_screens_say(&mut shop, &json!({}), both, "no period");
}

#[test]
fn history_counts_a_sale_cancelled_the_next_day_on_that_day_as_the_report_does() {
    let (mut shop, sale) = monday_sale_of_five_cups();
    shop.cancel(&sale["id"]).expect("sale_cancel");

    // Monday still holds the sale. Tuesday holds the cancel as 100.00 taken back. Together the
    // sale was made and cancelled inside them, so it is only a cancelled order.
    let monday = history_summary_of(1, "100.00", "0.00", "100.00", (0, "0.00"));
    let tuesday = history_summary_of(0, "0.00", "100.00", "-100.00", (0, "0.00"));
    let both = history_summary_of(0, "0.00", "0.00", "0.00", (1, "100.00"));
    assert_both_screens_say(&mut shop, &days(MONDAY, MONDAY), monday.clone(), "Monday");
    assert_both_screens_say(&mut shop, &days(TUESDAY, TUESDAY), tuesday.clone(), "Tuesday");
    assert_both_screens_say(&mut shop, &days(MONDAY, TUESDAY), both.clone(), "Monday to Tuesday");
    assert_both_screens_say(&mut shop, &json!({"to_date": MONDAY}), monday, "up to Monday");
    assert_both_screens_say(&mut shop, &json!({"from_date": TUESDAY}), tuesday, "from Tuesday");
    assert_both_screens_say(&mut shop, &json!({"preset": "allTime"}), both, "All time");
}

#[test]
fn history_counts_a_sale_made_and_cancelled_on_one_day_only_as_a_cancelled_order() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.open_drawer("0.00");
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.cancel(&sold["sale"]["id"]).expect("sale_cancel");
    shop.freeze_clock(TUESDAY_NOON);

    let cancelled = history_summary_of(0, "0.00", "0.00", "0.00", (1, "100.00"));
    let nothing = history_summary_of(0, "0.00", "0.00", "0.00", (0, "0.00"));
    assert_both_screens_say(&mut shop, &days(MONDAY, MONDAY), cancelled.clone(), "Monday");
    assert_both_screens_say(&mut shop, &days(TUESDAY, TUESDAY), nothing, "Tuesday");
    assert_both_screens_say(&mut shop, &days(MONDAY, TUESDAY), cancelled.clone(), "Monday to Tuesday");
    assert_both_screens_say(&mut shop, &json!({"preset": "allTime"}), cancelled, "All time");
}

#[test]
fn history_and_the_report_agree_on_all_time_with_every_kind_of_event_together() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let cup = shop.product("Cup", &[("Standard", "20.00")])[0];
    let monday_drawer = shop.open_drawer("0.00");
    // Monday: a kept sale, a sale part returned the next day, a sale cancelled the next day, one
    // cancelled at once, and an old cancelled sale with no cancel record.
    shop.sell(&[(cup, 5, "20.00")], "100.00", "cash", None);
    let part = shop.sell(&[(cup, 4, "20.00")], "80.00", "cash", None)["sale"].clone();
    let later = shop.sell(&[(cup, 3, "20.00")], "60.00", "cash", None)["sale"].clone();
    let at_once = shop.sell(&[(cup, 2, "20.00")], "40.00", "cash", None)["sale"].clone();
    let old = shop.sell(&[(cup, 1, "20.00")], "20.00", "cash", None)["sale"]["id"]
        .as_i64()
        .expect("sale id");
    shop.cancel(&at_once["id"]).expect("cancel at once");
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute("UPDATE sales SET is_cancelled=1 WHERE id=?1", [old])
        .expect("cancel the sale without a cancel record");
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    // Tuesday: the part comes back, the other sale is cancelled, and a new sale is made and cancelled.
    open_tuesday_drawer(&mut shop, monday_drawer, "260.00");
    take_cups_back(&mut shop, &part, 1);
    shop.cancel(&later["id"]).expect("cancel the next day");
    let tuesday_mistake = shop.sell(&[(cup, 1, "20.00")], "20.00", "cash", None)["sale"].clone();
    shop.cancel(&tuesday_mistake["id"]).expect("cancel on Tuesday");

    // Monday: the kept sale, the part and the one cancelled the next day are sales, 240.00 sold.
    // The two cancelled that day are only cancelled orders. Nothing came back on Monday.
    assert_both_screens_say(
        &mut shop,
        &days(MONDAY, MONDAY),
        history_summary_of(3, "240.00", "0.00", "240.00", (2, "60.00")),
        "Monday",
    );
    // Tuesday: nothing sold stays a sale. 20.00 went back as a part and 60.00 as a cancel (the one
    // made and cancelled on Tuesday is only a cancelled order).
    assert_both_screens_say(
        &mut shop,
        &days(TUESDAY, TUESDAY),
        history_summary_of(0, "0.00", "80.00", "-80.00", (1, "20.00")),
        "Tuesday",
    );
    // Together: the sale cancelled the next day was made and cancelled inside them, so it is only a
    // cancelled order, and so is the cancel of it no return.
    let all_time = history_summary_of(2, "180.00", "20.00", "160.00", (4, "140.00"));
    assert_both_screens_say(&mut shop, &days(MONDAY, TUESDAY), all_time.clone(), "Monday to Tuesday");
    assert_both_screens_say(&mut shop, &json!({"preset": "allTime"}), all_time.clone(), "All time");
    assert_both_screens_say(&mut shop, &json!({}), all_time, "no period");
}

// ---- One table of scenarios, every period, both screens -----------------------------------------
// Each scenario is a list of what happens at the till, with the time it happens at. After it ran,
// History's strip and the sales report are asked for the same periods and must say the same, field
// by field. To cover a new case, add a scenario to `SCENARIOS`. Every sale is of 20.00 cups, paid by
// card (a refund then needs no cash in the drawer), and has a name the later steps point to.

#[derive(Clone, Copy)]
enum Step {
    // A sale of that many cups.
    Sell(&'static str, i64),
    // That many cups of the sale come back.
    Return(&'static str, i64),
    Cancel(&'static str),
    // The sale was cancelled in an old shop: it is flagged and has no cancel record.
    OldCancel(&'static str),
}
use Step::{Cancel, OldCancel, Return, Sell};

struct Scenario {
    name: &'static str,
    steps: &'static [(&'static str, Step)],
}

const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "a part returned the next day",
        steps: &[(NOON, Sell("a", 5)), (TUESDAY_NOON, Return("a", 2))],
    },
    Scenario {
        name: "a sale cancelled the next day",
        steps: &[(NOON, Sell("a", 5)), (TUESDAY_NOON, Cancel("a"))],
    },
    Scenario {
        name: "a sale cancelled the day it was made",
        steps: &[(NOON, Sell("a", 5)), (NOON, Cancel("a")), (TUESDAY_NOON, Sell("b", 1))],
    },
    Scenario {
        name: "a part returned, then the rest cancelled two days later",
        steps: &[
            (NOON, Sell("a", 4)),
            (NOON, Return("a", 1)),
            (TUESDAY_NOON, Return("a", 1)),
            (WEDNESDAY_NOON, Cancel("a")),
        ],
    },
    Scenario {
        name: "an old cancelled sale next to a kept one and a new one cancelled later",
        steps: &[
            (NOON, Sell("old", 3)),
            (NOON, OldCancel("old")),
            (NOON, Sell("kept", 2)),
            (TUESDAY_NOON, Sell("new", 4)),
            (WEDNESDAY_NOON, Cancel("new")),
            (WEDNESDAY_NOON, Return("kept", 1)),
        ],
    },
    Scenario {
        name: "everything mixed over three days",
        steps: &[
            (NOON, Sell("a", 5)),
            (NOON, Sell("b", 3)),
            (NOON, Sell("c", 2)),
            (NOON, Sell("d", 1)),
            (NOON, Return("a", 1)),
            (NOON, Cancel("b")),
            (NOON, OldCancel("d")),
            (TUESDAY_NOON, Return("a", 2)),
            (TUESDAY_NOON, Cancel("c")),
            (TUESDAY_NOON, Sell("e", 4)),
            (TUESDAY_NOON, Sell("f", 1)),
            (TUESDAY_NOON, Cancel("f")),
            (WEDNESDAY_NOON, Return("e", 1)),
            (WEDNESDAY_NOON, Cancel("a")),
            (WEDNESDAY_NOON, Sell("g", 2)),
        ],
    },
];

// The shop after the scenario ran.
fn shop_after(scenario: &Scenario) -> Shop {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let cup = shop.product("Cup", &[("Standard", "20.00")])[0];
    shop.open_drawer("0.00");
    let mut sales = std::collections::BTreeMap::<&str, Value>::new();
    for &(at, step) in scenario.steps {
        shop.freeze_clock(at);
        match step {
            Sell(name, cups) => {
                let total = format!("{}.00", cups * 20);
                let sold = shop.sell(&[(cup, cups, "20.00")], &total, "card", None);
                sales.insert(name, sold["sale"].clone());
            }
            Return(name, cups) => take_cups_back(&mut shop, &sales[name], cups),
            Cancel(name) => {
                shop.cancel(&sales[name]["id"]).expect("sale_cancel");
            }
            OldCancel(name) => {
                let id = sales[name]["id"].as_i64().expect("sale id");
                shop.stop();
                let database = Connection::open(&shop.paths.database).expect("open the test shop");
                database
                    .execute("UPDATE sales SET is_cancelled=1 WHERE id=?1", [id])
                    .expect("cancel the sale without a cancel record");
                database.close().expect("close the test shop");
                shop.start();
                shop.login(OWNER, OWNER_PASSWORD);
            }
        }
    }
    shop
}

#[test]
fn history_and_the_report_say_the_same_in_every_scenario_and_period() {
    let periods = [
        days(MONDAY, MONDAY),
        days(TUESDAY, TUESDAY),
        days(WEDNESDAY, WEDNESDAY),
        days(MONDAY, TUESDAY),
        days(TUESDAY, WEDNESDAY),
        days(MONDAY, WEDNESDAY),
        json!({"to_date": MONDAY}),
        json!({"to_date": TUESDAY}),
        json!({"from_date": TUESDAY}),
        json!({"from_date": WEDNESDAY}),
        json!({"preset": "allTime"}),
    ];
    for scenario in SCENARIOS {
        let mut shop = shop_after(scenario);
        let mut anything_counted = false;
        for period in &periods {
            let from_the_report = report_strip(&mut shop, period);
            let from_history = history_strip(&mut shop, period);
            for field in ["order_count", "total_sales", "returned_total", "net_sales", "cancelled"] {
                assert_eq!(
                    from_history[field], from_the_report[field],
                    "{}: {field} for {period}",
                    scenario.name
                );
            }
            // Every sale is paid by card: asking History for card changes nothing, and asking for
            // cash leaves nothing, in the returns it takes off as well.
            let mut by_card = period.clone();
            by_card["method"] = json!("card");
            assert_eq!(
                history_strip(&mut shop, &by_card),
                from_history,
                "{}: card sales only, {period}",
                scenario.name
            );
            let mut by_cash = period.clone();
            by_cash["method"] = json!("cash");
            assert_eq!(
                history_strip(&mut shop, &by_cash),
                history_summary_of(0, "0.00", "0.00", "0.00", (0, "0.00")),
                "{}: cash sales only, {period}",
                scenario.name
            );
            anything_counted |= from_the_report["order_count"] != 0
                || from_the_report["returned_total"] != "0.00"
                || from_the_report["cancelled"]["count"] != 0;
        }
        // The comparison is of real figures, not of two screens that are both empty.
        assert!(anything_counted, "{}: nothing was counted in any period", scenario.name);
    }
}

// ------------------------------------------------------------ a shift saved with its end before its start

#[test]
fn the_report_of_a_shift_saved_with_its_close_before_its_open_still_opens() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let drawer = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-15T09:30:00.000000Z");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    shop.call("register_close", json!({"id": drawer, "counted_total": "110.00"}))
        .expect("register_close");
    // The way an old shop saved a close after the PC clock was moved back: closed at 07:00,
    // opened at 09:00.
    Connection::open(&shop.paths.database)
        .expect("open the shop database")
        .execute(
            "UPDATE register_sessions SET closed_at = ?1 WHERE id = ?2",
            rusqlite::params![
                safqa::time::UtcMicros::parse("2026-06-15T07:00:00.000000Z")
                    .expect("test time")
                    .value(),
                drawer
            ],
        )
        .expect("move the close back");

    let report = shop
        .call("sales_report", json!({"shift_id": drawer}))
        .expect("the shift's report opens");

    assert_eq!(report["shift"]["opened_at"], "2026-06-15T09:00:00.000000Z");
    assert_eq!(report["shift"]["closed_at"], "2026-06-15T07:00:00.000000Z");
    assert_eq!(report["period_label"], "shift");
    // The sale was saved while the shift was open, so the report holds it whatever the saved
    // close says.
    assert_eq!(report["summary"]["order_count"], 1);
    shop.call("document_get", json!({"kind": "report", "shift_id": drawer}))
        .expect("the printed report opens too");
}

#[test]
fn a_report_period_picked_with_its_end_before_its_start_is_still_refused() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");

    for period in [
        json!({"from_date": "2026-06-16", "to_date": "2026-06-15"}),
        json!({"from_date": "2026-06-15", "to_date": "2026-06-14"}),
    ] {
        assert_eq!(shop.call_err("sales_report", period.clone()).0, "validation", "{period}");
        let mut document = period.clone();
        document["kind"] = json!("report");
        assert_eq!(shop.call_err("document_get", document).0, "validation", "{period}");
    }
    // A single day, and a shift of the same day, are not refused.
    shop.call("sales_report", json!({"from_date": "2026-06-15", "to_date": "2026-06-15"}))
        .expect("one day");
}

// ------------------------------------------------------------ a shift's report holds what was saved in that shift

fn shift_report(shop: &mut Shop, shift: i64) -> Value {
    shop.call("sales_report", json!({"shift_id": shift}))
        .expect("the shift's report")
}

fn close_shift(shop: &mut Shop, shift: i64, counted: &str) -> Value {
    shop.call("register_close", json!({"id": shift, "counted_total": counted}))
        .expect("register_close")
}

#[test]
fn when_the_clock_goes_back_between_two_shifts_each_report_holds_only_its_own_sales() {
    let mut shop = Shop::new();
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("english");
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let first = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-15T09:30:00.000000Z");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    shop.freeze_clock("2026-06-15T10:00:00.000000Z");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "card", None);
    shop.freeze_clock("2026-06-15T14:00:00.000000Z");
    let first_close = close_shift(&mut shop, first, "110.00");

    // The PC clock is put right, an hour back: the second shift opens before the first one ended.
    shop.freeze_clock("2026-06-15T13:00:00.000000Z");
    let second = shop.open_drawer("110.00");
    shop.freeze_clock("2026-06-15T13:10:00.000000Z");
    shop.sell(&[(tea, 2, "10.00")], "20.00", "cash", None);
    shop.freeze_clock("2026-06-15T13:20:00.000000Z");
    shop.sell(&[(tea, 3, "10.00")], "30.00", "card", None);
    shop.freeze_clock("2026-06-15T13:40:00.000000Z");
    let second_close = close_shift(&mut shop, second, "130.00");

    let first_report = shift_report(&mut shop, first);
    assert_eq!(first_report["summary"]["order_count"], 2);
    assert_eq!(first_report["summary"]["total_sales"], "20.00");
    assert_eq!(first_report["split"]["cash"], "10.00");
    assert_eq!(first_report["split"]["card"], "10.00");
    // The report and the drawer's close-out agree about the cash.
    assert_eq!(first_report["split"]["cash"], first_close["summary"]["sales_cash_total"]);

    let second_report = shift_report(&mut shop, second);
    assert_eq!(second_report["summary"]["order_count"], 2);
    assert_eq!(second_report["summary"]["total_sales"], "50.00");
    assert_eq!(second_report["split"]["cash"], "20.00");
    assert_eq!(second_report["split"]["card"], "30.00");
    assert_eq!(second_report["split"]["cash"], second_close["summary"]["sales_cash_total"]);

    // The printed report of the first shift holds the same two sales.
    let printed = shop
        .call("document_get", json!({"kind": "report", "shift_id": first}))
        .expect("the printed report");
    assert_eq!(find_row(&printed, "Total sales"), Some("20.00 SYP"), "{}", doc_text(&printed));
}

#[test]
fn a_sale_stamped_before_its_shift_opened_still_shows_in_that_shifts_report() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let shift = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-15T09:10:00.000000Z");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);

    // The PC clock goes back an hour while the shift is open.
    shop.freeze_clock("2026-06-15T08:10:00.000000Z");
    shop.sell(&[(tea, 2, "10.00")], "20.00", "cash", None);
    shop.sell(&[(tea, 1, "10.00")], "10.00", "card", None);
    let open = shift_report(&mut shop, shift);
    assert_eq!(open["summary"]["order_count"], 3);
    assert_eq!(open["summary"]["total_sales"], "40.00");

    shop.freeze_clock("2026-06-15T09:40:00.000000Z");
    close_shift(&mut shop, shift, "130.00");
    let closed = shift_report(&mut shop, shift);
    assert_eq!(closed["summary"]["order_count"], 3);
    assert_eq!(closed["split"]["cash"], "30.00");
    assert_eq!(closed["split"]["card"], "10.00");
}

#[test]
fn a_payment_taken_in_one_shift_and_reversed_in_the_next_is_counted_then_taken_off() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let cup = shop.product("Cup", &[("Standard", "10.00")])[0];
    let first = shop.open_drawer("0.00");
    // A hand-added debt paid 20.00 in cash, and a credit sale paid 15.00 by card on its debt.
    let hand_debt = shop.debt("Ahmad", "50.00")["debt"]["id"].as_i64().expect("debt id");
    let cash_payment = shop.receive(hand_debt, "20.00", "cash")["payment"]["id"]
        .as_i64()
        .expect("payment id");
    let sold = shop.sell(&[(cup, 4, "10.00")], "10.00", "cash", Some("Ali"));
    let sale_debt = debt_of_sale(&mut shop, &sold["sale"]["id"]);
    let card_payment = shop.receive(sale_debt, "15.00", "card")["payment"]["id"]
        .as_i64()
        .expect("payment id");
    shop.freeze_clock("2026-06-15T14:00:00.000000Z");
    close_shift(&mut shop, first, "30.00");

    // The clock is put an hour back, so the second shift opens before the first one ended and
    // reverses both payments at 13:10.
    shop.freeze_clock("2026-06-15T13:00:00.000000Z");
    let second = shop.open_drawer("30.00");
    shop.freeze_clock("2026-06-15T13:10:00.000000Z");
    reverse_payment(&mut shop, cash_payment);
    reverse_payment(&mut shop, card_payment);

    let first_report = shift_report(&mut shop, first);
    assert_eq!(first_report["collections"], collections_of("20.00", "15.00", "35.00"));
    let owner = the_cashier_line(&first_report, OWNER);
    assert_eq!(owner["cash_taken"], "30.00");
    assert_eq!(owner["card_taken"], "15.00");

    let second_report = shift_report(&mut shop, second);
    assert_eq!(second_report["collections"], collections_of("-20.00", "-15.00", "-35.00"));
    assert_eq!(second_report["summary"]["order_count"], 0);
    let owner = the_cashier_line(&second_report, OWNER);
    assert_eq!(owner["cash_taken"], "-20.00");
    assert_eq!(owner["card_taken"], "-15.00");
}

#[test]
fn a_payment_made_and_reversed_in_one_shift_is_left_out_of_it() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let shift = shop.open_drawer("0.00");
    let hand_debt = shop.debt("Ahmad", "50.00")["debt"]["id"].as_i64().expect("debt id");
    let mistaken = shop.receive(hand_debt, "5.00", "cash")["payment"]["id"]
        .as_i64()
        .expect("payment id");
    shop.receive(hand_debt, "20.00", "cash");
    // The clock is a minute behind when the mistake is reversed.
    shop.freeze_clock("2026-06-15T08:59:00.000000Z");
    reverse_payment(&mut shop, mistaken);

    assert_eq!(
        shift_report(&mut shop, shift)["collections"],
        collections_of("20.00", "0.00", "20.00")
    );
}

#[test]
fn a_cancel_in_the_next_shift_of_a_sale_from_the_one_before_is_a_deduction_in_the_next_shift() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let first = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-15T09:30:00.000000Z");
    let kept = shop.sell(&[(tea, 2, "10.00")], "20.00", "cash", None);
    // A sale made and cancelled inside the first shift is only a cancelled order there.
    let mistaken = shop.sell(&[(tea, 1, "10.00")], "10.00", "card", None);
    shop.cancel(&mistaken["sale"]["id"]).expect("cancel the mistake");
    shop.freeze_clock("2026-06-15T14:00:00.000000Z");
    close_shift(&mut shop, first, "120.00");

    // The clock is put an hour back: the second shift cancels the first shift's sale at 13:10,
    // inside the first shift's own hours.
    shop.freeze_clock("2026-06-15T13:00:00.000000Z");
    let second = shop.open_drawer("120.00");
    shop.freeze_clock("2026-06-15T13:10:00.000000Z");
    shop.cancel(&kept["sale"]["id"]).expect("cancel the first shift's sale");

    let first_report = shift_report(&mut shop, first);
    assert_eq!(first_report["summary"]["order_count"], 1);
    assert_eq!(first_report["summary"]["total_sales"], "20.00");
    assert_eq!(first_report["cancelled"], json!({"count": 1, "total": "10.00"}));
    assert_eq!(first_report["returns"]["count"], 0);
    assert_eq!(first_report["net_sales"], "20.00");

    let second_report = shift_report(&mut shop, second);
    assert_eq!(second_report["summary"]["order_count"], 0);
    assert_eq!(second_report["cancelled"], json!({"count": 0, "total": "0.00"}));
    assert_eq!(second_report["returns"], returns_of(1, "20.00", "0.00", "20.00", "0.00"));
    assert_eq!(second_report["net_sales"], "-20.00");
}

#[test]
fn a_sale_rung_up_with_no_shift_open_is_in_no_shifts_report() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let first = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-15T10:00:00.000000Z");
    close_shift(&mut shop, first, "100.00");
    // A card sale needs no open drawer.
    shop.freeze_clock("2026-06-15T10:30:00.000000Z");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "card", None);
    shop.freeze_clock("2026-06-15T11:00:00.000000Z");
    let second = shop.open_drawer("100.00");

    assert_eq!(shift_report(&mut shop, first)["summary"]["order_count"], 0);
    assert_eq!(shift_report(&mut shop, second)["summary"]["order_count"], 0);
    assert_eq!(day_report(&mut shop, "2026-06-15")["summary"]["order_count"], 1);
}

// The shift links are new: a shop that has sales from before them gets them linked to the shift
// whose hours held them (the migration), so every shift's report reads as it did.
#[test]
fn a_shop_from_before_the_shift_links_gets_its_rows_linked_to_the_shift_that_held_them() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let first = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-15T09:10:00.000000Z");
    let kept = shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    shop.freeze_clock("2026-06-15T09:20:00.000000Z");
    let mistaken = shop.sell(&[(tea, 1, "10.00")], "10.00", "card", None);
    shop.freeze_clock("2026-06-15T09:25:00.000000Z");
    shop.cancel(&mistaken["sale"]["id"]).expect("cancel the mistake");
    shop.freeze_clock("2026-06-15T09:30:00.000000Z");
    let hand_debt = shop.debt("Ahmad", "50.00")["debt"]["id"].as_i64().expect("debt id");
    shop.freeze_clock("2026-06-15T09:35:00.000000Z");
    let cash_payment = shop.receive(hand_debt, "20.00", "cash")["payment"]["id"]
        .as_i64()
        .expect("payment id");
    shop.freeze_clock("2026-06-15T09:40:00.000000Z");
    let credit = shop.sell(&[(tea, 4, "10.00")], "10.00", "cash", Some("Ali"));
    let credit_debt = debt_of_sale(&mut shop, &credit["sale"]["id"]);
    shop.freeze_clock("2026-06-15T09:45:00.000000Z");
    let card_payment = shop.receive(credit_debt, "15.00", "card")["payment"]["id"]
        .as_i64()
        .expect("payment id");
    shop.freeze_clock("2026-06-15T10:00:00.000000Z");
    close_shift(&mut shop, first, "140.00");
    // No shift is open at 10:30.
    shop.freeze_clock("2026-06-15T10:30:00.000000Z");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "card", None);
    shop.freeze_clock("2026-06-15T11:00:00.000000Z");
    let second = shop.open_drawer("140.00");
    shop.freeze_clock("2026-06-15T11:20:00.000000Z");
    shop.cancel(&kept["sale"]["id"]).expect("cancel the first shift's sale");
    shop.freeze_clock("2026-06-15T11:30:00.000000Z");
    reverse_payment(&mut shop, cash_payment);
    reverse_payment(&mut shop, card_payment);
    shop.freeze_clock("2026-06-15T11:40:00.000000Z");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    shop.freeze_clock("2026-06-15T12:00:00.000000Z");
    close_shift(&mut shop, second, "120.00");
    let first_before = shift_report(&mut shop, first);
    let second_before = shift_report(&mut shop, second);
    assert_eq!(first_before["summary"]["order_count"], 2);
    assert_eq!(second_before["summary"]["order_count"], 1);

    // Take the shop back to the step before the links: no link columns, none of their indexes.
    shop.stop();
    let connection = Connection::open(&shop.paths.database).expect("open the test shop");
    common::remove_shift_links(&connection);
    connection
        .execute_batch(
            "DELETE FROM schema_migrations WHERE version > 11;
             PRAGMA user_version = 11;",
        )
        .expect("recreate the version 11 schema");
    drop(connection);
    std::fs::remove_dir_all(&shop.paths.recovery).expect("remove setup records");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    assert_eq!(shift_report(&mut shop, first), first_before);
    assert_eq!(shift_report(&mut shop, second), second_before);
}
