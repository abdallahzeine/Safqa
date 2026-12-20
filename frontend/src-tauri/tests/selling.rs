//! Selling and checkout behaviour.
//!
//! The shop sells Tea (one size, 100.00) and Cake (one size, 2.50) unless a test sets up
//! its own items. Unless a test says otherwise, the cash drawer is open with 0.00 and every
//! sale gets a fresh reference.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, sale_input};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use uuid::Uuid;

// A fresh shop with Tea and Cake and no drawer open. Returns the shop and the two size ids.
fn shop_without_drawer() -> (Shop, i64, i64) {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let cake = shop.product("Cake", &[("Standard", "2.50")])[0];
    (shop, tea, cake)
}

// The same shop with the drawer open (starting cash 0.00).
fn shop_with_drawer() -> (Shop, i64, i64) {
    let (mut shop, tea, cake) = shop_without_drawer();
    shop.open_drawer("0.00");
    (shop, tea, cake)
}

fn sales_count(shop: &mut Shop) -> usize {
    let sales = shop.rows("sales_list", json!({})).expect("sales_list");
    sales.as_array().expect("a list of sales").len()
}

fn all_debts(shop: &mut Shop) -> Vec<Value> {
    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    debts.as_array().expect("a list of debts").clone()
}

fn files_under(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .map(|entry| entry.expect("folder entry").path())
        .flat_map(|path| {
            if path.is_dir() {
                files_under(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

fn catalog(shop: &mut Shop) -> Vec<(String, String, String)> {
    let products = shop
        .call("products_list", json!({}))
        .expect("products_list");
    let text = |value: &Value| value.as_str().expect("text").to_owned();
    products
        .as_array()
        .expect("a list of products")
        .iter()
        .flat_map(|product| {
            product["variants"]
                .as_array()
                .expect("sizes")
                .iter()
                .map(|size| {
                    (
                        text(&product["name"]),
                        text(&size["name"]),
                        text(&size["price"]),
                    )
                })
        })
        .collect()
}

#[test]
fn a_cash_sale_paid_in_full_is_saved_with_the_right_total() {
    let (mut shop, tea, cake) = shop_with_drawer();

    let first = shop.sell(
        &[(tea, 1, "100.00"), (cake, 2, "2.50")],
        "105.00",
        "cash",
        None,
    );

    assert_eq!(first["sale"]["order_number"], 1);
    assert_eq!(first["sale"]["total"], "105.00");
    assert_eq!(first["sale"]["status"], "paid");
    assert_eq!(first["sale"]["remaining"], "0.00");
    assert_eq!(first["cash_attached"], true);

    let second = shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    assert_eq!(second["sale"]["order_number"], 2);
}

#[test]
fn pay_later_makes_the_whole_sale_a_debt() {
    let (mut shop, tea, _cake) = shop_with_drawer();

    let sold = shop.sell(&[(tea, 1, "100.00")], "0.00", "cash", Some("Ali"));

    assert_eq!(sold["sale"]["status"], "debt");
    assert_eq!(sold["sale"]["remaining"], "100.00");
    let debts = all_debts(&mut shop);
    assert_eq!(debts.len(), 1);
    assert_eq!(debts[0]["customer_name"], "Ali");
    assert_eq!(debts[0]["remaining_balance"], "100.00");
}

#[test]
fn part_now_part_later_makes_a_debt_for_the_rest() {
    let (mut shop, tea, _cake) = shop_with_drawer();

    let sold = shop.sell(&[(tea, 1, "100.00")], "40.00", "cash", Some("Ali"));

    assert_eq!(sold["sale"]["status"], "partial");
    assert_eq!(sold["sale"]["remaining"], "60.00");
    let debts = all_debts(&mut shop);
    assert_eq!(debts.len(), 1);
    assert_eq!(debts[0]["customer_name"], "Ali");
    assert_eq!(debts[0]["remaining_balance"], "60.00");
}

#[test]
fn pay_later_without_a_customer_name_is_refused() {
    let (mut shop, tea, _cake) = shop_with_drawer();
    let before = sales_count(&mut shop);

    let code = shop
        .try_sell(&[(tea, 1, "100.00")], "0.00", "cash", None)
        .expect_err("a debt without a name must be refused");

    assert_eq!(code, "validation");
    assert_eq!(sales_count(&mut shop), before);
}

#[test]
fn paying_more_than_the_total_is_refused_and_nothing_is_saved() {
    let (mut shop, tea, _cake) = shop_with_drawer();
    let before = sales_count(&mut shop);

    let code = shop
        .try_sell(&[(tea, 1, "100.00")], "150.00", "cash", None)
        .expect_err("overpaying must be refused");

    assert_eq!(code, "overpayment");
    assert_eq!(sales_count(&mut shop), before);
}

#[test]
fn invalid_cart_lines_are_refused_without_saving_a_sale() {
    let (mut shop, tea, _cake) = shop_with_drawer();

    for lines in [
        Vec::<(i64, i64, &str)>::new(),
        vec![(tea, 0, "100.00")],
        vec![(tea, 1, "100.00"), (tea, 1, "100.00")],
        // docs/codebase/11-api-commands.md — "sale_create": quantity above 100,000 and a zero expected price.
        vec![(tea, 100_001, "100.00")],
        vec![(tea, 1, "0.00")],
    ] {
        let code = shop
            .try_sell(&lines, "0.00", "card", Some("Ali"))
            .expect_err("invalid cart lines must be refused");
        assert_eq!(code, "validation");
    }
    assert_eq!(sales_count(&mut shop), 0);
}

#[test]
fn the_same_sale_sent_twice_is_saved_once() {
    let (mut shop, tea, _cake) = shop_with_drawer();
    let reference = Uuid::new_v4().to_string();
    let request = sale_input(&reference, &[(tea, 1, "100.00")], "100.00", "cash", None);
    let before = sales_count(&mut shop);

    let first = shop
        .call("sale_create", request.clone())
        .expect("first send");
    let second = shop.call("sale_create", request).expect("second send");

    assert_eq!(first["duplicate"], false);
    assert_eq!(second["duplicate"], true);
    assert_eq!(second["sale"]["id"], first["sale"]["id"]);
    assert_eq!(sales_count(&mut shop), before + 1);
}

#[test]
fn a_cashier_recovers_a_lost_checkout_after_restart_and_the_owner_refunds_it_once() {
    let mut shop = Shop::new();
    let soap = shop.product("صابون", &[("قطعة", "2.35")])[0];
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    let drawer = shop.open_drawer("15.00");
    let reference = Uuid::new_v4().to_string();
    let mut input = sale_input(&reference, &[(soap, 3, "2.35")], "7.05", "cash", None);
    input["cash_received"] = json!("10.00");
    let created = shop.call("sale_create", input.clone()).unwrap();
    assert_eq!(created["sale"]["order_number"], 1);
    assert_eq!(created["sale"]["total"], "7.05");
    assert_eq!(created["sale"]["change"], "2.95");
    assert_eq!(created["sale"]["created_by_username"], "sara");
    assert_eq!(created["cash_attached"], true);

    shop.restart();
    shop.login("sara", "password2");
    let mut replay = created.clone();
    replay["duplicate"] = json!(true);
    assert_eq!(
        shop.lookup("sale_create", &input).unwrap(),
        json!({"state": "committed", "command": "sale_create", "result": replay})
    );
    assert_eq!(shop.call("sale_create", input.clone()).unwrap(), replay);
    input["cash_received"] = json!("12.00");
    assert_eq!(shop.call_err("sale_create", input).0, "reference_conflict");

    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "22.05"
    );
    let sale = created["sale"]["id"].clone();
    let cancelled = shop.cancel(&json!(sale)).unwrap();
    assert_eq!(cancelled["sale"]["is_cancelled"], true);
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let history = shop.rows("sales_list", json!({})).unwrap();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["id"], sale);
    assert_eq!(history[0]["is_cancelled"], true);
    assert_eq!(history[0]["items"][0]["line_total"], "7.05");
    let movements = shop
        .call("register_movements", json!({"session": drawer}))
        .unwrap();
    let refunds = movements
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "cash_out")
        .collect::<Vec<_>>();
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0]["amount"], "7.05");
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "15.00"
    );
    let report = shop
        .call("sales_report", json!({"preset": "allTime"}))
        .unwrap();
    // A cancelled sale is not a sale: it is counted only as cancelled.
    assert_eq!(report["summary"]["order_count"], 0);
    assert_eq!(report["summary"]["total_sales"], "0.00");
    assert_eq!(report["net_sales"], "0.00");
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "7.05"}));
}

