//! Cash drawer sessions, movements, limits, blind close, and movement reason language.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, sale_input};
use rusqlite::Connection;
use serde_json::{Value, json};
use uuid::Uuid;

fn find_by_str<'a>(rows: &'a [Value], key: &str, expected: &str) -> &'a Value {
    rows.iter()
        .find(|row| row[key].as_str() == Some(expected))
        .unwrap_or_else(|| panic!("missing row with {key}={expected:?} in {rows:?}"))
}

fn doc_text(doc: &Value) -> String {
    doc["lines"]
        .as_array()
        .expect("doc lines")
        .iter()
        .map(|line| match line["type"].as_str() {
            Some("text") => line["text"].as_str().unwrap_or("").to_owned(),
            Some("row") => format!(
                "{} {}",
                line["label"].as_str().unwrap_or(""),
                line["value"].as_str().unwrap_or("")
            ),
            _ => String::new(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// The value of the row labelled `label`, so each fact is checked on its own row and not found anywhere on the page.
fn find_row<'a>(doc: &'a Value, label: &str) -> Option<&'a str> {
    doc["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .find(|line| line["type"] == "row" && line["label"] == label)
        .map(|line| line["value"].as_str().expect("row value"))
}

fn move_cash(shop: &mut Shop, drawer: i64, kind: &str, amount: &str, reason: &str) {
    shop.call(
        "cash_movement_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "session": drawer,
            "kind": kind,
            "amount": amount,
            "reason": reason,
        }),
    )
    .expect("cash_movement_create");
}

#[test]
fn a_second_drawer_cannot_be_opened_while_one_is_open() {
    let mut shop = Shop::new();
    shop.open_drawer("50.00");

    let (code, _details) = shop.call_err(
        "register_open",
        json!({"client_reference": Uuid::new_v4().to_string(), "opening_float": "10.00"}),
    );

    assert_eq!(code, "register_already_open");
}

#[test]
fn a_full_day_adds_up_and_closing_shows_the_difference() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let cake = shop.product("Cake", &[("Standard", "30.00")])[0];
    let drawer = shop.open_drawer("50.00");

    shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.sell(&[(cake, 1, "30.00")], "30.00", "card", None);
    let omar = shop.debt("Omar", "20.00")["debt"]["id"]
        .as_i64()
        .expect("debt id");
    shop.receive(omar, "20.00", "cash");
    move_cash(&mut shop, drawer, "cash_in", "10.00", "More change");
    move_cash(&mut shop, drawer, "cash_out", "5.00", "Buy sugar");

    let current = shop
        .call("register_current", json!({}))
        .expect("register_current");
    assert_eq!(current["summary"]["expected"], "175.00");
    assert_eq!(current["session"]["opened_by_username"], "owner");
    assert_eq!(current["session"]["closed_by_username"], json!(null));

    let closed = shop
        .call(
            "register_close",
            json!({"id": drawer, "counted_total": "170.00"}),
        )
        .expect("register_close");
    assert_eq!(closed["session"]["status"], "closed");
    assert_eq!(closed["summary"]["expected"], "175.00");
    assert_eq!(closed["summary"]["counted"], "170.00");
    assert_eq!(closed["summary"]["difference"], "-5.00");
    assert_eq!(closed["session"]["opened_by_username"], "owner");
    assert_eq!(closed["session"]["closed_by_username"], "owner");
    let history = shop
        .call("register_sessions", json!({}))
        .expect("register_sessions");
    assert_eq!(history[0]["closed_by_username"], "owner");
}

#[test]
fn reopening_the_shop_preserves_the_cash_movement_and_the_exact_closeout() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("25.00");
    let paid_out = json!({
        "client_reference": Uuid::new_v4().to_string(),
        "session": drawer,
        "kind": "cash_out",
        "amount": "4.75",
        "reason": "أكياس ورقية",
    });
    let movement = shop.call("cash_movement_create", paid_out).unwrap();
    assert_eq!(movement["duplicate"], false);
    assert_eq!(movement["movement"]["amount"], "4.75");
    assert_eq!(movement["movement"]["reason"], "أكياس ورقية");
    let count = json!({"id": drawer, "counted_total": "20.00", "note": "Evening count"});
    let closeout = shop.call("register_close", count.clone()).unwrap();
    assert_eq!(closeout["duplicate"], false);
    assert_eq!(
        closeout["summary"],
        json!({
            "opening": "25.00", "sales_cash_total": "0.00", "sales_cash_count": 0,
            "debt_cash_total": "0.00", "debt_cash_count": 0, "cash_in_total": "0.00",
            "cash_out_total": "4.75", "expected": "20.25", "counted": "20.00",
            "difference": "-0.25"
        })
    );

    let nothing_open = json!({"session": null, "summary": null, "last_counted_total": "20.00"});
    assert_eq!(
        shop.call("register_current", json!({})).unwrap(),
        nothing_open
    );

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("register_current", json!({})).unwrap(),
        nothing_open
    );
    assert_eq!(
        shop.call("register_movements", json!({})).unwrap(),
        json!([movement["movement"]])
    );
    assert_eq!(closeout["session"]["closing_count"], "20.00");
    assert_eq!(closeout["session"]["expected_total"], "20.25");
    assert_eq!(closeout["session"]["difference"], "-0.25");
    assert_eq!(closeout["session"]["closing_note"], "Evening count");
    let mut expected_replay = closeout.clone();
    expected_replay["duplicate"] = json!(true);
    assert_eq!(shop.call("register_close", count).unwrap(), expected_replay);
    assert_eq!(
        shop.call_err(
            "register_close",
            json!({"id": drawer, "counted_total": "20.25"})
        )
        .0,
        "register_closed"
    );
    assert_eq!(
        shop.call("register_sessions", json!({})).unwrap(),
        json!([closeout["session"]])
    );
    assert_eq!(
        shop.call("register_movements", json!({"session": drawer}))
            .unwrap(),
        json!([movement["movement"]])
    );

    let closeout_document = shop
        .document(json!({"kind": "closeout", "id": drawer}))
        .unwrap();
    for (label, amount) in [
        ("المفروض أن يكون في الصندوق", "\u{200F}\u{2066}20.25\u{2069} ل.س"),
        ("المعدود", "\u{200F}\u{2066}20.00\u{2069} ل.س"),
        ("الفرق", "\u{200F}\u{2066}-0.25\u{2069} ل.س"),
    ] {
        assert_eq!(find_row(&closeout_document, label), Some(amount), "{label}");
    }
}

