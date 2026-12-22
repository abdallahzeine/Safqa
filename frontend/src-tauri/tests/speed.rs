//! Speed test: a big generated shop, then the time of every read command the screens send.
//!
//! The shop is about three busy years of one small shop: 600 products, 400 customers, 150,000
//! sales, debts, collections, returns, cancellations, a drawer shift per day and an audit row for
//! everything the app itself audits. Rows are written with SQL in one transaction (150,000 calls
//! to `sale_create` would take hours). Every sale also gets the receipt row `sale_create` saves,
//! because the app reads that row each time it shows a sale.
//!
//! It is ignored in a normal run. Run it by hand, in both builds:
//!   cargo test -j 2 --test speed -- --ignored --nocapture
//!   cargo test -j 2 --release --test speed -- --ignored --nocapture
//! `SAFQA_SPEED_SALES=20000` makes a smaller shop for a quick try.
//!
//! Two limits, checked in the release build only, keep the morning from getting slow: opening this
//! shop, and the first change of a day with its daily copy, take at most 15 seconds each. They are
//! meant for a modest shop PC, so a fast PC should be far below them.
//!
//! The numbers are the time of the Rust command (`shop.run`, which includes building the JSON
//! value the window receives) as the median of up to 5 runs after one warm-up. The time to turn
//! that value into text, the rows and the size of the text are reported next to it. The window's
//! own parsing and drawing are not measured.

mod common;

use common::{OWNER, OWNER_PASSWORD, Shop};
use rusqlite::{Connection, OpenFlags, Statement, ToSql, params, types::Value as Sql};
use safqa::{money::format_cents, time::UtcMicros};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

// The clock stands still. The shop is set up on the day before, so the first write on "now"
// is the first write of a new day, like the first sale of a morning.
const SETUP_TIME: &str = "2026-12-17T08:00:00.000000Z";
const NOW: &str = "2026-12-18T09:00:00.000000Z";

const SECOND: i64 = 1_000_000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
// The default shop time zone, Asia/Damascus, is UTC+3 all year.
const SHOP_OFFSET: i64 = 3 * HOUR;
// Three years of days, ending today.
const DAYS: i64 = 1096;
const OPEN_LIMIT: Duration = Duration::from_secs(15);
const FIRST_CHANGE_LIMIT: Duration = Duration::from_secs(15);

// ------------------------------------------------------------------------------ random numbers

// A small repeatable generator, so every run builds the same shop and no crate is added.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn between(&mut self, low: i64, high: i64) -> i64 {
        low + (self.next() % (high - low + 1) as u64) as i64
    }
    // `per_mille` out of 1000.
    fn chance(&mut self, per_mille: u64) -> bool {
        self.next() % 1000 < per_mille
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    // An index below `n` that favours the low ones (a few products and customers do most of the work).
    fn skewed(&mut self, n: usize, power: f64) -> usize {
        (((self.unit().powf(power)) * n as f64) as usize).min(n - 1)
    }
    fn reference(&mut self) -> String {
        let mut bytes = [0u8; 16];
        bytes[..8].copy_from_slice(&self.next().to_le_bytes());
        bytes[8..].copy_from_slice(&self.next().to_le_bytes());
        uuid::Builder::from_random_bytes(bytes)
            .into_uuid()
            .to_string()
    }
}

fn money(cents: i64) -> String {
    format_cents(i128::from(cents))
}

fn wire(micros: i64) -> String {
    UtcMicros::new(micros)
        .expect("a valid time")
        .wire()
        .expect("a wire time")
}

fn env_number(name: &str, default: i64) -> i64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

// ------------------------------------------------------------------------------ what to build

struct Plan {
    sales: i64,
    collections: i64,
    manual_debts: i64,
    other_audit: i64,
}

fn plan() -> Plan {
    let sales = env_number("SAFQA_SPEED_SALES", 150_000);
    let scaled = |full: i64| (full * sales / 150_000).max(1);
    Plan {
        sales,
        collections: scaled(4_000),
        manual_debts: scaled(600),
        other_audit: scaled(2_500),
    }
}

struct Variant {
    id: i64,
    product: i64,
    product_name: String,
    name: String,
    price: i64,
}

struct Account {
    id: i64,
    name: String,
    phone: String,
}

struct Debt {
    id: i64,
    customer: usize,
    sale: Option<i64>,
    sale_total: i64,
    sale_paid: i64,
    remaining: i64,
    created_at: i64,
    closed: bool,
}

#[derive(Clone)]
struct Line {
    item_id: i64,
    quantity: i64,
    unit_price: i64,
    total: i64,
}

struct Sale {
    id: i64,
    order: i64,
    total: i64,
    paid: i64,
    cash: bool,
    debt: Option<usize>,
    lines: Vec<Line>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Paid,
    Partial,
    Debt,
}

enum Event {
    Sale(Kind),
    Collect,
    ManualDebt,
    CashIn,
    CashOut,
    Return(usize),
    Cancel(usize),
    OtherAudit,
}

struct Day {
    session: i64,
    drawer: i64,
    start: i64,
    sales: Vec<Sale>,
}

#[derive(Default)]
struct Counters {
    sale: i64,
    item: i64,
    payment: i64,
    debt: i64,
    debt_payment: i64,
    movement: i64,
    audit: i64,
    ret: i64,
    session: i64,
}

#[derive(Default)]
struct Made {
    sales: i64,
    debts: i64,
    collections: i64,
    returns: i64,
    cancels: i64,
    last_count: i64,
}

const CATEGORIES: [&str; 12] = [
    "Grocery", "Drinks", "Sweets", "Dairy", "Bakery", "Cleaning", "Snacks", "Canned", "Frozen",
    "Tea and coffee", "Stationery", "Other",
];
const THINGS: [&str; 20] = [
    "Rice", "Sugar", "Tea", "Coffee", "Milk", "Cheese", "Bread", "Juice", "Water", "Soap", "Oil",
    "Flour", "Pasta", "Beans", "Biscuits", "Chocolate", "Chips", "Detergent", "Notebook", "Pen",
];
const FIRST_NAMES: [&str; 20] = [
    "Ahmad", "Mohammad", "Sara", "Omar", "Layla", "Khaled", "Nour", "Hassan", "Rania", "Yusuf",
    "Huda", "Samir", "Dina", "Tarek", "Mona", "Ziad", "Reem", "Bassam", "Lina", "Fadi",
];
const FAMILY_NAMES: [&str; 20] = [
    "Haddad", "Khoury", "Nasser", "Saleh", "Mansour", "Aziz", "Darwish", "Hamdan", "Ibrahim",
    "Jaber", "Kassem", "Latif", "Masri", "Najjar", "Othman", "Qasem", "Rahal", "Sabbagh",
    "Tawil", "Zein",
];
const PRICES_SYP: [i64; 12] = [
    500, 750, 1000, 1500, 2000, 2500, 3500, 5000, 7500, 10_000, 15_000, 25_000,
];
const REASONS: [&str; 4] = [
    "Customer changed mind",
    "Wrong item",
    "Damaged item",
    "Price mistake",
];

// What a cash movement links to, so `Gen::movement` stays short.
#[derive(Default)]
struct Moved<'a> {
    kind: &'a str,
    cents: i64,
    reason: &'a str,
    sale: Option<i64>,
    sale_payment: Option<i64>,
    debt_payment: Option<i64>,
}

struct Gen<'c> {
    conn: &'c Connection,
    statements: RefCell<HashMap<&'static str, Statement<'c>>>,
    rng: Rng,
    users: Vec<(i64, String)>,
    variants: Vec<Variant>,
    accounts: Vec<Account>,
    debts: Vec<Debt>,
    // Per customer, the debts that may still be collected, oldest first.
    open_debts: Vec<VecDeque<usize>>,
    next: Counters,
    made: Made,
    // (sales so far, seconds since the start) at every 10,000th sale.
    checkpoints: Vec<(i64, f64)>,
    started: Instant,
}

