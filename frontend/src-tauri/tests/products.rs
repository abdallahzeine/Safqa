//! Products, sizes, names, prices, and deletion rules.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use serde_json::{Value, json};

fn product_names(products: &Value) -> Vec<String> {
    products
        .as_array()
        .expect("products array")
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_owned())
        .collect()
}

fn shop_with_tea() -> (Shop, i64, i64, i64) {
    let mut shop = Shop::new();
    let sizes = shop.product("Tea", &[("Small", "1.00"), ("Large", "2.00")]);
    let tea = tea_now(&mut shop);
    let tea_id = tea["id"].as_i64().expect("product id");
    (shop, tea_id, sizes[0], sizes[1])
}

fn tea_now(shop: &mut Shop) -> Value {
    let list = shop
        .call("products_list", json!({}))
        .expect("products_list");
    let list = list.as_array().expect("a list of products");
    assert_eq!(list.len(), 1, "these tests only have Tea");
    list[0].clone()
}

fn size(id: i64, name: &str, price: &str) -> Value {
    json!({"id": id, "name": name, "price": price, "is_active": true})
}

fn product_form(id: i64, name: &str, sizes: Vec<Value>) -> Value {
    json!({"id": id, "name": name, "category": "", "is_active": true, "variants": sizes})
}

fn new_product_form(name: &str) -> Value {
    json!({
        "id": null,
        "name": name,
        "category": "",
        "is_active": true,
        "variants": [{"id": null, "name": "Bar", "price": "1.00", "is_active": true}],
    })
}

