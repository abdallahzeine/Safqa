//! Story 2.6: shop settings. See IMPLEMENTATION-PLAN.md, section 2.6.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use serde_json::{Value, json};

// The settings as a plain list of (key, value), in the order the app returns them.
fn keys_and_values(settings: &Value) -> Vec<(String, String)> {
    settings
        .as_array()
        .expect("a list of settings")
        .iter()
        .map(|setting| {
            (
                setting["key"].as_str().expect("key").to_owned(),
                setting["value"].as_str().expect("value").to_owned(),
            )
        })
        .collect()
}

// 1. Saving one setting changes only that setting.
#[test]
fn saving_the_shop_name_leaves_every_other_setting_alone() {
    let mut shop = Shop::new();
    let before = keys_and_values(&shop.call("settings_get", json!({})).expect("settings_get"));
    assert!(
        before.iter().any(|(key, _)| key == "paper_width"),
        "a new shop has a paper_width setting"
    );

    shop.call(
        "settings_save",
        json!({"values": {"shop_name": "Corner Shop"}}),
    )
    .expect("settings_save");

    let after = keys_and_values(&shop.call("settings_get", json!({})).expect("settings_get"));
    // Same keys, same order; only shop_name has a new value.
    let expected: Vec<(String, String)> = before
        .into_iter()
        .map(|(key, value)| {
            if key == "shop_name" {
                (key, "Corner Shop".to_owned())
            } else {
                (key, value)
            }
        })
        .collect();
    assert_eq!(after, expected);
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        keys_and_values(&shop.call("settings_get", json!({})).unwrap()),
        expected
    );
}