#[test]
fn a_busy_database_leaves_no_partial_sale_and_the_cashier_can_retry_the_same_reference() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Regular", "2.05")])[0];
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    shop.open_drawer("10.00");
    let reference = Uuid::new_v4().to_string();
    let request = sale_input(&reference, &[(tea, 2, "2.05")], "4.10", "cash", None);

    let writer = Connection::open(&shop.paths.database).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let error = shop.call_err("sale_create", request.clone()).0;
    writer.execute_batch("ROLLBACK").unwrap();
    writer.close().unwrap();
    assert_eq!(error, "database_busy");
    assert_eq!(
        shop.lookup("sale_create", &request).unwrap(),
        json!({"state": "absent"})
    );
    assert_eq!(sales_count(&mut shop), 0);
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "10.00"
    );

    shop.login("sara", "password2");
    let saved = shop.call("sale_create", request).unwrap();
    assert_eq!(saved["duplicate"], false);
    assert_eq!(saved["sale"]["order_number"], 1);
    assert_eq!(saved["sale"]["total"], "4.10");
    shop.restart();
    shop.login("sara", "password2");
    assert_eq!(
        shop.rows("sales_list", json!({})).unwrap(),
        json!([saved["sale"]])
    );
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "14.10"
    );
}

#[test]
fn a_price_changed_while_in_the_cart_is_refused_and_then_sells_once_at_the_new_price() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    let size = shop.product("شاي", &[("كوب", "1.50")])[0];
    let product = shop.call("products_list", json!({})).unwrap()[0]["id"].clone();
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    shop.open_drawer("10.00");
    // The cart holds 3 cups at 1.50.
    let stale_reference = Uuid::new_v4().to_string();
    let stale = sale_input(&stale_reference, &[(size, 3, "1.50")], "4.50", "cash", None);

    shop.login(OWNER, OWNER_PASSWORD);
    shop.call(
        "product_save",
        json!({"id": product, "name": "شاي", "category": "", "is_active": true,
               "variants": [{"id": size, "name": "كوب", "price": "1.75", "is_active": true}]}),
    )
    .unwrap();
    shop.login("sara", "password2");

    let (code, details) = shop.call_err("sale_create", stale.clone());
    assert_eq!(code, "price_changed");
    assert_eq!(details["variants"].as_array().unwrap().len(), 1);
    assert_eq!(details["variants"][0]["id"], size);
    assert_eq!(details["variants"][0]["price"], "1.75");
    assert_eq!(
        shop.lookup("sale_create", &stale).unwrap(),
        json!({"state": "absent"})
    );
    assert_eq!(sales_count(&mut shop), 0);
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "10.00"
    );

    // The next Pay press: a new reference, the new price. Pressed twice.
    shop.login("sara", "password2");
    let reference = Uuid::new_v4().to_string();
    let request = sale_input(&reference, &[(size, 3, "1.75")], "5.25", "cash", None);
    let sold = shop.call("sale_create", request.clone()).unwrap();
    assert_eq!(sold["duplicate"], false);
    assert_eq!(sold["sale"]["order_number"], 1);
    assert_eq!(sold["sale"]["total"], "5.25");
    assert_eq!(
        shop.call("sale_create", request).unwrap()["duplicate"],
        true
    );

    shop.restart();
    shop.login("sara", "password2");
    let history = shop.rows("sales_list", json!({})).unwrap();
    assert_eq!(history, json!([sold["sale"]]));
    assert_eq!(history[0]["items"][0]["unit_price"], "1.75");
    assert_eq!(history[0]["items"][0]["quantity"], 3);
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "15.25"
    );
}

