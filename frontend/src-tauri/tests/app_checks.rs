//! App-wide checks: command registry, wire-sample golden file, and Arabic source encoding.

mod common;

use common::{OWNER_PASSWORD, Shop, customer_payment_input, sale_input};
use safqa::{command_inventory::COMMANDS, db::Paths, dispatch, state::Store};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const NOW: &str = "2026-11-29T09:30:00.123456Z";
const SALE_REFERENCE: &str = "5f0c2a8e-1b7d-4c3e-9a6f-2d8b7e4c1a90";
const SHORT_REFERENCE: &str = "a3e1f9c4-6d2b-4e8a-b7c5-0f1d3e5a7b92";
const CUSTOMER_PAYMENT_REFERENCE: &str = "3b9d7e41-5c28-4a60-9f1e-8d2c6b0a4e75";
// Every shop gets a new random dataset id; the sample keeps a fixed one of the same form.
const DATASET_EPOCH: &str = "0b6f1d2e-3c4a-4b5d-8e9f-a1b2c3d4e5f6";
const OPEN_REFERENCE: &str = "1e6a9b3c-2f4d-4a8e-b0c1-7d5e3f9a2b64";
const DEBT_REFERENCE: &str = "9c4b2a7e-8d1f-4e3a-a5b6-0c2d4e6f8a13";
const DEBT_PAYMENT_REFERENCE: &str = "2a8d5f1b-6c3e-4b9a-8f7d-4e1a0b9c6d52";
const CASH_MOVEMENT_REFERENCE: &str = "6f3b8c2d-9a1e-4d7f-b4c5-8e0a2f1d3c97";
// Recovery codes and session ids are random too; the samples keep fixed ones of the same form.
const RECOVERY_CODE: &str = "7K3M-0QX9-B2RT-H8VW";
const SESSION_ID: &str = "7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34";

/// The window registers `commands::<name>` for every name in `command_names.rs`, and
/// `commands.rs` writes the function of every routed name from that same list. So the only
/// `#[tauri::command]` functions written by hand are the ones `dispatch` does not route.
#[test]
fn every_tauri_command_comes_from_the_inventory_or_is_hand_written_and_not_routed() {
    assert!(
        include_str!("../src/lib.rs").contains("command_names::with_commands!(desktop_handler)")
    );
    let source = include_str!("../src/commands.rs");
    assert!(source.contains("command_names::with_commands!(routed_commands)"));
    let mut hand_written: Vec<&str> = source
        .split("#[tauri::command]")
        .skip(1)
        .map(|after| {
            let signature = after.split('(').next().unwrap();
            signature.split_whitespace().last().unwrap()
        })
        // The macro that writes the routed commands has the one attribute of its own.
        .filter(|name| *name != "$name")
        .collect();
    hand_written.sort_unstable();
    let mut not_routed = dispatch::NOT_ROUTED.to_vec();
    not_routed.sort_unstable();
    assert_eq!(hand_written, not_routed);
}

/// Every name in the inventory is either routed by `dispatch::execute` or listed as hand-written.
/// A routed command decodes its body before it touches the Store, so a body that is not a JSON
/// object is refused as `validation` on `input`; a name the table does not know answers `internal`.
#[test]
fn dispatch_routes_every_command_it_does_not_list_as_hand_written() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = Store::startup(Paths::app_local(folder.path().to_path_buf()));
    for name in COMMANDS {
        let hand_written = dispatch::NOT_ROUTED.contains(name);
        for body in [Value::Null, json!([]), json!("input"), json!(7)] {
            let refused = dispatch::execute(&mut store, name, body).unwrap_err();
            if hand_written {
                assert_eq!(
                    refused.code, "internal",
                    "{name} is hand-written, not routed"
                );
            } else {
                assert_eq!(
                    refused.code, "validation",
                    "{name} is not routed by dispatch"
                );
                assert_eq!(
                    serde_json::to_value(&refused).unwrap()["fields"]["input"][0],
                    "Invalid command input.",
                    "{name}"
                );
            }
        }
    }
    assert!(
        dispatch::NOT_ROUTED
            .iter()
            .all(|name| COMMANDS.contains(name))
    );
    let unknown = dispatch::execute(&mut store, "no_such_command", json!({})).unwrap_err();
    assert_eq!(unknown.code, "internal");
}

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wire-samples.json")
}

