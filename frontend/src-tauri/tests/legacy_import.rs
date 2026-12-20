//! Bringing in an old shop database on first open.
//!
//! The importer only accepts the old database layout it knows. These tests build disposable
//! databases from `tests/fixtures/legacy_schema.sql` (schema and migrations only, with invented
//! shop data).

mod common;

use common::Shop;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

const NEEDS: &str = "tests/fixtures/legacy_schema.sql";

const OWNER: &str = "abu_ali";
const OWNER_PASSWORD: &str = "OldOwner#2026";
const CASHIER: &str = "sara";
const CASHIER_PASSWORD: &str = "SaraTill#2026";

const ROWS: &str = r#"
INSERT INTO auth_user (id, password, last_login, is_superuser, username, first_name, last_name, email, is_staff, is_active, date_joined) VALUES
 (1, 'pbkdf2_sha256$1000$legacyOwnerSalt$P5kV5aVUu8qYy27PaqogkNxShaxikTWrtXD4Qh9Uu8U=', NULL, 1, 'abu_ali', '', '', '', 1, 1, '2026-01-01 08:00:00.000000'),
 (2, 'pbkdf2_sha256$1000$legacySaraSalt$ZcQfkDRuuztK/RLKWqS92Q34CAcOKyCv/VeNqYnxuzQ=', NULL, 0, 'sara', '', '', '', 0, 1, '2026-01-02 08:00:00.000000'),
 (3, '!neverSet', NULL, 0, 'old_staff', '', '', '', 0, 0, '2026-01-03 08:00:00.000000');
INSERT INTO pos_userprofile (id, role, must_change_password, user_id) VALUES
 (1, 'admin', 0, 1), (2, 'user', 0, 2), (3, 'user', 0, 3);
INSERT INTO pos_product (id, name, category, price, is_active, created_at, updated_at) VALUES
 (1, 'خبز', 'مخبوزات', 2.5, 1, '2026-01-05 08:00:00.000000', '2026-01-05 08:00:00.000000'),
 (2, 'شاي', 'مشروبات', 1, 1, '2026-01-05 08:00:00.000000', '2026-01-05 08:00:00.000000');
INSERT INTO pos_productvariant (id, name, price, is_active, sort_order, product_id) VALUES
 (1, 'ربطة', 2.5, 1, 0, 1), (2, 'صغير', 1, 1, 0, 2), (3, 'كبير', 2, 1, 1, 2);
INSERT INTO pos_sale (id, order_number, occurred_at, total, status, method, amount_paid, remaining, is_cancelled, client_reference, notes, created_by_id) VALUES
 (1, 1, '2026-11-01 07:00:00.000000', 7.5, 'paid', 'cash', 7.5, 0, 0, NULL, '', 2),
 (2, 2, '2026-11-01 09:30:00.000000', 10, 'partial', 'cash', 6, 4, 0, NULL, '', 2),
 (3, 3, '2026-11-02 10:00:00.000000', 2, 'paid', 'card', 2, 0, 1, NULL, '', 1);
INSERT INTO pos_saleitem (id, product_name, variant_name, unit_price, quantity, line_total, product_id, sale_id, variant_id) VALUES
 (1, 'خبز', 'ربطة', 2.5, 3, 7.5, 1, 1, 1),
 (2, 'شاي', 'كبير', 2, 5, 10, 2, 2, 3),
 (3, 'شاي', 'صغير', 1, 2, 2, 2, 3, 2);
INSERT INTO pos_debt (id, customer_name, original_amount, remaining_balance, status, notes, created_at, updated_at, created_by_id, sale_id) VALUES
 (1, 'أحمد', 6, 4, 'open', '', '2026-11-01 09:30:00.000000', '2026-11-03 08:00:00.000000', 2, 2),
 (2, 'محمود', 25.25, 20.25, 'open', 'قرض', '2026-11-02 11:00:00.000000', '2026-11-03 09:00:00.000000', 1, NULL);