#[test]
fn a_closed_drawer_refuses_cash_but_allows_card_and_pay_later() {
    let (mut shop, tea, _) = shop_without_drawer();
    let lines = [(tea, 1, "100.00")];
    let cash = sale_input(&Uuid::new_v4().to_string(), &lines, "100.00", "cash", None);
    let partial = sale_input(
        &Uuid::new_v4().to_string(),
        &lines,
        "20.00",
        "cash",
        Some("Ali"),
    );
    for input in [&cash, &partial] {
        assert_eq!(
            shop.call_err("sale_create", input.clone()).0,
            "register_required"
        );
    }
    assert_eq!(sales_count(&mut shop), 0);
    assert!(all_debts(&mut shop).is_empty());

    // docs/level-understanding.md — "Take payment": card and pay-later work while the drawer is closed.
    // No cash was taken, so `cash_attached` is null ("null for non-cash", docs/codebase/21-selling.md).
    let card_sale = shop.sell(&lines, "100.00", "card", None);
    assert_eq!(card_sale["sale"]["status"], "paid");
    assert_eq!(card_sale["cash_attached"], Value::Null);
    let part_card = shop.sell(&lines, "20.00", "card", Some("Hana"));
    assert_eq!(part_card["sale"]["status"], "partial");
    assert_eq!(part_card["sale"]["remaining"], "80.00");
    assert_eq!(part_card["cash_attached"], Value::Null);
    shop.sell(&lines, "0.00", "cash", Some("Ali"));
    assert_eq!(sales_count(&mut shop), 3);

    let drawer = shop.open_drawer("0.00");
    assert_eq!(
        shop.call("sale_create", cash.clone()).unwrap()["cash_attached"],
        true
    );
    assert_eq!(
        shop.call("sale_create", partial).unwrap()["cash_attached"],
        true
    );
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "120.00"}),
    )
    .unwrap();
    assert_eq!(shop.call("sale_create", cash).unwrap()["duplicate"], true);
    assert_eq!(
        shop.call("register_movements", json!({"session": drawer}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn a_full_drawer_refuses_a_cash_sale_without_saving_it() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "0.02")])[0];
    let drawer = shop.open_drawer("9999999999.99");
    let reference = Uuid::new_v4().to_string();
    let input = sale_input(
        &reference,
        &[(tea, 1, "0.02")],
        "0.01",
        "cash",
        Some("Customer"),
    );
    let error = shop.run("sale_create", input.clone()).unwrap_err();
    assert_eq!(error.code, "validation");
    assert!(error.fields.unwrap().contains_key("amount_paid"));
    assert_eq!(sales_count(&mut shop), 0);
    assert_eq!(shop.rows("debts_list", json!({})).unwrap(), json!([]));
    assert_eq!(
        shop.call("register_movements", json!({"session": drawer}))
            .unwrap(),
        json!([])
    );
    assert_eq!(
        shop.lookup("sale_create", &input).unwrap(),
        json!({"state": "absent"})
    );
}

