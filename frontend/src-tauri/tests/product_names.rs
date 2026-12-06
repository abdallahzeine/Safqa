mod common;

use common::Shop;
use serde_json::{Value, json};

fn product_form(name: &str) -> Value {
    json!({
        "id": null,
        "name": name,
        "category": "",
        "is_active": true,
        "variants": [{"id": null, "name": "Bar", "price": "1.00", "is_active": true}],
    })
}

#[test]
fn a_new_product_cannot_reuse_a_name_with_different_case_and_spaces() {
    let mut shop = Shop::new();
    shop.product("Soap", &[("Bar", "1.00")]);

    let (code, details) = shop.call_err("product_save", product_form(" soap "));

    assert_eq!(code, "duplicate_name");
    assert_eq!(details, json!({"name": "Soap"}));
}

#[test]
fn a_product_can_be_saved_under_its_own_name() {
    let mut shop = Shop::new();
    let mut form = product_form("Soap");
    let product = shop.call("product_save", form.clone()).expect("new Soap");
    form["id"] = product["id"].clone();
    form["variants"][0]["id"] = product["variants"][0]["id"].clone();

    let saved = shop.call("product_save", form).expect("save existing Soap");

    assert_eq!(saved["id"], product["id"]);
    assert_eq!(saved["name"], "Soap");
}

#[test]
fn a_turned_off_product_still_reserves_its_name() {
    let mut shop = Shop::new();
    let product = shop
        .call("product_save", product_form("Soap"))
        .expect("new Soap");
    shop.call(
        "product_set_active",
        json!({"id": product["id"], "is_active": false}),
    )
    .expect("turn off Soap");

    let (code, details) = shop.call_err("product_save", product_form("Soap"));

    assert_eq!(code, "duplicate_name");
    assert_eq!(details, json!({"name": "Soap"}));
}

#[test]
fn the_name_limit_is_eighty_characters() {
    let mut shop = Shop::new();
    let too_long = "ش".repeat(81);
    let at_limit = "ش".repeat(80);

    let (code, details) = shop.call_err("product_save", product_form(&too_long));
    assert_eq!(code, "name_too_long");
    assert_eq!(details, json!({"max": 80}));

    let saved = shop
        .call("product_save", product_form(&at_limit))
        .expect("save an 80-character name");
    assert_eq!(saved["name"], at_limit);
}

#[test]
fn an_arabic_name_with_trailing_space_is_still_a_duplicate() {
    let mut shop = Shop::new();
    shop.product("شاي", &[("Bar", "1.00")]);

    let (code, details) = shop.call_err("product_save", product_form("شاي "));

    assert_eq!(code, "duplicate_name");
    assert_eq!(details, json!({"name": "شاي"}));
}