impl Gen<'_> {
    // Each statement is prepared once and used again (the `cache` feature of rusqlite is not on).
    fn exec(&self, sql: &'static str, values: &[&dyn ToSql]) {
        let mut statements = self.statements.borrow_mut();
        if !statements.contains_key(sql) {
            let statement = self
                .conn
                .prepare(sql)
                .unwrap_or_else(|error| panic!("{error}: {sql}"));
            statements.insert(sql, statement);
        }
        statements
            .get_mut(sql)
            .expect("just prepared")
            .execute(values)
            .unwrap_or_else(|error| panic!("{error}: {sql}"));
    }

    fn audit(&mut self, user: i64, action: &str, entity: &str, entity_id: Option<i64>, at: i64, details: Value) {
        self.next.audit += 1;
        let id = self.next.audit;
        self.exec(
            "INSERT INTO audit_log(id,user_id,action,entity_type,entity_id,occurred_at,details_json)
             VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![id, user, action, entity, entity_id, at, details.to_string()],
        );
    }

    fn movement(&mut self, day: &Day, moved: Moved, user: i64, at: i64) -> i64 {
        let Moved { kind, cents, reason, sale, sale_payment, debt_payment } = moved;
        self.next.movement += 1;
        let id = self.next.movement;
        self.exec(
            "INSERT INTO register_movements(id,session_id,kind,amount_cents,reason,sale_id,
                 sale_payment_id,debt_payment_id,method,created_by,occurred_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'cash',?9,?10)",
            params![id, day.session, kind, cents, reason, sale, sale_payment, debt_payment, user, at],
        );
        id
    }

    fn user(&mut self) -> usize {
        self.rng.below(self.users.len())
    }

    fn make_sale(&mut self, day: &mut Day, at: i64, kind: Kind) {
        let user_ix = self.user();
        let (user, username) = self.users[user_ix].clone();
        let line_count = match self.rng.below(100) {
            0..=44 => 1,
            45..=74 => 2,
            75..=91 => 3,
            _ => 4,
        };
        let mut chosen: Vec<usize> = Vec::new();
        while chosen.len() < line_count {
            let pick = self.rng.skewed(self.variants.len(), 1.6);
            if !chosen.contains(&pick) {
                chosen.push(pick);
            }
        }
        chosen.sort_unstable();
        self.next.sale += 1;
        let sale_id = self.next.sale;
        let mut lines = Vec::new();
        let mut total = 0;
        for &pick in &chosen {
            let quantity = match self.rng.below(100) {
                0..=69 => 1,
                70..=89 => 2,
                90..=96 => 3,
                _ => 4 + self.rng.below(2) as i64,
            };
            let unit_price = self.variants[pick].price;
            self.next.item += 1;
            lines.push(Line {
                item_id: self.next.item,
                quantity,
                unit_price,
                total: unit_price * quantity,
            });
            total += unit_price * quantity;
        }
        let paid = match kind {
            Kind::Paid => total,
            Kind::Debt => 0,
            Kind::Partial => {
                let percent = self.rng.between(20, 80);
                (total * percent / 100 / 100 * 100).clamp(100, total - 100)
            }
        };
        let cash = paid == 0 || self.rng.chance(620);
        let method = if cash { "cash" } else { "card" };
        let remaining = total - paid;
        let status = match kind {
            Kind::Paid => "paid",
            Kind::Partial => "partial",
            Kind::Debt => "debt",
        };
        let cash_received = (cash && paid > 0).then(|| (paid + 9_999) / 10_000 * 10_000);
        let attached = cash && paid > 0;
        let reference = self.rng.reference();
        let order = sale_id;
        self.exec(
            "INSERT INTO sales(id,order_number,occurred_at,total_cents,status,method,amount_paid_cents,
                 remaining_cents,created_by,is_cancelled,client_reference,notes,cash_received_cents)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,0,?10,'',?11)",
            params![sale_id, order, at, total, status, method, paid, remaining, user, reference, cash_received],
        );
        let mut items_json = Vec::new();
        for (line, &pick) in lines.iter().zip(&chosen) {
            let variant = &self.variants[pick];
            self.exec(
                "INSERT INTO sale_items(id,sale_id,product_id,product_name,variant_id,variant_name,
                     unit_price_cents,quantity,line_total_cents)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    line.item_id, sale_id, variant.product, variant.product_name, variant.id,
                    variant.name, line.unit_price, line.quantity, line.total
                ],
            );
            items_json.push(json!({
                "id": line.item_id, "sale": sale_id, "product": variant.product,
                "product_name": variant.product_name, "variant": variant.id,
                "variant_name": variant.name, "unit_price": money(line.unit_price),
                "quantity": line.quantity, "line_total": money(line.total),
            }));
        }
        let mut payments_json = Vec::new();
        if paid > 0 {
            self.next.payment += 1;
            let payment_id = self.next.payment;
            self.exec(
                "INSERT INTO sale_payments(id,sale_id,amount_cents,method,occurred_at,recorded_by)
                 VALUES(?1,?2,?3,?4,?5,?6)",
                params![payment_id, sale_id, paid, method, at, user],
            );
            payments_json.push(json!({
                "id": payment_id, "sale": sale_id, "amount": money(paid), "method": method,
                "occurred_at": wire(at), "recorded_by": user,
                "cash_attached": if attached { json!(true) } else { Value::Null },
            }));
            if attached {
                self.movement(day, Moved { kind: "sale", cents: paid, sale: Some(sale_id), sale_payment: Some(payment_id), ..Moved::default() }, user, at);
                day.drawer += paid;
            }
        }
        let mut debt_index = None;
        let mut customer_phone: Option<String> = None;
        let mut customer_name: Option<String> = None;
        let mut customer_id = None;
        if remaining > 0 {
            let customer = self.rng.skewed(self.accounts.len(), 1.8);
            self.next.debt += 1;
            let debt_id = self.next.debt;
            let account = &self.accounts[customer];
            self.exec(
                "INSERT INTO debts(id,customer_name,customer_id,sale_id,original_amount_cents,
                     remaining_balance_cents,status,notes,created_by,created_at,updated_at)
                 VALUES(?1,?2,?3,?4,?5,?5,'open','',?6,?7,?7)",
                params![debt_id, account.name, account.id, sale_id, remaining, user, at],
            );
            customer_name = Some(account.name.clone());
            customer_phone = Some(account.phone.clone());
            customer_id = Some(account.id);
            self.debts.push(Debt {
                id: debt_id,
                customer,
                sale: Some(sale_id),
                sale_total: total,
                sale_paid: paid,
                remaining,
                created_at: at,
                closed: false,
            });
            debt_index = Some(self.debts.len() - 1);
            self.open_debts[customer].push_back(self.debts.len() - 1);
            self.made.debts += 1;
            let details = json!({"customer_id": customer_id, "amount": money(remaining), "sale_id": sale_id});
            self.audit(user, "create", "debt", Some(debt_id), at, details);
        }
        self.exec(
            "INSERT INTO sale_receipt_texts(sale_id,shop_name,receipt_header,receipt_footer,
                 cashier_name,customer_name,customer_phone)
             VALUES(?1,'Test','Welcome','Thank you',?2,?3,?4)",
            params![sale_id, username, customer_name, customer_phone],
        );
        // What `sale_create` keeps so a retried request gets its first answer. Like the app's
        // own text, it leaves out a tender and a customer ID that are not there.
        let mut request = json!({
            "actor_id": user,
            "lines": lines.iter().zip(&chosen).map(|(line, &pick)| json!({
                "variant": self.variants[pick].id, "quantity": line.quantity,
                "expected_unit_price": money(line.unit_price)})).collect::<Vec<_>>(),
            "method": method, "amount_paid": money(paid),
            "customer_name": customer_name.clone().unwrap_or_default(), "notes": "",
        });
        if let Some(received) = cash_received {
            request["cash_received"] = json!(money(received));
        }
        if let Some(id) = customer_id {
            request["customer_id"] = json!(id);
        }
        let response = json!({
            "sale": {
                "id": sale_id, "order_number": order, "occurred_at": wire(at),
                "total": money(total), "status": status, "method": method,
                "amount_paid": money(paid), "cash_received": cash_received.map(money),
                "change": cash_received.map(|received| money(received - paid)),
                "remaining": money(remaining), "created_by": user,
                "created_by_username": username, "is_cancelled": false,
                "client_reference": reference, "notes": "",
                "items": items_json, "payments": payments_json, "returns": [],
            },
            "cash_attached": if attached { json!(true) } else { Value::Null },
            "duplicate": false,
        });
        self.exec(
            "INSERT INTO operation_receipts(client_reference,command,actor_id,request_json,response_json,created_at)
             VALUES(?1,'sale_create',?2,?3,?4,?5)",
            params![reference, user, request.to_string(), response.to_string(), at],
        );
        self.audit(user, "create", "sale", Some(sale_id), at, json!({"order_number": order, "total": money(total)}));
        day.sales.push(Sale { id: sale_id, order, total, paid, cash: cash && paid > 0, debt: debt_index, lines });
        self.made.sales += 1;
        if self.made.sales % 10_000 == 0 {
            self.checkpoints.push((self.made.sales, self.started.elapsed().as_secs_f64()));
        }
    }

    // A customer pays off part or all of their oldest open debt.
    fn collect(&mut self, day: &mut Day, at: i64) {
        for _ in 0..8 {
            let customer = self.rng.skewed(self.accounts.len(), 1.8);
            while let Some(&front) = self.open_debts[customer].front() {
                if self.debts[front].closed {
                    self.open_debts[customer].pop_front();
                } else {
                    break;
                }
            }
            let Some(&index) = self.open_debts[customer].front() else {
                continue;
            };
            // A debt made today waits for another day.
            if self.debts[index].created_at >= day.start {
                continue;
            }
            let remaining = self.debts[index].remaining;
            let amount = if self.rng.chance(450) || remaining <= 10_000 {
                remaining
            } else {
                let percent = self.rng.between(20, 80);
                (remaining * percent / 100 / 100 * 100).clamp(100, remaining)
            };
            let cash = self.rng.chance(700);
            let method = if cash { "cash" } else { "card" };
            let user_ix = self.user();
            let user = self.users[user_ix].0;
            self.next.debt_payment += 1;
            let payment_id = self.next.debt_payment;
            let reference = self.rng.reference();
            let debt_id = self.debts[index].id;
            self.exec(
                "INSERT INTO debt_payments(id,debt_id,amount_cents,method,occurred_at,recorded_by,client_reference)
                 VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![payment_id, debt_id, amount, method, at, user, reference],
            );
            let left = remaining - amount;
            self.exec(
                "UPDATE debts SET remaining_balance_cents=?1,status=?2,updated_at=?3 WHERE id=?4",
                params![left, if left == 0 { "paid" } else { "open" }, at, debt_id],
            );
            self.debts[index].remaining = left;
            self.debts[index].closed = left == 0;
            if let Some(sale) = self.debts[index].sale {
                let paid = self.debts[index].sale_paid + amount;
                self.debts[index].sale_paid = paid;
                let sale_left = self.debts[index].sale_total - paid;
                self.exec(
                    "UPDATE sales SET amount_paid_cents=?1,remaining_cents=?2,status=?3 WHERE id=?4",
                    params![paid, sale_left, if sale_left == 0 { "paid" } else { "partial" }, sale],
                );
                self.next.payment += 1;
                let mirror = self.next.payment;
                self.exec(
                    "INSERT INTO sale_payments(id,sale_id,amount_cents,method,occurred_at,recorded_by,debt_payment_id)
                     VALUES(?1,?2,?3,?4,?5,?6,?7)",
                    params![mirror, sale, amount, method, at, user, payment_id],
                );
            }
            let name = self.accounts[self.debts[index].customer].name.clone();
            if cash {
                let reason = format!("تحصيل دين: {name}");
                self.movement(day, Moved { kind: "debt_payment", cents: amount, reason: &reason, debt_payment: Some(payment_id), ..Moved::default() }, user, at);
                day.drawer += amount;
            }
            self.audit(user, "payment", "debt", Some(debt_id), at,
                json!({"amount": money(amount), "method": method, "remaining": money(left)}));
            if let Some(sale) = self.debts[index].sale {
                let sale_left = self.debts[index].sale_total - self.debts[index].sale_paid;
                self.audit(user, "payment", "sale", Some(sale), at,
                    json!({"amount": money(amount), "remaining": money(sale_left), "via_debt": true}));
            }
            self.made.collections += 1;
            return;
        }
    }

    fn manual_debt(&mut self, at: i64) {
        let customer = self.rng.skewed(self.accounts.len(), 1.8);
        let user_ix = self.user();
        let user = self.users[user_ix].0;
        let amount = self.rng.between(5_000, 200_000) * 100;
        self.next.debt += 1;
        let debt_id = self.next.debt;
        let account = &self.accounts[customer];
        self.exec(
            "INSERT INTO debts(id,customer_name,customer_id,sale_id,original_amount_cents,
                 remaining_balance_cents,status,notes,created_by,created_at,updated_at)
             VALUES(?1,?2,?3,NULL,?4,?4,'open','',?5,?6,?6)",
            params![debt_id, account.name, account.id, amount, user, at],
        );
        let details = json!({"customer_name": account.name, "amount": money(amount), "manual": true});
        self.debts.push(Debt {
            id: debt_id,
            customer,
            sale: None,
            sale_total: 0,
            sale_paid: 0,
            remaining: amount,
            created_at: at,
            closed: false,
        });
        self.open_debts[customer].push_back(self.debts.len() - 1);
        self.made.debts += 1;
        self.audit(user, "create", "debt", Some(debt_id), at, details);
    }

    fn cash_move(&mut self, day: &mut Day, at: i64, out: bool) {
        let amount = self.rng.between(5_000, 40_000) * 100;
        if out && amount > day.drawer {
            return;
        }
        let user_ix = self.user();
        let user = self.users[user_ix].0;
        let kind = if out { "cash_out" } else { "cash_in" };
        let reason = if out { "شراء مستلزمات" } else { "تعبئة الصندوق" };
        let id = self.movement(day, Moved { kind, cents: amount, reason, ..Moved::default() }, user, at);
        day.drawer += if out { -amount } else { amount };
        self.audit(user, "create", "register_movement", Some(id), at,
            json!({"kind": kind, "amount": money(amount), "session_id": day.session}));
    }

    // A return of one unit, or a cancel of the whole sale. Both are refunded the way the sale was paid.
    fn adjust(&mut self, day: &mut Day, index: usize, cancel: bool, at: i64) {
        let sale = &day.sales[index];
        let (sale_id, order, total, paid, cash, debt) = (sale.id, sale.order, sale.total, sale.paid, sale.cash, sale.debt);
        let lines: Vec<Line> = if cancel {
            sale.lines.clone()
        } else {
            let longest = sale.lines.iter().max_by_key(|line| line.total).expect("a line").clone();
            vec![Line { quantity: 1, total: longest.unit_price, ..longest }]
        };
        let value: i64 = lines.iter().map(|line| line.total).sum();
        let debt_reduced = if cancel { total - paid } else { 0 };
        let refund = value - debt_reduced;
        let (cash_cents, card_cents) = if cash { (refund, 0) } else { (0, refund) };
        let drawer_cash = if cash { refund } else { 0 };
        self.next.ret += 1;
        let return_id = self.next.ret;
        let user = self.users[0].0;
        let reason = REASONS[self.rng.below(REASONS.len())];
        let reference = self.rng.reference();
        self.exec(
            "INSERT INTO sale_returns(id,sale_id,is_cancel,value_cents,debt_reduced_cents,cash_cents,
                 card_cents,other_cents,drawer_cash_cents,reason,actor_id,occurred_at,client_reference)
             VALUES(?1,?2,?3,?4,?5,?6,?7,0,?8,?9,?10,?11,?12)",
            params![return_id, sale_id, cancel, value, debt_reduced, cash_cents, card_cents, drawer_cash, reason, user, at, reference],
        );
        self.exec(
            "INSERT INTO return_receipt_texts(return_id,shop_name,receipt_header,receipt_footer,cashier_name)
             VALUES(?1,'Test','Welcome','Thank you','owner')",
            params![return_id],
        );
        for line in &lines {
            self.exec(
                "INSERT INTO sale_return_lines(return_id,item_id,quantity,value_cents) VALUES(?1,?2,?3,?4)",
                params![return_id, line.item_id, line.quantity, line.total],
            );
        }
        if cancel {
            self.exec("UPDATE sales SET is_cancelled=1 WHERE id=?1", params![sale_id]);
            if let Some(debt) = debt {
                let debt_id = self.debts[debt].id;
                self.exec(
                    "UPDATE debts SET status='cancelled',remaining_balance_cents=0,updated_at=?1 WHERE id=?2",
                    params![at, debt_id],
                );
                self.debts[debt].remaining = 0;
                self.debts[debt].closed = true;
                self.audit(user, "cancel", "debt", Some(debt_id), at,
                    json!({"sale_id": sale_id, "voided": true, "reason": reason}));
            }
            self.made.cancels += 1;
        } else {
            self.made.returns += 1;
        }
        self.audit(user, if cancel { "cancel" } else { "return" }, "sale", Some(sale_id), at,
            json!({"order_number": order, "return_id": return_id, "reason": reason, "total": money(value)}));
        if drawer_cash > 0 {
            let text = if cancel { format!("إلغاء البيع #{order}") } else { format!("مرتجع من البيع #{order}") };
            self.movement(day, Moved { kind: "cash_out", cents: drawer_cash, reason: &text, sale: Some(sale_id), ..Moved::default() }, user, at);
            day.drawer -= drawer_cash;
        }
    }

    fn run_day(&mut self, day_number: i64, today_start: i64, now: i64, plan: &Plan) {
        let start = today_start - (DAYS - 1 - day_number) * DAY;
        let is_today = day_number == DAYS - 1;
        let open_at = start + 8 * HOUR + self.rng.between(0, 20) * MINUTE;
        let close_at = start + 21 * HOUR + self.rng.between(0, 30) * MINUTE;
        let last_sale = if is_today { now - 30 * MINUTE } else { start + 20 * HOUR + 30 * MINUTE };
        let limit = if is_today { now - MINUTE } else { close_at - MINUTE };
        // The drawer: it opens with what the last close counted, usually exactly.
        let delta = if day_number > 0 && self.rng.chance(100) { self.rng.between(-50, 50) * 100 } else { 0 };
        let opening = if day_number == 0 { 200_000 * 100 } else { (self.made.last_count + delta).max(0) };
        let difference = (day_number > 0).then_some(opening - self.made.last_count);
        let opener_ix = self.user();
        let opener = self.users[opener_ix].0;
        self.next.session += 1;
        let session = self.next.session;
        self.exec(
            "INSERT INTO register_sessions(id,status,opened_at,opening_float_cents,opened_by,opening_note,
                 closing_note,opening_difference_cents)
             VALUES(?1,'open',?2,?3,?4,'','',?5)",
            params![session, open_at, opening, opener, difference],
        );
        self.audit(opener, "create", "register_session", Some(session), open_at,
            json!({"opening_float": money(opening), "last_counted_total": (day_number > 0).then(|| money(self.made.last_count)),
                   "opening_difference": difference.map(money)}));
        let mut day = Day { session, drawer: opening, start, sales: Vec::new() };

        // Plan the day, then do it in time order.
        let spread = |full: i64| (day_number + 1) * full / DAYS - day_number * full / DAYS;
        let mut sale_count = spread(plan.sales);
        if is_today {
            sale_count = sale_count * (last_sale - open_at) / (13 * HOUR);
        }
        let mut sale_times: Vec<i64> = (0..sale_count)
            .map(|_| self.rng.between(open_at + 5 * MINUTE, last_sale))
            .collect();
        sale_times.sort_unstable();
        let mut events: Vec<(i64, Event)> = Vec::new();
        for (index, &at) in sale_times.iter().enumerate() {
            let kind = match self.rng.below(100) {
                0..=89 => Kind::Paid,
                90..=93 => Kind::Debt,
                _ => Kind::Partial,
            };
            events.push((at, Event::Sale(kind)));
            let later = (at + self.rng.between(10, 180) * MINUTE).min(limit).max(at + MINUTE);
            if self.rng.chance(10) {
                events.push((later, Event::Cancel(index)));
            } else if kind == Kind::Paid && self.rng.chance(22) {
                events.push((later, Event::Return(index)));
            }
        }
        let other = |count: i64, make: fn(&mut Rng) -> Event, rng: &mut Rng, events: &mut Vec<(i64, Event)>| {
            for _ in 0..count {
                events.push((rng.between(open_at + 5 * MINUTE, last_sale), make(rng)));
            }
        };
        other(spread(plan.collections), |_| Event::Collect, &mut self.rng, &mut events);
        other(spread(plan.manual_debts), |_| Event::ManualDebt, &mut self.rng, &mut events);
        other(spread(plan.other_audit), |_| Event::OtherAudit, &mut self.rng, &mut events);
        let moves = self.rng.below(4) as i64;
        other(moves, |rng| if rng.chance(600) { Event::CashOut } else { Event::CashIn }, &mut self.rng, &mut events);
        events.sort_by_key(|(at, _)| *at);

        for (at, event) in events {
            match event {
                Event::Sale(kind) => self.make_sale(&mut day, at, kind),
                Event::Collect => self.collect(&mut day, at),
                Event::ManualDebt => self.manual_debt(at),
                Event::CashIn => self.cash_move(&mut day, at, false),
                Event::CashOut => self.cash_move(&mut day, at, true),
                Event::Return(index) => self.adjust(&mut day, index, false, at),
                Event::Cancel(index) => self.adjust(&mut day, index, true, at),
                Event::OtherAudit => {
                    let product = self.rng.between(1, self.variants.last().map_or(1, |v| v.product));
                    let price = self.rng.between(500, 25_000) * 100;
                    self.audit(1, "update", "product", Some(product), at,
                        json!({"price": {"from": money(price), "to": money(price + 50_000)}}));
                }
            }
        }

        if !is_today {
            let expected = day.drawer;
            let diff = if self.rng.chance(100) { self.rng.between(-50, 50) * 100 } else { 0 };
            let counted = (expected + diff).max(0);
            let closer_ix = self.user();
            let closer = self.users[closer_ix].0;
            self.exec(
                "UPDATE register_sessions SET status='closed',closed_at=?1,closing_count_cents=?2,
                     expected_total_cents=?3,difference_cents=?4,closed_by=?5 WHERE id=?6",
                params![close_at, counted, expected, counted - expected, closer, session],
            );
            self.audit(closer, "update", "register_session", Some(session), close_at,
                json!({"opening": money(opening), "expected": money(expected), "counted": money(counted),
                       "difference": money(counted - expected)}));
            self.made.last_count = counted;
        }
    }
}

