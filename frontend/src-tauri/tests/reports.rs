//! Story 2.8: reports. See IMPLEMENTATION-PLAN.md, section 2.8.
//!
//! The shop clock is frozen, so no test can straddle a real midnight. The shop keeps
//! Damascus time (UTC+3): 10:00 UTC on 22 November is 13:00 in the shop.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use rusqlite::Connection;
use serde_json::{Value, json};

const NOON: &str = "2026-11-22T10:00:00.000000Z";

// A shop with a drawer open, Tea at 100.00 and Cake at 50.00. Returns (shop, tea, cake).
fn shop_with_two_products() -> (Shop, i64, i64) {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let cake = shop.product("Cake", &[("Standard", "50.00")])[0];
    shop.open_drawer("0.00");
    (shop, tea, cake)
}

// One 100.00 cash sale and one 50.00 card sale, both paid in full.
fn sell_tea_for_cash_and_cake_by_card(shop: &mut Shop, tea: i64, cake: i64) {
    shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.sell(&[(cake, 1, "50.00")], "50.00", "card", None);
}

// 1. Today's numbers add up, per payment method too.
#[test]
fn todays_report_adds_up_sales_and_splits_them_by_method() {
    let (mut shop, tea, cake) = shop_with_two_products();
    sell_tea_for_cash_and_cake_by_card(&mut shop, tea, cake);

    let report = shop.today_report();

    assert_eq!(report["summary"]["total_sales"], "150.00");
    assert_eq!(report["summary"]["order_count"], 2);
    assert_eq!(report["summary"]["average_order"], "75.00");
    assert_eq!(report["split"]["cash"], "100.00");
    assert_eq!(report["split"]["card"], "50.00");
}

// 2. A cancelled sale is counted on its own, not in the sales totals.
#[test]
fn a_cancelled_sale_is_left_out_of_the_totals_and_counted_separately() {
    let (mut shop, tea, cake) = shop_with_two_products();
    let juice = shop.product("Juice", &[("Standard", "30.00")])[0];
    sell_tea_for_cash_and_cake_by_card(&mut shop, tea, cake);
    // A 30.00 cash sale, cancelled (the drawer is open, so the refund works).
    let sold = shop.sell(&[(juice, 1, "30.00")], "30.00", "cash", None);
    let sale = sold["sale"]["id"].as_i64().expect("sale id");
    shop.call("sale_cancel", json!({"id": sale}))
        .expect("sale_cancel");

    let report = shop.today_report();

    // Same as test 1: the cancelled 30.00 is not in here.
    assert_eq!(report["summary"]["total_sales"], "150.00");
    assert_eq!(report["summary"]["order_count"], 2);
    assert_eq!(report["summary"]["average_order"], "75.00");
    assert_eq!(report["cancelled"]["count"], 1);
    assert_eq!(report["cancelled"]["total"], "30.00");
}

// 3. A day with no sales is a quiet report, not an error.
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

// 4. Asking for one whole day (from = to) includes that day's sales.
#[test]
fn a_report_from_and_to_the_same_day_includes_that_days_sales() {
    let (mut shop, tea, cake) = shop_with_two_products();
    sell_tea_for_cash_and_cake_by_card(&mut shop, tea, cake);

    let report: Value = shop
        .call(
            "sales_report",
            json!({"from_date": "2026-11-22", "to_date": "2026-11-22"}),
        )
        .expect("sales_report");

    assert_eq!(report["summary"]["total_sales"], "150.00");
    assert_eq!(report["summary"]["order_count"], 2);
    assert_eq!(report["split"]["cash"], "100.00");
    assert_eq!(report["split"]["card"], "50.00");
}

// 5. A sale paid in two steps (40.00, then 20.00 collected later) shows two payments, each once.
#[test]
fn the_payment_list_shows_each_payment_once() {
    let mut shop = Shop::new();
    shop.freeze_clock(NOON);
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    shop.open_drawer("0.00");
    shop.sell(&[(tea, 1, "100.00")], "40.00", "cash", Some("Ali"));
    let debts = shop.call("debts_list", json!({})).expect("debts_list");
    let debt = debts[0]["id"].as_i64().expect("Ali's debt id");
    shop.receive(debt, "20.00", "cash");

    let payments = shop
        .call("payments_history", json!({}))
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

// One day's sales report, asked for with the same date as both ends.
fn day_report(shop: &mut Shop, day: &str) -> Value {
    shop.call("sales_report", json!({"from_date": day, "to_date": day}))
        .expect("sales_report")
}

// The order numbers History shows for one day.
fn orders_on(shop: &mut Shop, day: &str) -> Vec<i64> {
    shop.call("sales_list", json!({"from_date": day, "to_date": day}))
        .expect("sales_list")
        .as_array()
        .expect("a list of sales")
        .iter()
        .map(|sale| sale["order_number"].as_i64().expect("order number"))
        .collect()
}

// Both days exactly as the owner should see them, whenever the question is asked.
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

// 6. Two sales one microsecond apart, either side of the shop's midnight: each belongs to
//    its own day, in the report, in History and in "today".
#[test]
fn two_sales_one_microsecond_apart_across_local_midnight_stay_on_their_own_days() {
    const LAST_INSTANT: &str = "2026-11-22T20:59:59.999999Z"; // 22 Nov 23:59:59.999999
    const MIDNIGHT: &str = "2026-11-22T21:00:00.000000Z"; // 23 Nov 00:00:00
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

// A cancelled sale's payments stay in the list, marked, so nobody adds them up as money kept.
#[test]
fn the_payment_list_marks_the_payments_of_cancelled_sales_and_debts() {
    let (mut shop, tea, cake) = shop_with_two_products();
    let undone = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.sell(&[(cake, 1, "50.00")], "50.00", "cash", None);
    // Two debts written by hand, each partly paid; the old shop had cancelled one of them.
    let kept = shop.debt("Ali", "20.00")["debt"]["id"]
        .as_i64()
        .expect("debt id");
    let dropped = shop.debt("Omar", "30.00")["debt"]["id"]
        .as_i64()
        .expect("debt id");
    shop.receive(kept, "5.00", "cash");
    shop.receive(dropped, "6.00", "cash");
    shop.call("sale_cancel", json!({"id": undone["sale"]["id"]}))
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
        .call("payments_history", json!({}))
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