INSERT INTO pos_debtpayment (id, amount, method, occurred_at, debt_id, recorded_by_id) VALUES
 (1, 2, 'cash', '2026-11-03 08:00:00.000000', 1, 2),
 (2, 5, 'cash', '2026-11-03 09:00:00.000000', 2, 1);
INSERT INTO pos_salepayment (id, amount, method, occurred_at, sale_id, recorded_by_id) VALUES
 (1, 7.5, 'cash', '2026-11-01 07:00:00.000000', 1, 2),
 (2, 4, 'cash', '2026-11-01 09:30:00.000000', 2, 2),
 (3, 2, 'cash', '2026-11-03 08:00:00.000000', 2, 2),
 (4, 2, 'card', '2026-11-02 10:00:00.000000', 3, 1);
INSERT INTO pos_auditlog (id, action, entity_type, entity_id, occurred_at, details, user_id) VALUES
 (1, 'create', 'sale', 1, '2026-11-01 07:00:00.000000', '{"order_number": 1}', 2);
INSERT INTO pos_appsetting (id, key, value, updated_at) VALUES
 (1, 'shop_name', 'بقالة الياسمين', '2026-01-01 08:00:00.000000'),
 (2, 'language', 'ar', '2026-01-01 08:00:00.000000'),
 (3, 'currency', 'SYP', '2026-01-01 08:00:00.000000');
"#;

fn old_shop_database(folder: &Path) -> PathBuf {
    let schema = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(NEEDS))
        .unwrap_or_else(|_| panic!("add {NEEDS}: the old CREATE statements, no shop data"));
    let file = folder.join("db.sqlite3");
    let connection = Connection::open(&file).unwrap();
    connection.execute_batch(&schema).unwrap();
    connection.execute_batch(ROWS).unwrap();
    connection.close().unwrap();
    file
}

fn state(shop: &mut Shop) -> Value {
    shop.call("app_status", json!({})).expect("app_status")["state"].clone()
}

fn apply(candidate: &Value, username: &str, password: &str) -> Value {
    json!({
        "candidate_id": candidate["candidate_id"],
        "username": username,
        "password": password,
    })
}

fn assert_the_old_shop_is_all_there(shop: &mut Shop) {
    let staff: Vec<(Value, Value, Value)> = shop
        .call("users_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|user| {
            (
                user["username"].clone(),
                user["role"].clone(),
                user["is_active"].clone(),
            )
        })
        .collect();
    assert_eq!(staff.len(), 3);
    for expected in [
        (json!(OWNER), json!("admin"), json!(true)),
        (json!(CASHIER), json!("user"), json!(true)),
        (json!("old_staff"), json!("user"), json!(false)),
    ] {
        assert!(staff.contains(&expected), "{expected:?} not in {staff:?}");
    }

    let mut prices: Vec<String> = shop
        .call("products_list", json!({}))
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|product| {
            product["variants"].as_array().unwrap().iter().map(|size| {
                format!(
                    "{} {} {}",
                    product["name"].as_str().unwrap(),
                    size["name"].as_str().unwrap(),
                    size["price"].as_str().unwrap()
                )
            })
        })
        .collect();
    prices.sort();
    let mut expected_prices = ["خبز ربطة 2.50", "شاي صغير 1.00", "شاي كبير 2.00"];
    expected_prices.sort();
    assert_eq!(prices, expected_prices);

    let sales = shop
        .rows("sales_list", json!({"ordering": "order_number"}))
        .unwrap();
    let totals: Vec<Value> = sales
        .as_array()
        .unwrap()
        .iter()
        .map(|sale| {
            json!([
                sale["order_number"],
                sale["total"],
                sale["amount_paid"],
                sale["remaining"],
                sale["is_cancelled"],
                sale["change"],
            ])
        })
        .collect();
    assert_eq!(
        totals,
        [
            json!([1, "7.50", "7.50", "0.00", false, null]),
            json!([2, "10.00", "6.00", "4.00", false, null]),
            json!([3, "2.00", "2.00", "0.00", true, null]),
        ]
    );
    let report = shop
        .call("sales_report", json!({"preset": "allTime"}))
        .unwrap();
    assert_eq!(report["summary"]["order_count"], 2);
    assert_eq!(report["summary"]["total_sales"], "17.50");
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "2.00"}));

    let owing = shop.call("debts_outstanding", json!({})).unwrap();
    let owing = owing.as_array().unwrap();
    assert_eq!(owing.len(), 2);
    for (name, balance) in [("أحمد", "4.00"), ("محمود", "20.25")] {
        let row = owing
            .iter()
            .find(|row| row["customer_name"] == name)
            .unwrap();
        assert_eq!(row["total_outstanding"], balance);
        assert_eq!(row["count"], 1);
        assert_eq!(row["customer_phone"], Value::Null);
        let id = row["customer_id"].as_i64().expect("imported customer ID");
        let ledger = shop
            .call("customer_ledger", json!({"customer_id": id}))
            .unwrap();
        assert_eq!(ledger["customer_name"], name);
        assert_eq!(ledger["total_remaining"], balance);
    }
    assert_ne!(owing[0]["customer_id"], owing[1]["customer_id"]);
    let settings = shop.call("settings_get", json!({})).unwrap();
    let setting = |key: &str| {
        settings
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["key"] == key)
            .unwrap()["value"]
            .clone()
    };
    assert_eq!(setting("shop_name"), "بقالة الياسمين");
    assert_eq!(setting("currency"), "SYP");
}

