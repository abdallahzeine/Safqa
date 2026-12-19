//! Searching, filtering, and ordering sales history.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

fn order_numbers(shop: &mut Shop, filter: Value) -> Vec<u64> {
    shop.rows("sales_list", filter)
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

    assert_eq!(order_numbers_of(&shop.rows("sales_list", json!({})).unwrap()), vec![3, 2, 1]);
    assert_eq!(
        order_numbers_of(&shop.rows("sales_list", json!({"ordering": "total"})).unwrap()),
        vec![2, 3, 1]
    );
    assert_eq!(
        order_numbers_of(&shop.rows("sales_list", json!({"ordering": "-total"})).unwrap()),
        vec![1, 3, 2]
    );
    assert_eq!(
        order_numbers_of(&shop.rows("sales_list", json!({"ordering": "order_number"})).unwrap()),
        vec![1, 2, 3]
    );
    assert_eq!(
        order_numbers_of(&shop.rows("sales_list", json!({"ordering": "occurred_at"})).unwrap()),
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
        .rows("sales_list", json!({"from_date": "2026-06-15", "to_date": "2026-06-15"}))
        .expect("june 15");
    assert_eq!(order_numbers_of(&june15), vec![2]);

    let range = shop
        .rows("sales_list", json!({"from_date": "2026-06-10", "to_date": "2026-06-15"}))
        .expect("june 10-15");
    assert_eq!(order_numbers_of(&range), vec![2, 1]);

    let today = shop
        .rows("sales_list", json!({"preset": "today"}))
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
        order_numbers_of(&shop.rows("sales_list", json!({"search": "أحمد"})).unwrap()),
        vec![2, 1]
    );
    assert_eq!(
        order_numbers_of(&shop.rows("sales_list", json!({"search": "079555"})).unwrap()),
        vec![2, 1]
    );
    assert_eq!(
        order_numbers_of(&shop.rows("sales_list", json!({"search": "أحمد", "method": "card"})).unwrap()),
        vec![1]
    );

    // Renaming the customer makes history search find their sales under the new name.
    shop.call(
        "customer_update",
        json!({"id": ahmad_id, "name": "أحمد منصور", "phone": "079555666", "note": "", "credit_limit": Value::Null}),
    )
    .expect("rename ahmad");
    assert_eq!(
        order_numbers_of(&shop.rows("sales_list", json!({"search": "منصور"})).unwrap()),
        vec![2, 1]
    );
}

// ---- Paging: `limit`, `offset`, `next_offset` and the first page's `summary` ----------------

/// A shop with `count` card sales of 1.00 each (order numbers 1 to `count`), a minute apart.
fn shop_with_sales(count: u32) -> Shop {
    let mut shop = Shop::new();
    let item = shop.product("Snack", &[("Unit", "1.00")])[0];
    for number in 1..=count {
        shop.freeze_clock(&format!("2026-06-15T09:{number:02}:00.000000Z"));
        shop.sell(&[(item, 1, "1.00")], "1.00", "card", None);
    }
    shop
}

fn refusal(shop: &mut Shop, input: Value) -> (String, BTreeMap<String, Vec<String>>) {
    let error = shop.run("sales_list", input).unwrap_err();
    (error.code.to_owned(), error.fields.expect("a field error"))
}

fn field(name: &str, message: &str) -> BTreeMap<String, Vec<String>> {
    BTreeMap::from([(name.to_owned(), vec![message.to_owned()])])
}

#[test]
fn a_limit_outside_1_to_200_or_an_offset_that_is_not_a_whole_number_is_refused_by_name() {
    let mut shop = shop_with_sales(1);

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
    // The edges are fine.
    for limit in [1, 50, 200] {
        let page = shop.call("sales_list", json!({"limit": limit, "offset": 0})).unwrap();
        assert_eq!(page["rows"].as_array().unwrap().len(), 1, "limit {limit}");
    }
}

