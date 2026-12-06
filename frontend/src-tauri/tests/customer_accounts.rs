mod common;

use common::{Shop, payment_input, sale_input};
use serde_json::json;
use uuid::Uuid;

#[test]
fn same_name_accounts_enforce_the_selected_limit_and_keep_separate_ledgers() {
    let mut shop = Shop::new();
    let size = shop.product("Tea", &[("Cup", "8.00")])[0];
    let mut existing = sale_input(
        &Uuid::new_v4().to_string(),
        &[(size, 1, "8.00")],
        "0.00",
        "card",
        Some("Ali"),
    );
    shop.call("sale_create", existing.clone()).unwrap();
    let debts = shop.call("debts_list", json!({})).unwrap();
    let first = debts[0]["customer_id"]
        .as_i64()
        .expect("existing debt has a customer");
    let second = shop
        .call("customer_create", json!({"name":"Ali","phone":"079222"}))
        .unwrap()["id"]
        .clone();
    assert_ne!(json!(first), second);
    shop.call(
        "customer_update",
        json!({"id":second,"name":"Ali","phone":"079222","credit_limit":"5.00"}),
    )
    .unwrap();
    existing["client_reference"] = json!(Uuid::new_v4().to_string());
    existing.as_object_mut().unwrap().remove("customer_name");
    existing["customer_id"] = second.clone();
    assert_eq!(
        shop.call_err("sale_create", existing.clone()).0,
        "credit_limit"
    );
    existing["amount_paid"] = json!("3.00");
    let sold = shop.call("sale_create", existing).unwrap();
    shop.call(
        "customer_update",
        json!({"id":second,"name":"Ali Hassan","phone":"079222","credit_limit":"5.00"}),
    )
    .unwrap();
    let document = |shop: &mut Shop, input| shop.call("document_get", input).unwrap().to_string();
    let receipt = document(
        &mut shop,
        json!({"kind":"receipt","id":sold["sale"]["id"],"utc_offset_minutes":0}),
    );
    assert!(receipt.contains("Ali Hassan") && receipt.contains("079222"));
    let statement = document(
        &mut shop,
        json!({"kind":"statement","customer_id":second,"utc_offset_minutes":0}),
    );
    assert!(statement.contains("Ali Hassan") && statement.contains("079222"));
    let found = shop
        .call("customers_list", json!({"search":"9222"}))
        .unwrap();
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["balance"], "5.00");
    let ledger = shop
        .call("customer_ledger", json!({"customer_id":first}))
        .unwrap();
    assert_eq!(ledger["total_remaining"], "8.00");
}