#[test]
fn the_first_sale_of_the_day_makes_exactly_one_backup() {
    let (mut shop, tea, _cake) = shop_without_drawer();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let backups = shop.root().join("backups").join("daily");
    let earlier_copies = files_under(&backups).len();
    assert_eq!(earlier_copies, 1, "catalogue changes made an earlier copy");

    shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
    assert_eq!(files_under(&backups).len(), earlier_copies + 1);
    assert!(shop.backup_failures().is_empty());

    shop.freeze_clock("2026-11-22T15:00:00.000000Z");
    shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
    assert_eq!(files_under(&backups).len(), earlier_copies + 1);
    assert_eq!(sales_count(&mut shop), 2);

    // Restore that one file into a disposable second shop folder.
    let copy = files_under(&backups)
        .into_iter()
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("auto-20261122-")
        })
        .expect("the new trading day's copy");
    let mut disposable = Shop::empty();
    let candidate = disposable
        .restore_prepare_from(&copy)
        .expect("restore_prepare the daily copy");
    assert_eq!(
        candidate["backup_created_at"],
        "2026-11-22T06:00:00.000000Z"
    );
    assert_eq!(
        candidate["counts"],
        json!({"products": 2, "sales": 0, "open_debts": 0, "users": 1})
    );
    let status = disposable
        .call(
            "restore_apply",
            json!({"candidate_id": candidate["candidate_id"], "username": OWNER, "password": OWNER_PASSWORD}),
        )
        .expect("restore_apply");
    assert_eq!(status["state"], "ready");
    disposable.restart();
    disposable.login(OWNER, OWNER_PASSWORD);
    let mut sizes = catalog(&mut disposable);
    sizes.sort();
    let size =
        |product: &str, price: &str| (product.to_owned(), "Standard".to_owned(), price.to_owned());
    assert_eq!(sizes, [size("Cake", "2.50"), size("Tea", "100.00")]);
    assert_eq!(sales_count(&mut disposable), 0);
}

