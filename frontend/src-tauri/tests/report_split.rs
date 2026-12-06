//! Sub-step 1.2: the report splits what came in at checkout into cash, card, other and
//! pay later. See FIX-PLAN.md, section 7, "1.2 Report split".
//!
//! One worked day (Soap 4000.00, Water 2500.00, drawer open at 500.00):
//! - Sale A: Soap 4000.00, cash, paid in full.
//! - Sale B: Soap 4000.00, card.
//! - Sale C: Water 2500.00, pay later, محمد.
//! - Sale D: Soap 4000.00, part cash 1250.25, Sara.
//! - Sale E: Soap 4000.00, cash, then cancelled.
//! - Payment: 250.25 cash on Sara's debt.

mod common;

use common::Shop;
use serde_json::{Value, json};

// The five sales and Sara's payment above. Returns the shop, ready for `today_report`.
fn full_day() -> Shop {
    let mut shop = Shop::new();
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
    let sale_e = sold["sale"]["id"].as_i64().expect("sale E id");
    shop.call("sale_cancel", json!({"id": sale_e}))
        .expect("cancel sale E");

    // Sara pays 250.25 cash towards her debt.
    let debts = shop.call("debts_list", json!({})).expect("debts_list");
    let sara = debts
        .as_array()
        .expect("a list of debts")
        .iter()
        .find(|debt| debt["customer_name"] == "Sara")
        .expect("Sara's debt");
    shop.receive(sara["id"].as_i64().expect("Sara's debt id"), "250.25", "cash");

    shop
}

// "5250.25" -> 525025. Only for the sum check below; the other asserts use the literal text.
fn cents(money: &Value) -> i64 {
    let text = money.as_str().expect("money is a string");
    let (whole, fraction) = text.split_once('.').expect("two decimals");
    whole.parse::<i64>().expect("whole part") * 100 + fraction.parse::<i64>().expect("fraction")
}

// 1. The split counts what was paid at checkout by method, and the unpaid part as pay later.
#[test]
fn the_split_shows_cash_card_and_pay_later_as_they_came_in() {
    let mut shop = full_day();

    let report = shop.today_report();

    assert_eq!(report["split"]["cash"], "5250.25");
    assert_eq!(report["split"]["card"], "4000.00");
    assert_eq!(report["split"]["pay_later"], "5249.75");
    assert_eq!(report["split"]["other"], "0.00");
    assert_eq!(report["summary"]["total_sales"], "14500.00");
    assert_eq!(report["summary"]["order_count"], 4);
}

// 2. Money collected from debts is shown on its own, never inside the cash split.
#[test]
fn money_collected_from_debts_is_counted_apart_from_the_split() {
    let mut shop = full_day();

    let report = shop.today_report();

    assert_eq!(report["collections"]["total"], "250.25");
    // Sara's 250.25 is not in cash: cash is only A (4000.00) and D's checkout part (1250.25).
    assert_eq!(report["split"]["cash"], "5250.25");
    // Pay later is what was unpaid at checkout: C's 2500.00 and D's 2749.75.
    assert_eq!(report["split"]["pay_later"], "5249.75");
}

// 3. cash + card + other + pay later is exactly the total of the sales.
#[test]
fn the_four_split_numbers_add_up_to_the_total_sales() {
    let mut shop = full_day();

    let report = shop.today_report();

    let split = &report["split"];
    let sum = cents(&split["cash"]) + cents(&split["card"]) + cents(&split["other"])
        + cents(&split["pay_later"]);
    // 5250.25 + 4000.00 + 0.00 + 5249.75 = 14500.00
    assert_eq!(sum, 1_450_000);
    assert_eq!(sum, cents(&report["summary"]["total_sales"]));
}

// 4. The cancelled sale E is only in the cancelled figures.
#[test]
fn a_cancelled_sale_is_only_in_the_cancelled_figures() {
    let mut shop = full_day();

    let report = shop.today_report();

    assert_eq!(report["cancelled"]["count"], 1);
    assert_eq!(report["cancelled"]["total"], "4000.00");
    // Not in the sales: 4 orders and 14500.00, not 5 and 18500.00.
    assert_eq!(report["summary"]["order_count"], 4);
    assert_eq!(report["summary"]["total_sales"], "14500.00");
    // Not in the split either: E's 4000.00 cash would make cash 9250.25.
    assert_eq!(report["split"]["cash"], "5250.25");
}
