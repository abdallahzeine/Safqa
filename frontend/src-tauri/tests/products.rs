//! Story 2.5: products and prices. See IMPLEMENTATION-PLAN.md, section 2.5.
//!
//! Every test starts with the product Tea: sizes Small 1.00 and Large 2.00.
//! Selling with no drawer open is allowed, so these tests never open one.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use serde_json::{Value, json};

// A fresh shop with Tea in it. Returns the shop, Tea's id, and the size ids (Small, Large).
fn shop_with_tea() -> (Shop, i64, i64, i64) {
    let mut shop = Shop::new();
    let sizes = shop.product("Tea", &[("Small", "1.00"), ("Large", "2.00")]);
    let tea = tea_now(&mut shop);
    let tea_id = tea["id"].as_i64().expect("product id");
    (shop, tea_id, sizes[0], sizes[1])
}

// Tea as the product list shows it right now (Tea is the only product in these tests).
fn tea_now(shop: &mut Shop) -> Value {
    let list = shop
        .call("products_list", json!({}))
        .expect("products_list");
    let list = list.as_array().expect("a list of products");
    assert_eq!(list.len(), 1, "these tests only have Tea");
    list[0].clone()
}

// One size, written the way the product form sends it.
fn size(id: i64, name: &str, price: &str) -> Value {
    json!({"id": id, "name": name, "price": price, "is_active": true})
}

// The whole product, written the way the product form sends it.
fn product_form(id: i64, name: &str, sizes: Vec<Value>) -> Value {
    json!({"id": id, "name": name, "category": "", "is_active": true, "variants": sizes})
}

// 1. A price change must not rewrite old sales.
#[test]
fn changing_a_price_does_not_rewrite_old_sales() {
    let (mut shop, tea, small, large) = shop_with_tea();
    let old = shop.sell(&[(large, 1, "2.00")], "2.00", "cash", None);
    let old_sale_id = old["sale"]["id"].as_i64().expect("sale id");

    // The owner raises Large to 2.50, sending the whole product with the same size ids.
    let form = product_form(
        tea,
        "Tea",
        vec![size(small, "Small", "1.00"), size(large, "Large", "2.50")],
    );
    shop.call("product_save", form).expect("product_save");

    // The new price is what a new sale costs.
    let new = shop.sell(&[(large, 1, "2.50")], "2.50", "cash", None);
    assert_eq!(new["sale"]["total"], "2.50");

    // The first sale still shows 2.00 everywhere.
    let sales = shop.call("sales_list", json!({})).expect("sales_list");
    let old_sale = sales
        .as_array()
        .expect("a list of sales")
        .iter()
        .find(|sale| sale["id"] == old_sale_id)
        .expect("the first sale is in the list");
    assert_eq!(old_sale["total"], "2.00");
    assert_eq!(old_sale["items"][0]["unit_price"], "2.00");
    assert_eq!(old_sale["items"][0]["line_total"], "2.00");
}

// 2. A size that was sold cannot be left out of a save, and nothing else in that save sticks.
#[test]
fn leaving_out_a_sold_size_is_refused_and_changes_nothing() {
    let (mut shop, tea, small, large) = shop_with_tea();
    shop.sell(&[(small, 1, "1.00")], "1.00", "cash", None);

    // Rename Tea and leave Small out of the sizes, in the same save.
    let form = product_form(tea, "Tea2", vec![size(large, "Large", "2.00")]);
    let (code, details) = shop.call_err("product_save", form);

    assert_eq!(code, "protected_history");
    assert_eq!(details["variant_ids"], json!([small]));

    // Tea is exactly as before: same name, both sizes.
    let tea = tea_now(&mut shop);
    assert_eq!(tea["name"], "Tea");
    let sizes = tea["variants"].as_array().expect("sizes");
    assert_eq!(sizes.len(), 2);
    assert_eq!(sizes[0]["name"], "Small");
    assert_eq!(sizes[0]["price"], "1.00");
    assert_eq!(sizes[1]["name"], "Large");
    assert_eq!(sizes[1]["price"], "2.00");
}

// 3. Hiding a sold size moves Tea's price to the next active size.
#[test]
fn hiding_a_sold_size_moves_the_product_price() {
    let (mut shop, _tea, small, _large) = shop_with_tea();
    shop.sell(&[(small, 1, "1.00")], "1.00", "cash", None);

    let hidden = shop
        .call("variant_delete", json!({"id": small, "force": true}))
        .expect("variant_delete");

    // A sold size is hidden, not removed.
    assert_eq!(hidden["deactivated"], true);
    assert_eq!(hidden["deleted"], false);
    // Large is now the first active size, so it sets Tea's price. Tea stays on.
    let tea = tea_now(&mut shop);
    assert_eq!(tea["price"], "2.00");
    assert_eq!(tea["is_active"], true);
}

