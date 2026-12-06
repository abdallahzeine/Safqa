//! Story 2.4: the cash drawer. See IMPLEMENTATION-PLAN.md, section 2.4.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop, sale_input};
use rusqlite::Connection;
use serde_json::{Value, json};
use uuid::Uuid;

// Put cash in or take cash out of the drawer, with a short reason.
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

// 1. Only one drawer can be open at a time.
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

// 2. A full day: the drawer should hold the start, plus cash in, minus cash out.
//    Card money never goes in the drawer.
#[test]
fn a_full_day_adds_up_and_closing_shows_the_difference() {
    let mut shop = Shop::new();
    let tea = shop.product("Tea", &[("Standard", "100.00")])[0];
    let cake = shop.product("Cake", &[("Standard", "30.00")])[0];
    let drawer = shop.open_drawer("50.00");

    // A cash sale of 100.00 and a card sale of 30.00, both paid in full.
    shop.sell(&[(tea, 1, "100.00")], "100.00", "cash", None);
    shop.sell(&[(cake, 1, "30.00")], "30.00", "card", None);
    // Omar owes 20.00 by hand, then pays it back in cash.
    let omar = shop.debt("Omar", "20.00")["debt"]["id"]
        .as_i64()
        .expect("debt id");
    shop.receive(omar, "20.00", "cash");
    // 10.00 put in, 5.00 taken out.
    move_cash(&mut shop, drawer, "cash_in", "10.00", "More change");
    move_cash(&mut shop, drawer, "cash_out", "5.00", "Buy sugar");

    // 50 start + 100 cash sale + 20 debt payment + 10 in - 5 out = 175. The card sale is not cash.
    let current = shop
        .call("register_current", json!({}))
        .expect("register_current");
    assert_eq!(current["summary"]["expected"], "175.00");
    // The drawer screens show who opened it by name; nobody has closed it yet.
    assert_eq!(current["session"]["opened_by_username"], "owner");
    assert_eq!(current["session"]["closed_by_username"], json!(null));

    // The cashier counts only 170.00, so the drawer is 5.00 short.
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
    // Names, not user numbers, both in the close reply and in the session history list.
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
    let movement = shop.call("cash_movement_create", paid_out.clone()).unwrap();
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

    // What the Register page reads straight after closing.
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

    let receipt = shop
        .call("register_receipt", json!({"id": drawer}))
        .unwrap();
    assert_eq!(receipt["width"], 32);
    assert_eq!(receipt["printed"], false);
    let text = receipt["receipt"].as_str().unwrap();
    for (label, amount) in [
        ("Expected:", "20.25"),
        ("Counted:", "20.00"),
        ("Difference:", "-0.25"),
    ] {
        assert_eq!(
            text.lines()
                .find_map(|line| line.strip_prefix(label))
                .unwrap()
                .trim(),
            amount
        );
    }
}