#[test]
fn a_sale_is_saved_when_the_daily_folder_is_blocked_and_the_copy_returns_after_a_restart() {
    let (mut shop, tea, _cake) = shop_without_drawer();
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    let backups = shop.root().join("backups");
    let daily = backups.join("daily");
    common::wait_for(|| std::fs::rename(&daily, backups.join("original-daily")).is_ok());
    std::fs::write(&daily, b"not a folder").unwrap();
    let request = sale_input(
        &Uuid::new_v4().to_string(),
        &[(tea, 1, "100.00")],
        "100.00",
        "card",
        None,
    );

    let sold = shop.call("sale_create", request).unwrap();
    assert_eq!(sold["sale"]["order_number"], 1);
    assert_eq!(sales_count(&mut shop), 1);
    assert!(daily.is_file());

    shop.restart();
    shop.login("sara", "password2");
    std::fs::remove_file(&daily).unwrap();
    let sold = shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
    assert_eq!(sold["sale"]["order_number"], 2);
    assert_eq!(
        shop.backup_failures().len(),
        1,
        "only the blocked first sale was told"
    );
    assert_eq!(files_under(&daily).len(), 1);
    assert_eq!(sales_count(&mut shop), 2);
}

// docs/level-understanding.md — "What the app always does" ("Gets the money right. Totals, change, debts and drawer counts are exact to the last cent")
#[test]
fn multi_line_sale_computes_exact_line_totals_grand_total_and_change_to_the_cent() {
    let mut shop = Shop::new();
    let gum = shop.product("Gum", &[("Pack", "0.33")])[0];
    let juice = shop.product("Juice", &[("Bottle", "1.99")])[0];
    let cake = shop.product("Cake", &[("Box", "12.50")])[0];
    shop.open_drawer("100.00");

    // 3 * 0.33 = 0.99; 7 * 1.99 = 13.93; 2 * 12.50 = 25.00; sum = 39.92; received 50.00 -> change 10.08.
    let created = shop.sell_cash(
        &[(gum, 3, "0.33"), (juice, 7, "1.99"), (cake, 2, "12.50")],
        "39.92",
        "50.00",
    );
    let sale = &created["sale"];
    assert_eq!(sale["total"], "39.92");
    assert_eq!(sale["amount_paid"], "39.92");
    assert_eq!(sale["remaining"], "0.00");
    assert_eq!(sale["cash_received"], "50.00");
    assert_eq!(sale["change"], "10.08");
    assert_eq!(sale["status"], "paid");
    assert_eq!(sale["items"][0]["line_total"], "0.99");
    assert_eq!(sale["items"][1]["line_total"], "13.93");
    assert_eq!(sale["items"][2]["line_total"], "25.00");

    // Drawer counts paid amount (39.92), never tendered amount (50.00).
    let drawer = shop.call("register_current", json!({})).expect("drawer");
    assert_eq!(drawer["summary"]["expected"], "139.92");

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let sales = shop.rows("sales_list", json!({})).expect("sales after restart");
    assert_eq!(sales[0]["total"], "39.92");
    assert_eq!(sales[0]["change"], "10.08");
    assert_eq!(
        shop.call("register_current", json!({})).expect("drawer after restart")["summary"]["expected"],
        "139.92"
    );
}

// The product names of a sale's items, in the order the sale lists them.
fn item_names(sale: &Value) -> Vec<String> {
    sale["items"]
        .as_array()
        .expect("a sale lists its items")
        .iter()
        .map(|item| item["product_name"].as_str().expect("a name").to_owned())
        .collect()
}

// The item lines a receipt prints, as the names it prints them under, in print order.
fn receipt_names(shop: &mut Shop, sale: &Value, names: &[&str]) -> Vec<String> {
    let receipt = shop
        .document(json!({"kind": "receipt", "id": sale["id"]}))
        .expect("the receipt");
    receipt["lines"]
        .as_array()
        .expect("a receipt has lines")
        .iter()
        .filter(|line| line["type"] == "text")
        .filter_map(|line| line["text"].as_str())
        .filter_map(|text| names.iter().find(|name| text.starts_with(**name)))
        .map(|name| (*name).to_owned())
        .collect()
}