#[test]
fn a_full_shift_with_every_way_of_paying_closes_to_the_same_money_the_report_shows() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-11-22T06:00:00.000000Z"); // 09:00 in the shop
    let bread = shop.product("خبز", &[("ربطة", "2.50")])[0];
    let milk = shop.product("حليب", &[("علبة", "7.25")])[0];
    let oil = shop.product("زيت", &[("ليتر", "40.00")])[0];
    shop.add_cashier("sara");
    shop.login("sara", "password2");
    let drawer = shop.open_drawer("100.00");

    shop.freeze_clock("2026-11-22T07:00:00.000000Z");
    let first = shop.sell_cash(&[(bread, 3, "2.50")], "7.50", "10.00");
    assert_eq!(first["sale"]["total"], "7.50");
    assert_eq!(first["sale"]["change"], "2.50");
    shop.sell(&[(milk, 2, "7.25")], "14.50", "card", None);
    shop.sell(&[(oil, 1, "40.00")], "40.00", "other", None);
    let owed = shop.sell(
        &[(oil, 1, "40.00"), (milk, 1, "7.25")],
        "20.00",
        "cash",
        Some("أحمد"),
    );
    assert_eq!(owed["sale"]["total"], "47.25");
    assert_eq!(owed["sale"]["remaining"], "27.25");
    let mistake = shop
        .call(
            "sale_create",
            sale_input(
                &Uuid::new_v4().to_string(),
                &[(oil, 1, "40.00")],
                "40.00",
                "cash",
                None,
            ),
        )
        .unwrap();
    assert_eq!(mistake["sale"]["order_number"], 5);
    shop.login(OWNER, OWNER_PASSWORD);
    shop.cancel(&json!(mistake["sale"]["id"])).unwrap();
    shop.login("sara", "password2");
    let debts = shop.rows("debts_list", json!({})).unwrap();
    let paid_back = shop.receive(debts[0]["id"].as_i64().unwrap(), "5.00", "cash");
    assert_eq!(paid_back["debt"]["remaining_balance"], "22.25");
    // Taking cash out is the owner's: sara can put cash in, but the owner takes the bags money out.
    shop.login(OWNER, OWNER_PASSWORD);
    move_cash(&mut shop, drawer, "cash_out", "3.00", "أكياس");
    shop.login("sara", "password2");

    let summary = json!({
        "opening": "100.00", "sales_cash_total": "67.50", "sales_cash_count": 3,
        "debt_cash_total": "5.00", "debt_cash_count": 1, "cash_in_total": "0.00",
        "cash_out_total": "43.00", "expected": "129.50", "counted": null, "difference": null
    });
    // A cashier always gets the blind form while the drawer is open; only the owner sees the running summary.
    let cashier_current = shop.call("register_current", json!({})).unwrap();
    assert_eq!(cashier_current["summary"], Value::Null);
    shop.login(OWNER, OWNER_PASSWORD);
    let current = shop.call("register_current", json!({})).unwrap();
    assert_eq!(current["summary"], summary);
    shop.login("sara", "password2");

    shop.freeze_clock("2026-11-22T15:00:00.000000Z"); // 18:00 in the shop
    let closed = shop
        .call(
            "register_close",
            json!({"id": drawer, "counted_total": "129.00"}),
        )
        .unwrap();
    let mut closed_summary = summary.clone();
    closed_summary["counted"] = json!("129.00");
    closed_summary["difference"] = json!("-0.50");
    assert_eq!(closed["summary"], closed_summary);
    assert_eq!(closed["session"]["closed_by_username"], "sara");

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    assert_eq!(
        shop.call("register_sessions", json!({})).unwrap(),
        json!([closed["session"]])
    );
    let movements = shop
        .call("register_movements", json!({"session": drawer}))
        .unwrap();
    let refunds: Vec<&Value> = movements
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "cash_out" && row["amount"] == "40.00")
        .collect();
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0]["reason"], "إلغاء البيع #5");

    // The cancelled 40.00 sale is no sale: it is not an order, not revenue, not paid, and its
    // refund is no return. The drawer still shows the cash that came in and went out (above), and
    // together they leave the drawer where the report's cash says (27.50 of sales and 5.00 collected).
    let report = shop.today_report();
    assert_eq!(
        report["summary"],
        json!({
            "total_sales": "109.25", "order_count": 4, "average_order": "27.31",
            "total_items_sold": 8, "total_paid": "87.00", "total_remaining": "22.25"
        })
    );
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "40.00"}));
    assert_eq!(report["net_sales"], "109.25");
    assert_eq!(report["returns"]["count"], 0);
    assert_eq!(report["returns"]["cash"], "0.00");
    assert_eq!(
        report["split"],
        json!({"cash": "27.50", "card": "14.50", "other": "40.00", "pay_later": "27.25"})
    );
    assert_eq!(
        report["collections"],
        json!({"sale_payments": "5.00", "debt_payments": "0.00", "total": "5.00"})
    );
    assert_eq!(report["manual_debts"], json!({"count": 0, "total": "0.00"}));

    let rows = |doc: &Value| -> Vec<(String, String)> {
        doc["lines"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|line| line["type"] == "row")
            .map(|line| {
                (
                    line["label"].as_str().unwrap().to_owned(),
                    line["value"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    };
    let expected = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(label, value)| ((*label).to_owned(), (*value).to_owned()))
            .collect()
    };
    let printed_report = shop
        .document(json!({"kind": "report", "preset": "today"}))
        .unwrap();
    assert_eq!(
        rows(&printed_report),
        expected(&[
            ("من", "22/11/2026"),
            ("إلى", "22/11/2026"),
            ("وقت الطباعة", "22/11/2026 18:00"),
            ("إجمالي المبيعات", "\u{200F}\u{2066}109.25\u{2069} ل.س"),
            ("عدد الطلبات", "4"),
            ("القطع المباعة", "8"),
            ("متوسط الطلب", "\u{200F}\u{2066}27.31\u{2069} ل.س"),
            ("نقدي", "\u{200F}\u{2066}27.50\u{2069} ل.س"),
            ("بطاقة", "\u{200F}\u{2066}14.50\u{2069} ل.س"),
            ("أخرى", "\u{200F}\u{2066}40.00\u{2069} ل.س"),
            ("دفع لاحقاً", "\u{200F}\u{2066}27.25\u{2069} ل.س"),
            ("المحصّل من الديون", "\u{200F}\u{2066}5.00\u{2069} ل.س"),
            ("المرتجعات والإلغاءات", "0"),
            ("قيمة المرتجعات", "\u{200F}\u{2066}0.00\u{2069} ل.س"),
            ("تخفيض الدين", "\u{200F}\u{2066}0.00\u{2069} ل.س"),
            ("المبالغ المستردة نقداً", "\u{200F}\u{2066}0.00\u{2069} ل.س"),
            ("المبالغ المستردة بالبطاقة", "\u{200F}\u{2066}0.00\u{2069} ل.س"),
            ("طلبات أُنشئت وأُلغيت في هذه الفترة", "1 (\u{200F}\u{2066}40.00\u{2069} ل.س)"),
            ("صافي المبيعات", "\u{200F}\u{2066}109.25\u{2069} ل.س"),
            ("ديون مضافة يدوياً", "0 (\u{200F}\u{2066}0.00\u{2069} ل.س)"),
            ("المبيعات", "4 (\u{200F}\u{2066}109.25\u{2069} ل.س)"),
            ("المقبوض نقداً", "\u{200F}\u{2066}32.50\u{2069} ل.س"),
            ("المقبوض بالبطاقة", "\u{200F}\u{2066}14.50\u{2069} ل.س"),
            ("حليب (علبة) × 3", "21.75"),
            ("خبز (ربطة) × 3", "7.50"),
            ("زيت (ليتر) × 2", "80.00"),
        ])
    );
    let closeout = shop
        .document(json!({"kind": "closeout", "id": drawer}))
        .unwrap();
    assert_eq!(
        rows(&closeout),
        expected(&[
            ("فُتحت", "22/11/2026 09:00"),
            ("فُتحت بواسطة", "sara"),
            ("أُغلقت", "22/11/2026 18:00"),
            ("أُغلقت بواسطة", "sara"),
            ("المبلغ الافتتاحي", "\u{200F}\u{2066}100.00\u{2069} ل.س"),
            ("مبيعات نقدية", "\u{200F}\u{2066}67.50\u{2069} ل.س"),
            ("تحصيل الديون نقداً", "\u{200F}\u{2066}5.00\u{2069} ل.س"),
            ("إدخال نقدي", "\u{200F}\u{2066}0.00\u{2069} ل.س"),
            ("إخراج نقدي", "\u{200F}\u{2066}43.00\u{2069} ل.س"),
            ("المفروض أن يكون في الصندوق", "\u{200F}\u{2066}129.50\u{2069} ل.س"),
            ("المعدود", "\u{200F}\u{2066}129.00\u{2069} ل.س"),
            ("الفرق", "\u{200F}\u{2066}-0.50\u{2069} ل.س"),
        ])
    );
}

#[test]
fn cash_in_can_reach_the_drawer_limit_replays_once_and_refuses_overflow() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("9999999999.98");
    let exact = json!({
        "client_reference": Uuid::new_v4().to_string(),
        "session": drawer, "kind": "cash_in", "amount": "0.01", "reason": "Change"
    });
    assert_eq!(
        shop.call("cash_movement_create", exact.clone()).unwrap()["duplicate"],
        false
    );
    assert_eq!(
        shop.call("cash_movement_create", exact).unwrap()["duplicate"],
        true
    );

    let overflow = shop
        .run(
            "cash_movement_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "session": drawer, "kind": "cash_in", "amount": "0.01", "reason": "Too much"
            }),
        )
        .unwrap_err();
    assert_eq!(overflow.code, "validation");
    assert!(overflow.fields.unwrap().contains_key("amount"));
    assert_eq!(
        shop.call("register_current", json!({})).unwrap()["summary"]["expected"],
        "9999999999.99"
    );

    let closed = shop
        .call(
            "register_close",
            json!({"id": drawer, "counted_total": "9999999999.99"}),
        )
        .unwrap();
    assert_eq!(closed["summary"]["difference"], "0.00");
}

#[test]
fn only_cash_movements_count_toward_the_drawer_totals() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "3.00")])[0];
    let drawer = shop.open_drawer("10.00");
    shop.sell(&[(tea, 1, "3.00")], "3.00", "cash", None);
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute(
            "INSERT INTO register_movements(session_id, kind, amount_cents, method, occurred_at)
             SELECT id, 'sale', 500, 'card', opened_at FROM register_sessions WHERE id=?1",
            [drawer],
        )
        .expect("insert an imported card movement");
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    let current = shop
        .call("register_current", json!({}))
        .expect("register_current");
    assert_eq!(current["summary"]["sales_cash_total"], "3.00");
    assert_eq!(current["summary"]["sales_cash_count"], 1);
    assert_eq!(current["summary"]["expected"], "13.00");
    let movements = shop
        .call("register_movements", json!({"session": drawer}))
        .expect("register_movements");
    assert_eq!(movements.as_array().expect("movements").len(), 2);

    let closed = shop
        .call(
            "register_close",
            json!({"id": drawer, "counted_total": "13.00"}),
        )
        .expect("register_close");
    assert_eq!(closed["summary"]["expected"], "13.00");
    assert_eq!(closed["summary"]["difference"], "0.00");
}

