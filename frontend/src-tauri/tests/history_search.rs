//! Searching, filtering, and ordering sales history.

mod common;

use common::Shop;
use serde_json::{Value, json};
use uuid::Uuid;

fn order_numbers(shop: &mut Shop, filter: Value) -> Vec<u64> {
    shop.call("sales_list", filter)
        .expect("sales_list")
        .as_array()
        .expect("a list of sales")
        .iter()
        .map(|sale| sale["order_number"].as_u64().expect("order number"))
        .collect()
}

fn order_numbers_of(sales: &Value) -> Vec<i64> {
    sales
        .as_array()
        .expect("sales array")
        .iter()
        .map(|s| s["order_number"].as_i64().unwrap())
        .collect()
}

fn sorted_order_numbers(shop: &mut Shop, filter: Value) -> Vec<u64> {
    let mut numbers = order_numbers(shop, filter);
    numbers.sort_unstable();
    numbers
}

#[test]
fn searching_history_finds_customers_by_name_or_phone_order_numbers_and_cashiers() {
    let mut shop = Shop::new();
    shop.add_cashier("cashier");
    let soap = shop.product("Soap", &[("Standard", "100.00")])[0];
    shop.open_drawer("500.00");
    let line = [(soap, 1, "100.00")];

    let sara = shop
        .call("customer_create", json!({"name": "Sara", "phone": "079888"}))
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    shop.sell(&line, "100.00", "cash", None); // #1
    shop.sell(&line, "0.00", "cash", Some("محمد")); // #2
    let mut sara_sale = common::sale_input(&Uuid::new_v4().to_string(), &line, "0.00", "cash", None);
    sara_sale["customer_id"] = json!(sara);
    shop.call("sale_create", sara_sale).unwrap(); // #3
    shop.sell(&line, "100.00", "card", None); // #4

    shop.login("cashier", "password2");
    for _ in 5..=7 {
        shop.sell(&line, "100.00", "cash", None); // #5 #6 #7
    }
    shop.login(common::OWNER, common::OWNER_PASSWORD);

    for _ in 8..=14 {
        shop.sell(&line, "100.00", "cash", None); // #8 to #14
    }

    assert_eq!(sorted_order_numbers(&mut shop, json!({"search": "محمد"})), vec![2]);
    assert_eq!(sorted_order_numbers(&mut shop, json!({"search": "sara"})), vec![3]);
    assert_eq!(sorted_order_numbers(&mut shop, json!({"search": "079888"})), vec![3]);
    assert_eq!(sorted_order_numbers(&mut shop, json!({"search": "4"})), vec![4, 14]);
    assert_eq!(
        sorted_order_numbers(&mut shop, json!({"search": "cashier"})),
        vec![5, 6, 7]
    );
    assert_eq!(
        sorted_order_numbers(&mut shop, json!({"search": "no-such-match"})),
        Vec::<u64>::new()
    );
}