#[test]
fn changing_a_price_does_not_rewrite_old_sales() {
    let (mut shop, tea, small, large) = shop_with_tea();
    let old = shop.sell(&[(large, 1, "2.00")], "2.00", "card", None);
    let old_sale_id = old["sale"]["id"].as_i64().expect("sale id");

    let form = product_form(
        tea,
        "Tea",
        vec![size(small, "Small", "1.00"), size(large, "Large", "2.50")],
    );
    shop.call("product_save", form).expect("product_save");

    let new = shop.sell(&[(large, 1, "2.50")], "2.50", "card", None);
    assert_eq!(new["sale"]["total"], "2.50");

    let sales = shop.rows("sales_list", json!({})).expect("sales_list");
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

#[test]
fn leaving_out_a_sold_size_is_refused_and_changes_nothing() {
    let (mut shop, tea, small, large) = shop_with_tea();
    shop.sell(&[(small, 1, "1.00")], "1.00", "card", None);

    let form = product_form(tea, "Tea2", vec![size(large, "Large", "2.00")]);
    let (code, details) = shop.call_err("product_save", form);

    assert_eq!(code, "protected_history");
    assert_eq!(details["variant_ids"], json!([small]));

    let tea = tea_now(&mut shop);
    assert_eq!(tea["name"], "Tea");
    let sizes = tea["variants"].as_array().expect("sizes");
    assert_eq!(sizes.len(), 2);
    assert_eq!(sizes[0]["name"], "Small");
    assert_eq!(sizes[0]["price"], "1.00");
    assert_eq!(sizes[1]["name"], "Large");
    assert_eq!(sizes[1]["price"], "2.00");
}

#[test]
fn hiding_a_sold_size_moves_the_product_price() {
    let (mut shop, _tea, small, _large) = shop_with_tea();
    shop.sell(&[(small, 1, "1.00")], "1.00", "card", None);

    let hidden = shop
        .call("variant_delete", json!({"id": small, "force": true}))
        .expect("variant_delete");

    assert_eq!(hidden["deactivated"], true);
    assert_eq!(hidden["deleted"], false);
    let tea = tea_now(&mut shop);
    assert_eq!(tea["price"], "2.00");
    assert_eq!(tea["is_active"], true);
}

#[test]
fn hiding_every_sold_size_switches_the_product_off() {
    let (mut shop, _tea, small, large) = shop_with_tea();
    shop.sell(&[(small, 1, "1.00")], "1.00", "card", None);
    shop.sell(&[(large, 1, "2.00")], "2.00", "card", None);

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
    let receipt = json!({"lines": [
        {"type": "text", "text": "Test", "align": "center", "size": "large", "bold": true},
        {"type": "row", "label": "الطلب", "value": "#1", "bold": false},
        {"type": "row", "label": "التاريخ", "value": "22/11/2026 13:00", "bold": false},
        {"type": "row", "label": "الكاشير", "value": "sara", "bold": false},
        {"type": "rule"},
        {"type": "text", "text": "Tea (Large)", "align": "start", "size": "normal", "bold": false},
        {"type": "row", "label": "3 × 2.00", "value": "6.00", "bold": false},
        {"type": "rule"},
        {"type": "row", "label": "المجموع", "value": "\u{200F}\u{2066}6.00\u{2069} ل.س", "bold": true},
        {"type": "row", "label": "مدفوع بالبطاقة", "value": "\u{200F}\u{2066}6.00\u{2069} ل.س", "bold": false},
        {"type": "rule"},
        {"type": "text", "text": "شكراً لكم", "align": "center", "size": "normal", "bold": false},
    ]});
    let reprint = json!({"kind": "receipt", "id": sold["sale"]["id"]});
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
    let history = shop.rows("sales_list", json!({})).unwrap();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["total"], "6.00");
    assert_eq!(history[0]["items"][0]["product_name"], "Tea");
    assert_eq!(history[0]["items"][0]["variant_name"], "Large");
    assert_eq!(history[0]["items"][0]["quantity"], 3);
    assert_eq!(history[0]["items"][0]["unit_price"], "2.00");
    assert_eq!(history[0]["items"][0]["line_total"], "6.00");
    assert_eq!(shop.call("document_get", reprint).unwrap(), receipt);
    let audit = shop
        .rows(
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

#[test]
fn duplicate_product_names_are_refused_across_case_spaces_arabic_and_inactive_products() {
    let mut shop = Shop::new();
    let mut form = new_product_form("Soap");
    let soap = shop.call("product_save", form.clone()).expect("new Soap");
    shop.product("شاي", &[("Bar", "1.00")]);

    // Saving a product under its own name succeeds.
    form["id"] = soap["id"].clone();
    form["variants"][0]["id"] = soap["variants"][0]["id"].clone();
    let saved = shop.call("product_save", form).expect("save existing Soap");
    assert_eq!(saved["id"], soap["id"]);
    assert_eq!(saved["name"], "Soap");

    // Different case and extra spaces are duplicates; Arabic trailing spaces are too.
    assert_eq!(
        shop.call_err("product_save", new_product_form(" soap ")),
        ("duplicate_name".into(), json!({"name": "Soap"}))
    );
    assert_eq!(
        shop.call_err("product_save", new_product_form("شاي ")),
        ("duplicate_name".into(), json!({"name": "شاي"}))
    );

    // Turning a product off still reserves its name.
    shop.call(
        "product_set_active",
        json!({"id": soap["id"], "is_active": false}),
    )
    .expect("turn off Soap");
    assert_eq!(
        shop.call_err("product_save", new_product_form("Soap")),
        ("duplicate_name".into(), json!({"name": "Soap"}))
    );
}

#[test]
fn the_name_limit_is_eighty_characters() {
    let mut shop = Shop::new();
    let too_long = "ش".repeat(81);
    let at_limit = "ش".repeat(80);

    let (code, details) = shop.call_err("product_save", new_product_form(&too_long));
    assert_eq!(code, "name_too_long");
    assert_eq!(details, json!({"max": 80}));

    let saved = shop
        .call("product_save", new_product_form(&at_limit))
        .expect("save an 80-character name");
    assert_eq!(saved["name"], at_limit);
}

#[test]
fn invalid_product_edits_unforced_sold_size_delete_and_cashier_changes_are_refused() {
    let (mut shop, tea, small, _large) = shop_with_tea();
    shop.sell(&[(small, 1, "1.00")], "1.00", "card", None);

    // Invalid product forms are refused.
    for bad in [
        json!({"id": null, "name": "  ", "category": "", "is_active": true,
               "variants": [{"id": null, "name": "Cup", "price": "1.00", "is_active": true}]}),
        json!({"id": null, "name": "Milk", "category": "", "is_active": true, "variants": []}),
        json!({"id": null, "name": "Milk", "category": "", "is_active": true,
               "variants": [{"id": null, "name": "Cup", "price": "1.00", "is_active": false}]}),
        json!({"id": null, "name": "Milk", "category": "", "is_active": true,
               "variants": [{"id": null, "name": "Cup", "price": "0.00", "is_active": true}]}),
    ] {
        assert_eq!(shop.call_err("product_save", bad).0, "validation");
    }

    // Deleting a sold size without force is refused.
    assert_eq!(
        shop.call_err("variant_delete", json!({"id": small, "force": false}))
            .0,
        "protected_history"
    );

    // Cashiers cannot edit products or sizes.
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    assert_eq!(
        shop.call_err("product_save", new_product_form("Juice")).0,
        "forbidden"
    );
    assert_eq!(
        shop.call_err("product_set_active", json!({"id": tea, "is_active": false}))
            .0,
        "forbidden"
    );
    assert_eq!(
        shop.call_err("variant_delete", json!({"id": small, "force": true}))
            .0,
        "forbidden"
    );
    assert_eq!(
        shop.call_err("product_delete", json!({"id": tea})).0,
        "forbidden"
    );
    // None of the refused attempts changed the catalogue.
    let products = shop.call("products_list", json!({})).expect("products_list");
    assert_eq!(products.as_array().unwrap().len(), 1);
    assert_eq!(products[0]["is_active"], true);
    assert_eq!(products[0]["variants"].as_array().unwrap().len(), 2);
}

// docs/level-understanding.md — "2. Find a product and choose how many" & 11-api-commands.md "products_list"
#[test]
fn catalog_search_category_active_filter_and_ordering_work_in_arabic_and_english() {
    let mut shop = Shop::new();

    let save = |shop: &mut Shop, name: &str, cat: &str, active: bool, variants: Value| {
        shop.call(
            "product_save",
            json!({"id": null, "name": name, "category": cat, "is_active": active, "variants": variants}),
        )
        .expect("save product")
    };

    save(
        &mut shop,
        "Tea",
        "Drinks",
        true,
        json!([
            {"id": null, "name": "Small", "price": "1.50", "is_active": true},
            {"id": null, "name": "Large", "price": "3.00", "is_active": true},
        ]),
    );
    save(
        &mut shop,
        "Croissant",
        "Bakery",
        true,
        json!([{"id": null, "name": "Butter", "price": "4.00", "is_active": true}]),
    );
    save(
        &mut shop,
        "كنافة",
        "حلويات",
        true,
        json!([{"id": null, "name": "وسط", "price": "12.00", "is_active": true}]),
    );
    save(
        &mut shop,
        "Old Cake",
        "Bakery",
        false,
        json!([{"id": null, "name": "Slice", "price": "2.00", "is_active": true}]),
    );

    // Search matches variant name, category, and Arabic text.
    assert_eq!(
        product_names(&shop.call("products_list", json!({"search": "Large"})).unwrap()),
        vec!["Tea"]
    );
    assert_eq!(
        product_names(&shop.call("products_list", json!({"search": "Butter"})).unwrap()),
        vec!["Croissant"]
    );
    assert_eq!(
        product_names(&shop.call("products_list", json!({"search": "وسط"})).unwrap()),
        vec!["كنافة"]
    );
    assert_eq!(
        product_names(&shop.call("products_list", json!({"search": "حلويات"})).unwrap()),
        vec!["كنافة"]
    );

    // Category and active filters.
    assert_eq!(
        product_names(&shop.call("products_list", json!({"category": "Drinks"})).unwrap()),
        vec!["Tea"]
    );
    assert_eq!(
        shop.call("products_list", json!({"is_active": true})).unwrap().as_array().unwrap().len(),
        3
    );
    assert_eq!(
        product_names(&shop.call("products_list", json!({"is_active": false})).unwrap()),
        vec!["Old Cake"]
    );

    // Price ordering ascending and descending, plus invalid ordering refusal.
    assert_eq!(
        product_names(&shop.call("products_list", json!({"ordering": "price"})).unwrap()),
        vec!["Tea", "Old Cake", "Croissant", "كنافة"]
    );
    assert_eq!(
        product_names(&shop.call("products_list", json!({"ordering": "-price"})).unwrap()),
        vec!["كنافة", "Croissant", "Old Cake", "Tea"]
    );
    assert_eq!(
        shop.call_err("products_list", json!({"ordering": "nonexistent"})).0,
        "validation"
    );
}

// docs/level-understanding.md — "1. Add and edit products and prices" ("Press Save once, and everything is saved together")
#[test]
fn saving_product_edits_is_atomic_and_old_orders_keep_their_name_and_price() {
    let mut shop = Shop::new();
    let variants = shop.product("Tea", &[("Small", "1.50"), ("Large", "2.50")]);
    let product_id = shop.call("products_list", json!({})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();

    // Sell Small once before editing.
    let old_sale = shop.sell(&[(variants[0], 1, "1.50")], "1.50", "card", None);

    // One atomic product_save: rename product, set category, raise Small price, drop unsold Large, add Medium.
    let updated = shop
        .call(
            "product_save",
            json!({
                "id": product_id,
                "name": "Green Tea",
                "category": "Hot",
                "is_active": true,
                "variants": [
                    {"id": variants[0], "name": "Small", "price": "2.00", "is_active": true},
                    {"id": null, "name": "Medium", "price": "2.25", "is_active": true},
                ],
            }),
        )
        .expect("atomic edit");
    assert_eq!(updated["name"], "Green Tea");
    assert_eq!(updated["category"], "Hot");
    assert_eq!(updated["variants"].as_array().unwrap().len(), 2);

    // An invalid edit fails atomically without committing the new product name.
    assert_eq!(
        shop.call_err(
            "product_save",
            json!({
                "id": product_id,
                "name": "Should Not Commit",
                "category": "Hot",
                "is_active": true,
                "variants": [
                    {"id": variants[0], "name": "Small", "price": "0.00", "is_active": true},
                ],
            })
        )
        .0,
        "validation"
    );
    let current = shop.call("products_list", json!({})).expect("products");
    assert_eq!(current[0]["name"], "Green Tea");

    // Old sale preserves original product name & price; new sale uses 2.00.
    let history = shop.rows("sales_list", json!({})).expect("history");
    let old_item = &history
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == old_sale["sale"]["id"])
        .unwrap()["items"][0];
    assert_eq!(old_item["product_name"], "Tea");
    assert_eq!(old_item["unit_price"], "1.50");

    let new_sale = shop.sell(&[(variants[0], 1, "2.00")], "2.00", "card", None);
    assert_eq!(new_sale["sale"]["items"][0]["product_name"], "Green Tea");
    assert_eq!(new_sale["sale"]["items"][0]["unit_price"], "2.00");
}

// ESSENTIALS-PLAN.md Phase 6 — "variants_list" (active filter excludes sizes of inactive products)
#[test]
fn active_variants_filter_excludes_sizes_of_inactive_products_and_survives_restart() {
    let mut shop = Shop::new();

    let prod_a = shop
        .call(
            "product_save",
            json!({
                "id": null,
                "name": "Coffee",
                "category": "",
                "is_active": true,
                "variants": [
                    {"id": null, "name": "Active Size", "price": "2.00", "is_active": true},
                    {"id": null, "name": "Off Size", "price": "3.00", "is_active": false},
                ],
            }),
        )
        .expect("prod A");
    let a1 = prod_a["variants"][0]["id"].as_i64().unwrap();
    let a2 = prod_a["variants"][1]["id"].as_i64().unwrap();

    let prod_b = shop
        .call(
            "product_save",
            json!({
                "id": null,
                "name": "Retired Tea",
                "category": "",
                "is_active": true,
                "variants": [
                    {"id": null, "name": "Cup", "price": "2.00", "is_active": true},
                ],
            }),
        )
        .expect("prod B");
    let b_id = prod_b["id"].as_i64().unwrap();
    let b1 = prod_b["variants"][0]["id"].as_i64().unwrap();
    shop.call("product_set_active", json!({"id": b_id, "is_active": false}))
        .expect("turn B off");

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);

    let active = shop
        .call("variants_list", json!({"is_active": true}))
        .expect("active variants");
    let active_ids: Vec<i64> = active
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["id"].as_i64().unwrap())
        .collect();
    assert_eq!(active_ids, vec![a1]);

    let inactive = shop
        .call("variants_list", json!({"is_active": false}))
        .expect("inactive variants");
    let mut inactive_ids: Vec<i64> = inactive
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["id"].as_i64().unwrap())
        .collect();
    inactive_ids.sort();
    let mut expected_inactive = vec![a2, b1];
    expected_inactive.sort();
    assert_eq!(inactive_ids, expected_inactive);
}