#[test]
fn the_next_open_compares_with_the_saved_count_and_the_close_stays_blind() {
    let mut shop = Shop::new();
    let first = shop
        .call(
            "register_open",
            json!({
                "opening_float": "25.00", "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .unwrap();
    assert_eq!(
        first["session"].get("opening_difference"),
        Some(&Value::Null)
    );
    let id = first["session"]["id"].as_i64().unwrap();
    let before = shop
        .call("register_current", json!({"blind": true}))
        .unwrap();
    assert_eq!(before["session"]["id"], id);
    assert_eq!(before["summary"], Value::Null);
    assert_eq!(before.get("last_counted_total"), Some(&Value::Null));

    let closed = shop
        .call(
            "register_close",
            json!({"id": id, "counted_total": "20.00"}),
        )
        .unwrap();
    assert_eq!(closed["summary"]["expected"], "25.00");
    assert_eq!(closed["summary"]["counted"], "20.00");
    assert_eq!(closed["summary"]["difference"], "-5.00");
    assert_eq!(
        shop.call("register_current", json!({"blind": true}))
            .unwrap()["last_counted_total"],
        "20.00"
    );

    shop.add_cashier("sara");
    shop.login("sara", "password2");
    let input = json!({"opening_float": "18.50", "client_reference": Uuid::new_v4().to_string()});
    let next = shop.call("register_open", input.clone()).unwrap();
    let id = next["session"]["id"].as_i64().unwrap();
    assert_eq!(next["session"]["opening_difference"], "-1.50");
    assert_eq!(next["session"]["opened_by_username"], "sara");
    let closed = shop
        .call(
            "register_close",
            json!({"id": id, "counted_total": "18.50"}),
        )
        .unwrap();
    assert_eq!(closed["session"]["opening_difference"], "-1.50");
    assert_eq!(closed["summary"]["expected"], "18.50");
    assert_eq!(
        shop.call("register_open", input).unwrap()["session"],
        next["session"]
    );

    shop.login(OWNER, OWNER_PASSWORD);
    let audits = shop.rows("audit_list", json!({})).unwrap();
    let opening = audits
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| {
            entry["entity_type"] == "register_session"
                && entry["entity_id"] == id
                && entry["action"] == "create"
        })
        .unwrap();
    let details: Value = serde_json::from_str(opening["details"].as_str().unwrap()).unwrap();
    assert_eq!(details["opening_difference"], "-1.50");
    assert_eq!(opening["username"], "sara");
    let closeout = shop
        .document(json!({"kind": "closeout", "id": id}))
        .unwrap();
    assert_eq!(
        find_row(&closeout, "الفرق الافتتاحي"),
        Some("\u{200F}\u{2066}-1.50\u{2069} ل.س")
    );
    assert_eq!(find_row(&closeout, "فُتحت بواسطة"), Some("sara"));

    // docs/level-understanding.md — "Count the drawer" & ESSENTIALS-PLAN.md Phase 1 "Blind close":
    // an opening above the last count is recorded as a positive difference, an exact match as
    // "0.00", and an open drawer never shows the expected cash.
    let third = shop
        .call(
            "register_open",
            json!({"opening_float": "20.00", "client_reference": Uuid::new_v4().to_string()}),
        )
        .unwrap();
    assert_eq!(third["session"]["opening_difference"], "1.50");
    let third_id = third["session"]["id"].as_i64().unwrap();
    let blind = shop
        .call("register_current", json!({"blind": true}))
        .unwrap();
    assert_eq!(blind["session"]["id"], third_id);
    assert_eq!(blind["summary"], Value::Null);
    assert_eq!(blind["last_counted_total"], "18.50");
    shop.call(
        "register_close",
        json!({"id": third_id, "counted_total": "20.00"}),
    )
    .unwrap();
    let fourth = shop
        .call(
            "register_open",
            json!({"opening_float": "20.00", "client_reference": Uuid::new_v4().to_string()}),
        )
        .unwrap();
    assert_eq!(fourth["session"]["opening_difference"], "0.00");

    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);
    let blind_after = shop
        .call("register_current", json!({"blind": true}))
        .unwrap();
    assert_eq!(blind_after["summary"], Value::Null);
    assert_eq!(blind_after["session"]["opening_difference"], "0.00");
    assert_eq!(blind_after["last_counted_total"], "20.00");
}

#[test]
fn a_payout_cannot_exceed_expected_cash_and_an_exact_payout_replays_once() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("10.00");
    move_cash(&mut shop, drawer, "cash_in", "2.00", "Change");
    let mut payout = json!({
        "client_reference": Uuid::new_v4().to_string(), "session": drawer,
        "kind": "cash_out", "amount": "12.01", "reason": "Supplies",
    });
    assert_eq!(
        shop.call_err("cash_movement_create", payout.clone()).0,
        "insufficient_drawer_cash"
    );
    payout["amount"] = json!("12.00");
    assert_eq!(
        shop.call("cash_movement_create", payout.clone()).unwrap()["duplicate"],
        false
    );
    assert_eq!(
        shop.call("cash_movement_create", payout).unwrap()["duplicate"],
        true
    );
    let closed = shop
        .call(
            "register_close",
            json!({"id": drawer, "counted_total": "0.00"}),
        )
        .unwrap();
    assert_eq!(closed["summary"]["expected"], "0.00");
    assert_eq!(closed["summary"]["cash_out_total"], "12.00");
}

#[test]
fn cash_movements_require_an_open_drawer_positive_amount_and_reason() {
    let mut shop = Shop::new();
    let first = shop.open_drawer("10.00");
    for (amount, reason) in [("5.00", "   "), ("0.00", "Change")] {
        assert_eq!(
            shop.call_err(
                "cash_movement_create",
                json!({
                    "client_reference": Uuid::new_v4().to_string(),
                    "session": first, "kind": "cash_in", "amount": amount, "reason": reason,
                })
            )
            .0,
            "validation"
        );
    }
    assert_eq!(
        shop.call_err(
            "cash_movement_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "session": 9999, "kind": "cash_in", "amount": "1.00", "reason": "Change",
            })
        )
        .0,
        "not_found"
    );
    shop.call(
        "register_close",
        json!({"id": first, "counted_total": "10.00"}),
    )
    .unwrap();
    assert_eq!(
        shop.call_err(
            "cash_movement_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "session": first, "kind": "cash_in", "amount": "1.00", "reason": "Late",
            })
        )
        .0,
        "register_required"
    );
    shop.open_drawer("10.00");
    assert_eq!(
        shop.call_err(
            "cash_movement_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "session": first, "kind": "cash_in", "amount": "1.00", "reason": "Old shift",
            })
        )
        .0,
        "register_closed"
    );
    assert_eq!(
        shop.call_err(
            "register_close",
            json!({"id": 9999, "counted_total": "0.00"})
        )
        .0,
        "not_found"
    );
}

fn reasons_of(shop: &mut Shop, drawer: i64, kind: &str) -> Vec<String> {
    let movements = shop
        .call("register_movements", json!({"session": drawer}))
        .expect("register_movements");
    movements
        .as_array()
        .expect("a list of movements")
        .iter()
        .filter(|movement| movement["kind"] == kind)
        .map(|movement| movement["reason"].as_str().expect("a reason").to_owned())
        .collect()
}

fn exercise_automatic_reasons(shop: &mut Shop, customer: &str) -> i64 {
    let tea = shop.product("Tea", &[("Standard", "10.00")])[0];
    let drawer = shop.open_drawer("500.00");
    let first = shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    let second = shop.sell(&[(tea, 2, "10.00")], "20.00", "cash", None);
    shop.cancel(&first["sale"]["id"]).expect("sale_cancel");
    shop.call(
        "sale_return",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "id": second["sale"]["id"],
            "lines": [{"item_id": second["sale"]["items"][0]["id"], "quantity": 1}],
            "reason": "Damaged",
        }),
    )
    .expect("sale_return");
    let debt = shop.debt(customer, "50.00")["debt"]["id"]
        .as_i64()
        .expect("debt id");
    shop.receive(debt, "10.00", "cash");
    drawer
}

#[test]
fn an_arabic_shop_writes_drawer_reasons_in_arabic() {
    let mut shop = Shop::new();
    let drawer = exercise_automatic_reasons(&mut shop, "أحمد");

    assert_eq!(
        reasons_of(&mut shop, drawer, "cash_out"),
        ["مرتجع من البيع #2", "إلغاء البيع #1"]
    );
    assert_eq!(
        reasons_of(&mut shop, drawer, "debt_payment"),
        ["تحصيل دين: أحمد"]
    );
}

#[test]
fn an_english_shop_writes_drawer_reasons_in_english() {
    let mut shop = Shop::new();
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("settings_save");
    let drawer = exercise_automatic_reasons(&mut shop, "Ahmad");

    assert_eq!(
        reasons_of(&mut shop, drawer, "cash_out"),
        ["Returned items from sale #2", "Cancelled sale #1"]
    );
    assert_eq!(
        reasons_of(&mut shop, drawer, "debt_payment"),
        ["Debt collection: Ahmad"]
    );
}