// 4. Hiding every size switches the product off, so the sales screen does not offer it.
#[test]
fn hiding_every_sold_size_switches_the_product_off() {
    let (mut shop, _tea, small, large) = shop_with_tea();
    shop.sell(&[(small, 1, "1.00")], "1.00", "cash", None);
    shop.sell(&[(large, 1, "2.00")], "2.00", "cash", None);

    shop.call("variant_delete", json!({"id": small, "force": true}))
        .expect("hide Small");
    shop.call("variant_delete", json!({"id": large, "force": true}))
        .expect("hide Large");

    let tea = tea_now(&mut shop);
    assert_eq!(tea["is_active"], false);
}

#[test]
fn deleting_an_unsold_product_removes_its_sizes_after_restart() {
    let (mut shop, tea, small, large) = shop_with_tea();
    shop.product("Coffee", &[("Standard", "2.75")]);
    let variants = shop
        .call("variants_list", json!({"product": tea, "is_active": true}))
        .unwrap();
    assert_eq!(
        variants,
        json!([
            {"id": small, "product": tea, "name": "Small", "price": "1.00", "is_active": true, "sort_order": 0},
            {"id": large, "product": tea, "name": "Large", "price": "2.00", "is_active": true, "sort_order": 1}
        ])
    );

    assert_eq!(
        shop.call("product_delete", json!({"id": tea})).unwrap(),
        json!({"id": tea, "deleted": true, "deactivated": false})
    );
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("variants_list", json!({"product": tea})).unwrap(),
        json!([])
    );
    let coffee = shop.call("products_list", json!({})).unwrap();
    assert_eq!(coffee.as_array().unwrap().len(), 1);
    assert_eq!(coffee[0]["name"], "Coffee");
    assert_eq!(coffee[0]["price"], "2.75");
}

#[test]
fn removing_a_sold_product_preserves_its_receipt_and_hides_its_sizes() {
    let (mut shop, tea, _small, large) = shop_with_tea();
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let sold = shop.sell(&[(large, 3, "2.00")], "6.00", "card", None);
    // What the customer was given (the shop is Arabic; the PC is at UTC+3).
    let receipt = json!({"lines": [
        {"type": "text", "text": "Test", "align": "center", "size": "large", "bold": true},
        {"type": "row", "label": "الطلب", "value": "#1", "bold": false},
        {"type": "row", "label": "التاريخ", "value": "22/11/2026 13:00", "bold": false},
        {"type": "row", "label": "الكاشير", "value": "sara", "bold": false},
        {"type": "rule"},
        {"type": "row", "label": "Tea (Large) × 3", "value": "6.00", "bold": false},
        {"type": "rule"},
        {"type": "row", "label": "المجموع", "value": "6.00", "bold": true},
        {"type": "row", "label": "بطاقة", "value": "6.00", "bold": false},
        {"type": "rule"},
        {"type": "text", "text": "شكراً لكم", "align": "center", "size": "normal", "bold": false},
    ]});
    let reprint = json!({"kind": "receipt", "id": sold["sale"]["id"], "utc_offset_minutes": 180});
    assert_eq!(shop.call("document_get", reprint.clone()).unwrap(), receipt);
    assert_eq!(
        shop.call_err("product_delete", json!({"id": tea, "force": true}))
            .0,
        "forbidden"
    );

    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call_err("product_delete", json!({"id": tea})).0,
        "protected_history"
    );
    assert_eq!(
        shop.call("product_delete", json!({"id": tea, "force": true}))
            .unwrap(),
        json!({"id": tea, "deleted": false, "deactivated": true})
    );

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let product = tea_now(&mut shop);
    assert_eq!(product["is_active"], false);
    assert_eq!(
        shop.call("variants_list", json!({"product": tea, "is_active": true}))
            .unwrap(),
        json!([])
    );
    assert_eq!(
        shop.try_sell(&[(large, 1, "2.00")], "2.00", "card", None),
        Err("not_sellable".into())
    );
    let history = shop.call("sales_list", json!({})).unwrap();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["total"], "6.00");
    assert_eq!(history[0]["items"][0]["product_name"], "Tea");
    assert_eq!(history[0]["items"][0]["variant_name"], "Large");
    assert_eq!(history[0]["items"][0]["quantity"], 3);
    assert_eq!(history[0]["items"][0]["unit_price"], "2.00");
    assert_eq!(history[0]["items"][0]["line_total"], "6.00");
    // The reprint after the product is gone from the till is the same receipt.
    assert_eq!(shop.call("document_get", reprint).unwrap(), receipt);
    let audit = shop
        .call(
            "audit_list",
            json!({"action": "delete", "entity_type": "product"}),
        )
        .unwrap();
    assert_eq!(audit.as_array().unwrap().len(), 1);
    assert_eq!(audit[0]["entity_id"], tea);
    assert_eq!(audit[0]["username"], OWNER);
    assert_eq!(
        serde_json::from_str::<Value>(audit[0]["details"].as_str().unwrap()).unwrap(),
        json!({"name": "Tea", "forced": true, "deleted": false, "deactivated": true})
    );
}