#[test]
fn turning_on_a_product_whose_sizes_are_all_off_turns_them_all_on_sets_first_price_and_audits() {
    let (mut shop, tea, small, large) = {
        let mut shop = Shop::new();
        shop.freeze_clock("2026-12-18T11:55:00.000000Z");
        let sizes = shop.product("Tea", &[("Small", "5.00"), ("Large", "7.00")]);
        let tea = tea_now(&mut shop)["id"].as_i64().unwrap();
        (shop, tea, sizes[0], sizes[1])
    };
    shop.sell(&[(small, 1, "5.00")], "5.00", "card", None);
    shop.call("product_delete", json!({"id": tea, "force": true}))
        .expect("force-delete sold tea");
    let before = tea_now(&mut shop);
    assert_eq!(before["is_active"], false);
    assert_eq!(before["variants"][0]["is_active"], false);
    assert_eq!(before["variants"][1]["is_active"], false);

    let after_time = "2026-12-18T12:00:00.000000Z";
    shop.freeze_clock(after_time);
    let turned_on = shop
        .call("product_set_active", json!({"id": tea, "is_active": true}))
        .expect("turn tea back on");

    assert_eq!(turned_on["is_active"], true);
    assert_eq!(turned_on["price"], "5.00");
    assert_eq!(turned_on["updated_at"], after_time);
    assert_eq!(turned_on["variants"][0]["id"], small);
    assert_eq!(turned_on["variants"][0]["is_active"], true);
    assert_eq!(turned_on["variants"][1]["id"], large);
    assert_eq!(turned_on["variants"][1]["is_active"], true);

    let audit = shop
        .rows(
            "audit_list",
            json!({"action": "update", "entity_type": "product"}),
        )
        .unwrap();
    assert_eq!(audit.as_array().unwrap().len(), 1);
    assert_eq!(audit[0]["entity_id"], tea);
    assert_eq!(
        serde_json::from_str::<Value>(audit[0]["details"].as_str().unwrap()).unwrap(),
        json!({"is_active": {"from": false, "to": true}, "variants_turned_on": [small, large]})
    );

    // Both sizes can be sold again.
    shop.sell(&[(small, 1, "5.00"), (large, 1, "7.00")], "12.00", "card", None);
}