#[test]
fn the_old_shop_is_brought_in_and_reopens_with_its_staff_prices_sales_and_debts() {
    let folder = tempfile::tempdir().unwrap();
    let source = old_shop_database(folder.path());
    let original = fs::read(&source).unwrap();
    let mut shop = Shop::empty();

    let candidate = shop.import_prepare_from(&source).expect("import_prepare");
    assert_eq!(candidate["kind"], "legacy_import");
    assert_eq!(candidate["source_filename"], "db.sqlite3");
    assert_eq!(candidate["requires_owner_login"], true);
    assert_eq!(
        candidate["counts"],
        json!({
            "users": 3, "user_profiles": 3, "products": 2, "product_variants": 3,
            "sales": 3, "sale_items": 3, "debts": 2, "debt_payments": 2,
            "sale_payments": 4, "register_sessions": 0, "register_movements": 0,
            "audit_log": 1, "settings": 7
        })
    );
    assert_eq!(
        candidate["anomalies"],
        json!([{"code": "unusable_password", "entity": "auth_user", "id": 3}])
    );

    assert_eq!(
        shop.call("import_apply", apply(&candidate, OWNER, OWNER_PASSWORD))
            .expect("import_apply")["state"],
        "ready"
    );
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_the_old_shop_is_all_there(&mut shop);
    // docs/level-understanding.md — "The very first time the app opens": the old shop had no recovery
    // code, so the imported shop has none until the owner makes one.
    assert_eq!(
        shop.call("recovery_code_get", json!({})).unwrap(),
        json!({"created_at": null, "username": null, "works": false})
    );

    shop.login(CASHIER, CASHIER_PASSWORD);
    let bread = shop.call("variants_list", json!({"product": 1})).unwrap()[0]["id"]
        .as_i64()
        .unwrap();
    let sold = shop.sell(&[(bread, 1, "2.50")], "2.50", "card", None);
    assert_eq!(sold["sale"]["order_number"], 4);
    shop.restart();
    shop.login(CASHIER, CASHIER_PASSWORD);
    assert_eq!(
        shop.rows("sales_list", json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(fs::read(&source).unwrap(), original, "the old file changed");
}

#[test]
fn only_the_old_owners_password_publishes_the_imported_shop() {
    let folder = tempfile::tempdir().unwrap();
    let source = old_shop_database(folder.path());
    let mut shop = Shop::empty();
    let candidate = shop.import_prepare_from(&source).expect("import_prepare");

    for (username, password) in [
        (OWNER, "OldOwner#2025"),
        (CASHIER, CASHIER_PASSWORD),
        ("old_staff", ""),
        ("nobody", OWNER_PASSWORD),
    ] {
        assert_eq!(
            shop.call_err("import_apply", apply(&candidate, username, password))
                .0,
            "invalid_credentials",
            "{username}"
        );
        assert_eq!(state(&mut shop), "first_run");
        assert!(!shop.paths.database.exists(), "nothing was published");
    }
    assert_eq!(
        shop.call_err(
            "import_apply",
            json!({"candidate_id": Uuid::new_v4().to_string(), "username": OWNER, "password": OWNER_PASSWORD}),
        )
        .0,
        "candidate_expired"
    );

    assert_eq!(
        shop.call("import_apply", apply(&candidate, OWNER, OWNER_PASSWORD))
            .expect("import_apply")["state"],
        "ready"
    );
}

#[test]
fn imported_sale_collections_stay_off_checkout_reports_and_receipts() {
    let folder = tempfile::tempdir().unwrap();
    let source = old_shop_database(folder.path());
    let mut shop = Shop::empty();
    let candidate = shop.import_prepare_from(&source).unwrap();
    shop.call("import_apply", apply(&candidate, OWNER, OWNER_PASSWORD))
        .unwrap();
    shop.login(OWNER, OWNER_PASSWORD);

    let checkout = shop
        .call(
            "sales_report",
            json!({"from_date": "2026-11-01", "to_date": "2026-11-01"}),
        )
        .unwrap();
    assert_eq!(checkout["split"]["cash"], "11.50");
    assert_eq!(checkout["split"]["pay_later"], "6.00");
    assert_eq!(checkout["collections"]["sale_payments"], "0.00");

    let collection = shop
        .call(
            "sales_report",
            json!({"from_date": "2026-11-03", "to_date": "2026-11-03"}),
        )
        .unwrap();
    assert_eq!(
        collection["collections"],
        json!({"sale_payments": "2.00", "debt_payments": "5.00", "total": "7.00"})
    );

    let receipt = shop
        .call("document_get", json!({"kind": "receipt", "id": 2}))
        .unwrap();
    let paid_label = "مدفوع نقداً";
    let paid = receipt["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["type"] == "row" && line["label"] == paid_label)
        .unwrap();
    // A total-type line names the currency: the number isolated, then the symbol.
    assert_eq!(paid["value"], "\u{200F}\u{2066}4.00\u{2069} ل.س");
}

#[test]
fn ambiguous_imported_sale_collections_stay_unlinked_and_warn() {
    let folder = tempfile::tempdir().unwrap();
    let source = old_shop_database(folder.path());
    let connection = Connection::open(&source).unwrap();
    connection
        .execute(
            "INSERT INTO pos_debtpayment (amount, method, occurred_at, debt_id, recorded_by_id)
             SELECT amount, method, occurred_at, debt_id, recorded_by_id FROM pos_debtpayment WHERE id=1",
            [],
        )
        .unwrap();
    connection.close().unwrap();

    let mut shop = Shop::empty();
    let candidate = shop.import_prepare_from(&source).unwrap();
    assert!(candidate["anomalies"].as_array().unwrap().contains(&json!({
        "code": "ambiguous_sale_debt_payment", "entity": "pos_salepayment", "id": 3
    })));
    shop.call("import_apply", apply(&candidate, OWNER, OWNER_PASSWORD))
        .unwrap();
    shop.login(OWNER, OWNER_PASSWORD);
    let collection = shop
        .call(
            "sales_report",
            json!({"from_date": "2026-11-03", "to_date": "2026-11-03"}),
        )
        .unwrap();
    assert_eq!(collection["collections"]["sale_payments"], "0.00");
    let debt = shop.rows("debts_list", json!({})).unwrap();
    let source = debt
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["payments"]
                .as_array()
                .unwrap()
                .iter()
                .any(|payment| payment["id"] == 1)
        })
        .unwrap();
    let request = json!({"id": 1, "reason": "Wrong entry", "client_reference": Uuid::new_v4().to_string()});
    assert_eq!(
        shop.call_err("debt_payment_reverse", request).0,
        "inconsistent_balance"
    );
    assert_eq!(
        shop.call("debt_get", json!({"id": source["id"]})).unwrap(),
        *source
    );
}

#[test]
fn an_imported_shift_still_reports_the_sales_and_collections_of_its_hours() {
    let folder = tempfile::tempdir().unwrap();
    let source = old_shop_database(folder.path());
    let connection = Connection::open(&source).unwrap();
    connection
        .execute_batch(
            "INSERT INTO pos_registersession (id, status, opened_at, closed_at, opening_float, closing_count,
                 expected_total, difference, opening_note, closing_note, closed_by_id, opened_by_id) VALUES
             (1, 'closed', '2026-11-01 06:00:00.000000', '2026-11-01 12:00:00.000000', 0, 0, 0, 0, '', '', 1, 1),
             (2, 'closed', '2026-11-03 07:30:00.000000', '2026-11-03 10:00:00.000000', 0, 0, 0, 0, '', '', 1, 1);",
        )
        .unwrap();
    connection.close().unwrap();

    let mut shop = Shop::empty();
    let candidate = shop.import_prepare_from(&source).unwrap();
    shop.call("import_apply", apply(&candidate, OWNER, OWNER_PASSWORD))
        .unwrap();
    shop.login(OWNER, OWNER_PASSWORD);

    // The old data has no link to a shift, so the import links each row to the shift whose hours
    // held it: the two sales of 1 November, and the two collections of 3 November.
    let first = shop.call("sales_report", json!({"shift_id": 1})).unwrap();
    assert_eq!(first["summary"]["order_count"], 2);
    assert_eq!(first["summary"]["total_sales"], "17.50");
    assert_eq!(first["collections"]["total"], "0.00");
    let second = shop.call("sales_report", json!({"shift_id": 2})).unwrap();
    assert_eq!(second["summary"]["order_count"], 0);
    assert_eq!(
        second["collections"],
        json!({"sale_payments": "2.00", "debt_payments": "5.00", "total": "7.00"})
    );
}