#[test]
fn a_sale_keeps_the_order_the_items_were_rung_up_in_everywhere_it_is_read() {
    let mut shop = Shop::new();
    let first = shop.product("Gum", &[("Pack", "0.50")])[0];
    let second = shop.product("Juice", &[("Bottle", "1.50")])[0];
    let third = shop.product("Cake", &[("Box", "2.50")])[0];
    shop.open_drawer("10.00");

    // Rung up as the third size, then the first, then the second.
    let created = shop.sell(
        &[(third, 1, "2.50"), (first, 2, "0.50"), (second, 1, "1.50")],
        "5.00",
        "cash",
        None,
    );
    let sale = created["sale"].clone();
    let rung_up = ["Cake", "Gum", "Juice"];
    let variants = |sale: &Value| -> Vec<Value> {
        sale["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["variant"].clone())
            .collect()
    };
    assert_eq!(item_names(&sale), rung_up);
    assert_eq!(variants(&sale), [json!(third), json!(first), json!(second)]);

    // The receipt, the sale list (History) and a reread after a restart all keep it.
    assert_eq!(receipt_names(&mut shop, &sale, &rung_up), rung_up);
    let history = shop.rows("sales_list", json!({})).unwrap();
    assert_eq!(item_names(&history[0]), rung_up);
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let history = shop.rows("sales_list", json!({})).unwrap();
    assert_eq!(history[0]["id"], sale["id"]);
    assert_eq!(item_names(&history[0]), rung_up);
    assert_eq!(variants(&history[0]), [json!(third), json!(first), json!(second)]);
    assert_eq!(receipt_names(&mut shop, &history[0], &rung_up), rung_up);
}

#[test]
fn a_size_rung_up_twice_is_refused_wherever_it_sits_in_the_cart() {
    let (mut shop, tea, cake) = shop_with_drawer();

    for lines in [
        vec![(tea, 1, "100.00"), (tea, 1, "100.00")],
        vec![(tea, 1, "100.00"), (cake, 1, "2.50"), (tea, 2, "100.00")],
        vec![(cake, 1, "2.50"), (tea, 1, "100.00"), (cake, 1, "2.50")],
    ] {
        let error = shop
            .run(
                "sale_create",
                sale_input(&Uuid::new_v4().to_string(), &lines, "0.00", "card", Some("Ali")),
            )
            .expect_err("a repeated size must be refused");
        assert_eq!(error.code, "validation");
        assert_eq!(
            error.fields,
            Some(std::collections::BTreeMap::from([(
                "lines".to_owned(),
                vec!["Sale variants must be distinct.".to_owned()]
            )]))
        );
    }
    assert_eq!(sales_count(&mut shop), 0);
}

#[test]
fn the_same_reference_returns_the_saved_sale_in_its_saved_order_however_the_lines_are_sent() {
    let mut shop = Shop::new();
    let first = shop.product("Gum", &[("Pack", "0.50")])[0];
    let second = shop.product("Juice", &[("Bottle", "1.50")])[0];
    let third = shop.product("Cake", &[("Box", "2.50")])[0];
    shop.open_drawer("10.00");
    let reference = Uuid::new_v4().to_string();
    let rung_up = ["Cake", "Gum", "Juice"];
    let request = sale_input(
        &reference,
        &[(third, 1, "2.50"), (first, 2, "0.50"), (second, 1, "1.50")],
        "5.00",
        "cash",
        None,
    );

    let created = shop.call("sale_create", request.clone()).expect("first send");
    assert_eq!(created["duplicate"], false);
    assert_eq!(item_names(&created["sale"]), rung_up);

    // The same request again, and the same lines sent in another order: both return the saved
    // sale as it was saved, and no second sale.
    let reordered = sale_input(
        &reference,
        &[(first, 2, "0.50"), (second, 1, "1.50"), (third, 1, "2.50")],
        "5.00",
        "cash",
        None,
    );
    for retry in [&request, &reordered] {
        let again = shop.call("sale_create", retry.clone()).expect("a retry");
        assert_eq!(again["duplicate"], true);
        assert_eq!(again["sale"], created["sale"]);
        assert_eq!(item_names(&again["sale"]), rung_up);
        let found = shop.lookup("sale_create", retry).expect("a lookup");
        assert_eq!(found["state"], "committed");
        assert_eq!(found["result"]["sale"], created["sale"]);
    }

    // A changed quantity is still another request.
    let altered = sale_input(
        &reference,
        &[(third, 2, "2.50"), (first, 2, "0.50"), (second, 1, "1.50")],
        "7.50",
        "cash",
        None,
    );
    assert_eq!(shop.call_err("sale_create", altered).0, "reference_conflict");
    assert_eq!(sales_count(&mut shop), 1);
}

// docs/level-understanding.md — "Add and edit products and prices" ("To stop selling something, switch it off.")
#[test]
fn selling_an_inactive_product_or_inactive_size_is_refused_without_saving() {
    let mut shop = Shop::new();
    let off_variant = shop.product("Seasonal Pie", &[("Slice", "4.00")])[0];
    let products = shop.call("products_list", json!({})).expect("products");
    let pie_id = products[0]["id"].as_i64().unwrap();
    shop.call("product_set_active", json!({"id": pie_id, "is_active": false}))
        .expect("switch pie off");

    assert_eq!(
        shop.call_err(
            "sale_create",
            sale_input(&Uuid::new_v4().to_string(), &[(off_variant, 1, "4.00")], "4.00", "card", None),
        ),
        ("not_sellable".into(), json!({"variants": [off_variant]}))
    );

    // Active product with one active size and one inactive size.
    let saved = shop
        .call(
            "product_save",
            json!({
                "id": null,
                "name": "Coffee",
                "category": "Drinks",
                "is_active": true,
                "variants": [
                    {"id": null, "name": "Small", "price": "2.00", "is_active": true},
                    {"id": null, "name": "Jumbo", "price": "5.00", "is_active": false},
                ],
            }),
        )
        .expect("save coffee");
    let small_id = saved["variants"][0]["id"].as_i64().unwrap();
    let jumbo_id = saved["variants"][1]["id"].as_i64().unwrap();

    assert_eq!(
        shop.call_err(
            "sale_create",
            sale_input(&Uuid::new_v4().to_string(), &[(jumbo_id, 1, "5.00")], "5.00", "card", None),
        ),
        ("not_sellable".into(), json!({"variants": [jumbo_id]}))
    );
    assert_eq!(
        shop.rows("sales_list", json!({})).expect("sales").as_array().unwrap().len(),
        0
    );

    let ok = shop.sell(&[(small_id, 1, "2.00")], "2.00", "card", None);
    assert_eq!(ok["sale"]["total"], "2.00");
}

// ESSENTIALS-PLAN.md Part 10.1 — "sale_create" reports every unsellable line in cart order.
#[test]
fn not_sellable_lists_every_bad_line_in_cart_order_before_price_changes_and_saves_nothing() {
    let mut shop = Shop::new();
    let drawer_id = shop.open_drawer("100.00");
    let tea = shop
        .call(
            "product_save",
            json!({
                "id": null,
                "name": "Tea",
                "category": "",
                "is_active": true,
                "variants": [
                    {"id": null, "name": "A", "price": "2.00", "is_active": true},
                    {"id": null, "name": "B", "price": "3.00", "is_active": false},
                ],
            }),
        )
        .expect("save tea");
    let tea_id = tea["id"].as_i64().unwrap();
    let a = tea["variants"][0]["id"].as_i64().unwrap();
    let b = tea["variants"][1]["id"].as_i64().unwrap();

    let c = shop.product("Pie", &[("C", "4.00")])[0];
    let pie_id = shop
        .call("products_list", json!({"search": "Pie"}))
        .unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    shop.call("product_set_active", json!({"id": pie_id, "is_active": false}))
        .expect("turn pie off");

    let cake_sizes = shop.product("Cake", &[("Keep", "1.00"), ("D", "5.00")]);
    let d = cake_sizes[1];
    shop.call("variant_delete", json!({"id": d}))
        .expect("delete D");

    // Change A's price so sending 2.00 would fail with price_changed if not_sellable did not run first.
    shop.call(
        "product_save",
        json!({
            "id": tea_id,
            "name": "Tea",
            "category": "",
            "is_active": true,
            "variants": [
                {"id": a, "name": "A", "price": "2.50", "is_active": true},
                {"id": b, "name": "B", "price": "3.00", "is_active": false},
            ],
        }),
    )
    .expect("reprice A");

    // Cart order is [C, B, D, A], not sorted by id.
    let err = shop
        .run(
            "sale_create",
            sale_input(
                &Uuid::new_v4().to_string(),
                &[(c, 1, "4.00"), (b, 1, "3.00"), (d, 1, "5.00"), (a, 1, "2.00")],
                "14.00",
                "cash",
                None,
            ),
        )
        .unwrap_err();
    assert_eq!(err.code, "not_sellable");
    assert_eq!(err.message, "A sale variant is no longer available.");
    assert_eq!(err.details, Some(json!({"variants": [c, b, d]})));

    assert_eq!(shop.rows("sales_list", json!({})).unwrap().as_array().unwrap().len(), 0);
    assert_eq!(
        shop.call("register_movements", json!({"session": drawer_id}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        shop.rows("audit_list", json!({"action": "create", "entity_type": "sale"}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // Removing B, C, and D lets the sale succeed at the current price.
    let ok = shop.sell(&[(a, 1, "2.50")], "2.50", "cash", None);
    assert_eq!(ok["sale"]["total"], "2.50");
}

// docs/level-understanding.md — "Take payment" & "Back up the shop data" (monotonic order numbers)
#[test]
fn order_numbers_increment_monotonically_across_cancellations_and_restarts() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "2.00")])[0];

    let s1 = shop.sell(&[(tea, 1, "2.00")], "2.00", "card", None);
    let s2 = shop.sell(&[(tea, 1, "2.00")], "2.00", "card", None);
    assert_eq!(s1["sale"]["order_number"], 1);
    assert_eq!(s2["sale"]["order_number"], 2);

    shop.cancel(&s2["sale"]["id"]).expect("cancel order 2");
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);

    let s3 = shop.sell(&[(tea, 1, "2.00")], "2.00", "card", None);
    assert_eq!(s3["sale"]["order_number"], 3);
}

// docs/level-understanding.md — "What the app always does" ("Saves each sale once") & 11-api-commands.md
#[test]
fn reusing_a_sale_reference_with_different_payload_or_another_cashier_returns_reference_conflict() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "3.00")])[0];
    shop.add_cashier("ali");
    shop.add_cashier("noor");

    let reference = Uuid::new_v4().to_string();
    let req = sale_input(&reference, &[(tea, 1, "3.00")], "3.00", "card", None);

    shop.login("ali", "password2");
    let first = shop.call("sale_create", req.clone()).expect("first sale");
    assert_eq!(first["duplicate"], false);

    // Exact replay returns the original sale without creating a second one.
    let replay = shop.call("sale_create", req.clone()).expect("replay");
    assert_eq!(replay["duplicate"], true);
    assert_eq!(replay["sale"]["id"], first["sale"]["id"]);
    assert_eq!(replay["sale"]["order_number"], first["sale"]["order_number"]);

    // Same reference with a different quantity is a conflict.
    let altered = sale_input(&reference, &[(tea, 2, "3.00")], "6.00", "card", None);
    assert_eq!(
        shop.call_err("sale_create", altered).0,
        "reference_conflict"
    );

    // Another cashier reusing the same reference is also a conflict.
    shop.login("noor", "password2");
    assert_eq!(
        shop.call_err("sale_create", req).0,
        "reference_conflict"
    );

    assert_eq!(
        shop.rows("sales_list", json!({})).expect("sales").as_array().unwrap().len(),
        1
    );
}