#[test]
fn turning_on_a_product_with_all_sizes_hidden_uses_sort_order_for_price_and_audit() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-18T12:00:00.000000Z");
    let sizes = shop.product("Tea", &[("Small", "5.00"), ("Large", "7.00")]);
    let small = sizes[0];
    let large = sizes[1];
    let tea = tea_now(&mut shop)["id"].as_i64().unwrap();
    // Put Large (higher id) first so sort_order differs from id order.
    shop.call(
        "product_save",
        product_form(
            tea,
            "Tea",
            vec![size(large, "Large", "7.00"), size(small, "Small", "5.00")],
        ),
    )
    .expect("reorder sizes");
    shop.sell(&[(large, 1, "7.00"), (small, 1, "5.00")], "12.00", "card", None);
    shop.call("variant_delete", json!({"id": large, "force": true}))
        .expect("hide large");
    shop.call("variant_delete", json!({"id": small, "force": true}))
        .expect("hide small");
    let before = tea_now(&mut shop);
    assert_eq!(before["is_active"], false);
    assert_eq!(before["price"], "5.00");
    let prior_audits = shop
        .rows(
            "audit_list",
            json!({"action": "update", "entity_type": "product"}),
        )
        .unwrap()
        .as_array()
        .unwrap()
        .len();

    let after_time = "2026-12-18T12:05:00.000000Z";
    shop.freeze_clock(after_time);
    let turned_on = shop
        .call("product_set_active", json!({"id": tea, "is_active": true}))
        .expect("turn tea back on");

    assert_eq!(turned_on["is_active"], true);
    assert_eq!(turned_on["price"], "7.00");
    assert_eq!(turned_on["updated_at"], after_time);
    assert_eq!(turned_on["variants"][0]["is_active"], true);
    assert_eq!(turned_on["variants"][1]["is_active"], true);

    let audit = shop
        .rows(
            "audit_list",
            json!({"action": "update", "entity_type": "product"}),
        )
        .unwrap();
    assert_eq!(audit.as_array().unwrap().len(), prior_audits + 1);
    assert_eq!(
        serde_json::from_str::<Value>(audit[0]["details"].as_str().unwrap()).unwrap(),
        json!({"is_active": {"from": false, "to": true}, "variants_turned_on": [large, small]})
    );
}