#[test]
fn pages_walk_the_list_and_the_last_one_has_no_next_offset() {
    let mut shop = shop_with_sales(7);
    let page = |shop: &mut Shop, input: Value| shop.call("sales_list", input).unwrap();

    let first = page(&mut shop, json!({"limit": 3}));
    assert_eq!(order_numbers_of(&first["rows"]), vec![7, 6, 5]);
    assert_eq!(first["next_offset"], 3);

    let middle = page(&mut shop, json!({"limit": 3, "offset": 3}));
    assert_eq!(order_numbers_of(&middle["rows"]), vec![4, 3, 2]);
    assert_eq!(middle["next_offset"], 6);

    let last = page(&mut shop, json!({"limit": 3, "offset": 6}));
    assert_eq!(order_numbers_of(&last["rows"]), vec![1]);
    assert!(last["next_offset"].is_null());

    // Exactly the rows that are left: no empty extra page follows.
    let exact = page(&mut shop, json!({"limit": 3, "offset": 4}));
    assert_eq!(order_numbers_of(&exact["rows"]), vec![3, 2, 1]);
    assert!(exact["next_offset"].is_null());

    // The default limit is 50, so seven sales are one page.
    let all = page(&mut shop, json!({}));
    assert_eq!(all["rows"].as_array().unwrap().len(), 7);
    assert!(all["next_offset"].is_null());

    // Past the end: an empty page, with no summary because it is not the first.
    for offset in [7, 8, 1000] {
        assert_eq!(
            page(&mut shop, json!({"limit": 3, "offset": offset})),
            json!({"rows": [], "next_offset": null, "summary": null}),
            "offset {offset}"
        );
    }
}

#[test]
fn a_count_that_is_a_multiple_of_the_limit_ends_on_a_full_page_and_not_an_empty_one() {
    let mut shop = shop_with_sales(6);

    let second = shop.call("sales_list", json!({"limit": 3, "offset": 3})).unwrap();
    assert_eq!(order_numbers_of(&second["rows"]), vec![3, 2, 1]);
    assert!(second["next_offset"].is_null());
    let whole = shop.call("sales_list", json!({"limit": 6})).unwrap();
    assert_eq!(whole["rows"].as_array().unwrap().len(), 6);
    assert!(whole["next_offset"].is_null());
}

#[test]
fn every_ordering_gives_the_same_sequence_page_by_page_as_in_one_piece() {
    let mut shop = Shop::new();
    let item = shop.product("Snack", &[("Unit", "1.00")])[0];
    // Nine sales, three to a minute, with repeated totals, so every ordering has ties.
    for (index, quantity) in [3, 1, 3, 2, 1, 3, 2, 2, 1].into_iter().enumerate() {
        shop.freeze_clock(&format!("2026-06-15T09:{:02}:00.000000Z", index / 3));
        shop.sell(&[(item, quantity, "1.00")], &format!("{quantity}.00"), "card", None);
    }

    let expected = [
        ("occurred_at", vec![1, 2, 3, 4, 5, 6, 7, 8, 9]),
        ("-occurred_at", vec![7, 8, 9, 4, 5, 6, 1, 2, 3]),
        ("order_number", vec![1, 2, 3, 4, 5, 6, 7, 8, 9]),
        ("-order_number", vec![9, 8, 7, 6, 5, 4, 3, 2, 1]),
        ("total", vec![2, 5, 9, 4, 7, 8, 1, 3, 6]),
        ("-total", vec![1, 3, 6, 4, 7, 8, 2, 5, 9]),
    ];
    for (ordering, sequence) in expected {
        let whole = order_numbers(&mut shop, json!({"ordering": ordering, "limit": 200}));
        assert_eq!(whole, sequence, "{ordering} in one piece");

        let mut walked = Vec::new();
        let mut offset = 0;
        loop {
            let page = shop
                .call("sales_list", json!({"ordering": ordering, "limit": 2, "offset": offset}))
                .unwrap();
            walked.extend(order_numbers_of(&page["rows"]).into_iter().map(|number| number as u64));
            let Some(next) = page["next_offset"].as_u64() else { break };
            assert_eq!(next, offset + 2, "{ordering}");
            offset = next;
        }
        assert_eq!(walked, sequence, "{ordering} two at a time");
    }
}