// A whole shift, then the owner's numbers for the same day. Prices: bread 2.50, milk 7.25,
// oil 40.00. The drawer starts with 100.00. By hand:
//   sales kept in cash   7.50 + 20.00 (part paid) + 40.00 (later cancelled) =  67.50
//   debt paid back cash                                                         5.00
//   cash out             40.00 (refund) + 3.00 (bags)                       =  43.00
//   drawer should hold   100.00 + 67.50 + 5.00 - 43.00                      = 129.50
//   net sales            7.50 + 14.50 + 40.00 + 47.25 = 109.25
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
    // Cash with change.
    let first = shop.sell_cash(&[(bread, 3, "2.50")], "7.50", "10.00");
    assert_eq!(first["sale"]["total"], "7.50");
    assert_eq!(first["sale"]["change"], "2.50");
    // Card, then "other".
    shop.sell(&[(milk, 2, "7.25")], "14.50", "card", None);
    shop.sell(&[(oil, 1, "40.00")], "40.00", "other", None);
    // 20.00 now, the rest on أحمد's account.
    let owed = shop.sell(
        &[(oil, 1, "40.00"), (milk, 1, "7.25")],
        "20.00",
        "cash",
        Some("أحمد"),
    );
    assert_eq!(owed["sale"]["total"], "47.25");
    assert_eq!(owed["sale"]["remaining"], "27.25");
    // A cash sale rung up by mistake.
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
    // أحمد pays 5.00 back, and 3.00 leaves the drawer for bags.
    let debts = shop.call("debts_list", json!({})).unwrap();
    let paid_back = shop.receive(debts[0]["id"].as_i64().unwrap(), "5.00", "cash");
    assert_eq!(paid_back["debt"]["remaining_balance"], "22.25");
    move_cash(&mut shop, drawer, "cash_out", "3.00", "أكياس");

    let summary = json!({
        "opening": "100.00", "sales_cash_total": "67.50", "sales_cash_count": 3,
        "debt_cash_total": "5.00", "debt_cash_count": 1, "cash_in_total": "0.00",
        "cash_out_total": "43.00", "expected": "129.50", "counted": null, "difference": null
    });
    let current = shop.call("register_current", json!({})).unwrap();
    assert_eq!(current["summary"], summary);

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

    let report = shop.today_report();
    assert_eq!(
        report["summary"],
        json!({
            "total_sales": "149.25", "order_count": 5, "average_order": "29.85",
            "total_items_sold": 9, "total_paid": "127.00", "total_remaining": "22.25"
        })
    );
    assert_eq!(report["cancelled"], json!({"count": 1, "total": "40.00"}));
    assert_eq!(report["net_sales"], "109.25");
    assert_eq!(report["returns"]["cash"], "40.00");
    assert_eq!(
        report["split"],
        json!({"cash": "67.50", "card": "14.50", "other": "40.00", "pay_later": "27.25"})
    );
    assert_eq!(
        report["collections"],
        json!({"sale_payments": "5.00", "debt_payments": "0.00", "total": "5.00"})
    );
    assert_eq!(report["manual_debts"], json!({"count": 0, "total": "0.00"}));

    // The two printouts the owner keeps: the day's report and the close-out.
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
        .call(
            "document_get",
            json!({"kind": "report", "preset": "today", "utc_offset_minutes": 180}),
        )
        .unwrap();
    assert_eq!(
        rows(&printed_report),
        expected(&[
            ("إجمالي المبيعات", "149.25"),
            ("عدد الطلبات", "5"),
            ("متوسط الطلب", "29.85"),
            ("نقدي", "67.50"),
            ("بطاقة", "14.50"),
            ("أخرى", "40.00"),
            ("دفع لاحقاً", "27.25"),
            ("المحصّل من الديون", "5.00"),
            ("المرتجعات", "1"),
            ("قيمة المرتجعات", "40.00"),
            ("تخفيض الدين", "0.00"),
            ("المبالغ المستردة نقداً", "40.00"),
            ("المبالغ المستردة بالبطاقة", "0.00"),
            ("الطلبات الملغاة", "1 (40.00)"),
            ("صافي المبيعات", "109.25"),
            ("حليب (علبة) × 3", "21.75"),
            ("خبز (ربطة) × 3", "7.50"),
            ("زيت (ليتر) × 2", "80.00"),
        ])
    );
    let closeout = shop
        .call(
            "document_get",
            json!({"kind": "closeout", "id": drawer, "utc_offset_minutes": 180}),
        )
        .unwrap();
    assert_eq!(
        rows(&closeout),
        expected(&[
            ("فُتحت", "22/11/2026 09:00"),
            ("فُتحت بواسطة", "sara"),
            ("أُغلقت", "22/11/2026 18:00"),
            ("أُغلقت بواسطة", "sara"),
            ("المبلغ الافتتاحي", "100.00"),
            ("مبيعات نقدية", "67.50"),
            ("تحصيل الديون نقداً", "5.00"),
            ("إدخال نقدي", "0.00"),
            ("إخراج نقدي", "43.00"),
            ("المفروض أن يكون في الصندوق", "129.50"),
            ("المعدود", "129.00"),
            ("الفرق", "-0.50"),
        ])
    );
}

#[test]
fn cash_in_cannot_exceed_the_drawer_limit_and_the_drawer_can_close() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("9999999999.99");
    let error = shop
        .run(
            "cash_movement_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "session": drawer, "kind": "cash_in", "amount": "0.01", "reason": "Change"
            }),
        )
        .unwrap_err();
    assert_eq!(error.code, "validation");
    assert_eq!(
        error.fields.unwrap()["amount"],
        ["The cash drawer total would be out of range."]
    );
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
fn cash_in_can_reach_the_drawer_limit_and_replay_there() {
    let mut shop = Shop::new();
    let drawer = shop.open_drawer("9999999999.98");
    let input = json!({
        "client_reference": Uuid::new_v4().to_string(),
        "session": drawer, "kind": "cash_in", "amount": "0.01", "reason": "Change"
    });
    shop.call("cash_movement_create", input.clone()).unwrap();
    assert_eq!(
        shop.call("cash_movement_create", input).unwrap()["duplicate"],
        true
    );
    let closed = shop
        .call(
            "register_close",
            json!({"id": drawer, "counted_total": "9999999999.99"}),
        )
        .unwrap();
    assert_eq!(closed["summary"]["difference"], "0.00");
}

// A movement brought in from the old shop can carry a method other than cash. It stays in the
// movement list, but it is not money in the drawer.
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
    let audits = shop.call("audit_list", json!({})).unwrap();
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
    let receipt = shop.call("register_receipt", json!({"id": id})).unwrap();
    let receipt = receipt["receipt"].as_str().unwrap();
    assert!(
        receipt
            .lines()
            .any(|line| line.contains("Opening difference") && line.contains("-1.50"))
    );
    assert!(receipt.contains("sara"));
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