// docs/level-understanding.md — "A shop day at a glance" & "What the app always does"
#[test]
fn full_shop_day_reconciles_sales_debts_returns_cancel_payouts_and_reversals_across_restart() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T08:00:00.000000Z");

    shop.add_cashier("nadia");
    let coffee = shop.product("Coffee", &[("Small", "1.35"), ("Large", "2.65")]);
    let pastry = shop.product("Pastry", &[("Regular", "3.17")])[0];
    let water = shop.product("Water", &[("Bottle", "0.85")])[0];

    // Morning: cashier Nadia logs in and opens the drawer.
    shop.login("nadia", "password2");
    let opened = shop
        .call(
            "register_open",
            json!({"client_reference": Uuid::new_v4().to_string(), "opening_float": "50.00"}),
        )
        .expect("open drawer");
    assert_eq!(opened["session"]["opening_difference"], Value::Null);
    let drawer_id = opened["session"]["id"].as_i64().unwrap();

    let tariq = shop
        .call(
            "customer_create",
            json!({"name": "Tariq", "phone": "079100200"}),
        )
        .expect("create customer");
    let tariq_id = tariq["id"].as_i64().unwrap();

    // Sale 1: cash with change -> 3*1.35 + 1*3.17 = 7.22, received 10.00, change 2.78.
    let sale1 = shop.sell_cash(&[(coffee[0], 3, "1.35"), (pastry, 1, "3.17")], "7.22", "10.00");
    assert_eq!(sale1["sale"]["total"], "7.22");
    assert_eq!(sale1["sale"]["change"], "2.78");
    let s1_coffee_item = sale1["sale"]["items"][0]["id"].as_i64().unwrap();

    // Sale 2: card -> 2*2.65 + 1*0.85 = 6.15.
    let sale2 = shop.sell(&[(coffee[1], 2, "2.65"), (water, 1, "0.85")], "6.15", "card", None);
    assert_eq!(sale2["sale"]["total"], "6.15");

    // Sale 3: full pay-later -> 4*3.17 = 12.68.
    let sale3 = shop
        .call(
            "sale_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "lines": [{"variant": pastry, "quantity": 4, "expected_unit_price": "3.17"}],
                "method": "cash",
                "amount_paid": "0.00",
                "customer_id": tariq_id,
            }),
        )
        .expect("sale 3");
    assert_eq!(sale3["sale"]["total"], "12.68");
    assert_eq!(sale3["sale"]["remaining"], "12.68");

    // Sale 4: part cash + pay-later -> 2*2.65 + 2*0.85 = 7.00, paid 2.50 cash (received 5.00), debt 4.50.
    let sale4 = shop
        .call(
            "sale_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "lines": [
                    {"variant": coffee[1], "quantity": 2, "expected_unit_price": "2.65"},
                    {"variant": water, "quantity": 2, "expected_unit_price": "0.85"},
                ],
                "method": "cash",
                "amount_paid": "2.50",
                "cash_received": "5.00",
                "customer_id": tariq_id,
            }),
        )
        .expect("sale 4");
    assert_eq!(sale4["sale"]["total"], "7.00");
    assert_eq!(sale4["sale"]["change"], "2.50");
    assert_eq!(sale4["sale"]["remaining"], "4.50");
    let s4_coffee_item = sale4["sale"]["items"][0]["id"].as_i64().unwrap();
    let s4_water_item = sale4["sale"]["items"][1]["id"].as_i64().unwrap();

    // Sale 5: part card + pay-later -> 1*1.35 + 1*3.17 = 4.52, paid 1.52 card, debt 3.00.
    let sale5 = shop
        .call(
            "sale_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "lines": [
                    {"variant": coffee[0], "quantity": 1, "expected_unit_price": "1.35"},
                    {"variant": pastry, "quantity": 1, "expected_unit_price": "3.17"},
                ],
                "method": "card",
                "amount_paid": "1.52",
                "customer_id": tariq_id,
            }),
        )
        .expect("sale 5");
    assert_eq!(sale5["sale"]["total"], "4.52");
    assert_eq!(sale5["sale"]["remaining"], "3.00");

    // Cash movements during the shift.
    shop.call(
        "cash_movement_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "session": drawer_id,
            "kind": "cash_in",
            "amount": "20.00",
            "reason": "Extra coins",
        }),
    )
    .expect("cash in");
    // Only the owner takes cash out of the drawer.
    shop.login(OWNER, OWNER_PASSWORD);
    shop.call(
        "cash_movement_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "session": drawer_id,
            "kind": "cash_out",
            "amount": "15.50",
            "reason": "Bought milk",
        }),
    )
    .expect("cash out");

    // Owner adds a manual debt for Tariq.
    let manual_debt = shop
        .call(
            "debt_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "customer_id": tariq_id,
                "original_amount": "10.00",
                "notes": "Borrowed cash",
            }),
        )
        .expect("manual debt");
    let manual_debt_id = manual_debt["debt"]["id"].as_i64().unwrap();

    // Locate Tariq's sale-linked debts.
    let debts = shop.rows("debts_list", json!({})).expect("debts_list");
    let debt_for_sale = |sale_id: i64| -> i64 {
        debts
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["sale"].as_i64() == Some(sale_id))
            .expect("sale debt")["id"]
            .as_i64()
            .unwrap()
    };
    let s3_debt_id = debt_for_sale(sale3["sale"]["id"].as_i64().unwrap());
    let s4_debt_id = debt_for_sale(sale4["sale"]["id"].as_i64().unwrap());

    // Nadia collects three debt payments from Tariq.
    shop.login("nadia", "password2");
    shop.receive(s3_debt_id, "4.00", "cash");
    shop.receive(s4_debt_id, "2.00", "card");
    let manual_payment = shop.receive(manual_debt_id, "3.00", "cash");
    let manual_payment_id = manual_payment["payment"]["id"].as_i64().unwrap();

    // Owner performs a cash return, a mixed debt+cash+card return, a card cancel, and a cash reversal.
    shop.login(OWNER, OWNER_PASSWORD);
    let ret1 = shop
        .call(
            "sale_return",
            json!({
                "id": sale1["sale"]["id"],
                "lines": [{"item_id": s1_coffee_item, "quantity": 1}],
                "reason": "Spilled",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("return 1");
    assert_eq!(ret1["return_entry"]["total"], "1.35");
    assert_eq!(ret1["return_entry"]["refund_cash"], "1.35");
    assert_eq!(ret1["return_entry"]["refund_card"], "0.00");

    // Sale 4 has 2.50 unpaid debt remaining; returning 2.65 + 0.85 = 3.50 clears 2.50 debt,
    // leaving 1.00 refund split 0.40 cash + 0.60 card.
    let ret2 = shop
        .call(
            "sale_return",
            json!({
                "id": sale4["sale"]["id"],
                "lines": [
                    {"item_id": s4_coffee_item, "quantity": 1},
                    {"item_id": s4_water_item, "quantity": 1},
                ],
                "refund_cash": "0.40",
                "reason": "Damaged",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("return 2");
    assert_eq!(ret2["return_entry"]["total"], "3.50");
    assert_eq!(ret2["return_entry"]["debt_reduced"], "2.50");
    assert_eq!(ret2["return_entry"]["refund_cash"], "0.40");
    assert_eq!(ret2["return_entry"]["refund_card"], "0.60");

    // Cancel card Sale 2 (6.15): card refund only, drawer untouched.
    let cancelled = shop
        .call(
            "sale_cancel",
            json!({
                "id": sale2["sale"]["id"],
                "reason": "Double charge",
                "client_reference": Uuid::new_v4().to_string(),
            }),
        )
        .expect("cancel sale 2");
    assert_eq!(cancelled["return_entry"]["total"], "6.15");
    assert_eq!(cancelled["return_entry"]["refund_card"], "6.15");
    assert_eq!(cancelled["return_entry"]["refund_cash"], "0.00");

    // Reverse Nadia's 3.00 cash payment on the manual debt.
    shop.run(
        "debt_payment_reverse",
        json!({
            "id": manual_payment_id,
            "reason": "Wrong account",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .unwrap_or_else(|e| panic!("reverse manual cash payment failed: {e:?}"));

    // Evening: Nadia counts 65.00 and closes the drawer.
    // Expected = 50.00 + (7.22 + 2.50) + (4.00 + 3.00) + 20.00 - (15.50 + 1.35 + 0.40 + 3.00) = 66.47.
    shop.login("nadia", "password2");
    let closed = shop
        .call(
            "register_close",
            json!({"id": drawer_id, "counted_total": "65.00", "note": "Evening count"}),
        )
        .expect("close drawer");
    assert_eq!(closed["summary"]["opening"], "50.00");
    assert_eq!(closed["summary"]["sales_cash_total"], "9.72");
    assert_eq!(closed["summary"]["sales_cash_count"], 2);
    assert_eq!(closed["summary"]["debt_cash_total"], "7.00");
    assert_eq!(closed["summary"]["debt_cash_count"], 2);
    assert_eq!(closed["summary"]["cash_in_total"], "20.00");
    assert_eq!(closed["summary"]["cash_out_total"], "20.25");
    assert_eq!(closed["summary"]["expected"], "66.47");
    assert_eq!(closed["summary"]["counted"], "65.00");
    assert_eq!(closed["summary"]["difference"], "-1.47");

    // Restart the app and verify every report figure, drawer total, and customer balance survives.
    shop.restart();
    shop.login(OWNER, OWNER_PASSWORD);

    let report = shop.today_report();
    // Sale 2 was cancelled, so it is no sale: 4 orders and 31.42 of revenue, and the
    // cancelled one is counted on its own. Items sold are net of the returned ones: 14 - 3.
    assert_eq!(report["summary"]["order_count"], 4);
    assert_eq!(report["summary"]["total_sales"], "31.42");
    assert_eq!(report["summary"]["average_order"], "7.86");
    assert_eq!(report["summary"]["total_items_sold"], 11);
    assert_eq!(report["split"]["cash"], "9.72");
    assert_eq!(report["split"]["card"], "1.52");
    assert_eq!(report["split"]["other"], "0.00");
    assert_eq!(report["split"]["pay_later"], "20.18");
    assert_eq!(report["collections"]["sale_payments"], "6.00");
    assert_eq!(report["collections"]["debt_payments"], "0.00");
    assert_eq!(report["collections"]["total"], "6.00");
    // The cancel's refund is not a return: only the two real returns are counted.
    assert_eq!(report["returns"]["count"], 2);
    assert_eq!(report["returns"]["total"], "4.85");
    assert_eq!(report["returns"]["debt_reduced"], "2.50");
    assert_eq!(report["returns"]["cash"], "1.75");
    assert_eq!(report["returns"]["card"], "0.60");
    assert_eq!(report["cancelled"]["count"], 1);
    assert_eq!(report["cancelled"]["total"], "6.15");
    assert_eq!(report["net_sales"], "26.57");
    assert_eq!(report["manual_debts"]["count"], 1);
    assert_eq!(report["manual_debts"]["total"], "10.00");

    // Best sellers by net quantity: Pastry 6 (19.02), Coffee Small 3 (4.05), Coffee Large 1 (2.65), Water 1 (0.85).
    let best = report["best_sellers"].as_array().unwrap();
    assert_eq!(best.len(), 4);
    assert_eq!(best[0]["product_name"], "Pastry");
    assert_eq!(best[0]["quantity_sold"], 6);
    assert_eq!(best[0]["revenue"], "19.02");
    assert_eq!(best[1]["product_name"], "Coffee");
    assert_eq!(best[1]["variant_name"], "Small");
    assert_eq!(best[1]["quantity_sold"], 3);
    assert_eq!(best[1]["revenue"], "4.05");

    // Per-cashier breakdown: Nadia sold and collected; owner handled returns and cancellations.
    let by_cashier = report["by_cashier"].as_array().unwrap();
    let nadia_row = find_by_str(by_cashier, "username", "nadia");
    assert_eq!(nadia_row["order_count"], 4);
    assert_eq!(nadia_row["total_sales"], "31.42");
    assert_eq!(nadia_row["return_count"], 0);
    assert_eq!(nadia_row["returns_total"], "0.00");
    assert_eq!(nadia_row["cash_taken"], "13.72");
    assert_eq!(nadia_row["card_taken"], "3.52");
    assert_eq!(nadia_row["cash_refunded"], "0.00");
    assert_eq!(nadia_row["card_refunded"], "0.00");

    let owner_row = find_by_str(by_cashier, "username", OWNER);
    assert_eq!(owner_row["order_count"], 0);
    assert_eq!(owner_row["total_sales"], "0.00");
    assert_eq!(owner_row["return_count"], 2);
    assert_eq!(owner_row["returns_total"], "4.85");
    assert_eq!(owner_row["cash_taken"], "0.00");
    assert_eq!(owner_row["card_taken"], "0.00");
    assert_eq!(owner_row["cash_refunded"], "1.75");
    assert_eq!(owner_row["card_refunded"], "0.60");

    // Tariq's balance: 8.68 (sale 3) + 0.00 (sale 4) + 3.00 (sale 5) + 10.00 (manual) = 21.68.
    let ledger = shop
        .call("customer_ledger", json!({"customer_id": tariq_id}))
        .expect("tariq ledger");
    assert_eq!(ledger["total_remaining"], "21.68");

    let sessions = shop.call("register_sessions", json!({})).expect("sessions");
    assert_eq!(sessions[0]["expected_total"], "66.47");
    assert_eq!(sessions[0]["closing_count"], "65.00");
    assert_eq!(sessions[0]["difference"], "-1.47");
}

// docs/level-understanding.md — "Count the drawer" & ESSENTIALS-PLAN.md Phase 6 "Reports by cashier and by shift"
#[test]
fn two_shifts_in_one_day_track_opening_difference_and_isolate_shift_reports() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T07:00:00.000000Z");
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("english");

    shop.add_cashier("ami");
    shop.add_cashier("basel");
    let item = shop.product("Sandwich", &[("Regular", "5.00")])[0];

    // Morning shift by ami: float 100, cash sale 25, close counted 120 (diff -5).
    shop.login("ami", "password2");
    let shift1 = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-15T08:30:00.000000Z");
    shop.sell(&[(item, 5, "5.00")], "25.00", "cash", None);
    shop.freeze_clock("2026-06-15T11:00:00.000000Z");
    let close1 = shop
        .call("register_close", json!({"id": shift1, "counted_total": "120.00"}))
        .expect("close shift 1");
    assert_eq!(close1["summary"]["expected"], "125.00");
    assert_eq!(close1["summary"]["difference"], "-5.00");

    // Between shifts, register_current reports the last close count of 120.00.
    shop.login("basel", "password2");
    let between = shop.call("register_current", json!({})).expect("between shifts");
    assert_eq!(between["session"], Value::Null);
    assert_eq!(between["summary"], Value::Null);
    assert_eq!(between["last_counted_total"], "120.00");

    // Evening shift by basel: opens with 118.00 -> opening difference -2.00.
    shop.freeze_clock("2026-06-15T12:00:00.000000Z");
    let open2 = shop
        .call(
            "register_open",
            json!({"client_reference": Uuid::new_v4().to_string(), "opening_float": "118.00"}),
        )
        .expect("open shift 2");
    assert_eq!(open2["session"]["opening_difference"], "-2.00");
    let shift2 = open2["session"]["id"].as_i64().unwrap();

    shop.freeze_clock("2026-06-15T13:00:00.000000Z");
    shop.sell(&[(item, 3, "5.00")], "15.00", "card", None);
    shop.sell(&[(item, 2, "5.00")], "10.00", "cash", None);
    shop.freeze_clock("2026-06-15T17:00:00.000000Z");
    let close2 = shop
        .call("register_close", json!({"id": shift2, "counted_total": "128.00"}))
        .expect("close shift 2");
    assert_eq!(close2["summary"]["expected"], "128.00");
    assert_eq!(close2["summary"]["difference"], "0.00");

    // Close-out receipt for shift 2 shows the -2.00 opening difference and basel's name.
    let closeout = shop
        .document(json!({"kind": "closeout", "id": shift2}))
        .expect("shift 2 closeout");
    let text = doc_text(&closeout);
    assert_eq!(find_row(&closeout, "Opening difference"), Some("-2.00 SYP"), "{text}");
    // basel both opened and closed this drawer, so "basel" alone would match either row.
    assert_eq!(find_row(&closeout, "Opened by"), Some("basel"), "{text}");
    assert_eq!(find_row(&closeout, "Closed by"), Some("basel"), "{text}");

    // Owner checks shift-isolated reports and audit log.
    shop.login(OWNER, OWNER_PASSWORD);
    let r_shift1 = shop
        .call("sales_report", json!({"shift_id": shift1}))
        .expect("shift 1 report");
    assert_eq!(r_shift1["summary"]["order_count"], 1);
    assert_eq!(r_shift1["summary"]["total_sales"], "25.00");
    assert_eq!(r_shift1["split"]["cash"], "25.00");
    assert_eq!(r_shift1["split"]["card"], "0.00");
    assert_eq!(r_shift1["shift"]["id"], shift1);

    let r_shift2 = shop
        .call("sales_report", json!({"shift_id": shift2}))
        .expect("shift 2 report");
    assert_eq!(r_shift2["summary"]["order_count"], 2);
    assert_eq!(r_shift2["summary"]["total_sales"], "25.00");
    assert_eq!(r_shift2["split"]["cash"], "10.00");
    assert_eq!(r_shift2["split"]["card"], "15.00");
    assert_eq!(r_shift2["shift"]["id"], shift2);

    let r_today = shop.today_report();
    assert_eq!(r_today["summary"]["order_count"], 3);
    assert_eq!(r_today["summary"]["total_sales"], "50.00");

    // Combining shift_id with a period is refused; unknown shift or cashier is not_found.
    assert_eq!(
        shop.call_err("sales_report", json!({"shift_id": shift1, "preset": "today"})).0,
        "validation"
    );
    assert_eq!(
        shop.call_err("sales_report", json!({"shift_id": 999999})).0,
        "not_found"
    );
    assert_eq!(
        shop.call_err("sales_report", json!({"cashier_id": 999999})).0,
        "not_found"
    );

    // Audit log recorded basel's opening difference.
    let audit = shop.rows("audit_list", json!({})).expect("audit");
    assert!(
        audit.as_array().unwrap().iter().any(|entry| {
            entry["username"].as_str() == Some("basel")
                && entry["details"].as_str().unwrap_or("").contains("-2.00")
        }),
        "expected audit entry for basel's -2.00 opening difference"
    );
}

// docs/level-understanding.md — "Count the drawer" (payouts capped at cash only, close idempotency, closed drawer rejects movements)
#[test]
fn drawer_payout_ignores_card_sales_honors_refunds_and_closed_drawer_replays_identical_close_only() {
    let mut shop = Shop::new();
    let item = shop.product("Coffee", &[("Cup", "10.00")])[0];

    let d1 = shop.open_drawer("0.00");
    // A 20.00 card sale does NOT add cash to the drawer -> any cash_out is refused.
    shop.sell(&[(item, 2, "10.00")], "20.00", "card", None);
    assert_eq!(
        shop.call_err(
            "cash_movement_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "session": d1,
                "kind": "cash_out",
                "amount": "1.00",
                "reason": "Supplies",
            })
        )
        .0,
        "insufficient_drawer_cash"
    );

    // 10.00 cash sale minus 6.00 cash return leaves 4.00 expected cash.
    let soda = shop.product("Soda", &[("Can", "2.00")])[0];
    let cash_sale = shop.sell(&[(soda, 5, "2.00")], "10.00", "cash", None);
    let soda_item = cash_sale["sale"]["items"][0]["id"].as_i64().unwrap();
    shop.call(
        "sale_return",
        json!({
            "id": cash_sale["sale"]["id"],
            "lines": [{"item_id": soda_item, "quantity": 3}],
            "reason": "Warm cans",
            "client_reference": Uuid::new_v4().to_string(),
        }),
    )
    .expect("refund 6.00");

    assert_eq!(
        shop.call_err(
            "cash_movement_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "session": d1,
                "kind": "cash_out",
                "amount": "4.01",
                "reason": "Over limit",
            })
        )
        .0,
        "insufficient_drawer_cash"
    );
    shop.call(
        "cash_movement_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "session": d1,
            "kind": "cash_out",
            "amount": "4.00",
            "reason": "Exact payout",
        }),
    )
    .expect("exact 4.00 payout");

    // Close drawer with 0.00; identical retry replays as duplicate, different count returns register_closed.
    let close1 = shop
        .call("register_close", json!({"id": d1, "counted_total": "0.00", "note": "All clear"}))
        .expect("close d1");
    assert_eq!(close1["duplicate"], false);
    assert_eq!(close1["summary"]["expected"], "0.00");

    let close_replay = shop
        .call("register_close", json!({"id": d1, "counted_total": "0.00", "note": "All clear"}))
        .expect("replay close");
    assert_eq!(close_replay["duplicate"], true);

    assert_eq!(
        shop.call_err(
            "register_close",
            json!({"id": d1, "counted_total": "5.00", "note": "All clear"})
        )
        .0,
        "register_closed"
    );
}

// What the close-out document says about who opened and who closed the drawer.
#[test]
fn the_closeout_names_who_opened_and_who_closed_the_drawer_and_has_no_closer_while_it_is_open() {
    let mut shop = Shop::new();
    shop.call("settings_save", json!({"values": {"language": "en"}}))
        .expect("en");
    shop.add_cashier("sara");

    let s1 = shop.open_drawer("30.00");
    shop.login("sara", "password2");
    shop.call("register_close", json!({"id": s1, "counted_total": "30.00"}))
        .expect("sara closes drawer");

    let closed = shop
        .document(json!({"kind": "closeout", "id": s1}))
        .expect("the closed drawer's close-out");
    let text = doc_text(&closed);
    assert_eq!(find_row(&closed, "Opened by"), Some(OWNER), "{text}");
    assert_eq!(find_row(&closed, "Closed by"), Some("sara"), "{text}");

    let s2 = shop.open_drawer("30.00");
    assert_eq!(
        shop.call_err("document_image", json!({"kind": "closeout", "id": s2}))
            .0,
        "forbidden"
    );
    shop.login(OWNER, OWNER_PASSWORD);
    let open = shop
        .document(json!({"kind": "closeout", "id": s2}))
        .expect("the open drawer's close-out");
    let text = doc_text(&open);
    assert_eq!(find_row(&open, "Opened by"), Some("sara"), "{text}");
    assert_eq!(find_row(&open, "Closed by"), None, "{text}");

    // A closer who is no longer a user reads as a dash.
    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open the test shop");
    database
        .execute("UPDATE register_sessions SET closed_by = NULL WHERE id = ?1", [s1])
        .expect("forget who closed the drawer");
    database.close().expect("close the test shop");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);
    let closed = shop
        .document(json!({"kind": "closeout", "id": s1}))
        .expect("the close-out of a drawer closed by nobody we know");
    assert_eq!(find_row(&closed, "Closed by"), Some("-"));
}