/// What History's rows add up to by hand when no dates are picked (All time, where nothing is before
/// or after the period, so the state of each sale now is all there is): the sales that were not
/// cancelled are the orders and the sales total (with their returns subtracted in `net_sales`), and
/// the cancelled ones, however they were cancelled, are counted apart. Returns ((count, sales_cents,
/// returned_cents), (cancelled_count, cancelled_cents)).
fn client_sums(rows: &Value) -> ((u64, i64, i64), (u64, i64)) {
    let mut kept = (0, 0, 0);
    let mut cancelled = (0, 0);
    for sale in rows.as_array().expect("sales") {
        let total = sale["total"].as_str().unwrap().replace('.', "").parse::<i64>().unwrap();
        if sale["is_cancelled"] == true {
            cancelled.0 += 1;
            cancelled.1 += total;
        } else {
            kept.0 += 1;
            kept.1 += total;
            for entry in sale["returns"].as_array().expect("returns") {
                if entry["is_cancel"] != true {
                    kept.2 += entry["total"].as_str().unwrap().replace('.', "").parse::<i64>().unwrap();
                }
            }
        }
    }
    (kept, cancelled)
}

fn money_text(cents: i64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

#[test]
fn the_first_page_summary_covers_the_whole_filtered_list_and_later_pages_have_none() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    shop.open_drawer("100.00");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None); // #1 paid cash, 10.00
    let sale2 = shop.sell(&[(tea, 3, "10.00")], "30.00", "card", None)["sale"].clone(); // #2 paid card, 30.00
    shop.call(
        "sale_return",
        json!({
            "id": sale2["id"],
            "lines": [{"item_id": sale2["items"][0]["id"], "quantity": 1}],
            "reason": "Damaged",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return 10.00 on #2");
    shop.sell(&[(tea, 2, "10.00")], "5.00", "cash", Some("Ali")); // #3 partly paid, 20.00
    shop.sell(&[(tea, 4, "10.00")], "0.00", "cash", Some("Nour")); // #4 on credit, 40.00
    let cancelled = shop.sell(&[(tea, 5, "10.00")], "50.00", "cash", None)["sale"]["id"].clone();
    shop.cancel(&cancelled).expect("cancel #5"); // #5 cancelled with a cancel record, 50.00
    let old = shop.sell(&[(tea, 6, "10.00")], "60.00", "card", None)["sale"]["id"]
        .as_i64()
        .unwrap(); // #6 becomes an old cancelled sale with no cancel record, 60.00

    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute("UPDATE sales SET is_cancelled=1 WHERE id=?1", [old])
        .expect("cancel the sale without a cancel record");
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    // Only #1 to #4 are orders and sales; #2 has a 10.00 return so net is 90.00. #5 (cancelled
    // now) and #6 (an old cancelled sale) are not sales: they are two cancelled orders, 110.00.
    let everything = shop.call("sales_list", json!({"limit": 2})).unwrap();
    assert_eq!(
        everything["summary"],
        json!({
            "order_count": 4, "total_sales": "100.00", "returned_total": "10.00", "net_sales": "90.00",
            "cancelled": {"count": 2, "total": "110.00"}
        })
    );
    assert_eq!(order_numbers_of(&everything["rows"]), vec![6, 5]);
    assert_eq!(everything["next_offset"], 2);

    for filter in [
        json!({}),
        json!({"status": "paid"}),
        json!({"status": "debt"}),
        json!({"method": "card"}),
        json!({"is_cancelled": true}),
        json!({"is_cancelled": false}),
        json!({"search": "ali"}),
        json!({"status": "partial", "method": "cash"}),
    ] {
        let all = shop
            .rows("sales_list", {
                let mut all = filter.clone();
                all["limit"] = json!(200);
                all
            })
            .unwrap();
        let ((count, cents, returned_cents), (cancelled_count, cancelled_cents)) = client_sums(&all);
        let mut small = filter.clone();
        small["limit"] = json!(1);
        let first = shop.call("sales_list", small.clone()).unwrap();
        assert_eq!(
            first["summary"],
            json!({
                "order_count": count,
                "total_sales": money_text(cents),
                "returned_total": money_text(returned_cents),
                "net_sales": money_text(cents - returned_cents),
                "cancelled": {"count": cancelled_count, "total": money_text(cancelled_cents)}
            }),
            "summary for {filter}"
        );
        // Later pages carry none.
        small["offset"] = json!(1);
        let later = shop.call("sales_list", small).unwrap();
        assert!(later["summary"].is_null(), "no summary on page 2 for {filter}");
    }

    // Nothing found: zeroes, and no rows.
    let none = shop.call("sales_list", json!({"search": "no-such-match"})).unwrap();
    assert_eq!(
        none,
        json!({
            "rows": [], "next_offset": null,
            "summary": {
                "order_count": 0, "total_sales": "0.00", "returned_total": "0.00", "net_sales": "0.00",
                "cancelled": {"count": 0, "total": "0.00"}
            }
        })
    );
    // Only the old cancelled sale found: it is listed, it adds nothing to the orders and sales,
    // and it is one cancelled order, exactly as a sale cancelled now (#5) is.
    let only_old = shop.call("sales_list", json!({"search": "6"})).unwrap();
    assert_eq!(order_numbers_of(&only_old["rows"]), vec![6]);
    assert_eq!(
        only_old["summary"],
        json!({
            "order_count": 0, "total_sales": "0.00", "returned_total": "0.00", "net_sales": "0.00",
            "cancelled": {"count": 1, "total": "60.00"}
        })
    );
    let only_new = shop.call("sales_list", json!({"search": "5"})).unwrap();
    assert_eq!(order_numbers_of(&only_new["rows"]), vec![5]);
    assert_eq!(
        only_new["summary"],
        json!({
            "order_count": 0, "total_sales": "0.00", "returned_total": "0.00", "net_sales": "0.00",
            "cancelled": {"count": 1, "total": "50.00"}
        })
    );
}

#[test]
fn history_search_folds_arabic_customer_names_for_rows_and_summary() {
    let mut shop = Shop::new();
    let tea = shop.product("شاي", &[("كوب", "10.00")])[0];
    let fatima = shop
        .call(
            "customer_create",
            json!({"name": "فاطمة", "phone": "079333"}),
        )
        .expect("create fatima")["id"]
        .as_i64()
        .unwrap();

    let mut sale = common::sale_input(
        &Uuid::new_v4().to_string(),
        &[(tea, 1, "10.00")],
        "0.00",
        "card",
        None,
    );
    sale["customer_id"] = json!(fatima);
    shop.call("sale_create", sale).expect("sale for fatima"); // #1
    shop.sell(&[(tea, 2, "10.00")], "20.00", "card", None); // #2

    let found = shop
        .call("sales_list", json!({"search": "فاطمه"}))
        .expect("sales_list folded");
    assert_eq!(order_numbers_of(&found["rows"]), vec![1]);
    assert_eq!(
        found["summary"],
        json!({
            "order_count": 1, "total_sales": "10.00", "returned_total": "0.00", "net_sales": "10.00",
            "cancelled": {"count": 0, "total": "0.00"}
        })
    );

    let found_tatweel = shop
        .call("sales_list", json!({"search": "فاطمـــة"}))
        .expect("sales_list tatweel");
    assert_eq!(order_numbers_of(&found_tatweel["rows"]), vec![1]);
    assert_eq!(
        found_tatweel["summary"],
        json!({
            "order_count": 1, "total_sales": "10.00", "returned_total": "0.00", "net_sales": "10.00",
            "cancelled": {"count": 0, "total": "0.00"}
        })
    );

    // Phone, order number, and cashier search stay unchanged.
    assert_eq!(sorted_order_numbers(&mut shop, json!({"search": "079333"})), vec![1]);
    assert_eq!(sorted_order_numbers(&mut shop, json!({"search": "2"})), vec![2]);
    assert_eq!(sorted_order_numbers(&mut shop, json!({"search": OWNER})), vec![1, 2]);
}

// ---- Phase 10.3: old customer names, old phones, and paid-off tab sales --------------------

fn create_customer(shop: &mut Shop, name: &str, phone: Option<&str>) -> i64 {
    let mut input = json!({"name": name});
    if let Some(phone) = phone {
        input["phone"] = json!(phone);
    }
    shop.call("customer_create", input).expect("customer_create")["id"]
        .as_i64()
        .expect("customer id")
}

fn sell_on_tab(shop: &mut Shop, variant: i64, price: &str, customer_id: i64) -> Value {
    let mut sale = common::sale_input(
        &Uuid::new_v4().to_string(),
        &[(variant, 1, price)],
        "0.00",
        "card",
        None,
    );
    sale["customer_id"] = json!(customer_id);
    shop.call("sale_create", sale).expect("tab sale")["sale"].clone()
}

fn assert_finds_only(shop: &mut Shop, search: &str, order: i64, total: &str) -> Value {
    let page = shop
        .call("sales_list", json!({"search": search}))
        .unwrap_or_else(|code| panic!("sales_list({search:?}) failed: {code}"));
    assert_eq!(
        order_numbers_of(&page["rows"]),
        vec![order],
        "search {search:?}"
    );
    assert_eq!(
        page["summary"],
        json!({
            "order_count": 1, "total_sales": total, "returned_total": "0.00", "net_sales": total,
            "cancelled": {"count": 0, "total": "0.00"}
        }),
        "summary for {search:?}"
    );
    page["rows"][0].clone()
}

#[test]
fn history_search_finds_renamed_customer_by_old_and_new_name_and_excludes_cash_sale() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    shop.open_drawer("100.00");
    let samer = create_customer(&mut shop, "Samer", Some("0991111111"));

    shop.sell(&[(tea, 2, "10.00")], "20.00", "cash", None); // #1 cash paid in full, no customer
    let tab = sell_on_tab(&mut shop, tea, "10.00", samer); // #2 tab sale
    let tab_order = tab["order_number"].as_i64().unwrap();

    shop.call(
        "customer_update",
        json!({"id": samer, "name": "Fadi", "phone": "0991111111", "note": "", "credit_limit": Value::Null}),
    )
    .expect("rename Samer to Fadi");

    assert_finds_only(&mut shop, "Samer", tab_order, "10.00");
    assert_finds_only(&mut shop, "Fadi", tab_order, "10.00");
}

#[test]
fn history_search_finds_customer_by_old_and_new_phone_after_phone_change() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    shop.open_drawer("100.00");
    let samer = create_customer(&mut shop, "Samer", Some("0991111111"));

    shop.sell(&[(tea, 2, "10.00")], "20.00", "cash", None); // #1 cash paid in full
    let tab = sell_on_tab(&mut shop, tea, "10.00", samer); // #2 tab sale
    let tab_order = tab["order_number"].as_i64().unwrap();

    shop.call(
        "customer_update",
        json!({"id": samer, "name": "Samer", "phone": "0992222222", "note": "", "credit_limit": Value::Null}),
    )
    .expect("change Samer phone");

    assert_finds_only(&mut shop, "0991111111", tab_order, "10.00");
    assert_finds_only(&mut shop, "0992222222", tab_order, "10.00");
}