fn samples() -> Value {
    let mut shop = Shop::new();
    shop.freeze_clock(NOW);

    let mut app_status = shop.call("app_status", json!({})).unwrap();
    assert_eq!(app_status["state"], "ready");
    assert!(app_status["dataset_epoch"].is_string());
    app_status["dataset_epoch"] = json!(DATASET_EPOCH);

    let tea = shop.product("Tea", &[("Standard", "2.35")])[0];
    shop.open_drawer("100.00");
    let mut sale = sale_input(SALE_REFERENCE, &[(tea, 3, "2.35")], "7.05", "cash", None);
    sale["cash_received"] = json!("10.00");
    let sale_create = shop.call("sale_create", sale.clone()).unwrap();
    let register_current = shop.call("register_current", json!({})).unwrap();
    let operation_lookup = shop.lookup("sale_create", &sale).unwrap();

    let mut short = sale_input(SHORT_REFERENCE, &[(tea, 1, "2.35")], "2.35", "cash", None);
    short["cash_received"] = json!("1.00");
    let cash_short = shop.run("sale_create", short).unwrap_err();
    let cash_short = serde_json::to_value(cash_short).unwrap();
    assert_eq!(cash_short["code"], "cash_short");

    let sale_return = shop
        .call(
            "sale_return",
            json!({
                "id": sale_create["sale"]["id"],
                "lines": [{"item_id": sale_create["sale"]["items"][0]["id"], "quantity": 1}],
                "reason": "Wrong size",
                "client_reference": "87fbc380-3900-41dd-b543-61f89e3511b8"
            }),
        )
        .unwrap();
    let sale_cancel = shop
        .call(
            "sale_cancel",
            json!({
                "id": sale_create["sale"]["id"], "reason": "Customer returned the rest",
                "client_reference": "d7439977-f045-49ff-b314-52000b9d1967"
            }),
        )
        .unwrap();
    let sales_report = shop.today_report();
    let document_image = shop
        .call(
            "document_image",
            json!({
                "kind": "return_receipt", "id": sale_return["return_entry"]["id"]
            }),
        )
        .unwrap();

    let customer = shop
        .call("customer_create", json!({"name":"Ali", "phone":"079111"}))
        .unwrap();
    let customer_update = shop
        .call(
            "customer_update",
            json!({"id":customer["id"],"name":"Ali","phone":"079111","credit_limit":"5.00"}),
        )
        .unwrap();
    let other = shop
        .call("customer_create", json!({"name":"Ali", "phone":"079222"}))
        .unwrap();
    let mut on_credit = sale_input(
        "14c2e0d0-bfec-4212-b93d-93beedab768c",
        &[(tea, 3, "2.35")],
        "0.00",
        "card",
        None,
    );
    on_credit["customer_id"] = customer["id"].clone();
    let credit_limit = shop.run("sale_create", on_credit).unwrap_err();
    assert_eq!(credit_limit.code, "credit_limit");
    let debt = shop.debt("Sara", "5.00");
    let target = shop.debt("Other", "6.00");
    let payment = shop.receive(debt["debt"]["id"].as_i64().unwrap(), "2.00", "card");
    let debt_payment_move = shop
        .call(
            "debt_payment_move",
            json!({
                "id":payment["payment"]["id"],"debt":target["debt"]["id"],"reason":"Wrong account",
                "client_reference":"8d74eadf-1303-442d-b1c2-4888c134786a"
            }),
        )
        .unwrap();
    let debt_payment_reverse = shop
        .call(
            "debt_payment_reverse",
            json!({
                "id":payment["payment"]["id"],"reason":"Wrong amount",
                "client_reference":"62507cd7-3560-4bad-982f-719db7577288"
            }),
        )
        .unwrap();
    let customer_merge = shop
        .call(
            "customer_merge",
            json!({
                "source":other["id"],"target":customer["id"],"reason":"Duplicate",
                "client_reference":"ce55e6eb-a700-424a-b6f8-7da822615e85"
            }),
        )
        .unwrap();
    // A credit sale for the same customer, so the ledger shows a debt with items beside the
    // hand-written one that has none.
    let mut credit_sale = sale_input(
        "c0a8e5b2-71d3-4f6a-9b84-3e5d2f1a7c60",
        &[(tea, 3, "2.35")],
        "0.00",
        "card",
        None,
    );
    credit_sale["customer_id"] = target["debt"]["customer_id"].clone();
    let credit_sale = shop.call("sale_create", credit_sale).unwrap();
    // One of the three comes back, so the sample ledger has a partly returned sale.
    shop.call(
        "sale_return",
        json!({
            "id": credit_sale["sale"]["id"],
            "lines": [{"item_id": credit_sale["sale"]["items"][0]["id"], "quantity": 1}],
            "reason": "One too many",
            "client_reference": "e3d91f7a-2c64-4b08-9a15-7f0c4d8b6e29"
        }),
    )
    .unwrap();
    let ledger = shop
        .call(
            "customer_ledger",
            json!({"customer_id":target["debt"]["customer_id"]}),
        )
        .unwrap();
    // Two pages of one row each: the first has another page to come, so `next_offset` is a number.
    let sales_list = shop.call("sales_list", json!({"limit": 1})).unwrap();
    assert_eq!(sales_list["rows"].as_array().unwrap().len(), 1);
    assert_eq!(sales_list["next_offset"], 1);
    assert!(sales_list["summary"].is_object());
    let debts_list = shop.call("debts_list", json!({"limit": 1})).unwrap();
    assert_eq!(debts_list["rows"].as_array().unwrap().len(), 1);
    assert_eq!(debts_list["next_offset"], 1);
    // The newest entries are the shop's own set-up, stamped with the real time. The debt entries
    // all carry the stopped clock, so the sample does not change from one run to the next.
    // One row of the list, with the payment of the sale and the one moved between hand-added debts
    // behind it.
    let payments_history = shop.call("payments_history", json!({"limit": 1})).unwrap();
    assert_eq!(payments_history["rows"].as_array().unwrap().len(), 1);
    assert_eq!(payments_history["next_offset"], 1);
    let audit_list = shop
        .call("audit_list", json!({"entity_type": "debt", "limit": 1}))
        .unwrap();
    assert_eq!(audit_list["rows"].as_array().unwrap().len(), 1);
    assert_eq!(audit_list["next_offset"], 1);
    let debt_items: Vec<usize> = ledger["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "debt")
        .map(|entry| entry["items"].as_array().unwrap().len())
        .collect();
    assert_eq!(debt_items, [0, 1]);
    assert!(ledger["entries"].as_array().unwrap().iter().any(|entry| {
        entry["items"][0]["quantity"] == 3 && entry["items"][0]["returned_quantity"] == 1
    }));
    let customers_list = shop
        .call("customers_list", json!({"search":"079"}))
        .unwrap();
    // One payment over two debts of a new customer: the first is paid in full, the second in part.
    let first = shop.debt("Mona", "4.00");
    shop.debt("Mona", "6.00");
    let customer_payment_create = shop
        .call(
            "customer_payment_create",
            customer_payment_input(
                CUSTOMER_PAYMENT_REFERENCE,
                &first["debt"]["customer_id"],
                "7.00",
                "cash",
            ),
        )
        .unwrap();

    let pending_operations_save = shop
        .call(
            "pending_operations_save",
            json!({"value": "{\"operations\":[]}"}),
        )
        .unwrap();
    let pending_operations_load = shop.call("pending_operations_load", json!({})).unwrap();
    let backup_location_get = shop.call("backup_location_get", json!({})).unwrap();
    let backup_location_set = shop
        .call("backup_location_set", json!({"clear":true}))
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("shop-backup.sqlite3");
    shop.backup_to(&file).unwrap();
    shop.add_cashier("sara");
    let mut restore_prepare = shop.restore_prepare_from(&file).unwrap();
    restore_prepare["candidate_id"] = json!(DATASET_EPOCH);

    let mut recovery_code_create = shop
        .call("recovery_code_create", json!({"password": OWNER_PASSWORD}))
        .unwrap();
    let code = recovery_code_create["recovery_code"].clone();
    recovery_code_create["recovery_code"] = json!(RECOVERY_CODE);
    let recovery_code_get = shop.call("recovery_code_get", json!({})).unwrap();
    shop.call("auth_lock", json!({})).unwrap();
    let session_locked = shop.run("products_list", json!({})).unwrap_err();
    let session_locked = serde_json::to_value(session_locked).unwrap();
    let mut auth_unlock = shop
        .call("auth_unlock", json!({"password": OWNER_PASSWORD}))
        .unwrap();
    auth_unlock["session_id"] = json!(SESSION_ID);
    shop.logout();
    let mut auth_recover = shop
        .call(
            "auth_recover",
            json!({"recovery_code": code, "new_password": "brandnew1"}),
        )
        .unwrap();
    auth_recover["recovery_code"] = json!(RECOVERY_CODE);
    let wrong = json!({"recovery_code": RECOVERY_CODE, "new_password": "brandnew1"});
    for _ in 0..3 {
        shop.run("auth_recover", wrong.clone()).unwrap_err();
    }
    let too_many_attempts = shop.run("auth_recover", wrong).unwrap_err();
    let too_many_attempts = serde_json::to_value(too_many_attempts).unwrap();
    assert_eq!(too_many_attempts["code"], "too_many_attempts");

    // The newest samples come from a shop of their own, so that nothing above moves.
    let mut till = Shop::new();
    till.freeze_clock(NOW);
    let register_open = till
        .call(
            "register_open",
            json!({"client_reference": OPEN_REFERENCE, "opening_float": "50.00", "note": "Morning"}),
        )
        .unwrap();
    let debt_create = till
        .call(
            "debt_create",
            json!({
                "client_reference": DEBT_REFERENCE, "customer_name": "Huda",
                "original_amount": "8.00", "notes": "Rice"
            }),
        )
        .unwrap();
    let debt_payment_create = till
        .call(
            "debt_payment_create",
            common::payment_input(
                DEBT_PAYMENT_REFERENCE,
                debt_create["debt"]["id"].as_i64().unwrap(),
                "3.00",
                "cash",
            ),
        )
        .unwrap();
    let cash_movement_create = till
        .call(
            "cash_movement_create",
            json!({
                "client_reference": CASH_MOVEMENT_REFERENCE,
                "session": register_open["session"]["id"],
                "kind": "cash_in", "amount": "20.00", "reason": "Change"
            }),
        )
        .unwrap();
    let second_folder = tempfile::tempdir().unwrap();
    till.select_second_backup_folder(second_folder.path())
        .unwrap();
    let mut backup_status = Value::Null;
    common::wait_for(|| {
        backup_status = till.call("backup_status", json!({})).unwrap();
        !backup_status["second_copy_at"].is_null()
    });
    till.add_cashier("sara");
    till.login("sara", "password2");
    till.call(
        "pending_operations_save",
        json!({"value": "{\"operations\":[1]}"}),
    )
    .unwrap();
    till.login(common::OWNER, OWNER_PASSWORD);
    let pending_operations_others = till.call("pending_operations_others", json!({})).unwrap();
    assert_eq!(pending_operations_others, true);

    // A cashier who closes the drawer: their shift list and their close-out.
    till.login("sara", "password2");
    let drawer = register_open["session"]["id"].clone();
    till.call(
        "register_close",
        json!({"id": drawer, "counted_total": "73.00"}),
    )
    .unwrap();
    let register_sessions = till.call("register_sessions", json!({})).unwrap();
    assert_eq!(register_sessions.as_array().unwrap().len(), 1);
    let cashier_closeout = till
        .call("document_image", json!({"kind": "closeout", "id": drawer}))
        .unwrap();

    let mut fresh = Shop::empty();
    let mut setup_create = fresh.call("setup_create", common::setup_input()).unwrap();
    setup_create["dataset_epoch"] = json!(DATASET_EPOCH);
    setup_create["recovery_code"] = json!(RECOVERY_CODE);

    json!({
        "outputs": {
            "setup_create": setup_create,
            "recovery_code_create": recovery_code_create,
            "recovery_code_get": recovery_code_get,
            "auth_unlock": auth_unlock,
            "auth_recover": auth_recover,
            "pending_operations_load": pending_operations_load,
            "pending_operations_save": pending_operations_save,
            "pending_operations_others": pending_operations_others,
            "backup_status": backup_status,
            "register_open": register_open,
            "debt_create": debt_create,
            "debt_payment_create": debt_payment_create,
            "cash_movement_create": cash_movement_create,
            "register_sessions": register_sessions,
            "backup_location_get": backup_location_get,
            "backup_location_set": backup_location_set,
            "restore_prepare": restore_prepare,
            "app_status": app_status,
            "sale_create": sale_create,
            "sale_return": sale_return,
            "sale_cancel": sale_cancel,
            "sales_report": sales_report,
            "sales_list": sales_list,
            "debts_list": debts_list,
            "audit_list": audit_list,
            "document_image": document_image,
            "register_current": register_current,
            "payments_history": payments_history,
            "operation_lookup": operation_lookup,
            "customers_list": customers_list,
            "customer_payment_create": customer_payment_create,
            "customer_create": customer,
            "customer_update": customer_update,
            "customer_merge": customer_merge,
            "debt_payment_move": debt_payment_move,
            "debt_payment_reverse": debt_payment_reverse,
            "customer_ledger": ledger,
        },
        "errors": [cash_short, credit_limit, session_locked, too_many_attempts],
        // `outputs` holds one sample a command, under its name. A second one goes here.
        "as_cashier": {"document_image": cashier_closeout},
    })
}

#[test]
fn real_replies_match_the_golden_file_the_client_checks() {
    let actual = samples();
    let path = golden_path();
    if std::env::var_os("SAFQA_UPDATE_WIRE").is_some_and(|value| value == "1") {
        let mut text = serde_json::to_string_pretty(&actual).unwrap();
        text.push('\n');
        fs::write(&path, text).unwrap();
        return;
    }
    let golden: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "{} is missing; run with SAFQA_UPDATE_WIRE=1",
            path.display()
        )
    }))
    .unwrap();
    assert_eq!(
        actual, golden,
        "a reply changed; if on purpose, run with SAFQA_UPDATE_WIRE=1 and then the frontend tests"
    );
}