// Catalog, customers, then day by day. Returns the generator (for its counts) and what the
// timing part needs to know about the shop.
struct Built {
    made: Made,
    checkpoints: Vec<(i64, f64)>,
    seconds: f64,
    sellable: (i64, i64),
}

fn build(conn: &Connection, plan: &Plan, today_start: i64, now: i64) -> Built {
    let mut rng = Rng(0x5AFA_2026);
    let users: Vec<(i64, String)> = conn
        .prepare("SELECT id, username FROM users ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let max = |table: &str| -> i64 {
        conn.query_row(&format!("SELECT COALESCE(MAX(id),0) FROM {table}"), [], |row| row.get(0)).unwrap()
    };
    let next = Counters {
        audit: max("audit_log"),
        ..Counters::default()
    };

    conn.execute_batch("BEGIN").unwrap();
    let started = Instant::now();

    // 600 products with 1 to 3 sizes.
    let first_day = today_start - (DAYS - 1) * DAY;
    let mut variants = Vec::new();
    let mut sellable = (0, 0);
    let mut variant_id = 0;
    for product in 1..=600i64 {
        let name = format!("{} {}", THINGS[product as usize % THINGS.len()], product);
        let category = CATEGORIES[product as usize % CATEGORIES.len()];
        let sizes: &[&str] = match rng.below(10) {
            0..=4 => &["Standard"],
            5..=7 => &["Small", "Large"],
            _ => &["Small", "Medium", "Large"],
        };
        let base = PRICES_SYP[rng.below(PRICES_SYP.len())] * 100;
        let active = !rng.chance(50);
        conn.execute(
            "INSERT INTO products(id,name,category,price_cents,is_active,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?6)",
            params![product, name, category, base, active, first_day],
        )
        .unwrap();
        for (order, size) in sizes.iter().enumerate() {
            variant_id += 1;
            let price = base * (2 + order as i64) / 2 / 100 * 100;
            conn.execute(
                "INSERT INTO product_variants(id,product_id,name,price_cents,is_active,sort_order) VALUES(?1,?2,?3,?4,1,?5)",
                params![variant_id, product, size, price, order as i64],
            )
            .unwrap();
            if active && order == 0 && sellable == (0, 0) {
                sellable = (variant_id, price);
            }
            variants.push(Variant { id: variant_id, product, product_name: name.clone(), name: (*size).to_owned(), price });
        }
    }
    // 400 customers, a few with a credit limit.
    let mut accounts = Vec::new();
    for index in 0..400usize {
        let id = index as i64 + 1;
        let name = format!("{} {}", FIRST_NAMES[index % 20], FAMILY_NAMES[index / 20]);
        let phone = format!("09{:08}", 31_000_000 + index * 123_457);
        let limit = (index % 16 == 0).then_some(500_000_000i64);
        conn.execute(
            "INSERT INTO customers(id,name,phone,note,credit_limit_cents) VALUES(?1,?2,?3,NULL,?4)",
            params![id, name, phone, limit],
        )
        .unwrap();
        accounts.push(Account { id, name, phone });
    }

    let customer_count = accounts.len();
    let mut generator = Gen {
        conn,
        statements: RefCell::new(HashMap::new()),
        rng,
        users,
        variants,
        accounts,
        debts: Vec::new(),
        open_debts: vec![VecDeque::new(); customer_count],
        next,
        made: Made::default(),
        checkpoints: Vec::new(),
        started,
    };
    for day in 0..DAYS {
        generator.run_day(day, today_start, now, plan);
    }
    conn.execute_batch("COMMIT").unwrap();
    Built {
        made: generator.made,
        checkpoints: generator.checkpoints,
        seconds: started.elapsed().as_secs_f64(),
        sellable,
    }
}

// ------------------------------------------------------------------------------ timing

struct Measured {
    group: &'static str,
    label: String,
    runs: usize,
    median_ms: f64,
    min_ms: f64,
    max_ms: f64,
    rows: usize,
    kilobytes: f64,
    text_ms: f64,
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn count_rows(value: &Value) -> usize {
    match value {
        Value::Array(rows) => rows.len(),
        // A document preview counts the lines of its document.
        Value::Object(fields) if fields.contains_key("doc") => count_rows(&fields["doc"]),
        Value::Object(fields) => ["entries", "lines", "rows"]
            .iter()
            .find_map(|key| fields.get(*key).and_then(Value::as_array))
            .map_or(1, Vec::len),
        _ => 1,
    }
}

// One command: a warm-up (its reply is returned), then up to 5 timed runs. A very slow command is
// run fewer times so the test ends; its run count says so.
fn timed(
    shop: &mut Shop,
    results: &mut Vec<Measured>,
    group: &'static str,
    label: &str,
    command: &str,
    input: Value,
    min_rows: usize,
) -> Value {
    let started = Instant::now();
    let reply = shop
        .run(command, input.clone())
        .unwrap_or_else(|error| panic!("{label}: {command} failed: {error}"));
    let warm = started.elapsed();
    let rows = count_rows(&reply);
    // A small try-out shop may have no sale today, so only the full shop must have the rows.
    let min_rows = if plan().sales < 100_000 { 0 } else { min_rows };
    assert!(rows >= min_rows, "{label}: {command} returned {rows} rows, expected at least {min_rows}");
    let text_started = Instant::now();
    let text = serde_json::to_string(&reply).expect("the reply is JSON");
    let text_ms = ms(text_started.elapsed());
    let extra = match warm.as_secs() {
        0 => 5,
        1..=4 => 3,
        5..=19 => 2,
        _ => 0,
    };
    let mut times = Vec::new();
    for _ in 0..extra {
        let run = Instant::now();
        let again = shop
            .run(command, input.clone())
            .unwrap_or_else(|error| panic!("{label}: {command} failed: {error}"));
        times.push(run.elapsed());
        drop(again);
    }
    if times.is_empty() {
        times.push(warm);
    }
    times.sort();
    results.push(Measured {
        group,
        label: label.to_owned(),
        runs: times.len(),
        median_ms: ms(times[times.len() / 2]),
        min_ms: ms(times[0]),
        max_ms: ms(times[times.len() - 1]),
        rows,
        kilobytes: text.len() as f64 / 1024.0,
        text_ms,
    });
    reply
}

// The SQL alone, rows read and not turned into anything: the share of a command's time that
// the database itself takes.
fn probe(conn: &Connection, results: &mut Vec<Measured>, label: &str, sql: &str, binds: Vec<Sql>) {
    probe_in("SQL alone", conn, results, label, sql, binds);
}

fn probe_in(group: &'static str, conn: &Connection, results: &mut Vec<Measured>, label: &str, sql: &str, binds: Vec<Sql>) {
    let mut statement = conn.prepare(sql).unwrap_or_else(|error| panic!("{error}: {sql}"));
    let mut run = || -> (Duration, usize) {
        let started = Instant::now();
        let mut rows = statement.query(rusqlite::params_from_iter(binds.iter())).unwrap();
        let mut count = 0;
        while let Some(row) = rows.next().unwrap() {
            let _: Sql = row.get(0).unwrap();
            count += 1;
        }
        (started.elapsed(), count)
    };
    let (warm, rows) = run();
    let extra = if warm.as_secs() >= 5 { 1 } else { 3 };
    let mut times: Vec<Duration> = (0..extra).map(|_| run().0).collect();
    times.push(warm);
    times.sort();
    results.push(Measured {
        group,
        label: label.to_owned(),
        runs: times.len(),
        median_ms: ms(times[times.len() / 2]),
        min_ms: ms(times[0]),
        max_ms: ms(times[times.len() - 1]),
        rows,
        kilobytes: 0.0,
        text_ms: 0.0,
    });
}

fn plan_of(conn: &Connection, label: &str, sql: &str, binds: &[Sql]) {
    println!("  {label}");
    let mut statement = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap_or_else(|error| panic!("{error}: {sql}"));
    let rows = statement
        .query_map(rusqlite::params_from_iter(binds.iter()), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, String>(3)?))
        })
        .unwrap();
    let mut depth: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    depth.insert(0, 0);
    for row in rows {
        let (id, parent, detail) = row.unwrap();
        let level = depth.get(&parent).copied().unwrap_or(0) + 1;
        depth.insert(id, level);
        println!("    {}{detail}", "  ".repeat(level - 1));
    }
}