#[test]
fn the_closeout_prints_each_typed_header_and_footer_line_on_its_own_line() {
    let mut shop = Shop::new();
    shop.call(
        "settings_save",
        json!({"values": {
            "language": "en",
            "receipt_header": "12 Market Street\n  Tel 0999 111 222  \n\n",
            "receipt_footer": "Returns accepted within seven days with the receipt\nThank you for your visit",
        }}),
    )
    .expect("a header and a footer with several lines");
    let drawer = shop.open_drawer("30.00");
    shop.call("register_close", json!({"id": drawer, "counted_total": "30.00"}))
        .expect("close");

    let closeout = shop
        .document(json!({"kind": "closeout", "id": drawer}))
        .expect("the close-out document");
    let texts: Vec<&str> = closeout["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .filter(|line| line["type"] == "text")
        .map(|line| line["text"].as_str().expect("text"))
        .collect();
    // Each typed line stands alone and trimmed, the empty ones are dropped, and the header sits
    // under the shop name and the footer ends the document.
    assert_eq!(
        texts[..3],
        ["Test", "12 Market Street", "Tel 0999 111 222"],
        "{texts:?}"
    );
    assert_eq!(
        texts[texts.len() - 2..],
        [
            "Returns accepted within seven days with the receipt",
            "Thank you for your visit"
        ],
        "{texts:?}"
    );
}

// ---------------------------------------------------------------- blind drawer enforcement (10.4)

#[test]
fn register_current_always_hides_summary_from_a_cashier_even_with_blind_false() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "4.00")])[0];
    shop.add_cashier("sara");
    let drawer = shop.open_drawer("50.00");
    shop.sell(&[(tea, 2, "4.00")], "8.00", "cash", None);

    // Owner with blind:false gets the running summary.
    let owner_view = shop
        .call("register_current", json!({"blind": false}))
        .expect("owner register_current");
    assert_eq!(owner_view["session"]["id"], drawer);
    assert_eq!(owner_view["summary"]["expected"], "58.00");

    // Cashier gets summary:null even when asking for blind:false or omitting blind.
    shop.login("sara", "password2");
    for input in [json!({"blind": false}), json!({}), json!({"blind": true})] {
        let cashier_view = shop
            .call("register_current", input)
            .expect("cashier register_current");
        assert_eq!(cashier_view["session"]["id"], drawer);
        assert_eq!(cashier_view["summary"], Value::Null);
    }
}

