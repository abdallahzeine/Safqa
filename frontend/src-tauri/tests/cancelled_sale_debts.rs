//! The old shop could leave a debt open on a cancelled sale. Every view reads it as cancelled.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// A shop with one real open debt (Ali) and one SQL-inserted open debt on a cancelled
/// sale (Sara). Returns the second debt's id.
fn shop_with_a_leftover_debt() -> (Shop, i64) {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "7.00")])[0];
    shop.debt("Ali", "3.00");
    let sold = shop.sell(&[(tea, 1, "7.00")], "7.00", "card", None);
    shop.call("sale_cancel", json!({"id": sold["sale"]["id"]}))
        .expect("sale_cancel");

    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute(
            "INSERT INTO debts (customer_name, sale_id, original_amount_cents,
                remaining_balance_cents, status, notes, created_by, created_at, updated_at)
             SELECT 'Sara', id, 700, 700, 'open', '', created_by, occurred_at, occurred_at
             FROM sales WHERE id=?1",
            params![sold["sale"]["id"].as_i64().expect("sale id")],
        )
        .expect("leftover debt");
    let id = database.last_insert_rowid();
    (shop, id)
}

fn names(debts: &Value) -> Vec<&str> {
    debts
        .as_array()
        .expect("debts")
        .iter()
        .map(|debt| debt["customer_name"].as_str().expect("name"))
        .collect()
}

#[test]
fn the_debt_list_and_the_single_debt_read_as_cancelled() {
    let (mut shop, leftover) = shop_with_a_leftover_debt();
    let mut list = |status: Option<&str>| {
        let filter = match status {
            Some(status) => json!({"status": status, "ordering": "customer_name"}),
            None => json!({"ordering": "customer_name"}),
        };
        shop.call("debts_list", filter).expect("debts_list")
    };

    let all = list(None);
    assert_eq!(names(&all), ["Ali", "Sara"]);
    assert_eq!(all[0]["status"], "open");
    assert_eq!(all[1]["status"], "cancelled");
    assert_eq!(names(&list(Some("open"))), ["Ali"]);
    assert_eq!(names(&list(Some("cancelled"))), ["Sara"]);

    let one = shop
        .call("debt_get", json!({"id": leftover}))
        .expect("debt_get");
    assert_eq!(one["status"], "cancelled");

    // Reading changed nothing in the saved row.
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    let saved: String = database
        .query_row("SELECT status FROM debts WHERE id=?1", [leftover], |row| {
            row.get(0)
        })
        .expect("saved status");
    assert_eq!(saved, "open");
}

#[test]
fn the_restore_preview_does_not_count_it_as_open() {
    let (mut shop, _leftover) = shop_with_a_leftover_debt();
    shop.login(OWNER, OWNER_PASSWORD);
    let folder = tempfile::tempdir().expect("backup folder");
    let backup = folder.path().join("backup.sqlite3");
    shop.backup_to(&backup).expect("backup");

    let candidate = shop.restore_prepare_from(&backup).expect("restore_prepare");

    assert_eq!(candidate["counts"]["open_debts"], 1);
}