fn nulls(count: usize) -> Vec<Sql> {
    vec![Sql::Null; count]
}

fn print_table(results: &[Measured]) {
    let build = if cfg!(debug_assertions) { "DEBUG" } else { "RELEASE" };
    println!("\n==== timings, {build} build ====");
    println!(
        "{:<74} {:>2} {:>10} {:>10} {:>10} {:>8} {:>10} {:>9}",
        "command and input", "n", "median ms", "min ms", "max ms", "rows", "KB", "text ms"
    );
    let mut group = "";
    for row in results {
        if row.group != group {
            group = row.group;
            println!("-- {group}");
        }
        println!(
            "{:<74} {:>2} {:>10.1} {:>10.1} {:>10.1} {:>8} {:>10.1} {:>9.1}",
            row.label, row.runs, row.median_ms, row.min_ms, row.max_ms, row.rows, row.kilobytes, row.text_ms
        );
    }
}

// The whole-database checks one step ran, in order: which file, how deep, how long. The checks
// are the part of start and of the first write of a day that repeats work, so each is listed.
fn print_checks(label: &str, total: Duration, checks: &[safqa::db::CheckRun]) {
    println!("{label}: {:.1} s in total", total.as_secs_f64());
    let name = |file: &std::path::Path| {
        let name = file.file_name().and_then(|name| name.to_str()).unwrap_or("?");
        let folder = file.parent().and_then(|folder| folder.file_name()).and_then(|name| name.to_str()).unwrap_or("");
        if folder.starts_with("safqa-inspect-") {
            "the inspection copy (a temporary copy of the live file)".to_owned()
        } else if name == "safqa.db" {
            "the live file".to_owned()
        } else if name.starts_with(".safqa-manual-") {
            "the daily copy, under its temporary name".to_owned()
        } else if name.starts_with("auto-") {
            "the daily copy, under its final name".to_owned()
        } else {
            name.to_owned()
        }
    };
    let mut spent = Duration::ZERO;
    let mut full = 0;
    for (number, run) in checks.iter().enumerate() {
        spent += run.took;
        full += usize::from(run.full);
        println!(
            "  check {:>2}: {:<5} {:>8.0} ms ({:>6.0} ms of it integrity_check and foreign_key_check)  on {}",
            number + 1,
            if run.full { "full" } else { "light" },
            ms(run.took),
            ms(run.pragmas),
            name(&run.file)
        );
    }
    println!(
        "  {} full and {} light checks took {:.1} s; everything else took {:.1} s",
        full,
        checks.len() - full,
        spent.as_secs_f64(),
        total.saturating_sub(spent).as_secs_f64()
    );
}

fn folder_bytes(path: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else { return 0 };
    entries
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(meta) if meta.is_dir() => folder_bytes(&entry.path()),
            Ok(meta) => meta.len(),
            Err(_) => 0,
        })
        .sum()
}

// ------------------------------------------------------------------------------ the test