#[test]
fn history_search_finds_merged_customer_by_old_debt_name_and_target_name() {
    let mut shop = Shop::new();
    let tea = shop.product("شاي", &[("كوب", "10.00")])[0];
    shop.open_drawer("100.00");
    let khaled = create_customer(&mut shop, "خالد", None);
    let abu_omar = create_customer(&mut shop, "أبو عمر", None);

    shop.sell(&[(tea, 2, "10.00")], "20.00", "cash", None); // #1 cash paid in full
    let tab = sell_on_tab(&mut shop, tea, "10.00", khaled); // #2 tab sale
    let tab_order = tab["order_number"].as_i64().unwrap();

    shop.call(
        "customer_merge",
        json!({
            "source": khaled,
            "target": abu_omar,
            "reason": "Duplicate account",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("merge خالد into أبو عمر");

    assert_finds_only(&mut shop, "خالد", tab_order, "10.00");
    assert_finds_only(&mut shop, "عمر", tab_order, "10.00");
}

#[test]
fn history_search_folds_old_arabic_name_after_rename() {
    let mut shop = Shop::new();
    let tea = shop.product("شاي", &[("كوب", "10.00")])[0];
    shop.open_drawer("100.00");
    let fatima = create_customer(&mut shop, "فاطمة", None);

    shop.sell(&[(tea, 2, "10.00")], "20.00", "cash", None); // #1 cash paid in full
    let tab = sell_on_tab(&mut shop, tea, "10.00", fatima); // #2 tab sale
    let tab_order = tab["order_number"].as_i64().unwrap();

    shop.call(
        "customer_update",
        json!({"id": fatima, "name": "أم علي", "phone": "", "note": "", "credit_limit": Value::Null}),
    )
    .expect("rename فاطمة to أم علي");

    assert_finds_only(&mut shop, "فاطمه", tab_order, "10.00");
    assert_finds_only(&mut shop, "أم علي", tab_order, "10.00");
}

#[test]
fn history_search_finds_paid_off_tab_sale_by_customer_name_and_phone() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    shop.open_drawer("100.00");
    let rami = create_customer(&mut shop, "Rami", Some("0993334444"));

    shop.sell(&[(tea, 2, "10.00")], "20.00", "cash", None); // #1 cash paid in full
    let tab = sell_on_tab(&mut shop, tea, "10.00", rami); // #2 tab sale
    let tab_order = tab["order_number"].as_i64().unwrap();

    let debt_id = shop.rows("debts_list", json!({})).expect("debts_list")[0]["id"]
        .as_i64()
        .expect("debt id");
    shop.call(
        "debt_payment_create",
        common::payment_input(&Uuid::new_v4().to_string(), debt_id, "10.00", "cash"),
    )
    .expect("pay off debt");

    let by_name = assert_finds_only(&mut shop, "Rami", tab_order, "10.00");
    assert_eq!(by_name["status"], "paid");
    let by_phone = assert_finds_only(&mut shop, "0993334444", tab_order, "10.00");
    assert_eq!(by_phone["status"], "paid");
}

// The sale numbers whose `on_credit` is true, from a list of sales.
fn on_credit_orders(sales: &Value) -> Vec<i64> {
    let mut orders: Vec<i64> = sales
        .as_array()
        .expect("sales array")
        .iter()
        .filter(|sale| sale["on_credit"] == json!(true))
        .map(|sale| sale["order_number"].as_i64().unwrap())
        .collect();
    orders.sort_unstable();
    orders
}

fn debt_of_sale(shop: &mut Shop, sale_id: i64) -> i64 {
    shop.rows("debts_list", json!({})).expect("debts_list")
        .as_array()
        .expect("debts")
        .iter()
        .find(|debt| debt["sale"] == json!(sale_id))
        .expect("the sale left a debt")["id"]
        .as_i64()
        .expect("debt id")
}

#[test]
fn on_credit_is_true_for_pay_later_and_part_paid_sales_and_stays_true_after_they_are_paid_off() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    shop.open_drawer("100.00");

    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None); // #1 cash
    shop.sell(&[(tea, 1, "10.00")], "10.00", "card", None); // #2 card
    let later = shop.sell(&[(tea, 1, "10.00")], "0.00", "cash", Some("Ali")); // #3 pay later
    let part = shop.sell(&[(tea, 2, "10.00")], "5.00", "cash", Some("Nour")); // #4 part paid
    assert_eq!(later["sale"]["on_credit"], json!(true));
    assert_eq!(part["sale"]["on_credit"], json!(true));

    let listed = shop.rows("sales_list", json!({})).unwrap();
    assert_eq!(on_credit_orders(&listed), vec![3, 4]);
    for sale in listed.as_array().unwrap() {
        assert!(sale["on_credit"].is_boolean(), "every sale says on_credit: {sale}");
    }

    // The pay-later sale is paid off by card, the part-paid one with cash.
    let later_debt = debt_of_sale(&mut shop, later["sale"]["id"].as_i64().unwrap());
    let part_debt = debt_of_sale(&mut shop, part["sale"]["id"].as_i64().unwrap());
    shop.call(
        "debt_payment_create",
        common::payment_input(&Uuid::new_v4().to_string(), later_debt, "10.00", "card"),
    )
    .expect("pay off #3 by card");
    shop.call(
        "debt_payment_create",
        common::payment_input(&Uuid::new_v4().to_string(), part_debt, "15.00", "cash"),
    )
    .expect("pay off #4 with cash");

    let listed = shop.rows("sales_list", json!({})).unwrap();
    let sale = |order: usize| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|sale| sale["order_number"] == json!(order))
            .unwrap()
            .clone()
    };
    // Paid in full now, and still marked as a sale that was on credit at checkout.
    assert_eq!(sale(3)["status"], "paid");
    assert_eq!(sale(3)["method"], "cash");
    assert_eq!(sale(3)["on_credit"], json!(true));
    assert_eq!(sale(3)["payments"][0]["method"], "card");
    assert_eq!(sale(4)["status"], "paid");
    assert_eq!(sale(4)["on_credit"], json!(true));
    assert_eq!(on_credit_orders(&listed), vec![3, 4]);
}