#[test]
fn sale_create_matches_customer_by_folded_arabic_name_and_refuses_ambiguous_variants() {
    let mut shop = Shop::new();
    let tea = shop.product("شاي", &[("كوب", "10.00")])[0];
    let fatima = shop
        .call("customer_create", json!({"name": "فاطمة"}))
        .expect("create fatima")["id"]
        .as_i64()
        .unwrap();

    // Name-only pay-later sale with variant spelling reuses the existing account.
    shop.sell(&[(tea, 1, "10.00")], "0.00", "card", Some("فاطمه"));
    let customers = shop.call("customers_list", json!({})).expect("customers");
    assert_eq!(customers.as_array().unwrap().len(), 1);
    assert_eq!(customers[0]["id"], fatima);
    let debts = shop.rows("debts_list", json!({})).expect("debts");
    assert_eq!(debts.as_array().unwrap().len(), 1);
    assert_eq!(debts[0]["customer_id"], fatima);

    // Two accounts that fold to the same name refuse name-only sale_create and save nothing.
    shop.call("customer_create", json!({"name": "فاطمه"}))
        .expect("create variant fatima");
    let err = shop
        .run(
            "sale_create",
            sale_input(
                &Uuid::new_v4().to_string(),
                &[(tea, 1, "10.00")],
                "0.00",
                "card",
                Some("فاطمه"),
            ),
        )
        .expect_err("ambiguous variant customer");
    assert_eq!(err.code, "validation");
    assert_eq!(
        err.fields.unwrap().get("customer_id"),
        Some(&vec!["Select the customer by account.".to_owned()])
    );
    assert_eq!(
        shop.rows("sales_list", json!({})).unwrap().as_array().unwrap().len(),
        1
    );
    assert_eq!(
        shop.rows("debts_list", json!({})).unwrap().as_array().unwrap().len(),
        1
    );
}