#[test]
fn turning_on_a_product_with_a_size_already_on_leaves_sizes_and_price_alone() {
    let mut shop = Shop::new();
    let tea = shop
        .call(
            "product_save",
            json!({
                "id": null,
                "name": "Tea",
                "category": "",
                "is_active": false,
                "variants": [
                    {"id": null, "name": "Small", "price": "5.00", "is_active": true},
                    {"id": null, "name": "Large", "price": "7.00", "is_active": false},
                ],
            }),
        )
        .expect("save tea");
    let tea_id = tea["id"].as_i64().unwrap();
    let tea_before_updated_at = tea["updated_at"].clone();

    let turned_on = shop
        .call("product_set_active", json!({"id": tea_id, "is_active": true}))
        .expect("turn tea on");
    assert_eq!(turned_on["is_active"], true);
    assert_eq!(turned_on["price"], "5.00");
    assert_eq!(turned_on["updated_at"], tea_before_updated_at);
    assert_eq!(turned_on["variants"][0]["is_active"], true);
    assert_eq!(turned_on["variants"][1]["is_active"], false);

    let audit = shop
        .rows(
            "audit_list",
            json!({"action": "update", "entity_type": "product"}),
        )
        .unwrap();
    assert_eq!(audit.as_array().unwrap().len(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(audit[0]["details"].as_str().unwrap()).unwrap(),
        json!({"is_active": {"from": false, "to": true}})
    );

    // Turning off a product leaves sizes on, and turning on an already-on product is a no-op.
    let turned_off = shop
        .call("product_set_active", json!({"id": tea_id, "is_active": false}))
        .expect("turn tea off");
    assert_eq!(turned_off["is_active"], false);
    assert_eq!(turned_off["variants"][0]["is_active"], true);
    assert_eq!(turned_off["variants"][1]["is_active"], false);

    let audit_after_off = shop
        .rows(
            "audit_list",
            json!({"action": "update", "entity_type": "product"}),
        )
        .unwrap();
    assert_eq!(audit_after_off.as_array().unwrap().len(), 2);
    assert_eq!(
        serde_json::from_str::<Value>(audit_after_off[0]["details"].as_str().unwrap()).unwrap(),
        json!({"is_active": {"from": true, "to": false}})
    );

    shop.call("product_set_active", json!({"id": tea_id, "is_active": true}))
        .expect("turn tea back on");
    shop.call("product_set_active", json!({"id": tea_id, "is_active": true}))
        .expect("turn already-on tea on again");
    let audit_after_noop = shop
        .rows(
            "audit_list",
            json!({"action": "update", "entity_type": "product"}),
        )
        .unwrap();
    assert_eq!(audit_after_noop.as_array().unwrap().len(), 3);
}

fn assert_needs_a_size(error: safqa::error::ApiError) {
    assert_eq!(error.code, "validation");
    assert_eq!(
        error.fields.expect("a field error"),
        std::collections::BTreeMap::from([(
            "variants".to_owned(),
            vec!["An active product requires an active variant.".to_owned()]
        )])
    );
}

#[test]
fn a_product_whose_only_never_sold_size_was_deleted_cannot_be_turned_on() {
    let mut shop = Shop::new();
    let sizes = shop.product("Tea", &[("Small", "1.00")]);
    let tea = tea_now(&mut shop)["id"].as_i64().unwrap();
    // The size never sold, so it is really deleted and the product switches off.
    let deleted = shop
        .call("variant_delete", json!({"id": sizes[0], "force": false}))
        .expect("delete the never-sold size");
    assert_eq!(deleted["deleted"], true);
    let before = tea_now(&mut shop);
    assert_eq!(before["is_active"], false);
    assert_eq!(before["variants"], json!([]));
    let audits_before = shop
        .rows(
            "audit_list",
            json!({"action": "update", "entity_type": "product"}),
        )
        .unwrap()
        .as_array()
        .unwrap()
        .len();

    let error = shop
        .run("product_set_active", json!({"id": tea, "is_active": true}))
        .unwrap_err();
    assert_needs_a_size(error);

    // Nothing changed: still off, still no sizes, and no audit entry was added.
    let after = tea_now(&mut shop);
    assert_eq!(after["is_active"], false);
    assert_eq!(after["variants"], json!([]));
    assert_eq!(after["updated_at"], before["updated_at"]);
    let audits_after = shop
        .rows(
            "audit_list",
            json!({"action": "update", "entity_type": "product"}),
        )
        .unwrap()
        .as_array()
        .unwrap()
        .len();
    assert_eq!(audits_after, audits_before);
}

#[test]
fn turning_on_an_old_product_row_that_has_no_sizes_is_refused() {
    // Older data can still hold a product row with no sizes at all.
    let (mut shop, tea, _small, _large) = shop_with_tea();
    shop.stop();
    let conn = rusqlite::Connection::open(&shop.paths.database).expect("open db");
    conn.execute("DELETE FROM product_variants WHERE product_id=?1", [tea])
        .expect("delete variants");
    conn.execute("UPDATE products SET is_active=0 WHERE id=?1", [tea])
        .expect("deactivate product");
    drop(conn);
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let error = shop
        .run("product_set_active", json!({"id": tea, "is_active": true}))
        .unwrap_err();
    assert_needs_a_size(error);
    assert_eq!(tea_now(&mut shop)["is_active"], false);
    let audit = shop
        .rows(
            "audit_list",
            json!({"action": "update", "entity_type": "product"}),
        )
        .unwrap();
    assert_eq!(audit.as_array().unwrap().len(), 0);
}

#[test]
fn product_save_turns_a_hidden_size_back_on_and_recalculates_price() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-12-18T12:00:00.000000Z");
    let sizes = shop.product("Tea", &[("Small", "5.00"), ("Large", "7.00")]);
    let small = sizes[0];
    let large = sizes[1];
    let tea = tea_now(&mut shop)["id"].as_i64().unwrap();
    shop.sell(&[(small, 1, "5.00")], "5.00", "card", None);
    shop.call("variant_delete", json!({"id": small, "force": true}))
        .expect("hide small");
    assert_eq!(tea_now(&mut shop)["price"], "7.00");

    let saved = shop
        .call(
            "product_save",
            product_form(
                tea,
                "Tea",
                vec![size(small, "Small", "5.00"), size(large, "Large", "7.00")],
            ),
        )
        .expect("re-enable small");
    assert_eq!(saved["price"], "5.00");
    assert_eq!(saved["variants"][0]["is_active"], true);
    assert_eq!(saved["variants"][1]["is_active"], true);
    shop.sell(&[(small, 1, "5.00")], "5.00", "card", None);
}