#[test]
fn on_credit_is_false_for_cash_and_card_sales_and_true_for_a_cancelled_credit_sale() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    shop.open_drawer("100.00");

    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None); // #1
    shop.sell(&[(tea, 1, "10.00")], "10.00", "card", None); // #2
    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", Some("Ali")); // #3 a customer, but no debt
    let cancelled = shop.sell(&[(tea, 1, "10.00")], "0.00", "cash", Some("Ali"))["sale"]["id"]
        .as_i64()
        .unwrap(); // #4
    shop.call(
        "sale_cancel",
        json!({
            "id": cancelled,
            "reason": "Mistake",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .unwrap();

    let listed = shop.rows("sales_list", json!({})).unwrap();
    for sale in listed.as_array().unwrap() {
        let order = sale["order_number"].as_i64().unwrap();
        assert_eq!(sale["on_credit"], json!(order == 4), "sale #{order}");
    }
}

#[test]
fn the_on_credit_filter_returns_only_the_sales_that_were_or_were_not_on_credit() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    shop.open_drawer("100.00");

    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None); // #1 cash
    shop.sell(&[(tea, 1, "10.00")], "10.00", "card", None); // #2 card
    let later = shop.sell(&[(tea, 1, "10.00")], "0.00", "cash", Some("Ali")); // #3 pay later
    shop.sell(&[(tea, 2, "10.00")], "5.00", "card", Some("Nour")); // #4 part paid
    let debt = debt_of_sale(&mut shop, later["sale"]["id"].as_i64().unwrap());
    shop.call(
        "debt_payment_create",
        common::payment_input(&Uuid::new_v4().to_string(), debt, "10.00", "card"),
    )
    .expect("pay off #3 by card");

    assert_eq!(sorted_order_numbers(&mut shop, json!({"on_credit": true})), vec![3, 4]);
    assert_eq!(sorted_order_numbers(&mut shop, json!({"on_credit": false})), vec![1, 2]);
    assert_eq!(sorted_order_numbers(&mut shop, json!({})), vec![1, 2, 3, 4]);
    // The three History choices that depend on it.
    assert_eq!(
        sorted_order_numbers(&mut shop, json!({"status": "paid", "on_credit": true})),
        vec![3]
    );
    assert_eq!(
        sorted_order_numbers(&mut shop, json!({"status": "paid", "method": "cash", "on_credit": false})),
        vec![1]
    );
    assert_eq!(
        sorted_order_numbers(&mut shop, json!({"status": "paid", "method": "card", "on_credit": false})),
        vec![2]
    );
    // The summary counts the same rows as the list.
    let page = shop.call("sales_list", json!({"on_credit": true})).unwrap();
    assert_eq!(page["summary"]["order_count"], 2);
    assert_eq!(page["summary"]["total_sales"], "30.00");
    // A value that is not true or false is refused.
    assert_eq!(shop.call_err("sales_list", json!({"on_credit": "yes"})).0, "validation");
}