#[test]
fn merging_moving_and_reversing_a_payment_preserve_the_ledger_after_restart() {
    let mut shop = Shop::new();
    let from = shop.debt("Source", "12.00");
    let to = shop.debt("Destination", "10.00");
    let payment = shop
        .call(
            "debt_payment_create",
            payment_input(
                &Uuid::new_v4().to_string(),
                from["debt"]["id"].as_i64().unwrap(),
                "4.00",
                "card",
            ),
        )
        .unwrap();
    let id = &payment["payment"]["id"];
    let movement = json!({"id":id,"debt":to["debt"]["id"],"reason":"Wrong account","client_reference":Uuid::new_v4().to_string()});
    shop.call("debt_payment_move", movement.clone()).unwrap();
    assert_eq!(
        shop.call("debt_payment_move", movement).unwrap()["duplicate"],
        true
    );
    assert_eq!(
        shop.call("debt_get", json!({"id":from["debt"]["id"]}))
            .unwrap()["remaining_balance"],
        "12.00"
    );
    let target = shop
        .call("debt_get", json!({"id":to["debt"]["id"]}))
        .unwrap();
    assert_eq!(target["remaining_balance"], "6.00");
    let reversal =
        json!({"id":id,"reason":"Wrong amount","client_reference":Uuid::new_v4().to_string()});
    shop.call("debt_payment_reverse", reversal.clone()).unwrap();
    assert_eq!(
        shop.call("debt_payment_reverse", reversal).unwrap()["duplicate"],
        true
    );
    let source = shop
        .call("debt_get", json!({"id":from["debt"]["id"]}))
        .unwrap();
    let merge = json!({"source":source["customer_id"],"target":target["customer_id"],"reason":"Duplicate account","client_reference":Uuid::new_v4().to_string()});
    shop.call("customer_merge", merge.clone()).unwrap();
    assert_eq!(
        shop.call("customer_merge", merge).unwrap()["duplicate"],
        true
    );
    shop.stop();
    shop.start();
    shop.login(common::OWNER, common::OWNER_PASSWORD);
    let ledger = shop
        .call(
            "customer_ledger",
            json!({"customer_id":target["customer_id"]}),
        )
        .unwrap();
    assert_eq!(ledger["total_remaining"], "22.00");
    assert_eq!(ledger["debt_count"], 2);
    assert!(
        ledger["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["id"] == *id && !entry["reversed_at"].is_null())
    );
}

#[test]
fn phase_four_debt_ids_payments_and_balances_survive_the_upgrade() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    for migration in safqa::migrations::MIGRATIONS.iter().take(4) {
        db.execute_batch(migration.sql).unwrap();
    }
    db.execute_batch(
        "INSERT INTO debts(id,customer_name,original_amount_cents,remaining_balance_cents,status,created_at,updated_at)
         VALUES (10,' Ali ',1200,700,'open',1,1),(11,'ali',300,300,'open',1,1),(12,'Sara',100,0,'paid',1,1);
         INSERT INTO debt_payments(id,debt_id,amount_cents,method,occurred_at)
         VALUES (20,10,500,'card',2),(21,12,100,'cash',2);",
    ).unwrap();
    let rows = |sql: &str| -> Vec<(i64, i64, i64)> {
        db.prepare(sql)
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let debts = "SELECT id,original_amount_cents,remaining_balance_cents FROM debts ORDER BY id";
    let payments = "SELECT id,debt_id,amount_cents FROM debt_payments ORDER BY id";
    let before = (rows(debts), rows(payments));
    for migration in safqa::migrations::MIGRATIONS.iter().skip(4) {
        db.execute_batch(migration.sql).unwrap();
    }
    assert_eq!((rows(debts), rows(payments)), before);
    assert_eq!(
        rows(
            "SELECT d.customer_id,COUNT(*),SUM(d.remaining_balance_cents) FROM debts d GROUP BY d.customer_id ORDER BY COUNT(*) DESC"
        ),
        [(1, 2, 1000), (2, 1, 0)]
    );
}

#[test]
fn moving_cash_to_another_sale_does_not_post_cash_and_reversing_checks_the_current_drawer() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("0.00");
    let size = shop.product("Tea", &[("Cup", "8.00")])[0];
    let original = shop.sell(&[(size, 1, "8.00")], "0.00", "card", Some("A"));
    let destination = shop.sell(&[(size, 1, "8.00")], "0.00", "card", Some("B"));
    let get_debt = |shop: &mut Shop, name| {
        shop.call("debts_list", json!({"search":name})).unwrap()[0]["id"]
            .as_i64()
            .unwrap()
    };
    let original_debt = get_debt(&mut shop, "A");
    let destination_debt = get_debt(&mut shop, "B");
    let payment = shop.receive(original_debt, "3.00", "cash");
    let id = payment["payment"]["id"].clone();
    let movement = json!({"id":id,"debt":destination_debt,"reason":"Wrong order","client_reference":Uuid::new_v4().to_string()});
    shop.call("debt_payment_move", movement.clone()).unwrap();
    assert_eq!(
        shop.lookup("debt_payment_move", &movement).unwrap()["state"],
        "committed"
    );
    let current = shop.call("register_current", json!({})).unwrap();
    assert_eq!(current["summary"]["expected"], "3.00");
    let sales = shop.call("sales_list", json!({})).unwrap();
    let sale = |id: &serde_json::Value| {
        sales
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == *id)
            .unwrap()
    };
    assert_eq!(sale(&original["sale"]["id"])["remaining"], "8.00");
    assert_eq!(sale(&destination["sale"]["id"])["remaining"], "5.00");

    shop.call(
        "register_close",
        json!({"id":drawer,"counted_total":"3.00"}),
    )
    .unwrap();
    let reversal = json!({"id":id,"reason":"Payment did not happen","client_reference":Uuid::new_v4().to_string()});
    assert_eq!(
        shop.call_err("debt_payment_reverse", reversal.clone()).0,
        "register_required"
    );
    let next = shop.open_drawer("2.00");
    assert_eq!(
        shop.call_err("debt_payment_reverse", reversal.clone()).0,
        "insufficient_drawer_cash"
    );
    assert_eq!(
        shop.call("debt_get", json!({"id":destination_debt}))
            .unwrap()["remaining_balance"],
        "5.00"
    );
    shop.call("cash_movement_create", json!({"session":next,"kind":"cash_in","amount":"1.00","reason":"Drawer float","client_reference":Uuid::new_v4().to_string()})).unwrap();
    shop.call("debt_payment_reverse", reversal.clone()).unwrap();
    assert_eq!(
        shop.call("debt_payment_reverse", reversal).unwrap()["duplicate"],
        true
    );
    assert_eq!(
        shop.call("debt_get", json!({"id":destination_debt}))
            .unwrap()["remaining_balance"],
        "8.00"
    );
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "0.00"
    );
    assert_eq!(shop.today_report()["collections"]["total"], "0.00");
}