#[test]
fn arabic_spelling_variants_block_duplicate_products_allow_own_rename_and_match_search() {
    let mut shop = Shop::new();
    let tea = shop
        .call(
            "product_save",
            json!({
                "id": null,
                "name": "شاي أخضر",
                "category": "مشروبات ساخنة",
                "is_active": true,
                "variants": [
                    {"id": null, "name": "كبيرة", "price": "5.00", "is_active": true},
                ],
            }),
        )
        .expect("save green tea");
    let tea_id = tea["id"].as_i64().unwrap();
    let size_id = tea["variants"][0]["id"].as_i64().unwrap();

    // A new product whose name folds the same is refused and nothing is saved.
    assert_eq!(
        shop.call_err("product_save", new_product_form("شاى اخضر")),
        ("duplicate_name".into(), json!({"name": "شاي أخضر"}))
    );
    assert_eq!(
        shop.call_err("product_save", new_product_form("شـــاي  أَخْضَر")),
        ("duplicate_name".into(), json!({"name": "شاي أخضر"}))
    );
    assert_eq!(
        shop.call("products_list", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Search folds product name, category and size name.
    assert_eq!(
        product_names(&shop.call("products_list", json!({"search": "اخضر"})).unwrap()),
        vec!["شاي أخضر"]
    );
    assert_eq!(
        product_names(&shop.call("products_list", json!({"search": "ساخنه"})).unwrap()),
        vec!["شاي أخضر"]
    );
    assert_eq!(
        product_names(&shop.call("products_list", json!({"search": "كبيره"})).unwrap()),
        vec!["شاي أخضر"]
    );

    // Renaming a product to a variant spelling of its own name is allowed.
    let renamed = shop
        .call(
            "product_save",
            json!({
                "id": tea_id,
                "name": "شاى اخضر",
                "category": "مشروبات ساخنة",
                "is_active": true,
                "variants": [
                    {"id": size_id, "name": "كبيرة", "price": "5.00", "is_active": true},
                ],
            }),
        )
        .expect("rename to own folded spelling");
    assert_eq!(renamed["id"], tea_id);
    assert_eq!(renamed["name"], "شاى اخضر");
}