#[test]
fn first_open_refuses_an_incompatible_old_database_and_can_still_start_a_new_shop() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("older-till.sqlite3");
    let connection = Connection::open(&file).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE old_products (id INTEGER PRIMARY KEY, name TEXT, price TEXT);
         INSERT INTO old_products VALUES (7, 'Tea', '2.55');",
        )
        .unwrap();
    connection.close().unwrap();
    let original = fs::read(&file).unwrap();
    let mut shop = Shop::empty();

    assert_eq!(
        shop.import_prepare_from(&file),
        Err("import_invalid".into())
    );
    assert_eq!(fs::read(&file).unwrap(), original);
    assert_eq!(state(&mut shop), "first_run");
    assert_eq!(
        shop.call_err(
            "import_apply",
            json!({
                "candidate_id": Uuid::new_v4().to_string(),
                "username": common::OWNER, "password": common::OWNER_PASSWORD,
            })
        )
        .0,
        "candidate_expired"
    );
    shop.restart();
    assert_eq!(state(&mut shop), "first_run");
    assert_eq!(
        shop.call("setup_create", common::setup_input()).unwrap()["state"],
        "ready"
    );
    shop.login(common::OWNER, common::OWNER_PASSWORD);
    assert_eq!(shop.call("products_list", json!({})).unwrap(), json!([]));
}

#[test]
fn importing_into_an_already_set_up_shop_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let source = old_shop_database(folder.path());
    let mut shop = Shop::new();

    assert_eq!(
        shop.import_prepare_from(&source),
        Err("setup_already_completed".into())
    );
    assert_eq!(state(&mut shop), "ready");
}
