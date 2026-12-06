//! Story 2.2: selling. See IMPLEMENTATION-PLAN.md, section 2.2.
//!
//! The shop sells Tea (one size, 100.00) and Cake (one size, 2.50). Unless a test says
//! otherwise, the cash drawer is open with 0.00 and every sale gets a fresh reference.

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
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "22.05"
    );

    shop.login(OWNER, OWNER_PASSWORD);
    let sale = created["sale"]["id"].clone();
    let cancelled = shop.cancel(&json!(sale)).unwrap();
    assert_eq!(cancelled["sale"]["is_cancelled"], true);
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let history = shop.call("sales_list", json!({})).unwrap();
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
    assert_eq!(report["summary"]["order_count"], 1);
    assert_eq!(report["summary"]["total_sales"], "7.05");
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
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "10.00"
    );

    let saved = shop.call("sale_create", request).unwrap();
    assert_eq!(saved["duplicate"], false);
    assert_eq!(saved["sale"]["order_number"], 1);
    assert_eq!(saved["sale"]["total"], "4.10");
    shop.restart();
    shop.login("sara", "password2");
    assert_eq!(
        shop.call("sales_list", json!({})).unwrap(),
        json!([saved["sale"]])
    );
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "14.10"
    );
}

// The same shop with the drawer open (starting cash 0.00).
fn shop_with_drawer() -> (Shop, i64, i64) {
    let (mut shop, tea, cake) = shop_without_drawer();
    shop.open_drawer("0.00");
    (shop, tea, cake)
}

// How many sales History shows right now.
fn sales_count(shop: &mut Shop) -> usize {
    let sales = shop.call("sales_list", json!({})).expect("sales_list");
    sales.as_array().expect("a list of sales").len()
}

// The debts list, as the Debts page gets it.
fn all_debts(shop: &mut Shop) -> Vec<Value> {
    let debts = shop.call("debts_list", json!({})).expect("debts_list");
    debts.as_array().expect("a list of debts").clone()
}

// Every file anywhere under `folder` (none when the folder does not exist yet).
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

// The Products page as (product, size, price) lines.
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

// 1. A paid cash sale: the total adds up, and order numbers count up from 1.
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

// 2. Pay later: nothing paid now, so the whole sale becomes Ali's debt.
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

// 3. Part now, rest later: Ali's debt is only the unpaid part.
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

// 4. A debt needs a customer name, and a refused sale leaves no trace.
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

// 5. Paying more than the total is refused. (Change given back is a screen-only number.)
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

// 6. Pressing Pay twice (same reference, same request) saves one sale.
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

// 7. A price that changed since the cart was filled is refused, with the current price.
#[test]
fn a_changed_price_is_refused_and_shows_the_current_price() {
    let (mut shop, tea, _cake) = shop_with_drawer();
    let before = sales_count(&mut shop);
    let reference = Uuid::new_v4().to_string();
    // The cart still thinks Tea costs 90.00.
    let request = sale_input(&reference, &[(tea, 1, "90.00")], "90.00", "cash", None);

    let (code, details) = shop.call_err("sale_create", request);

    assert_eq!(code, "price_changed");
    let changed = details["variants"].as_array().expect("the changed sizes");
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0]["id"], tea);
    assert_eq!(changed[0]["price"], "100.00");
    assert_eq!(sales_count(&mut shop), before);
}