#[test]
fn only_the_owner_lists_the_drawer_movements() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "5.00")])[0];
    shop.add_cashier("sara");
    let drawer = shop.open_drawer("20.00");
    shop.sell(&[(tea, 1, "5.00")], "5.00", "cash", None);

    let owner_view = shop
        .call("register_movements", json!({"session": drawer}))
        .expect("owner movements");
    assert_eq!(owner_view.as_array().unwrap().len(), 1);

    // A cashier is refused, while the drawer is open and also for a shift they closed themselves.
    shop.login("sara", "password2");
    assert_eq!(
        shop.call("register_movements", json!({"session": drawer})),
        Err("forbidden".into())
    );
    shop.call(
        "register_close",
        json!({"id": drawer, "counted_total": "25.00"}),
    )
    .expect("sara closes");
    for filter in [json!({"session": drawer}), json!({})] {
        assert_eq!(
            shop.call("register_movements", filter),
            Err("forbidden".into())
        );
    }
}

#[test]
fn register_sessions_and_open_drawer_documents_do_not_reveal_running_cash_to_a_cashier() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "6.00")])[0];
    shop.add_cashier("sara");

    let closed_drawer = shop.open_drawer("10.00");
    shop.sell(&[(tea, 1, "6.00")], "6.00", "cash", None);
    shop.login("sara", "password2");
    shop.call(
        "register_close",
        json!({"id": closed_drawer, "counted_total": "16.00"}),
    )
    .expect("close first drawer");

    let open_drawer = shop.open_drawer("16.00");
    shop.sell(&[(tea, 3, "6.00")], "18.00", "cash", None);

    // The open shift is not in the cashier's list.
    let sessions = shop
        .call("register_sessions", json!({}))
        .expect("cashier register_sessions");
    assert_eq!(shift_ids(&sessions), [closed_drawer]);

    // Cashier cannot read or print a closeout document of an OPEN drawer.
    assert_eq!(
        shop.call_err("document_image", json!({"kind": "closeout", "id": open_drawer}))
            .0,
        "forbidden"
    );
    assert_eq!(
        shop.call_err("print_document", json!({"kind": "closeout", "id": open_drawer}))
            .0,
        "forbidden"
    );

    // Cashier can still read the closeout of the drawer they closed.
    shop.document(json!({"kind": "closeout", "id": closed_drawer}))
        .expect("cashier closed closeout");

    // Owner can still read the open drawer's closeout document.
    shop.login(OWNER, OWNER_PASSWORD);
    shop.document(json!({"kind": "closeout", "id": open_drawer}))
        .expect("owner open closeout");
}

// ---------------------------------------------------------------- what a cashier may see of past shifts

fn shift_ids(sessions: &Value) -> Vec<i64> {
    sessions
        .as_array()
        .expect("a list of shifts")
        .iter()
        .map(|shift| shift["id"].as_i64().expect("shift id"))
        .collect()
}

/// The cashier signed in now may open the close-out of `allowed` and of no other shift.
fn assert_cashier_sees(shop: &mut Shop, allowed: Option<i64>, shifts: &[i64]) {
    let listed = shop
        .call("register_sessions", json!({}))
        .expect("cashier register_sessions");
    assert_eq!(shift_ids(&listed), allowed.into_iter().collect::<Vec<_>>());
    for &id in shifts {
        for command in ["document_image", "print_document"] {
            let answer = shop.call(command, json!({"kind": "closeout", "id": id}));
            if allowed == Some(id) {
                answer.unwrap_or_else(|code| panic!("{command} of shift {id}: {code}"));
            } else {
                assert_eq!(answer, Err("forbidden".into()), "{command} of shift {id}");
            }
        }
    }
}

#[test]
fn a_cashier_sees_only_the_latest_closed_shift_and_only_when_they_closed_it() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    shop.add_cashier("omar");
    let close = |shop: &mut Shop, id: i64| {
        shop.call(
            "register_close",
            json!({"id": id, "counted_total": "10.00"}),
        )
        .expect("close")
    };

    shop.login("sara", "password2");
    assert_cashier_sees(&mut shop, None, &[999]);

    // Sara closes the first shift while the clock is a day ahead.
    shop.freeze_clock("2026-11-23T08:00:00.000000Z");
    let first = shop.open_drawer("10.00");
    let summary = close(&mut shop, first);
    assert_eq!(summary["summary"]["expected"], "10.00");
    assert_cashier_sees(&mut shop, Some(first), &[first, 999]);
    let mine = shop.call("register_sessions", json!({})).unwrap();
    assert_eq!(mine[0]["expected_total"], "10.00");
    assert_eq!(mine[0]["difference"], "0.00");

    // An open shift changes nothing: the first is still the latest closed one.
    shop.freeze_clock("2026-11-22T08:00:00.000000Z");
    let second = shop.open_drawer("10.00");
    assert_cashier_sees(&mut shop, Some(first), &[first, second]);

    shop.login("omar", "password2");
    assert_cashier_sees(&mut shop, None, &[first, second]);

    // Omar closes the second. It is the latest by number, though the clock says it closed first.
    close(&mut shop, second);
    assert_cashier_sees(&mut shop, Some(second), &[first, second]);
    shop.login("sara", "password2");
    assert_cashier_sees(&mut shop, None, &[first, second]);

    shop.login(OWNER, OWNER_PASSWORD);
    let all = shop.call("register_sessions", json!({})).unwrap();
    assert_eq!(shift_ids(&all), [second, first]);
    for id in [first, second] {
        shop.document(json!({"kind": "closeout", "id": id}))
            .expect("the owner opens any shift");
    }
}

#[test]
fn closing_a_closed_shift_again_answers_only_its_closer_or_the_owner() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    shop.add_cashier("omar");
    let drawer = shop.open_drawer("10.00");
    let again = json!({"id": drawer, "counted_total": "7.00", "note": "Short"});

    shop.login("sara", "password2");
    shop.call("register_close", again.clone()).expect("close");
    let replay = shop
        .call("register_close", again.clone())
        .expect("sara again");
    assert_eq!(replay["duplicate"], true);
    assert_eq!(replay["summary"]["expected"], "10.00");

    // Another cashier learns nothing, whether or not they guess what was counted.
    shop.login("omar", "password2");
    for counted in ["7.00", "10.00"] {
        assert_eq!(
            shop.call(
                "register_close",
                json!({"id": drawer, "counted_total": counted, "note": "Short"})
            ),
            Err("register_closed".into())
        );
    }

    shop.login(OWNER, OWNER_PASSWORD);
    let replay = shop.call("register_close", again).expect("the owner again");
    assert_eq!(replay["summary"]["difference"], "-3.00");
}

// ---------------------------------------------------------------- owner fixes a mistyped count (10.5)