#[test]
fn history_summary_counts_a_return_and_a_cancel_on_the_day_they_were_made() {
    let mut shop = Shop::new();
    let item = shop.product("Jacket", &[("M", "20.00")])[0];
    shop.open_drawer("500.00");

    // Day 1: a 100.00 sale (5 × 20.00), and a 60.00 sale (3 × 20.00) that gets a return then cancel.
    shop.freeze_clock("2026-06-10T10:00:00.000000Z");
    let kept = shop.sell(&[(item, 5, "20.00")], "100.00", "cash", None)["sale"].clone();
    let cancelled = shop.sell(&[(item, 3, "20.00")], "60.00", "cash", None)["sale"].clone();

    // Day 2: 40.00 returned on the kept sale, and 20.00 returned on the other sale before cancelling it.
    shop.freeze_clock("2026-06-15T12:00:00.000000Z");
    shop.call(
        "sale_return",
        json!({
            "id": kept["id"],
            "lines": [{"item_id": kept["items"][0]["id"], "quantity": 2}],
            "reason": "Too big",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return 40.00");
    shop.call(
        "sale_return",
        json!({
            "id": cancelled["id"],
            "lines": [{"item_id": cancelled["items"][0]["id"], "quantity": 1}],
            "reason": "Partial return before cancel",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("return 20.00 before cancel");
    shop.cancel(&cancelled["id"]).expect("cancel sale");

    // Day 1 is what Day 1 sold: both sales (the 60.00 one was only cancelled later). Day 2's returns
    // and cancel are not taken off it.
    let summary = |shop: &mut Shop, from: &str, to: &str| {
        shop.call("sales_list", json!({"from_date": from, "to_date": to}))
            .expect("sales_list")["summary"]
            .clone()
    };
    assert_eq!(
        summary(&mut shop, "2026-06-10", "2026-06-10"),
        json!({
            "order_count": 2, "total_sales": "160.00", "returned_total": "0.00",
            "net_sales": "160.00", "cancelled": {"count": 0, "total": "0.00"}
        })
    );
    // Day 2 sold nothing and took back 40.00 on the kept sale, 20.00 on the other and the 40.00
    // left of it when it was cancelled.
    assert_eq!(
        summary(&mut shop, "2026-06-15", "2026-06-15"),
        json!({
            "order_count": 0, "total_sales": "0.00", "returned_total": "100.00",
            "net_sales": "-100.00", "cancelled": {"count": 0, "total": "0.00"}
        })
    );
    // Both days: the 60.00 sale was made and cancelled inside them, so it is only a cancelled order
    // and nothing taken back from it is a return. The 40.00 on the kept sale is.
    assert_eq!(
        summary(&mut shop, "2026-06-10", "2026-06-15"),
        json!({
            "order_count": 1, "total_sales": "100.00", "returned_total": "40.00",
            "net_sales": "60.00", "cancelled": {"count": 1, "total": "60.00"}
        })
    );
}