#[test]
fn history_filters_by_status_method_and_cancellation_and_refuses_invalid_ordering() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    shop.open_drawer("100.00");

    // #1: paid cash (10.00)
    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    // #2: paid card (30.00)
    shop.sell(&[(tea, 3, "10.00")], "30.00", "card", None);
    // #3: partial cash (20.00 total, 5.00 paid)
    shop.sell(&[(tea, 2, "10.00")], "5.00", "cash", Some("Ali"));
    // #4: debt / pay later (40.00 total, 0.00 paid)
    shop.sell(&[(tea, 4, "10.00")], "0.00", "cash", Some("Nour"));
    // #5: paid cash then cancelled (50.00)
    let cancelled = shop.sell(&[(tea, 5, "10.00")], "50.00", "cash", None)["sale"]["id"]
        .as_i64()
        .unwrap();
    shop.call(
        "sale_cancel",
        json!({
            "id": cancelled,
            "reason": "Mistake",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .unwrap();

    assert_eq!(
        sorted_order_numbers(&mut shop, json!({"status": "paid"})),
        vec![1, 2, 5]
    );
    assert_eq!(
        sorted_order_numbers(&mut shop, json!({"status": "partial"})),
        vec![3]
    );
    assert_eq!(
        sorted_order_numbers(&mut shop, json!({"status": "debt"})),
        vec![4]
    );
    assert_eq!(
        sorted_order_numbers(&mut shop, json!({"method": "card"})),
        vec![2]
    );
    assert_eq!(
        sorted_order_numbers(&mut shop, json!({"is_cancelled": true})),
        vec![5]
    );
    assert_eq!(
        sorted_order_numbers(&mut shop, json!({"is_cancelled": false})),
        vec![1, 2, 3, 4]
    );
    assert_eq!(
        order_numbers(&mut shop, json!({"ordering": "order_number"})),
        vec![1, 2, 3, 4, 5]
    );
    assert_eq!(
        order_numbers(&mut shop, json!({"ordering": "-order_number"})),
        vec![5, 4, 3, 2, 1]
    );
    assert_eq!(
        order_numbers(&mut shop, json!({"ordering": "total"})),
        vec![1, 3, 2, 4, 5]
    );
    assert_eq!(
        order_numbers(&mut shop, json!({"ordering": "-total"})),
        vec![5, 4, 2, 3, 1]
    );

    let error = shop
        .run("sales_list", json!({"ordering": "bogus"}))
        .unwrap_err();
    assert_eq!(error.code, "validation");
    assert!(error.fields.unwrap().contains_key("ordering"));
}

// docs/level-understanding.md — "5. Look back at old sales" ("The History page lists every sale, newest first") & 11-api-commands.md
#[test]
fn history_lists_newest_first_by_default_and_sorts_by_total_and_order_number() {
    let mut shop = Shop::new();
    let item = shop.product("Snack", &[("Unit", "1.00")])[0];

    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    shop.sell(&[(item, 20, "1.00")], "20.00", "card", None); // order 1, total 20.00

    shop.freeze_clock("2026-06-15T10:00:00.000000Z");
    shop.sell(&[(item, 5, "1.00")], "5.00", "card", None); // order 2, total 5.00

    shop.freeze_clock("2026-06-15T11:00:00.000000Z");
    shop.sell(&[(item, 12, "1.00")], "12.00", "card", None); // order 3, total 12.00

    assert_eq!(order_numbers_of(&shop.call("sales_list", json!({})).unwrap()), vec![3, 2, 1]);
    assert_eq!(
        order_numbers_of(&shop.call("sales_list", json!({"ordering": "total"})).unwrap()),
        vec![2, 3, 1]
    );
    assert_eq!(
        order_numbers_of(&shop.call("sales_list", json!({"ordering": "-total"})).unwrap()),
        vec![1, 3, 2]
    );
    assert_eq!(
        order_numbers_of(&shop.call("sales_list", json!({"ordering": "order_number"})).unwrap()),
        vec![1, 2, 3]
    );
    assert_eq!(
        order_numbers_of(&shop.call("sales_list", json!({"ordering": "occurred_at"})).unwrap()),
        vec![1, 2, 3]
    );
}

// docs/level-understanding.md — "5. Look back at old sales" ("filter by date or payment type")
#[test]
fn history_date_filters_and_presets_separate_days_and_reject_invalid_ranges() {
    let mut shop = Shop::new();
    let item = shop.product("Tea", &[("Cup", "1.00")])[0];

    shop.freeze_clock("2026-06-10T09:00:00.000000Z");
    shop.sell(&[(item, 10, "1.00")], "10.00", "card", None); // order 1

    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    shop.sell(&[(item, 15, "1.00")], "15.00", "card", None); // order 2

    shop.freeze_clock("2026-06-20T09:00:00.000000Z");
    shop.sell(&[(item, 20, "1.00")], "20.00", "card", None); // order 3

    let june15 = shop
        .call("sales_list", json!({"from_date": "2026-06-15", "to_date": "2026-06-15"}))
        .expect("june 15");
    assert_eq!(order_numbers_of(&june15), vec![2]);

    let range = shop
        .call("sales_list", json!({"from_date": "2026-06-10", "to_date": "2026-06-15"}))
        .expect("june 10-15");
    assert_eq!(order_numbers_of(&range), vec![2, 1]);

    let today = shop
        .call("sales_list", json!({"preset": "today"}))
        .expect("today");
    assert_eq!(order_numbers_of(&today), vec![3]);

    // Reversed date range and mixing preset with dates are refused.
    assert_eq!(
        shop.call_err(
            "sales_list",
            json!({"from_date": "2026-06-20", "to_date": "2026-06-10"})
        )
        .0,
        "validation"
    );
    assert_eq!(
        shop.call_err(
            "sales_list",
            json!({"preset": "today", "from_date": "2026-06-15"})
        )
        .0,
        "validation"
    );
}

// docs/level-understanding.md — "5. Look back at old sales" (Arabic search by name/phone + method filter + rename)
#[test]
fn history_search_finds_arabic_customer_by_name_or_phone_and_combines_with_payment_method() {
    let mut shop = Shop::new();
    let coffee = shop.product("قهوة", &[("كوب", "10.00")])[0];

    let ahmad_id = shop
        .call("customer_create", json!({"name": "أحمد العلي", "phone": "079555666"}))
        .expect("ahmad")["id"]
        .as_i64()
        .unwrap();
    let sara_id = shop
        .call("customer_create", json!({"name": "سارة", "phone": "079444333"}))
        .expect("sara")["id"]
        .as_i64()
        .unwrap();

    // Order 1: Ahmad partial card; Order 2: Ahmad full debt (cash method, 0 paid); Order 3: Sara partial card.
    shop.call(
        "sale_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "lines": [{"variant": coffee, "quantity": 1, "expected_unit_price": "10.00"}],
            "method": "card",
            "amount_paid": "5.00",
            "customer_id": ahmad_id,
        }),
    )
    .expect("order 1");
    shop.call(
        "sale_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "lines": [{"variant": coffee, "quantity": 1, "expected_unit_price": "10.00"}],
            "method": "cash",
            "amount_paid": "0.00",
            "customer_id": ahmad_id,
        }),
    )
    .expect("order 2");
    shop.call(
        "sale_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "lines": [{"variant": coffee, "quantity": 1, "expected_unit_price": "10.00"}],
            "method": "card",
            "amount_paid": "2.00",
            "customer_id": sara_id,
        }),
    )
    .expect("order 3");

    assert_eq!(
        order_numbers_of(&shop.call("sales_list", json!({"search": "أحمد"})).unwrap()),
        vec![2, 1]
    );
    assert_eq!(
        order_numbers_of(&shop.call("sales_list", json!({"search": "079555"})).unwrap()),
        vec![2, 1]
    );
    assert_eq!(
        order_numbers_of(&shop.call("sales_list", json!({"search": "أحمد", "method": "card"})).unwrap()),
        vec![1]
    );

    // Renaming the customer makes history search find their sales under the new name.
    shop.call(
        "customer_update",
        json!({"id": ahmad_id, "name": "أحمد منصور", "phone": "079555666", "note": "", "credit_limit": Value::Null}),
    )
    .expect("rename ahmad");
    assert_eq!(
        order_numbers_of(&shop.call("sales_list", json!({"search": "منصور"})).unwrap()),
        vec![2, 1]
    );
}