fn session_row(shop: &mut Shop, id: i64) -> Value {
    shop.call("register_sessions", json!({}))
        .expect("register_sessions")
        .as_array()
        .expect("sessions array")
        .iter()
        .find(|row| row["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("missing register session {id}"))
}

fn count_fix_audits(shop: &mut Shop, session_id: i64) -> Vec<Value> {
    shop.rows("audit_list", json!({"entity_type": "register_session"}))
        .expect("audit_list")
        .as_array()
        .expect("audit rows")
        .iter()
        .filter(|entry| {
            entry["entity_id"] == session_id && entry["action"] == "update"
        })
        .filter_map(|entry| {
            let details: Value = serde_json::from_str(entry["details"].as_str()?).ok()?;
            (details["count_fix"] == true).then_some(details)
        })
        .collect()
}

#[test]
fn owner_fixes_closed_drawer_count_and_audits_the_change() {
    let mut shop = Shop::new();
    let d1 = shop.open_drawer("150.00");
    let closed = shop
        .call(
            "register_close",
            json!({"id": d1, "counted_total": "1500.00", "note": "Evening close"}),
        )
        .expect("close with typo")["session"]
        .clone();
    assert_eq!(closed["closing_count"], "1500.00");
    assert_eq!(closed["expected_total"], "150.00");
    assert_eq!(closed["difference"], "1350.00");

    let fixed = shop
        .call(
            "register_count_fix",
            json!({"id": d1, "counted_total": "150.00", "reason": "  typed one zero too many  "}),
        )
        .expect("register_count_fix");
    assert_eq!(fixed["duplicate"], false);
    assert_eq!(fixed["session"]["closing_count"], "150.00");
    assert_eq!(fixed["session"]["expected_total"], "150.00");
    assert_eq!(fixed["session"]["difference"], "0.00");
    assert_eq!(fixed["session"]["closed_at"], closed["closed_at"]);
    assert_eq!(fixed["session"]["closed_by"], closed["closed_by"]);
    assert_eq!(fixed["session"]["closing_note"], "Evening close");
    assert_eq!(session_row(&mut shop, d1), fixed["session"]);

    let audits = count_fix_audits(&mut shop, d1);
    assert_eq!(audits.len(), 1);
    assert_eq!(
        audits[0],
        json!({
            "count_fix": true,
            "counted_before": "1500.00",
            "counted": "150.00",
            "difference_before": "1350.00",
            "difference": "0.00",
            "reason": "typed one zero too many",
        })
    );
}

#[test]
fn fixing_a_closed_drawer_updates_only_the_next_drawers_opening_difference() {
    let mut shop = Shop::new();
    let d1 = shop.open_drawer("150.00");
    shop.call(
        "register_close",
        json!({"id": d1, "counted_total": "1500.00"}),
    )
    .expect("close d1");

    let d2 = shop.open_drawer("150.00");
    shop.call("register_close", json!({"id": d2, "counted_total": "150.00"}))
        .expect("close d2");
    let d2_before = session_row(&mut shop, d2);
    assert_eq!(d2_before["opening_difference"], "-1350.00");

    let d3 = shop.open_drawer("150.00");
    shop.call("register_close", json!({"id": d3, "counted_total": "160.00"}))
        .expect("close d3");
    let d3_before = session_row(&mut shop, d3);
    assert_eq!(d3_before["opening_difference"], "0.00");

    let fixed = shop
        .call(
            "register_count_fix",
            json!({"id": d1, "counted_total": "150.00", "reason": "typed one zero too many"}),
        )
        .expect("fix d1");
    assert_eq!(fixed["duplicate"], false);
    assert_eq!(fixed["session"]["closing_count"], "150.00");
    assert_eq!(fixed["session"]["difference"], "0.00");

    let d2_after = session_row(&mut shop, d2);
    assert_eq!(d2_after["opening_difference"], "0.00");
    assert_eq!(d2_after["closing_count"], d2_before["closing_count"]);
    assert_eq!(d2_after["expected_total"], d2_before["expected_total"]);
    assert_eq!(d2_after["difference"], d2_before["difference"]);
    assert_eq!(session_row(&mut shop, d3), d3_before);

    let audits = count_fix_audits(&mut shop, d1);
    assert_eq!(audits.len(), 1);
    assert_eq!(
        audits[0],
        json!({
            "count_fix": true,
            "counted_before": "1500.00",
            "counted": "150.00",
            "difference_before": "1350.00",
            "difference": "0.00",
            "reason": "typed one zero too many",
            "next_session": d2,
            "next_opening_difference_before": "-1350.00",
            "next_opening_difference": "0.00",
        })
    );
}

#[test]
fn register_current_and_register_open_use_the_fixed_count() {
    let mut shop = Shop::new();
    let d1 = shop.open_drawer("150.00");
    shop.call(
        "register_close",
        json!({"id": d1, "counted_total": "1500.00"}),
    )
    .expect("close d1");
    shop.call(
        "register_count_fix",
        json!({"id": d1, "counted_total": "150.00", "reason": "extra zero"}),
    )
    .expect("fix d1");

    let current = shop
        .call("register_current", json!({}))
        .expect("register_current");
    assert_eq!(current["last_counted_total"], "150.00");

    let opened = shop
        .call(
            "register_open",
            json!({"client_reference": Uuid::new_v4().to_string(), "opening_float": "150.00"}),
        )
        .expect("register_open");
    assert_eq!(opened["session"]["opening_difference"], "0.00");
}

#[test]
fn fixing_to_the_same_count_is_a_no_op_duplicate() {
    let mut shop = Shop::new();
    let d1 = shop.open_drawer("150.00");
    shop.call(
        "register_close",
        json!({"id": d1, "counted_total": "1500.00"}),
    )
    .expect("close d1");
    let first = shop
        .call(
            "register_count_fix",
            json!({"id": d1, "counted_total": "150.00", "reason": "extra zero"}),
        )
        .expect("first fix");
    assert_eq!(first["duplicate"], false);

    let replay = shop
        .call(
            "register_count_fix",
            json!({"id": d1, "counted_total": "150.00", "reason": "extra zero"}),
        )
        .expect("second fix");
    assert_eq!(replay["duplicate"], true);
    assert_eq!(replay["session"], first["session"]);
    assert_eq!(count_fix_audits(&mut shop, d1).len(), 1);
}

#[test]
fn register_count_fix_enforces_owner_closed_exists_and_reason_rules() {
    let mut shop = Shop::new();
    shop.add_cashier("sara");
    let d1 = shop.open_drawer("150.00");
    shop.call(
        "register_close",
        json!({"id": d1, "counted_total": "1500.00"}),
    )
    .expect("close d1");
    let d2 = shop.open_drawer("150.00");

    // Cashier is refused.
    shop.login("sara", "password2");
    assert_eq!(
        shop.call_err(
            "register_count_fix",
            json!({"id": d1, "counted_total": "150.00", "reason": "typo"}),
        )
        .0,
        "forbidden"
    );

    // Owner checks validation and not_found errors.
    shop.login(OWNER, OWNER_PASSWORD);
    let open_err = shop
        .run(
            "register_count_fix",
            json!({"id": d2, "counted_total": "150.00", "reason": "typo"}),
        )
        .unwrap_err();
    assert_eq!(open_err.code, "validation");
    assert_eq!(
        open_err.fields.unwrap()["id"],
        vec!["Only a closed drawer's count can be fixed."]
    );

    assert_eq!(
        shop.call_err(
            "register_count_fix",
            json!({"id": 9999, "counted_total": "150.00", "reason": "typo"}),
        )
        .0,
        "not_found"
    );

    let blank_reason = shop
        .run(
            "register_count_fix",
            json!({"id": d1, "counted_total": "150.00", "reason": "   "}),
        )
        .unwrap_err();
    assert_eq!(blank_reason.code, "validation");
    assert_eq!(
        blank_reason.fields.unwrap()["reason"],
        vec!["Enter a reason."]
    );

    let long_reason = shop
        .run(
            "register_count_fix",
            json!({"id": d1, "counted_total": "150.00", "reason": "a".repeat(4001)}),
        )
        .unwrap_err();
    assert_eq!(long_reason.code, "validation");
    assert_eq!(
        long_reason.fields.unwrap()["reason"],
        vec!["Use at most 4000 characters."]
    );

    // Nothing changed on any refusal.
    assert_eq!(session_row(&mut shop, d1)["closing_count"], "1500.00");
    assert_eq!(session_row(&mut shop, d2)["opening_difference"], "-1350.00");
    assert_eq!(count_fix_audits(&mut shop, d1).len(), 0);
}

#[test]
fn fixing_a_closed_drawer_leaves_a_null_next_opening_difference_null() {
    let mut shop = Shop::new();
    let d1 = shop.open_drawer("150.00");
    shop.call(
        "register_close",
        json!({"id": d1, "counted_total": "1500.00"}),
    )
    .expect("close d1");
    let d2 = shop.open_drawer("150.00");
    shop.call("register_close", json!({"id": d2, "counted_total": "150.00"}))
        .expect("close d2");

    shop.stop();
    let database = Connection::open(&shop.paths.database).expect("open test db");
    database
        .execute(
            "UPDATE register_sessions SET opening_difference_cents = NULL WHERE id = ?1",
            [d2],
        )
        .expect("clear opening_difference_cents");
    database.close().expect("close test db");
    shop.start();
    shop.login(OWNER, OWNER_PASSWORD);

    shop.call(
        "register_count_fix",
        json!({"id": d1, "counted_total": "150.00", "reason": "extra zero"}),
    )
    .expect("fix d1");

    assert_eq!(session_row(&mut shop, d1)["closing_count"], "150.00");
    assert_eq!(session_row(&mut shop, d1)["difference"], "0.00");
    assert_eq!(session_row(&mut shop, d2)["opening_difference"], Value::Null);
    let audits = count_fix_audits(&mut shop, d1);
    assert_eq!(audits.len(), 1);
    assert!(audits[0].get("next_session").is_none());
}

#[test]
fn register_close_after_count_fix_refuses_the_old_count_with_register_closed() {
    let mut shop = Shop::new();
    let d1 = shop.open_drawer("150.00");
    shop.call(
        "register_close",
        json!({"id": d1, "counted_total": "1500.00"}),
    )
    .expect("close d1");
    shop.call(
        "register_count_fix",
        json!({"id": d1, "counted_total": "150.00", "reason": "extra zero"}),
    )
    .expect("fix d1");

    assert_eq!(
        shop.call_err(
            "register_close",
            json!({"id": d1, "counted_total": "1500.00"}),
        )
        .0,
        "register_closed"
    );
    assert_eq!(session_row(&mut shop, d1)["closing_count"], "150.00");
    assert_eq!(session_row(&mut shop, d1)["difference"], "0.00");
}

#[test]
fn the_closeout_document_shows_the_fixed_count() {
    let mut shop = Shop::new();
    let d1 = shop.open_drawer("150.00");
    shop.call(
        "register_close",
        json!({"id": d1, "counted_total": "1500.00"}),
    )
    .expect("close d1");
    shop.call(
        "register_count_fix",
        json!({"id": d1, "counted_total": "150.00", "reason": "extra zero"}),
    )
    .expect("fix d1");

    let closeout = shop
        .document(json!({"kind": "closeout", "id": d1}))
        .expect("closeout");
    let text = doc_text(&closeout);
    // A total-type line names the currency: the number isolated, then the symbol.
    assert_eq!(
        find_row(&closeout, "المعدود"),
        Some("\u{200F}\u{2066}150.00\u{2069} ل.س"),
        "{text}"
    );
    assert_eq!(
        find_row(&closeout, "الفرق"),
        Some("\u{200F}\u{2066}0.00\u{2069} ل.س"),
        "{text}"
    );
}

// ------------------------------------------------------------ a PC clock moved back during a shift

#[test]
fn a_shift_closed_after_the_clock_moved_back_ends_at_its_last_sale_and_its_report_still_opens() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let drawer = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-15T10:30:00.000000Z");
    shop.sell(&[(tea, 3, "10.00")], "30.00", "cash", None);
    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);

    // Somebody sets the PC clock two hours back, and the shift is closed at 08:30.
    shop.freeze_clock("2026-06-15T08:30:00.000000Z");
    let closed = shop
        .call("register_close", json!({"id": drawer, "counted_total": "140.00"}))
        .expect("register_close");

    // The shift never ends before the sale that happened in it.
    assert_eq!(closed["session"]["opened_at"], "2026-06-15T09:00:00.000000Z");
    assert_eq!(closed["session"]["closed_at"], "2026-06-15T10:30:00.000000Z");
    let report = shop
        .call("sales_report", json!({"shift_id": drawer}))
        .expect("the shift's report opens");
    assert_eq!(report["summary"]["order_count"], 2);
    assert_eq!(report["summary"]["total_sales"], "40.00");

    // Closing again with the same count replays the saved close and keeps its time.
    shop.freeze_clock("2026-06-15T12:00:00.000000Z");
    let again = shop
        .call("register_close", json!({"id": drawer, "counted_total": "140.00"}))
        .expect("replay");
    assert_eq!(again["duplicate"], true);
    assert_eq!(again["session"]["closed_at"], closed["session"]["closed_at"]);
    assert_eq!(session_row(&mut shop, drawer)["closed_at"], "2026-06-15T10:30:00.000000Z");
}