#[test]
#[ignore = "speed test: run with --ignored --nocapture"]
fn speed_of_every_screen_read_on_a_big_shop() {
    let plan = plan();
    let build_name = if cfg!(debug_assertions) { "debug" } else { "release" };
    println!("\nspeed test, {build_name} build, {} sales planned", plan.sales);

    // The shop, set up the day before "now" with three cashiers.
    let mut shop = Shop::empty();
    shop.freeze_clock(SETUP_TIME);
    shop.call("setup_create", common::setup_input()).expect("setup_create");
    shop.login(OWNER, OWNER_PASSWORD);
    for cashier in ["amal", "bilal", "carla"] {
        shop.add_cashier(cashier);
    }
    shop.stop();

    // The big shop, written with SQL.
    let now = UtcMicros::parse(NOW).expect("now").value();
    let today_start = (now + SHOP_OFFSET).div_euclid(DAY) * DAY - SHOP_OFFSET;
    let built = {
        let conn = Connection::open(&shop.paths.database).expect("open the test shop");
        conn.pragma_update(None, "synchronous", "OFF").unwrap();
        conn.pragma_update(None, "journal_mode", "OFF").unwrap();
        conn.pragma_update(None, "cache_size", -262_144).unwrap();
        conn.pragma_update(None, "temp_store", "MEMORY").unwrap();
        build(&conn, &plan, today_start, now)
    };
    println!("generated in {:.1} s", built.seconds);
    let mut last = (0, 0.0);
    for (sales, seconds) in &built.checkpoints {
        println!("  {sales:>7} sales after {seconds:>6.1} s ({:.1} s per 10,000)", seconds - last.1);
        last = (*sales, *seconds);
    }
    println!(
        "made: {} sales, {} debts, {} collections, {} returns, {} cancels",
        built.made.sales, built.made.debts, built.made.collections, built.made.returns, built.made.cancels
    );
    // How many sales, debts, activity-log entries and listed payments the shop holds: what the
    // pages below are checked against.
    let (counts, debt_total, audit_total, payment_total) = {
        let conn = Connection::open_with_flags(&shop.paths.database, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        for table in [
            "products", "product_variants", "customers", "sales", "sale_items", "sale_payments",
            "debts", "debt_payments", "register_sessions", "register_movements", "audit_log",
            "sale_returns", "sale_return_lines", "sale_receipt_texts", "operation_receipts",
        ] {
            let rows: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0)).unwrap();
            println!("  {table:<20} {rows:>9} rows");
        }
        let count = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
        (
            count("SELECT COUNT(*) FROM sales"),
            count("SELECT COUNT(*) FROM debts"),
            count("SELECT COUNT(*) FROM audit_log"),
            // What `payments_history` lists: every sale payment and the payments on hand-added debts.
            count(
                "SELECT (SELECT COUNT(*) FROM sale_payments)
                      + (SELECT COUNT(*) FROM debt_payments p JOIN debts d ON d.id=p.debt_id WHERE d.sale_id IS NULL)",
            ),
        )
    };
    let database_bytes = std::fs::metadata(&shop.paths.database).unwrap().len();
    println!("  database file        {:>9.1} MB", database_bytes as f64 / 1_048_576.0);

    // The database's own open (what the app does first at start), on its own: the share of
    // the start that is the checks, and not the rest of the start.
    {
        safqa::db::watch_checks();
        let started = Instant::now();
        let database = safqa::db::open_existing(&shop.paths).expect("the big shop opens");
        drop(database);
        let took = started.elapsed();
        print_checks("safqa::db::open_existing alone", took, &safqa::db::take_checks());
    }

    // Opening the app on it, with every whole-database check it runs at start listed.
    safqa::db::watch_checks();
    let started = Instant::now();
    shop.start();
    let startup = started.elapsed();
    print_checks("app start on the big shop", startup, &safqa::db::take_checks());
    shop.freeze_clock(NOW);
    shop.login(OWNER, OWNER_PASSWORD);

    // Things to ask about.
    let (busiest, session_ids, one_debt_sale, one_return, middle_session, middle_debt) = {
        let conn = Connection::open_with_flags(&shop.paths.database, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let busiest: (i64, i64) = conn
            .query_row(
                "SELECT customer_id, COUNT(*) FROM debts GROUP BY customer_id ORDER BY COUNT(*) DESC, customer_id LIMIT 1",
                [], |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        println!("the customer with the most debts has {} debts", busiest.1);
        let sessions: Vec<i64> = conn
            .prepare("SELECT id FROM register_sessions ORDER BY id DESC LIMIT 2")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let one_debt_sale: i64 = conn
            .query_row("SELECT sale_id FROM debts WHERE sale_id IS NOT NULL ORDER BY id LIMIT 1 OFFSET (SELECT COUNT(*)/3 FROM debts)", [], |row| row.get(0))
            .unwrap_or(1);
        let one_return: i64 = conn
            .query_row("SELECT id FROM sale_returns WHERE is_cancel=0 ORDER BY id LIMIT 1 OFFSET 5", [], |row| row.get(0))
            .unwrap_or(1);
        let middle_session: i64 = conn
            .query_row("SELECT id FROM register_sessions ORDER BY id LIMIT 1 OFFSET 500", [], |row| row.get(0))
            .unwrap();
        let middle_debt: i64 = conn
            .query_row("SELECT id FROM debts ORDER BY id LIMIT 1 OFFSET (SELECT COUNT(*)/2 FROM debts)", [], |row| row.get(0))
            .unwrap();
        (busiest, sessions, one_debt_sale, one_return, middle_session, middle_debt)
    };
    let (top_customer, _) = busiest;
    let (today_session, yesterday_session) = (session_ids[0], session_ids[1]);
    let cashier_id = 2;
    let (sell_variant, sell_price) = built.sellable;

    let mut results: Vec<Measured> = Vec::new();

    // History: the screen asks for 50 sales at a time, and the first page also carries the two
    // figures (`summary`). The row count of every call is the page's, at most 50.
    let g = "History (sales_list, 50 a page)";
    timed(&mut shop, &mut results, g, "sales_list today, first page (the screen's start)", "sales_list", json!({"preset": "today"}), 1);
    timed(&mut shop, &mut results, g, "sales_list this_week, first page", "sales_list", json!({"preset": "this_week"}), 1);
    let month_first = timed(&mut shop, &mut results, g, "sales_list this_month, first page", "sales_list", json!({"preset": "this_month"}), 50);
    timed(&mut shop, &mut results, g, "sales_list custom year 2026-01-01..2026-12-31, first page", "sales_list", json!({"from_date": "2026-01-01", "to_date": "2026-12-31"}), 50);
    timed(&mut shop, &mut results, g, "sales_list this_month + search 'Ahmad', first page", "sales_list", json!({"preset": "this_month", "search": "Ahmad"}), 0);
    timed(&mut shop, &mut results, g, "sales_list this_month + status debt, not cancelled, first page", "sales_list", json!({"preset": "this_month", "status": "debt", "is_cancelled": false}), 0);
    timed(&mut shop, &mut results, g, "sales_list this_month ordering -total, first page", "sales_list", json!({"preset": "this_month", "ordering": "-total"}), 50);
    timed(&mut shop, &mut results, g, "sales_list all time ordering -total, first page", "sales_list", json!({"ordering": "-total"}), 50);
    timed(&mut shop, &mut results, g, "sales_list all time + search '12345', first page", "sales_list", json!({"search": "12345"}), 1);
    timed(&mut shop, &mut results, g, "sales_list all time + search 'Ahmad', first page", "sales_list", json!({"search": "Ahmad"}), 1);
    let all_first = timed(&mut shop, &mut results, g, "sales_list all time, no filter, first page (History 'All time')", "sales_list", json!({}), 50);
    let shown = |page: &Value| page["rows"].as_array().expect("a page has rows").len() as i64;
    assert_eq!(shown(&all_first), counts.min(50), "the first page holds 50 sales, or all of them");
    assert_eq!(
        all_first["next_offset"],
        if counts > 50 { json!(50) } else { Value::Null },
        "the first page says where the next one starts"
    );
    // A cancelled sale is no order: the summary counts it apart.
    let summed = |pointer: &str| all_first.pointer(pointer).and_then(Value::as_i64).expect("a count");
    assert_eq!(
        summed("/summary/order_count") + summed("/summary/cancelled/count"),
        counts,
        "the summary counted every sale"
    );
    // A later page: rows only (no summary), the next ones in order and none repeated.
    let all_second = timed(&mut shop, &mut results, g, "sales_list all time, page 2 (offset 50)", "sales_list", json!({"offset": 50}), 50);
    assert!(all_second["summary"].is_null(), "a later page has no summary");
    assert_eq!(shown(&all_second), (counts - 50).clamp(0, 50), "page 2 holds the next 50 sales");
    let ids_of = |page: &Value| -> Vec<i64> {
        page["rows"].as_array().unwrap().iter().map(|sale| sale["id"].as_i64().unwrap()).collect()
    };
    let (first_ids, second_ids) = (ids_of(&all_first), ids_of(&all_second));
    assert!(first_ids.iter().all(|id| !second_ids.contains(id)), "no sale is on both pages");
    if counts > 100 {
        assert_eq!(all_second["next_offset"], json!(100));
    }
    timed(&mut shop, &mut results, g, "sales_list all time, page 5 (offset 200)", "sales_list", json!({"offset": 200}), 50);
    timed(&mut shop, &mut results, g, "sales_list this_month, page 2 (offset 50)", "sales_list", json!({"preset": "this_month", "offset": 50}), 50);
    assert!(month_first["summary"]["order_count"].as_i64().unwrap() >= shown(&month_first));
    let past_end = timed(&mut shop, &mut results, g, "sales_list all time, offset past the end", "sales_list", json!({"offset": counts + 10}), 0);
    assert_eq!(past_end["rows"], json!([]), "past the end there are no rows");
    assert!(past_end["next_offset"].is_null(), "past the end there is no next page");

    // Debts and customers
    let g = "Debts, customers";
    timed(&mut shop, &mut results, g, "customers_list (Debts page, Selling pay-later picker)", "customers_list", json!({}), 400);
    timed(&mut shop, &mut results, g, "customers_list + search 'Ahmad'", "customers_list", json!({"search": "Ahmad"}), 1);
    let top_ledger = timed(&mut shop, &mut results, g, "customer_ledger, the customer with most debts (each debt carries its sale's items)", "customer_ledger", json!({"customer_id": top_customer}), 10);
    for entry in top_ledger["entries"].as_array().unwrap().iter().filter(|entry| entry["kind"] == "debt") {
        let items = entry["items"].as_array().expect("a ledger debt has an items list");
        assert_eq!(items.is_empty(), entry["sale_id"].is_null(), "items are there when the debt has a sale: {entry}");
    }
    drop(top_ledger);
    timed(&mut shop, &mut results, g, "customer_ledger, customer number 200 (a typical one)", "customer_ledger", json!({"customer_id": 200}), 0);
    // The Move payment dialog asks for 21 open debts (it shows 20) and a search narrows them. Every
    // debts_list call is one page of at most 50, or the limit asked for.
    let debts_first = timed(&mut shop, &mut results, g, "debts_list, first page, no filter", "debts_list", json!({}), 50);
    assert_eq!(shown(&debts_first), debt_total.min(50), "the first page holds 50 debts, or all of them");
    assert_eq!(
        debts_first["next_offset"],
        if debt_total > 50 { json!(50) } else { Value::Null },
        "the first page of debts says where the next one starts"
    );
    let debts_second = timed(&mut shop, &mut results, g, "debts_list, page 2 (offset 50)", "debts_list", json!({"offset": 50}), 50);
    assert_eq!(shown(&debts_second), (debt_total - 50).clamp(0, 50), "page 2 holds the next 50 debts");
    assert!(
        ids_of(&debts_first).iter().all(|id| !ids_of(&debts_second).contains(id)),
        "no debt is on both pages"
    );
    timed(&mut shop, &mut results, g, "debts_list, page 100 (offset 4950)", "debts_list", json!({"offset": 4950}), 50);
    let move_first = timed(&mut shop, &mut results, g, "debts_list status open, 21 rows (Move-payment dialog)", "debts_list", json!({"status": "open", "limit": 21}), 21);
    assert!(shown(&move_first) <= 21, "the Move payment dialog reads at most 21 open debts");
    if plan.sales >= 100_000 {
        assert_eq!(shown(&move_first), 21, "the full shop has more than 21 open debts");
    }
    timed(&mut shop, &mut results, g, "debts_list status open + search 'Ahmad', 21 rows (Move-payment dialog typing)", "debts_list", json!({"status": "open", "search": "Ahmad", "limit": 21}), 21);
    let no_match = timed(&mut shop, &mut results, g, "debts_list search that finds nothing (reads every debt once)", "debts_list", json!({"search": "no-such-customer-xyz"}), 0);
    assert_eq!(no_match["rows"], json!([]), "nothing matches");
    assert!(no_match["next_offset"].is_null());
    for ordering in ["original_amount", "remaining_balance", "customer_name"] {
        let sorted = timed(&mut shop, &mut results, g, &format!("debts_list ordering {ordering}, first page (no screen uses it)"), "debts_list", json!({"ordering": ordering}), 50);
        assert_eq!(shown(&sorted), debt_total.min(50));
    }
    let debts_past_end = timed(&mut shop, &mut results, g, "debts_list, offset past the end", "debts_list", json!({"offset": debt_total + 10}), 0);
    assert_eq!(debts_past_end["rows"], json!([]), "past the end there are no debts");
    assert!(debts_past_end["next_offset"].is_null());
    timed(&mut shop, &mut results, g, "debts_outstanding", "debts_outstanding", json!({}), 1);
    timed(&mut shop, &mut results, g, "debt_get, one debt", "debt_get", json!({"id": middle_debt}), 1);

    // Catalog and users
    let g = "Catalog, users, settings";
    timed(&mut shop, &mut results, g, "products_list, no filter (Products page)", "products_list", json!({}), 600);
    timed(&mut shop, &mut results, g, "products_list ordering name, active only (Selling)", "products_list", json!({"ordering": "name", "is_active": true}), 1);
    timed(&mut shop, &mut results, g, "products_list active + search 'Rice'", "products_list", json!({"ordering": "name", "is_active": true, "search": "Rice"}), 1);
    timed(&mut shop, &mut results, g, "variants_list is_active true", "variants_list", json!({"is_active": true}), 1);
    timed(&mut shop, &mut results, g, "users_list", "users_list", json!({}), 4);
    timed(&mut shop, &mut results, g, "settings_get", "settings_get", json!({}), 1);

    // Activity log: the Users page reads 50 entries at a time and Load more goes back through the
    // whole log, so it is no longer cut at 200.
    let g = "Activity log (audit_list, 50 a page)";
    let audit_first = timed(&mut shop, &mut results, g, "audit_list, first page (Users page)", "audit_list", json!({}), 50);
    assert_eq!(shown(&audit_first), audit_total.min(50), "the first page holds 50 entries, or all of them");
    assert_eq!(
        audit_first["next_offset"],
        if audit_total > 50 { json!(50) } else { Value::Null },
        "the first page of the log says where the next one starts"
    );
    let audit_second = timed(&mut shop, &mut results, g, "audit_list, page 2 (offset 50)", "audit_list", json!({"offset": 50}), 50);
    assert_eq!(shown(&audit_second), (audit_total - 50).clamp(0, 50), "page 2 holds the next 50 entries");
    assert!(
        ids_of(&audit_first).iter().all(|id| !ids_of(&audit_second).contains(id)),
        "no entry is on both pages"
    );
    let audit_big = timed(&mut shop, &mut results, g, "audit_list, limit 200, first page", "audit_list", json!({"limit": 200}), 200);
    assert_eq!(shown(&audit_big), audit_total.min(200));
    let deep = timed(&mut shop, &mut results, g, "audit_list, page at offset 50000", "audit_list", json!({"offset": 50_000}), 50);
    assert_eq!(shown(&deep), (audit_total - 50_000).clamp(0, 50), "the page at offset 50000 holds the next 50 entries");
    timed(&mut shop, &mut results, g, "audit_list + search 'product', first page", "audit_list", json!({"search": "product"}), 1);
    timed(&mut shop, &mut results, g, "audit_list + entity_type 'product', first page", "audit_list", json!({"entity_type": "product"}), 1);
    timed(&mut shop, &mut results, g, "audit_list + user 2, first page", "audit_list", json!({"user": 2}), 1);
    let audit_none = timed(&mut shop, &mut results, g, "audit_list search that matches nothing (reads every entry once)", "audit_list", json!({"search": "zzzzzz"}), 0);
    assert_eq!(audit_none["rows"], json!([]), "nothing matches");
    assert!(audit_none["next_offset"].is_null());
    // The last page of the whole log has what is left and no next page.
    let last_offset = (audit_total - 1) / 50 * 50;
    let audit_last = timed(&mut shop, &mut results, g, "audit_list, the last page of the whole log", "audit_list", json!({"offset": last_offset}), 1);
    assert_eq!(shown(&audit_last), audit_total - last_offset, "the last page holds what is left");
    assert!(audit_last["next_offset"].is_null(), "the last page has no next page");
    let audit_past_end = timed(&mut shop, &mut results, g, "audit_list, offset past the end", "audit_list", json!({"offset": audit_total + 10}), 0);
    assert_eq!(audit_past_end["rows"], json!([]));
    assert!(audit_past_end["next_offset"].is_null());

    // Payments: no screen shows the list yet. Each kind of payment is cut before the two are
    // merged, so a page costs about the page and not the whole list.
    let g = "Payments history (payments_history, 50 a page)";
    timed(&mut shop, &mut results, g, "payments_history today, first page", "payments_history", json!({"preset": "today"}), 1);
    timed(&mut shop, &mut results, g, "payments_history this_month, first page", "payments_history", json!({"preset": "this_month"}), 50);
    let pay_first = timed(&mut shop, &mut results, g, "payments_history all time, first page", "payments_history", json!({}), 50);
    assert_eq!(shown(&pay_first), payment_total.min(50), "the first page holds 50 payments, or all of them");
    assert_eq!(
        pay_first["next_offset"],
        if payment_total > 50 { json!(50) } else { Value::Null },
        "the first page of payments says where the next one starts"
    );
    let pay_second = timed(&mut shop, &mut results, g, "payments_history all time, page 2 (offset 50)", "payments_history", json!({"offset": 50}), 50);
    assert_eq!(shown(&pay_second), (payment_total - 50).clamp(0, 50), "page 2 holds the next 50 payments");
    let pay_ids = |page: &Value| -> Vec<String> {
        page["rows"].as_array().unwrap().iter().map(|payment| payment["id"].as_str().unwrap().to_owned()).collect()
    };
    assert!(
        pay_ids(&pay_first).iter().all(|id| !pay_ids(&pay_second).contains(id)),
        "no payment is on both pages"
    );
    timed(&mut shop, &mut results, g, "payments_history all time, page 5 (offset 200)", "payments_history", json!({"offset": 200}), 50);
    timed(&mut shop, &mut results, g, "payments_history all time, method cash, first page", "payments_history", json!({"method": "cash"}), 50);
    let pay_past_end = timed(&mut shop, &mut results, g, "payments_history, offset past the end", "payments_history", json!({"offset": payment_total + 10}), 0);
    assert_eq!(pay_past_end["rows"], json!([]), "past the end there are no payments");
    assert!(pay_past_end["next_offset"].is_null());

    // Reports
    let g = "Reports (sales_report)";
    let today_report = timed(&mut shop, &mut results, g, "sales_report today (the screen's start)", "sales_report", json!({"preset": "today"}), 1);
    assert!(plan.sales < 100_000 || today_report["summary"]["order_count"].as_i64().unwrap() > 0);
    timed(&mut shop, &mut results, g, "sales_report this_week", "sales_report", json!({"preset": "this_week"}), 1);
    timed(&mut shop, &mut results, g, "sales_report this_month", "sales_report", json!({"preset": "this_month"}), 1);
    // The app has no "this year" button: the owner types the two dates. The short range is the
    // last seven days; the year is the one the shop is in.
    timed(&mut shop, &mut results, g, "sales_report custom range 2026-12-11..2026-12-18", "sales_report", json!({"from_date": "2026-12-11", "to_date": "2026-12-18"}), 1);
    timed(&mut shop, &mut results, g, "sales_report custom year 2026-01-01..2026-12-31", "sales_report", json!({"from_date": "2026-01-01", "to_date": "2026-12-31"}), 1);
    timed(&mut shop, &mut results, g, "sales_report this_month + cashier", "sales_report", json!({"preset": "this_month", "cashier_id": cashier_id}), 1);
    timed(&mut shop, &mut results, g, "sales_report one shift (yesterday)", "sales_report", json!({"shift_id": yesterday_session}), 1);
    let all_report = timed(&mut shop, &mut results, g, "sales_report all time (also Settings 'count sales')", "sales_report", json!({}), 1);
    assert_eq!(
        all_report["summary"]["order_count"].as_i64().unwrap()
            + all_report["cancelled"]["count"].as_i64().unwrap(),
        counts,
        "the all-time report counted every sale"
    );

    // Drawer
    let g = "Drawer (register)";
    timed(&mut shop, &mut results, g, "register_current blind (Selling, Drawer)", "register_current", json!({"blind": true}), 1);
    timed(&mut shop, &mut results, g, "register_current with totals", "register_current", json!({}), 1);
    timed(&mut shop, &mut results, g, "register_sessions (Drawer, Reports shift menu)", "register_sessions", json!({}), DAYS as usize);
    timed(&mut shop, &mut results, g, "register_movements, today's shift (Drawer)", "register_movements", json!({"session": today_session}), 1);
    timed(&mut shop, &mut results, g, "register_movements, one past shift", "register_movements", json!({"session": middle_session}), 1);
    timed(&mut shop, &mut results, g, "register_movements, no session (no screen asks)", "register_movements", json!({}), 1);

    // Documents
    let g = "Documents (document_image)";
    timed(&mut shop, &mut results, g, "document_image receipt (a sale with a debt)", "document_image", json!({"kind": "receipt", "id": one_debt_sale}), 1);
    timed(&mut shop, &mut results, g, "document_image return_receipt", "document_image", json!({"kind": "return_receipt", "id": one_return}), 1);
    timed(&mut shop, &mut results, g, "document_image closeout (yesterday's shift)", "document_image", json!({"kind": "closeout", "id": yesterday_session}), 1);
    timed(&mut shop, &mut results, g, "document_image statement, the customer with most debts", "document_image", json!({"kind": "statement", "customer_id": top_customer}), 10);
    timed(&mut shop, &mut results, g, "document_image report this_month", "document_image", json!({"kind": "report", "preset": "this_month"}), 1);
    timed(&mut shop, &mut results, g, "document_image report all time", "document_image", json!({"kind": "report"}), 1);

    // Checkout. The first write of a new day makes the daily copy before it saves anything.
    let g = "Checkout (sale_create)";
    let price = money(sell_price);
    let received = money((sell_price + 9_999) / 10_000 * 10_000);
    safqa::db::watch_checks();
    let first = Instant::now();
    shop.sell(&[(sell_variant, 1, price.as_str())], &price, "card", None);
    let first_took = first.elapsed();
    let first_write = ms(first_took);
    print_checks("the first write of the day (makes the daily copy)", first_took, &safqa::db::take_checks());
    results.push(Measured {
        group: g,
        label: "sale_create, FIRST write of the day (makes the daily copy)".into(),
        runs: 1,
        median_ms: first_write,
        min_ms: first_write,
        max_ms: first_write,
        rows: 1,
        kilobytes: 0.0,
        text_ms: 0.0,
    });
    for (label, cash) in [("sale_create card, 1 line, later in the day", false), ("sale_create cash, 1 line, later in the day", true)] {
        let mut times = Vec::new();
        for run in 0..6 {
            let started = Instant::now();
            if cash {
                shop.sell_cash(&[(sell_variant, 1, price.as_str())], &price, &received);
            } else {
                shop.sell(&[(sell_variant, 1, price.as_str())], &price, "card", None);
            }
            if run > 0 {
                times.push(started.elapsed());
            }
        }
        times.sort();
        results.push(Measured {
            group: g,
            label: label.into(),
            runs: times.len(),
            median_ms: ms(times[times.len() / 2]),
            min_ms: ms(times[0]),
            max_ms: ms(times[times.len() - 1]),
            rows: 1,
            kilobytes: 0.0,
            text_ms: 0.0,
        });
    }
    let backups = folder_bytes(&shop.paths.backups);
    println!("backups folder after the first write: {:.1} MB", backups as f64 / 1_048_576.0);

    // The same queries without the Rust around them, to say what the database takes.
    let conn = Connection::open_with_flags(&shop.paths.database, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let today_from = today_start;
    let today_to = today_start + DAY;
    let month_from = today_start - 17 * DAY;
    let sales_headers = "SELECT s.id, s.order_number, s.occurred_at, s.total_cents,
        s.status, s.method, s.amount_paid_cents, s.remaining_cents, s.created_by, u.username,
        s.is_cancelled, s.client_reference, s.notes, receipt.response_json, s.cash_received_cents
        FROM sales s LEFT JOIN users u ON u.id=s.created_by
        LEFT JOIN operation_receipts receipt ON receipt.client_reference=s.client_reference
            AND receipt.command='sale_create'
        WHERE (?1 IS NULL OR s.occurred_at >= ?1) AND (?2 IS NULL OR s.occurred_at < ?2)
          AND (?3 IS NULL OR s.status=?3) AND (?4 IS NULL OR s.method=?4)
          AND (?5 IS NULL OR s.is_cancelled=?5)
          AND (?6 IS NULL OR instr(CAST(s.order_number AS TEXT), lower(?6)) > 0
                          OR instr(lower(u.username), lower(?6)) > 0
                          OR EXISTS(SELECT 1 FROM debts d JOIN customers c ON c.id=d.customer_id WHERE d.sale_id=s.id
                                    AND (instr(lower(c.name), lower(?6)) > 0 OR instr(c.phone, ?6)>0)))
        ORDER BY s.occurred_at DESC, s.id ASC";
    let period = |from: i64, to: i64| vec![Sql::Integer(from), Sql::Integer(to), Sql::Null, Sql::Null, Sql::Null, Sql::Null];
    probe(&conn, &mut results, "sales header query, today (no projection)", sales_headers, period(today_from, today_to));
    probe(&conn, &mut results, "sales header query, this month", sales_headers, period(month_from, today_to));
    probe(&conn, &mut results, "sales header query, all time", sales_headers, nulls(6));
    let report_sales = "SELECT is_cancelled AND NOT EXISTS(SELECT 1 FROM sale_returns r WHERE r.sale_id=sales.id AND r.is_cancel=1),
                total_cents, amount_paid_cents, remaining_cents, method, status,
                (SELECT COALESCE(SUM(p.amount_cents), 0) FROM sale_payments p
                 JOIN debt_payments dp ON dp.id=p.debt_payment_id
                 WHERE p.sale_id=sales.id AND dp.reversed_at IS NULL)
         FROM sales
         WHERE (?1 IS NULL OR occurred_at >= ?1) AND (?2 IS NULL OR occurred_at < ?2)
           AND (?3 IS NULL OR created_by=?3)";
    probe(&conn, &mut results, "report: sale totals query, today", report_sales, vec![Sql::Integer(today_from), Sql::Integer(today_to), Sql::Null]);
    probe(&conn, &mut results, "report: sale totals query, all time", report_sales, nulls(3));
    let report_items = "SELECT i.product_id, i.variant_id, i.product_name, i.variant_name, i.quantity, i.line_total_cents
         FROM sale_items i JOIN sales s ON s.id=i.sale_id
         WHERE (s.is_cancelled=0 OR EXISTS(SELECT 1 FROM sale_returns r WHERE r.sale_id=s.id AND r.is_cancel=1))
           AND (?1 IS NULL OR s.occurred_at >= ?1) AND (?2 IS NULL OR s.occurred_at < ?2)
           AND (?3 IS NULL OR s.created_by=?3)";
    probe(&conn, &mut results, "report: sold items query, today", report_items, vec![Sql::Integer(today_from), Sql::Integer(today_to), Sql::Null]);
    probe(&conn, &mut results, "report: sold items query, all time", report_items, nulls(3));
    let audit_sql = "SELECT a.id, a.user_id, u.username, a.action, a.entity_type, a.entity_id,
                 a.occurred_at, a.details_json,
                 COALESCE(target_user.username, product.name, '#' || sale.order_number, customer.name, debt_customer.name)
          FROM audit_log a
          LEFT JOIN users u ON u.id = a.user_id
          LEFT JOIN users target_user ON a.entity_type = 'user' AND target_user.id = a.entity_id
          LEFT JOIN products product ON a.entity_type = 'product' AND product.id = a.entity_id
          LEFT JOIN sales sale ON a.entity_type = 'sale' AND sale.id = a.entity_id
          LEFT JOIN debts debt ON a.entity_type = 'debt' AND debt.id = a.entity_id
          LEFT JOIN customers customer ON a.entity_type='customer' AND customer.id=a.entity_id
          LEFT JOIN customers debt_customer ON debt_customer.id=debt.customer_id
          WHERE (?1 IS NULL OR a.action = ?1)
            AND (?2 IS NULL OR a.entity_type = ?2)
            AND (?3 IS NULL OR a.user_id = ?3)
            AND (?4 IS NULL OR instr(lower(a.action), lower(?4)) > 0
                 OR instr(lower(a.entity_type), lower(?4)) > 0
                 OR instr(lower(u.username), lower(?4)) > 0)
          ORDER BY a.occurred_at DESC, a.id DESC
          LIMIT COALESCE(?5, -1)";
    probe(&conn, &mut results, "audit query, limit 200", audit_sql, vec![Sql::Null, Sql::Null, Sql::Null, Sql::Null, Sql::Integer(200)]);
    probe(&conn, &mut results, "audit query, limit 200 + search 'product'", audit_sql, vec![Sql::Null, Sql::Null, Sql::Null, Sql::Text("product".into()), Sql::Integer(200)]);
    probe(&conn, &mut results, "audit query, no limit", audit_sql, nulls(5));
    let debt_headers = "SELECT id, customer_name, sale_id, original_amount_cents,
        remaining_balance_cents, status, notes, created_by, created_at, updated_at, customer_id, phone
        FROM (SELECT d.id, c.name AS customer_name, d.sale_id, d.original_amount_cents,
            d.remaining_balance_cents,
            CASE WHEN EXISTS(SELECT 1 FROM sales s WHERE s.id=d.sale_id AND s.is_cancelled=1)
                 THEN 'cancelled' ELSE d.status END AS status,
            d.notes, d.created_by, d.created_at, d.updated_at, d.customer_id, c.phone
            FROM debts d JOIN customers c ON c.id=d.customer_id)
        WHERE (?1 IS NULL OR instr(lower(customer_name), lower(?1)) > 0 OR instr(phone, ?1)>0)
          AND (?2 IS NULL OR status=?2)
        ORDER BY created_at DESC, id ASC";
    probe(&conn, &mut results, "debt headers query, no filter", debt_headers, nulls(2));
    let debt_payments = "SELECT p.id, p.debt_id, p.amount_cents, p.method, p.occurred_at, p.recorded_by,
                    p.client_reference IS NOT NULL,
                    p.method='cash' AND EXISTS(
                        SELECT 1 FROM register_movements m
                        WHERE m.debt_payment_id=p.id AND m.kind='debt_payment' AND m.method='cash'
                          AND (m.sale_id IS NULL OR m.sale_id=?2)), p.reversed_at
                 FROM debt_payments p WHERE p.debt_id=?1 ORDER BY p.occurred_at DESC, p.id ASC";
    probe(&conn, &mut results, "one debt's payments query (run once per debt)", debt_payments, vec![Sql::Integer(middle_debt), Sql::Null]);
    let ledger_debts = "SELECT d.id, d.original_amount_cents, d.remaining_balance_cents,
                    CASE WHEN s.is_cancelled=1 THEN 'cancelled' ELSE d.status END,
                    d.created_at, d.sale_id, s.order_number, d.notes
             FROM debts d LEFT JOIN sales s ON s.id = d.sale_id
             WHERE d.customer_id=?1";
    probe(&conn, &mut results, "ledger: the customer's debts query", ledger_debts, vec![Sql::Integer(top_customer)]);
    let ledger_payments = "SELECT p.id, p.amount_cents, p.method, p.occurred_at, p.debt_id, p.recorded_by, p.reversed_at
             FROM debts d JOIN debt_payments p ON p.debt_id = d.id
             WHERE d.customer_id=?1";
    probe(&conn, &mut results, "ledger: the customer's payments query", ledger_payments, vec![Sql::Integer(top_customer)]);
    let history_payments = "SELECT kind, payment_id, amount_cents, method, occurred_at, parent_id,
                    customer_name, order_number, recorded_by, cancelled
             FROM (
                 SELECT 'sale' AS kind, p.id AS payment_id, p.amount_cents, p.method,
                        p.occurred_at, s.id AS parent_id, '' AS customer_name,
                        s.order_number, p.recorded_by, s.is_cancelled OR dp.reversed_at IS NOT NULL AS cancelled
                 FROM sale_payments p JOIN sales s ON s.id=p.sale_id
                 LEFT JOIN debt_payments dp ON dp.id=p.debt_payment_id
                 UNION ALL
                 SELECT 'debt', p.id, p.amount_cents, p.method, p.occurred_at, d.id,
                        c.name, NULL, p.recorded_by, d.status='cancelled' OR p.reversed_at IS NOT NULL
                 FROM debt_payments p JOIN debts d ON d.id=p.debt_id
                 JOIN customers c ON c.id=d.customer_id
                 WHERE d.sale_id IS NULL
             )
             WHERE (?1 IS NULL OR occurred_at >= ?1) AND (?2 IS NULL OR occurred_at < ?2)
               AND (?3 IS NULL OR method=?3)
             ORDER BY occurred_at DESC, kind ASC, payment_id ASC";
    probe(&conn, &mut results, "payments history query, today", history_payments, vec![Sql::Integer(today_from), Sql::Integer(today_to), Sql::Null]);
    probe(&conn, &mut results, "payments history query, all time", history_payments, nulls(3));
    let sessions_sql = "SELECT s.id, s.status, s.opened_at, s.closed_at,
        s.opening_float_cents, s.closing_count_cents, s.expected_total_cents, s.difference_cents,
        s.opened_by, s.closed_by, s.opening_note, s.closing_note,
        opener.username, closer.username, s.opening_difference_cents
        FROM register_sessions s
        LEFT JOIN users opener ON opener.id = s.opened_by
        LEFT JOIN users closer ON closer.id = s.closed_by ORDER BY s.opened_at DESC, s.id DESC";
    probe(&conn, &mut results, "drawer sessions query", sessions_sql, vec![]);

    // Whole-database work: what start-up and the first write of a day repeat. The app checks
    // the file with these same two pragmas several times on each of those two paths.
    probe(&conn, &mut results, "whole database: PRAGMA integrity_check", "PRAGMA integrity_check", vec![]);
    probe(&conn, &mut results, "whole database: PRAGMA foreign_key_check", "PRAGMA foreign_key_check", vec![]);
    {
        let database = shop.paths.database.clone();
        let copy_path = shop.paths.root.join("speed-copy.tmp");
        let mut time_once = |label: &str, work: &mut dyn FnMut()| {
            let started = Instant::now();
            work();
            let took = started.elapsed();
            results.push(Measured {
                group: "SQL alone",
                label: label.to_owned(),
                runs: 1,
                median_ms: ms(took),
                min_ms: ms(took),
                max_ms: ms(took),
                rows: 1,
                kilobytes: 0.0,
                text_ms: 0.0,
            });
        };
        time_once("whole database: copy the file once", &mut || {
            std::fs::copy(&database, &copy_path).unwrap();
        });
        time_once("whole database: SHA-256 of the file once", &mut || {
            use sha2::{Digest, Sha256};
            use std::io::Read;
            let mut file = std::fs::File::open(&copy_path).unwrap();
            let mut hash = Sha256::new();
            let mut buffer = vec![0u8; 65536];
            loop {
                let count = file.read(&mut buffer).unwrap();
                if count == 0 {
                    break;
                }
                hash.update(&buffer[..count]);
            }
            let _ = hash.finalize();
        });
        let _ = std::fs::remove_file(&copy_path);
        time_once("whole database: safqa::db::validate (one full check, as the app runs it)", &mut || {
            safqa::db::validate(&conn).expect("the big shop validates");
        });
        time_once("whole database: safqa::db::inspect (copy the file, then one full check)", &mut || {
            safqa::db::inspect(&database).expect("the big shop inspects");
        });
    }

    // ---- Proposed rewrites. They are not in the app. They ask the same questions the way
    // Phase 7 will ask them, so the targets in the plan rest on a measurement and not a guess.
    let proposed = "Proposed SQL (test only)";
    let low = "-9223372036854775807";
    let high = "9223372036854775807";
    let sale_filters = format!(
        "s.occurred_at >= COALESCE(?1, {low}) AND s.occurred_at < COALESCE(?2, {high})
          AND (?3 IS NULL OR s.status=?3) AND (?4 IS NULL OR s.method=?4)
          AND (?5 IS NULL OR s.is_cancelled=?5)
          AND (?6 IS NULL OR instr(CAST(s.order_number AS TEXT), lower(?6)) > 0
                          OR instr(lower(u.username), lower(?6)) > 0
                          OR EXISTS(SELECT 1 FROM debts d JOIN customers c ON c.id=d.customer_id WHERE d.sale_id=s.id
                                    AND (instr(lower(c.name), lower(?6)) > 0 OR instr(c.phone, ?6)>0)))"
    );
    let page_headers = |order: &str| {
        format!(
            "SELECT s.id, s.order_number, s.occurred_at, s.total_cents,
        s.status, s.method, s.amount_paid_cents, s.remaining_cents, s.created_by, u.username,
        s.is_cancelled, s.client_reference, s.notes, receipt.response_json, s.cash_received_cents
        FROM sales s LEFT JOIN users u ON u.id=s.created_by
        LEFT JOIN operation_receipts receipt ON receipt.client_reference=s.client_reference
            AND receipt.command='sale_create'
        WHERE {sale_filters}
        ORDER BY {order}, s.id ASC LIMIT 51 OFFSET ?7"
        )
    };
    let page_ids = |order: &str| {
        format!(
            "SELECT s.id FROM sales s LEFT JOIN users u ON u.id=s.created_by
        WHERE {sale_filters}
        ORDER BY {order}, s.id ASC LIMIT 51 OFFSET ?7"
        )
    };
    let summary_sql = format!(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN s.is_cancelled=0 OR EXISTS(SELECT 1 FROM sale_returns r WHERE r.sale_id=s.id AND r.is_cancel=1) THEN 1 END), 0),
                COALESCE(SUM(CASE WHEN s.is_cancelled=0 OR EXISTS(SELECT 1 FROM sale_returns r WHERE r.sale_id=s.id AND r.is_cancel=1) THEN s.total_cents END), 0)
         FROM sales s LEFT JOIN users u ON u.id=s.created_by
         WHERE {sale_filters}"
    );
    let at = |from: Option<i64>, to: Option<i64>, search: Option<&str>, status: Option<&str>, offset: i64| -> Vec<Sql> {
        vec![
            from.map_or(Sql::Null, Sql::Integer),
            to.map_or(Sql::Null, Sql::Integer),
            status.map_or(Sql::Null, |text| Sql::Text(text.into())),
            Sql::Null,
            Sql::Null,
            search.map_or(Sql::Null, |text| Sql::Text(text.into())),
            Sql::Integer(offset),
        ]
    };
    let newest = page_headers("s.occurred_at DESC");
    probe_in(proposed, &conn, &mut results, "sales page 1 (51 rows), today", &newest, at(Some(today_from), Some(today_to), None, None, 0));
    probe_in(proposed, &conn, &mut results, "sales page 1, this month", &newest, at(Some(month_from), Some(today_to), None, None, 0));
    probe_in(proposed, &conn, &mut results, "sales page 1, all time", &newest, at(None, None, None, None, 0));
    probe_in(proposed, &conn, &mut results, "sales page 5 (offset 200), all time", &newest, at(None, None, None, None, 200));
    probe_in(proposed, &conn, &mut results, "sales page 1, all time, status debt", &newest, at(None, None, None, Some("debt"), 0));
    probe_in(proposed, &conn, &mut results, "sales page 1, all time + search 'Ahmad'", &newest, at(None, None, Some("Ahmad"), None, 0));
    probe_in(proposed, &conn, &mut results, "sales page 1, all time + search '12345'", &newest, at(None, None, Some("12345"), None, 0));
    probe_in(proposed, &conn, &mut results, "sales page 1, all time + search with no match", &newest, at(None, None, Some("zzzzzz"), None, 0));
    probe_in(proposed, &conn, &mut results, "sales page 1, all time, ordering -total (ids only)", &page_ids("s.total_cents DESC"), at(None, None, None, None, 0));
    probe_in(proposed, &conn, &mut results, "sales page 1, all time, ordering -total (full headers)", &page_headers("s.total_cents DESC"), at(None, None, None, None, 0));
    probe_in(proposed, &conn, &mut results, "sales summary (count and revenue), today", &summary_sql, at(Some(today_from), Some(today_to), None, None, 0)[..6].to_vec());
    probe_in(proposed, &conn, &mut results, "sales summary, this month", &summary_sql, at(Some(month_from), Some(today_to), None, None, 0)[..6].to_vec());
    probe_in(proposed, &conn, &mut results, "sales summary, all time", &summary_sql, at(None, None, None, None, 0)[..6].to_vec());
    probe_in(proposed, &conn, &mut results, "sales summary, all time + search 'Ahmad'", &summary_sql, at(None, None, Some("Ahmad"), None, 0)[..6].to_vec());
    let sargable_bounds = |column: &str| format!("{column} >= COALESCE(?1, {low}) AND {column} < COALESCE(?2, {high})");
    let report_bounds = |column: &str| format!("({column} >= COALESCE(?1, {low}) AND {column} < COALESCE(?2, {high}))");
    let today3 = || vec![Sql::Integer(today_from), Sql::Integer(today_to), Sql::Null];
    let all3 = || vec![Sql::Null, Sql::Null, Sql::Null];
    let sale_totals_sargable = format!(
        "SELECT is_cancelled AND NOT EXISTS(SELECT 1 FROM sale_returns r WHERE r.sale_id=sales.id AND r.is_cancel=1),
                total_cents, amount_paid_cents, remaining_cents, method, status,
                (SELECT COALESCE(SUM(p.amount_cents), 0) FROM sale_payments p
                 JOIN debt_payments dp ON dp.id=p.debt_payment_id
                 WHERE p.sale_id=sales.id AND dp.reversed_at IS NULL)
         FROM sales WHERE {} AND (?3 IS NULL OR created_by=?3)",
        sargable_bounds("occurred_at")
    );
    probe_in(proposed, &conn, &mut results, "report: sale totals, today, bounds usable by the index", &sale_totals_sargable, today3());
    probe_in(proposed, &conn, &mut results, "report: sale totals, all time, same query", &sale_totals_sargable, all3());
    let items_sargable = format!(
        "SELECT i.product_id, i.variant_id, i.product_name, i.variant_name, i.quantity, i.line_total_cents
         FROM sale_items i JOIN sales s ON s.id=i.sale_id
         WHERE (s.is_cancelled=0 OR EXISTS(SELECT 1 FROM sale_returns r WHERE r.sale_id=s.id AND r.is_cancel=1))
           AND {} AND (?3 IS NULL OR s.created_by=?3)
         UNION ALL
         SELECT i.product_id, i.variant_id, i.product_name, i.variant_name, -l.quantity, l.value_cents
         FROM sale_return_lines l JOIN sale_returns r ON r.id=l.return_id JOIN sale_items i ON i.id=l.item_id
         WHERE {} AND (?3 IS NULL OR r.actor_id=?3)",
        sargable_bounds("s.occurred_at"),
        sargable_bounds("r.occurred_at")
    );
    probe_in(proposed, &conn, &mut results, "report: sold items and returned lines, today", &items_sargable, today3());
    probe_in(proposed, &conn, &mut results, "report: sold items and returned lines, all time", &items_sargable, all3());
    let collections_sargable = format!(
        "SELECT p.amount_cents FROM sale_payments p JOIN sales s ON s.id=p.sale_id
         WHERE (s.is_cancelled=0 OR EXISTS(SELECT 1 FROM sale_returns r WHERE r.sale_id=s.id AND r.is_cancel=1))
           AND EXISTS(SELECT 1 FROM debt_payments dp WHERE dp.id=p.debt_payment_id AND dp.reversed_at IS NULL)
           AND {} AND (?3 IS NULL OR p.recorded_by=?3)
         UNION ALL
         SELECT p.amount_cents FROM debt_payments p JOIN debts d ON d.id=p.debt_id
         WHERE d.sale_id IS NULL AND p.reversed_at IS NULL
           AND {} AND (?3 IS NULL OR p.recorded_by=?3)",
        report_bounds("p.occurred_at"),
        report_bounds("p.occurred_at")
    );
    probe_in(proposed, &conn, &mut results, "report: collections (both kinds), today", &collections_sargable, today3());
    probe_in(proposed, &conn, &mut results, "report: collections (both kinds), all time", &collections_sargable, all3());
    let returns_sargable = format!(
        "SELECT is_cancel, value_cents, debt_reduced_cents, cash_cents, card_cents, other_cents FROM sale_returns
         WHERE {} AND (?3 IS NULL OR actor_id=?3)",
        sargable_bounds("occurred_at")
    );
    probe_in(proposed, &conn, &mut results, "report: returns, today", &returns_sargable, today3());
    probe_in(proposed, &conn, &mut results, "report: returns, all time", &returns_sargable, all3());
    let manual_sargable = format!(
        "SELECT original_amount_cents FROM debts WHERE sale_id IS NULL AND {} AND (?3 IS NULL OR created_by=?3)",
        sargable_bounds("created_at")
    );
    probe_in(proposed, &conn, &mut results, "report: manual debts, today", &manual_sargable, today3());
    let balances = "SELECT c.id, c.name, c.phone, c.note, c.credit_limit_cents,
                COALESCE((SELECT SUM(d.remaining_balance_cents) FROM debts d
                          WHERE d.customer_id=c.id AND d.status='open'
                            AND NOT EXISTS(SELECT 1 FROM sales s WHERE s.id=d.sale_id AND s.is_cancelled=1)), 0)
         FROM customers c WHERE ?1 IS NULL OR instr(lower(c.name), lower(?1))>0 OR instr(COALESCE(c.phone,''), ?1)>0
         ORDER BY lower(c.name), c.id";
    probe_in(proposed, &conn, &mut results, "customers with balances, one query for all 400", balances, nulls(1));
    let balances_grouped = "SELECT c.id, c.name, c.phone, c.note, c.credit_limit_cents, COALESCE(owed.total, 0)
         FROM customers c LEFT JOIN (
             SELECT d.customer_id, SUM(d.remaining_balance_cents) AS total FROM debts d
             WHERE d.status='open' AND NOT EXISTS(SELECT 1 FROM sales s WHERE s.id=d.sale_id AND s.is_cancelled=1)
             GROUP BY d.customer_id) owed ON owed.customer_id=c.id
         WHERE ?1 IS NULL OR instr(lower(c.name), lower(?1))>0 OR instr(COALESCE(c.phone,''), ?1)>0
         ORDER BY lower(c.name), c.id";
    probe_in(proposed, &conn, &mut results, "customers with balances, grouped once", balances_grouped, nulls(1));
    let audit_page = audit_sql.replace("LIMIT COALESCE(?5, -1)", "LIMIT 51 OFFSET ?5");
    probe_in(proposed, &conn, &mut results, "audit page 1 (51 rows)", &audit_page, vec![Sql::Null, Sql::Null, Sql::Null, Sql::Null, Sql::Integer(0)]);
    probe_in(proposed, &conn, &mut results, "audit page 1000 (offset 50000)", &audit_page, vec![Sql::Null, Sql::Null, Sql::Null, Sql::Null, Sql::Integer(50_000)]);
    probe_in(proposed, &conn, &mut results, "audit page 1 + search with no match", &audit_page, vec![Sql::Null, Sql::Null, Sql::Null, Sql::Text("zzzzzz".into()), Sql::Integer(0)]);
    probe_in(proposed, &conn, &mut results, "audit page 1 + entity_type 'user' (rare)", &audit_page, vec![Sql::Null, Sql::Text("user".into()), Sql::Null, Sql::Null, Sql::Integer(0)]);
    let debt_page = debt_headers.replace("ORDER BY created_at DESC, id ASC", "ORDER BY created_at DESC, id ASC LIMIT 21 OFFSET ?3");
    probe_in(proposed, &conn, &mut results, "debts page 1 (21 rows), all, with debts_created (migration 8)", &debt_page, vec![Sql::Null, Sql::Null, Sql::Integer(0)]);
    probe_in(proposed, &conn, &mut results, "debts page 1, open + search 'Ahmad', with debts_created (migration 8)", &debt_page, vec![Sql::Text("Ahmad".into()), Sql::Text("open".into()), Sql::Integer(0)]);
    let payments_page = history_payments.replace("ORDER BY occurred_at DESC, kind ASC, payment_id ASC", "ORDER BY occurred_at DESC, kind ASC, payment_id ASC LIMIT 51 OFFSET ?4");
    probe_in(proposed, &conn, &mut results, "payments history page 1, all time, no index change", &payments_page, vec![Sql::Null, Sql::Null, Sql::Null, Sql::Integer(0)]);

    let payments_halves = format!(
        "SELECT kind, payment_id, amount_cents, method, occurred_at, parent_id,
                customer_name, order_number, recorded_by, cancelled
         FROM (
             SELECT * FROM (
                 SELECT 'sale' AS kind, p.id AS payment_id, p.amount_cents, p.method,
                        p.occurred_at, s.id AS parent_id, '' AS customer_name,
                        s.order_number, p.recorded_by, s.is_cancelled OR dp.reversed_at IS NOT NULL AS cancelled
                 FROM sale_payments p JOIN sales s ON s.id=p.sale_id
                 LEFT JOIN debt_payments dp ON dp.id=p.debt_payment_id
                 WHERE p.occurred_at >= COALESCE(?1, {low}) AND p.occurred_at < COALESCE(?2, {high})
                   AND (?3 IS NULL OR p.method=?3)
                 ORDER BY p.occurred_at DESC, p.id ASC LIMIT ?4)
             UNION ALL
             SELECT * FROM (
                 SELECT 'debt', p.id, p.amount_cents, p.method, p.occurred_at, d.id,
                        c.name, NULL, p.recorded_by, d.status='cancelled' OR p.reversed_at IS NOT NULL
                 FROM debt_payments p JOIN debts d ON d.id=p.debt_id
                 JOIN customers c ON c.id=d.customer_id
                 WHERE d.sale_id IS NULL
                   AND p.occurred_at >= COALESCE(?1, {low}) AND p.occurred_at < COALESCE(?2, {high})
                   AND (?3 IS NULL OR p.method=?3)
                 ORDER BY p.occurred_at DESC, p.id ASC LIMIT ?4)
         )
         ORDER BY occurred_at DESC, kind ASC, payment_id ASC LIMIT 51 OFFSET ?5"
    );
    probe_in(proposed, &conn, &mut results, "payments history page 1, all time, each half cut at 51 first", &payments_halves,
        vec![Sql::Null, Sql::Null, Sql::Null, Sql::Integer(51), Sql::Integer(0)]);
    probe_in(proposed, &conn, &mut results, "payments history page 1, today, each half cut at 51 first", &payments_halves,
        vec![Sql::Integer(today_from), Sql::Integer(today_to), Sql::Null, Sql::Integer(51), Sql::Integer(0)]);
    probe_in(proposed, &conn, &mut results, "payments history page 5 (offset 200), all time", &payments_halves,
        vec![Sql::Null, Sql::Null, Sql::Null, Sql::Integer(251), Sql::Integer(200)]);

    print_table(&results);

    // Why: the plans of the queries above.
    println!("\n==== query plans (EXPLAIN QUERY PLAN) ====");
    plan_of(&conn, "sales_list, today", sales_headers, &period(today_from, today_to));
    plan_of(&conn, "sales_list, all time", sales_headers, &nulls(6));
    plan_of(&conn, "sales_list, one sale's items", "SELECT id, sale_id, product_id, product_name, variant_id, variant_name,
                    unit_price_cents, quantity, line_total_cents
                 FROM sale_items WHERE sale_id=?1 ORDER BY id ASC", &[Sql::Integer(1)]);
    plan_of(&conn, "sales_list, one sale's payments", "SELECT p.id, p.sale_id, p.amount_cents, p.method, p.occurred_at, p.recorded_by,
                    p.debt_payment_id,
                    p.method='cash' AND (
                        EXISTS(SELECT 1 FROM register_movements m
                               WHERE m.sale_payment_id=p.id AND m.kind='sale' AND m.method='cash'
                                 AND (m.sale_id IS NULL OR m.sale_id=p.sale_id))
                        OR EXISTS(SELECT 1 FROM register_movements m
                                  WHERE m.debt_payment_id=p.debt_payment_id
                                    AND m.kind='debt_payment' AND m.method='cash'
                                    AND (m.sale_id IS NULL OR m.sale_id=p.sale_id)))
                 FROM sale_payments p WHERE p.sale_id=?1
                   AND NOT EXISTS(SELECT 1 FROM debt_payments dp WHERE dp.id=p.debt_payment_id AND dp.reversed_at IS NOT NULL)
                 ORDER BY p.occurred_at DESC, p.id ASC", &[Sql::Integer(1)]);
    plan_of(&conn, "sales_list, one sale's returns", "SELECT id, is_cancel, value_cents, debt_reduced_cents, cash_cents, card_cents, other_cents, drawer_cash_cents, reason, actor_id, occurred_at, client_reference
                 FROM sale_returns WHERE sale_id=?1 ORDER BY id", &[Sql::Integer(1)]);
    plan_of(&conn, "debts_list, no filter", debt_headers, &nulls(2));
    plan_of(&conn, "debts_list, one debt's payments", debt_payments, &[Sql::Integer(1), Sql::Null]);
    plan_of(&conn, "customers_list, one balance", "SELECT remaining_balance_cents FROM debts d WHERE customer_id=?1 AND status='open'
           AND NOT EXISTS(SELECT 1 FROM sales s WHERE s.id=d.sale_id AND s.is_cancelled=1)", &[Sql::Integer(1)]);
    plan_of(&conn, "customer_ledger, debts", ledger_debts, &[Sql::Integer(1)]);
    plan_of(&conn, "customer_ledger, payments", ledger_payments, &[Sql::Integer(1)]);
    plan_of(&conn, "sales_report, sale totals, today", report_sales, &[Sql::Integer(today_from), Sql::Integer(today_to), Sql::Null]);
    plan_of(&conn, "sales_report, sold items, today", report_items, &[Sql::Integer(today_from), Sql::Integer(today_to), Sql::Null]);
    plan_of(&conn, "sales_report, returns, today", "SELECT is_cancel, value_cents, debt_reduced_cents, cash_cents, card_cents, other_cents
         FROM sale_returns
         WHERE (?1 IS NULL OR occurred_at >= ?1) AND (?2 IS NULL OR occurred_at < ?2)
           AND (?3 IS NULL OR actor_id=?3)", &[Sql::Integer(today_from), Sql::Integer(today_to), Sql::Null]);
    plan_of(&conn, "sales_report, collections on sales, today", "SELECT p.amount_cents
         FROM sale_payments p JOIN sales s ON s.id=p.sale_id
         WHERE (s.is_cancelled=0 OR EXISTS(SELECT 1 FROM sale_returns r WHERE r.sale_id=s.id AND r.is_cancel=1))
           AND EXISTS(SELECT 1 FROM debt_payments dp WHERE dp.id=p.debt_payment_id AND dp.reversed_at IS NULL)
           AND (?1 IS NULL OR p.occurred_at >= ?1) AND (?2 IS NULL OR p.occurred_at < ?2)
           AND (?3 IS NULL OR p.recorded_by=?3)", &[Sql::Integer(today_from), Sql::Integer(today_to), Sql::Null]);
    plan_of(&conn, "audit_list, limit 200", audit_sql, &[Sql::Null, Sql::Null, Sql::Null, Sql::Null, Sql::Integer(200)]);
    plan_of(&conn, "audit_list, search", audit_sql, &[Sql::Null, Sql::Null, Sql::Null, Sql::Text("product".into()), Sql::Integer(200)]);
    plan_of(&conn, "payments_history, today", history_payments, &[Sql::Integer(today_from), Sql::Integer(today_to), Sql::Null]);
    plan_of(&conn, "register_sessions", sessions_sql, &[]);
    plan_of(&conn, "register_movements, one session", "SELECT id, session_id, kind, amount_cents, reason, sale_id,
    sale_payment_id, debt_payment_id, method, created_by, occurred_at FROM register_movements WHERE session_id = ?1 ORDER BY occurred_at DESC, id DESC", &[Sql::Integer(1)]);
    plan_of(&conn, "register: drawer cash of one session", "SELECT kind, amount_cents FROM register_movements WHERE session_id = ?1 AND method = 'cash'", &[Sql::Integer(1)]);
    plan_of(&conn, "products_list", "SELECT p.id,p.name,p.category,p.price_cents,p.is_active,p.created_at,p.updated_at,
             v.id,v.product_id,v.name,v.price_cents,v.is_active,v.sort_order
             FROM products p LEFT JOIN product_variants v ON v.product_id=p.id
             WHERE (?1 IS NULL OR instr(lower(p.name), lower(?1)) > 0
               OR instr(lower(p.category), lower(?1)) > 0
               OR EXISTS(SELECT 1 FROM product_variants matched
                 WHERE matched.product_id=p.id AND instr(lower(matched.name), lower(?1)) > 0))
             AND (?2 IS NULL OR p.category=?2) AND (?3 IS NULL OR p.is_active=?3)
             ORDER BY p.name ASC,p.id ASC,v.sort_order ASC,v.id ASC", &nulls(3));
    // `debts_created` now comes with the app (migration 8), so the plans below already use it.
    {
        println!("\n==== query plans of the proposed rewrites ====");
        plan_of(&conn, "sales page 1, all time, default order", &newest, &at(None, None, None, None, 0));
        plan_of(&conn, "sales page 1, all time + search", &newest, &at(None, None, Some("Ahmad"), None, 0));
        plan_of(&conn, "sales page 1, all time, -total", &page_ids("s.total_cents DESC"), &at(None, None, None, None, 0));
        plan_of(&conn, "sales summary, this month", &summary_sql, &at(Some(month_from), Some(today_to), None, None, 0)[..6]);
        plan_of(&conn, "report: sale totals, today", &sale_totals_sargable, &today3());
        plan_of(&conn, "report: sold items and returned lines, today", &items_sargable, &today3());
        plan_of(&conn, "report: collections, today", &collections_sargable, &today3());
        plan_of(&conn, "debts page 1, with debts_created", &debt_page, &[Sql::Null, Sql::Null, Sql::Integer(0)]);
        plan_of(&conn, "debts page 1 open + search, with debts_created", &debt_page, &[Sql::Text("Ahmad".into()), Sql::Text("open".into()), Sql::Integer(0)]);
    }
    println!(
        "\nsummary: database {:.0} MB, app start {:.1} s, {} sales, built in {:.0} s",
        database_bytes as f64 / 1_048_576.0, startup.as_secs_f64(), counts, built.seconds
    );

    // Both are printed before either can fail.
    let limits = [
        ("opening the shop", startup, OPEN_LIMIT),
        ("the first change of the day with its daily copy", first_took, FIRST_CHANGE_LIMIT),
    ];
    for (what, took, limit) in limits {
        println!("{what}: {:.1} s, limit {} s", took.as_secs_f64(), limit.as_secs());
    }
    if !cfg!(debug_assertions) {
        let over: Vec<&str> = limits
            .iter()
            .filter(|(_, took, limit)| took > limit)
            .map(|(what, _, _)| *what)
            .collect();
        assert!(over.is_empty(), "over the speed limit: {over:?}");
    }
}
