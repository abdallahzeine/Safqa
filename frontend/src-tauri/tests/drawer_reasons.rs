//! Plan 1.6: the reasons the app writes in the drawer follow the shop's language.

mod common;

use common::Shop;
use serde_json::{Value, json};

// Make 20 cash sales so the last one really is order number 20, then the owner cancels it.
// The drawer is open the whole time. Returns the drawer ID.
fn sell_twenty_and_cancel_the_last(shop: &mut Shop) -> i64 {
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let drawer = shop.open_drawer("500.00");
    let mut last = Value::Null;
    for _ in 0..20 {
        last = shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    }
    assert_eq!(last["sale"]["order_number"], 20);
    shop.call("sale_cancel", json!({"id": last["sale"]["id"]}))
        .expect("sale_cancel");
    drawer
}

// Ahmad owes 50.00 by hand and pays 10.00 of it in cash.
fn ahmad_pays_cash(shop: &mut Shop, name: &str) {
    let debt = shop.debt(name, "50.00")["debt"]["id"]
        .as_i64()
        .expect("debt id");
    shop.receive(debt, "10.00", "cash");
}

// The reason of the one drawer line of this kind (for example "cash_out" or "debt_payment").
fn reason_of(shop: &mut Shop, drawer: i64, kind: &str) -> String {
    let movements = shop
        .call("register_movements", json!({"session": drawer}))
        .expect("register_movements");
    let lines: Vec<&Value> = movements
        .as_array()
        .expect("a list of movements")
        .iter()
        .filter(|movement| movement["kind"] == kind)
        .collect();
    assert_eq!(lines.len(), 1, "expected one {kind} line");
    lines[0]["reason"].as_str().expect("a reason").to_owned()
}

fn use_english(shop: &mut Shop) {
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("settings_save");
}

// 1. Arabic shop: cancelling cash sale #20 writes the refund reason in Arabic.
#[test]
fn an_arabic_shop_writes_the_cancel_refund_reason_in_arabic() {
    let mut shop = Shop::new();

    let drawer = sell_twenty_and_cancel_the_last(&mut shop);

    assert_eq!(reason_of(&mut shop, drawer, "cash_out"), "إلغاء البيع #20");
}

// 2. Arabic shop: a cash payment from أحمد writes the collection reason in Arabic.
#[test]
fn an_arabic_shop_writes_the_debt_collection_reason_in_arabic() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("500.00");

    ahmad_pays_cash(&mut shop, "أحمد");

    assert_eq!(
        reason_of(&mut shop, drawer, "debt_payment"),
        "تحصيل دين: أحمد"
    );
}

// 3. English shop: both reasons are in English.
#[test]
fn an_english_shop_writes_both_reasons_in_english() {
    let mut shop = Shop::new();
    use_english(&mut shop);

    let drawer = sell_twenty_and_cancel_the_last(&mut shop);
    ahmad_pays_cash(&mut shop, "Ahmad");

    assert_eq!(
        reason_of(&mut shop, drawer, "cash_out"),
        "Cancelled sale #20"
    );
    assert_eq!(
        reason_of(&mut shop, drawer, "debt_payment"),
        "Debt collection: Ahmad"
    );
}