#[test]
fn a_shift_with_nothing_in_it_closed_after_the_clock_moved_back_ends_when_it_began() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let drawer = shop.open_drawer("100.00");

    shop.freeze_clock("2026-06-15T07:00:00.000000Z");
    let closed = shop
        .call("register_close", json!({"id": drawer, "counted_total": "100.00"}))
        .expect("register_close");

    assert_eq!(closed["session"]["closed_at"], closed["session"]["opened_at"]);
    shop.call("sales_report", json!({"shift_id": drawer}))
        .expect("the shift's report opens");
}

#[test]
fn a_shift_closed_in_the_normal_way_still_ends_when_it_was_closed() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let drawer = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-15T10:00:00.000000Z");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);

    shop.freeze_clock("2026-06-15T17:00:00.000000Z");
    let closed = shop
        .call("register_close", json!({"id": drawer, "counted_total": "110.00"}))
        .expect("register_close");

    assert_eq!(closed["session"]["closed_at"], "2026-06-15T17:00:00.000000Z");
}

// ---------------------------------------------------------------- the previous shift is the one before it in id order

#[test]
fn the_next_shift_is_measured_against_the_shift_before_it_even_when_the_clock_put_that_one_earlier() {
    let mut shop = Shop::new();
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let first = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-15T09:30:00.000000Z");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    shop.freeze_clock("2026-06-15T14:00:00.000000Z");
    shop.call("register_close", json!({"id": first, "counted_total": "110.00"}))
        .expect("close the first shift");

    // The PC clock is put right, an hour back: the second shift closes at 13:40, before the
    // first one closed (14:00).
    shop.freeze_clock("2026-06-15T13:00:00.000000Z");
    let second = shop.open_drawer("110.00");
    shop.freeze_clock("2026-06-15T13:10:00.000000Z");
    shop.sell(&[(tea, 2, "10.00")], "20.00", "cash", None);
    shop.freeze_clock("2026-06-15T13:40:00.000000Z");
    shop.call("register_close", json!({"id": second, "counted_total": "130.00"}))
        .expect("close the second shift");

    // What the drawer held when it was last counted is the second shift's count.
    let between = shop.call("register_current", json!({})).expect("between shifts");
    assert_eq!(between["session"], Value::Null);
    assert_eq!(between["last_counted_total"], "130.00");

    shop.freeze_clock("2026-06-15T13:50:00.000000Z");
    let third = shop.open_drawer("125.00");
    assert_eq!(session_row(&mut shop, third)["opening_difference"], "-5.00");

    // Fixing the second shift's count moves the third shift's opening difference with it.
    shop.call(
        "register_count_fix",
        json!({"id": second, "counted_total": "131.00", "reason": "miscounted a note"}),
    )
    .expect("fix the second shift's count");
    assert_eq!(session_row(&mut shop, third)["opening_difference"], "-6.00");
    assert_eq!(session_row(&mut shop, first)["closing_count"], "110.00");
}

// ---------------------------------------------------------------- the movements list names a sale by its receipt number

#[test]
fn the_movements_list_names_a_sale_by_its_receipt_number_not_its_row_number() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let drawer = shop.open_drawer("100.00");

    // A restore brings back an older shop, but this PC still remembers the receipts it printed:
    // the next sale is receipt 26, whatever row it gets.
    std::fs::write(shop.root().join("order-high-water"), "25").expect("remember 25 receipts");
    let sold = shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    let sale_row = sold["sale"]["id"].as_i64().expect("sale row");
    assert_eq!(sold["sale"]["order_number"], 26);
    assert_ne!(sale_row, 26, "the row and the receipt number must differ for this test");

    shop.cancel(&json!(sale_row)).expect("refund the sale");
    shop.call(
        "cash_movement_create",
        json!({
            "client_reference": Uuid::new_v4().to_string(),
            "session": drawer,
            "kind": "cash_in",
            "amount": "5.00",
            "reason": "More change",
        }),
    )
    .expect("cash_movement_create");

    let movements = shop
        .call("register_movements", json!({"session": drawer}))
        .expect("register_movements");
    let movements = movements.as_array().expect("movements");

    let sale = movements
        .iter()
        .find(|row| row["kind"] == "sale")
        .expect("the sale's movement");
    assert_eq!(sale["order_number"], 26);
    // The row number stays on the wire for anything that opens the sale.
    assert_eq!(sale["sale"], sale_row);

    let refund = movements
        .iter()
        .find(|row| row["kind"] == "cash_out")
        .expect("the refund's movement");
    assert_eq!(refund["order_number"], 26);
    assert_eq!(refund["sale"], sale_row);
    assert!(refund["reason"].as_str().unwrap().contains("26"), "{refund}");

    let cash_in = movements
        .iter()
        .find(|row| row["kind"] == "cash_in")
        .expect("the cash in");
    assert_eq!(cash_in["sale"], Value::Null);
    assert_eq!(cash_in["order_number"], Value::Null);
}

#[test]
fn a_cash_movement_just_made_has_no_receipt_number() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("100.00");

    let created = shop
        .call(
            "cash_movement_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "session": drawer,
                "kind": "cash_out",
                "amount": "3.00",
                "reason": "Bags",
            }),
        )
        .expect("cash_movement_create");

    assert_eq!(created["movement"]["sale"], Value::Null);
    assert_eq!(created["movement"]["order_number"], Value::Null);
}

#[test]
fn the_list_of_every_shift_names_a_sale_by_its_receipt_number_too() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Cup", "10.00")])[0];
    let drawer = shop.open_drawer("100.00");
    std::fs::write(shop.root().join("order-high-water"), "40").expect("remember 40 receipts");
    shop.sell(&[(tea, 1, "10.00")], "10.00", "cash", None);
    shop.call("register_close", json!({"id": drawer, "counted_total": "110.00"}))
        .expect("close the shift");

    // With and without naming the shift.
    for filter in [json!({"session": drawer}), json!({})] {
        let movements = shop
            .call("register_movements", filter)
            .expect("register_movements");
        let sale = movements
            .as_array()
            .expect("movements")
            .iter()
            .find(|row| row["kind"] == "sale")
            .expect("the sale's movement");
        assert_eq!(sale["order_number"], 41);
    }
}

// ---------------------------------------------------------------- the shift list runs newest first by shift number

#[test]
fn the_shift_list_puts_the_latest_shift_first_even_when_the_clock_was_a_day_ahead_for_an_earlier_one() {
    let mut shop = Shop::new();
    // Shift 1 runs while the PC clock is a day ahead.
    shop.freeze_clock("2026-06-16T09:00:00.000000Z");
    let first = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-16T17:00:00.000000Z");
    shop.call("register_close", json!({"id": first, "counted_total": "100.00"}))
        .expect("close the first shift");

    // The clock is put right before shift 2, so it opens earlier on the clock than shift 1.
    shop.freeze_clock("2026-06-15T09:00:00.000000Z");
    let second = shop.open_drawer("100.00");
    shop.freeze_clock("2026-06-15T17:00:00.000000Z");
    shop.call("register_close", json!({"id": second, "counted_total": "100.00"}))
        .expect("close the second shift");

    shop.freeze_clock("2026-06-15T18:00:00.000000Z");
    let third = shop.open_drawer("100.00");

    let sessions = shop
        .call("register_sessions", json!({}))
        .expect("register_sessions");
    let order: Vec<i64> = sessions
        .as_array()
        .expect("sessions")
        .iter()
        .map(|row| row["id"].as_i64().expect("shift id"))
        .collect();
    assert_eq!(order, vec![third, second, first]);
}