// 8. After a lost reply, the cashier can ask what happened to a reference.
#[test]
fn a_lost_reply_can_be_looked_up_by_its_reference() {
    let (mut shop, tea, cake) = shop_with_drawer();
    let reference = Uuid::new_v4().to_string();
    let request = sale_input(
        &reference,
        &[(tea, 1, "100.00"), (cake, 2, "2.50")],
        "105.00",
        "cash",
        None,
    );
    let sold = shop
        .call("sale_create", request.clone())
        .expect("sale_create");

    let found = shop
        .lookup("sale_create", &request)
        .expect("operation_lookup");

    assert_eq!(found["state"], "committed");
    assert_eq!(found["command"], "sale_create");
    assert_eq!(found["result"]["sale"]["id"], sold["sale"]["id"]);
    assert_eq!(found["result"]["duplicate"], true);

    // A reference that was never used is simply absent.
    let mut unsent = request;
    unsent["client_reference"] = json!(Uuid::new_v4().to_string());
    let unknown = shop
        .lookup("sale_create", &unsent)
        .expect("operation_lookup");
    assert_eq!(unknown["state"], "absent");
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

    shop.sell(&lines, "100.00", "card", None);
    shop.sell(&lines, "20.00", "card", Some("Hana"));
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

// 10. The first sale of the day makes one backup copy. More sales that day add none. The
//     copy really restores: the shop as it was just before that first sale.
#[test]
fn the_first_sale_of_the_day_makes_exactly_one_backup() {
    let (mut shop, tea, _cake) = shop_without_drawer();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z");
    let backups = shop.root().join("backups").join("daily");
    let earlier_copies = files_under(&backups).len();
    assert_eq!(earlier_copies, 1, "catalogue changes made an earlier copy");

    shop.sell(&[(tea, 1, "100.00")], "100.00", "card", None);
    assert_eq!(files_under(&backups).len(), earlier_copies + 1);
    assert_eq!(shop.backup_warning(), None);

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

// 11. A file blocks the daily directory, so the original sale can be retried after repair.
#[test]
fn a_sale_waits_for_a_primary_copy_when_the_daily_folder_is_blocked() {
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

    assert_eq!(
        shop.call("sale_create", request.clone()),
        Err("invalid_backup".into())
    );
    shop.restart();
    shop.login("sara", "password2");
    assert_eq!(sales_count(&mut shop), 0);
    assert_eq!(
        shop.call("sale_create", request.clone()),
        Err("invalid_backup".into())
    );

    std::fs::remove_file(&daily).unwrap();
    let sold = shop.call("sale_create", request).unwrap();
    assert_eq!(sold["sale"]["order_number"], 1);
    assert_eq!(shop.backup_warning(), None);
    assert_eq!(files_under(&daily).len(), 1);
    assert_eq!(sales_count(&mut shop), 1);
}

// 12. The sale is saved but the reply never arrives and the window is closed. After signing in
//     again the cashier finds exactly one sale, and sending the same request cannot sell twice.
#[test]
fn a_sale_whose_reply_was_lost_is_found_after_restart_and_a_retry_does_not_sell_twice() {
    let (mut shop, tea, _cake) = shop_without_drawer();
    shop.freeze_clock("2026-11-22T10:00:00.000000Z");
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    shop.open_drawer("50.00");
    let reference = Uuid::new_v4().to_string();
    let mut request = sale_input(&reference, &[(tea, 2, "100.00")], "200.00", "cash", None);
    request["cash_received"] = json!("250.00");
    // The reply is thrown away: the window never saw it.
    let _ = shop.call("sale_create", request.clone()).unwrap();

    shop.restart();
    shop.login("sara", "password2");
    let found = shop.lookup("sale_create", &request).unwrap();
    assert_eq!(found["state"], "committed");
    assert_eq!(found["command"], "sale_create");
    assert_eq!(found["result"]["duplicate"], true);
    assert_eq!(found["result"]["sale"]["order_number"], 1);
    assert_eq!(found["result"]["sale"]["total"], "200.00");
    assert_eq!(found["result"]["sale"]["change"], "50.00");
    assert_eq!(
        found["result"]["sale"]["client_reference"],
        reference.as_str()
    );

    let retried = shop.call("sale_create", request).unwrap();
    assert_eq!(retried, found["result"]);

    shop.restart();
    shop.login("sara", "password2");
    assert_eq!(
        shop.call("sales_list", json!({})).unwrap(),
        json!([found["result"]["sale"]])
    );
    // 50.00 start + 200.00 kept from the sale (the 50.00 change went back).
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "250.00"
    );
    let report = shop.today_report();
    assert_eq!(report["summary"]["order_count"], 1);
    assert_eq!(report["summary"]["total_sales"], "200.00");
}

// 13. The owner changes a price while it sits in the cashier's cart: the old price is refused,
//     then the sale goes through exactly once at the new price.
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
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "10.00"
    );

    // The next Pay press: a new reference, the new price. Pressed twice.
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
    let history = shop.call("sales_list", json!({})).unwrap();
    assert_eq!(history, json!([sold["sale"]]));
    assert_eq!(history[0]["items"][0]["unit_price"], "1.75");
    assert_eq!(history[0]["items"][0]["quantity"], 3);
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "15.25"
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
    assert_eq!(
        error.fields.unwrap()["amount_paid"],
        ["The cash drawer total would be out of range."]
    );
    assert_eq!(sales_count(&mut shop), 0);
    assert_eq!(shop.call("debts_list", json!({})).unwrap(), json!([]));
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