fn is_arabic(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
}

/// A file saved in the wrong encoding turns Arabic letters into "?", into the replacement
/// character, or into Latin look-alikes such as "Ø§". Arabic asks with "؟", never "?".
fn lost_arabic_letters(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let near_arabic = |i: usize| {
        let before = chars[..i].iter().rev().find(|c| **c != ' ');
        let after = chars[i + 1..].iter().find(|c| **c != ' ');
        before.is_some_and(|c| is_arabic(*c)) || after.is_some_and(|c| is_arabic(*c))
    };
    let mojibake = |pair: &[char]| {
        matches!(pair[0], 'Ø' | 'Ù' | 'Ú' | 'Û')
            && (('\u{0080}'..='\u{02FF}').contains(&pair[1])
                || ('\u{2010}'..='\u{203A}').contains(&pair[1]))
    };
    line.contains('\u{FFFD}')
        || line.contains("\"???")
        || line.contains("???\"")
        || chars.iter().enumerate().any(|(i, c)| *c == '?' && near_arabic(i))
        || chars.windows(2).any(mojibake)
}

#[test]
fn the_lost_letter_check_catches_question_marks_replacement_characters_and_mojibake() {
    assert!(lost_arabic_letters(r#"Ar => "???? ????","#));
    assert!(lost_arabic_letters(r#"Ar => "اختر ?لمجلد","#));
    assert!(lost_arabic_letters("Ar => \"نسخ \u{FFFD}\","));
    assert!(lost_arabic_letters(r#"Ar => "Ø§Ø®ØªØ±","#));
    assert!(!lost_arabic_letters(r#"Ar => "هل تريد المتابعة؟","#));
    assert!(!lost_arabic_letters(
        r#"receipt_setting(t, "shop_name", "صفقة", &mut keys)?;"#
    ));
}

#[test]
fn arabic_texts_in_rust_were_not_saved_as_question_marks() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut broken = Vec::new();
    let mut folders = vec![source];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            for (number, line) in text.lines().enumerate() {
                if lost_arabic_letters(line) {
                    broken.push(format!("{}:{}", path.display(), number + 1));
                }
            }
        }
    }
    assert_eq!(broken, Vec::<String>::new());
}
