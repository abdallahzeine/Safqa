//! The `Shop` test helper.
//!
//! A test talks to the app exactly like the desktop window does: it sends the same
//! JSON to the same `*_commands.rs` functions that `src/commands.rs` calls, and gets
//! the same JSON back. Every `Shop` lives in its own temporary folder, so a test can
//! never touch real shop data.
#![allow(dead_code)]

use safqa::{
    audit_commands, auth_commands, candidate, catalog_commands,
    daily_backup::{DailyBackup, ensure_daily_backup},
    db::Paths,
    debt_commands, document_commands,
    dto::{self, Empty, PublicEnvelope},
    error::{ApiError, Result as ApiResult},
    failure_log,
    maintenance_commands::{self, RestorePreparation},
    operation_commands, print_commands,
    printer::{FakePrinter, PrintLimits},
    register_commands, report_commands, sales_commands, settings_commands, staff_commands,
    state::Store,
    time::{UtcMicros, set_test_now},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use uuid::Uuid;

pub fn wait_for(mut ready: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !ready() {
        assert!(
            std::time::Instant::now() < deadline,
            "condition not met within 30 seconds"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub fn cancel_input(id: &Value) -> Value {
    json!({"id": id, "reason": "Wrong order", "client_reference": Uuid::new_v4().to_string()})
}

/// Take the shop one step back from migration 12: no shift links on sales, returns, debt payments
/// and debts, and none of their indexes. Edit a shop that is stopped.
pub fn remove_shift_links(connection: &rusqlite::Connection) {
    connection
        .execute_batch(
            "DROP INDEX sales_shift;
             DROP INDEX sale_returns_shift;
             DROP INDEX debt_payments_shift;
             DROP INDEX debt_payments_reversed_shift;
             DROP INDEX debts_hand_added_shift;
             ALTER TABLE sales DROP COLUMN shift_id;
             ALTER TABLE sale_returns DROP COLUMN shift_id;
             ALTER TABLE debt_payments DROP COLUMN shift_id;
             ALTER TABLE debt_payments DROP COLUMN reversed_shift_id;
             ALTER TABLE debts DROP COLUMN hand_added_shift_id;",
        )
        .expect("remove the shift links of version 12");
}

/// Take the shop one step back from migration 11: the table of saved operations is the one that
/// migration 5 left, which does not know `customer_payment_create`. Edit a shop that is stopped.
pub fn remove_customer_payment_schema(connection: &rusqlite::Connection) {
    remove_shift_links(connection);
    let migration = safqa::migrations::MIGRATIONS[4].sql;
    let start = migration.find("CREATE TABLE operation_receipts").unwrap();
    let table = migration[start..].split_once("STRICT;").unwrap().0;
    connection
        .execute_batch(&format!(
            "ALTER TABLE operation_receipts RENAME TO adjusted_operation_receipts;
         {table}STRICT;
         INSERT INTO operation_receipts SELECT * FROM adjusted_operation_receipts;
         DROP TABLE adjusted_operation_receipts;"
        ))
        .expect("restore the operation table of version 10");
}

pub fn remove_return_schema(connection: &rusqlite::Connection) {
    remove_shift_links(connection);
    let migration = safqa::migrations::MIGRATIONS[0].sql;
    let start = migration.find("CREATE TABLE operation_receipts").unwrap();
    let table = migration[start..].split_once("STRICT;").unwrap().0;
    connection
        .execute_batch(&format!(
            "DROP TABLE password_attempts;
         DROP TABLE return_receipt_texts;
         DROP TABLE sale_receipt_texts;
         DROP TABLE recovery_codes;
         DROP TRIGGER assign_legacy_debt_customer;
         DROP TRIGGER require_debt_customer;
         DROP INDEX debts_customer_id;
         DROP INDEX debts_created;
         ALTER TABLE debts DROP COLUMN customer_id;
         ALTER TABLE debt_payments DROP COLUMN reversed_at;
         DROP TABLE customers;
         DROP TABLE sale_return_lines;
         DROP TABLE sale_returns;
         ALTER TABLE operation_receipts RENAME TO adjusted_operation_receipts;
         {table}STRICT;
         INSERT INTO operation_receipts SELECT * FROM adjusted_operation_receipts;
         DROP TABLE adjusted_operation_receipts;
         UPDATE operation_receipts SET response_json=json_remove(response_json, '$.sale.returns', '$.sale.on_credit')
         WHERE command IN ('sale_create', 'debt_payment_create');"
        ))
        .expect("restore the old operation schema");
}

/// Make the saved receipts look like the ones the release before `Sale.on_credit` saved: every
/// field is there except `on_credit`. Edit a shop that is stopped.
pub fn forget_on_credit(connection: &rusqlite::Connection) {
    connection
        .execute_batch(
            "UPDATE operation_receipts SET response_json=json_remove(response_json, '$.sale.on_credit')
             WHERE command IN ('sale_create', 'debt_payment_create', 'sale_return', 'sale_cancel');",
        )
        .expect("forget on_credit in the saved receipts");
}

/// Make the saved receipts look like the ones the first release saved: none of the fields added
/// since (cash received and change, returns, on_credit, the drawer's opening difference and the
/// names of who opened and closed it). Edit a shop that is stopped.
pub fn forget_every_later_field(connection: &rusqlite::Connection) {
    connection
        .execute_batch(
            "UPDATE operation_receipts SET response_json=json_remove(response_json,
                 '$.sale.cash_received', '$.sale.change', '$.sale.returns', '$.sale.on_credit')
             WHERE command IN ('sale_create', 'debt_payment_create');
             UPDATE operation_receipts SET response_json=json_remove(response_json,
                 '$.session.opening_difference', '$.session.opened_by_username',
                 '$.session.closed_by_username')
             WHERE command = 'register_open';",
        )
        .expect("forget every later field in the saved receipts");
}

// Commands that need no login: they are sent as {"input": ...}.
const PUBLIC: &[&str] = &[
    "auth_login",
    "auth_me",
    "auth_recover",
    "app_status",
    "recovery_retry",
    "setup_create",
    "import_prepare",
    "import_apply",
];
// These work with or without a login, so the session id goes inside the input.
const DUAL_MODE: &[&str] = &[
    "daily_copies_list",
    "failure_log_list",
    "restore_prepare",
    "restore_apply",
    "candidate_discard",
];

pub const OWNER: &str = "owner";
pub const OWNER_PASSWORD: &str = "password1";

/// The JSON the setup screen sends for the standard test shop.
pub fn setup_input() -> Value {
    json!({
        "username": OWNER,
        "password": OWNER_PASSWORD,
        "shop_name": "Test",
        "language": "ar",
        "currency": "SYP",
    })
}

pub struct Shop {
    // `store` is declared before `dir`, so the database closes before the folder is removed.
    store: Option<Store>,
    pub paths: Paths,
    dir: TempDir,
    session_id: Option<String>,
    // Every shop prints to this fake, never to a real printer. It stays when the shop restarts.
    printer: Arc<FakePrinter>,
    print_limits: PrintLimits,
    // What the window would be told about the daily backup after the last command.
    backup_warning: Option<Value>,
    backup_events: Arc<Mutex<Vec<Value>>>,
    froze_clock: bool,
    // The code `setup_create` showed for this shop, when the helper set it up.
    recovery_code: Option<String>,
}

impl Drop for Shop {
    fn drop(&mut self) {
        if self.froze_clock {
            set_test_now(None);
        }
    }
}

impl Shop {
    /// A shop folder with nothing set up yet (status `first_run`).
    pub fn empty() -> Shop {
        let dir = tempfile::tempdir().expect("temp folder");
        let paths = Paths::app_local(dir.path().to_path_buf());
        let printer = Arc::new(FakePrinter::new());
        let backup_events = Arc::new(Mutex::new(Vec::new()));
        let mut store = Store::startup(paths.clone());
        store.printer = printer.clone();
        listen_for_backup_events(&mut store, &backup_events);
        Shop {
            store: Some(store),
            paths,
            dir,
            session_id: None,
            printer,
            print_limits: PrintLimits::default(),
            backup_warning: None,
            backup_events,
            froze_clock: false,
            recovery_code: None,
        }
    }

    /// Stop the shop clock at `at` (UTC), or move it there. Every command of this test
    /// is stamped with this time until it is moved again.
    /// The person at the till stays active while the clock moves, so the idle lock does
    /// not close the session. Use `idle_clock` to move the clock with nobody at the till.
    pub fn freeze_clock(&mut self, at: &str) {
        self.idle_clock(at);
        if let Some(store) = &self.store {
            store.keep_session_active();
        }
    }

    /// Move the stopped clock to `at` (UTC) without any activity at the till.
    pub fn idle_clock(&mut self, at: &str) {
        set_test_now(Some(UtcMicros::parse(at).expect("test clock time")));
        self.froze_clock = true;
    }

    /// The recovery code `setup_create` showed when `Shop::new` set the shop up.
    pub fn recovery_code(&self) -> &str {
        self.recovery_code.as_deref().expect("set up by Shop::new")
    }

    /// The daily-backup warning of the last command, exactly as the window receives it
    /// (`safqa:daily-backup-warning`); `None` when there was none.
    pub fn backup_warning(&self) -> Option<&Value> {
        self.backup_warning.as_ref()
    }

    pub fn backup_failures(&self) -> Vec<Value> {
        self.backup_events
            .lock()
            .expect("backup events")
            .iter()
            .filter(|event| event.get("code").is_some())
            .cloned()
            .collect()
    }

    /// The printer this shop prints to: it remembers every image it got.
    pub fn printer(&self) -> &FakePrinter {
        &self.printer
    }

    pub fn shared_printer(&self) -> Arc<FakePrinter> {
        Arc::clone(&self.printer)
    }

    pub fn set_print_limits(&mut self, overall: Duration, watch: Duration) {
        self.print_limits = PrintLimits { watch, overall };
        if let Some(store) = &mut self.store {
            store.print_limits = self.print_limits;
        }
    }

    /// Shop "Test" (Arabic, SYP) with owner `owner` / `password1`, logged in.
    pub fn new() -> Shop {
        let mut shop = Shop::empty();
        let ready = shop
            .call("setup_create", setup_input())
            .expect("setup_create");
        shop.recovery_code = ready["recovery_code"].as_str().map(str::to_owned);
        shop.login(OWNER, OWNER_PASSWORD);
        shop
    }

    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    pub fn session(&self) -> Option<String> {
        self.session_id.clone()
    }

    /// `call` never changes the session by itself (not even after `auth_login` or
    /// `auth_change_password`). The test decides which session the "window" holds.
    pub fn set_session(&mut self, id: Option<String>) {
        self.session_id = id;
    }

    /// Close the app (the database closes). The session is gone.
    pub fn stop(&mut self) {
        self.store = None;
        self.session_id = None;
    }

    /// Open the app again on the same folder.
    pub fn start(&mut self) {
        assert!(self.store.is_none(), "the shop is already running");
        let mut store = Store::startup(self.paths.clone());
        store.printer = self.printer.clone();
        store.print_limits = self.print_limits;
        listen_for_backup_events(&mut store, &self.backup_events);
        self.store = Some(store);
    }

    /// Close and re-open the app on the same folder. Nobody is logged in afterwards.
    pub fn restart(&mut self) {
        self.stop();
        self.start();
    }

    /// Switch the logged-in person: sign out the current one, sign in the new one.
    pub fn login(&mut self, username: &str, password: &str) {
        self.logout();
        let session = self
            .call(
                "auth_login",
                json!({"username": username, "password": password}),
            )
            .unwrap_or_else(|code| panic!("login as {username} failed: {code}"));
        self.session_id = Some(session_id_of(&session));
    }

    pub fn logout(&mut self) {
        if self.session_id.is_some() {
            self.call("auth_logout", json!({})).expect("logout");
            self.session_id = None;
        }
    }

    /// Run one command exactly as the window would, with the current session.
    /// Ok is the JSON reply; Err is the error `code`.
    pub fn call(&mut self, name: &str, input: Value) -> Result<Value, String> {
        self.run(name, input)
            .map_err(|error| error.code.to_string())
    }

    /// The document the input names, as the screen gets it: `document_image` returns it beside
    /// the image drawn from it. Ok is the document's JSON; Err is the error `code`.
    pub fn document(&mut self, input: Value) -> Result<Value, String> {
        self.call("document_image", input)
            .map(|mut preview| preview["doc"].take())
    }

    /// Like `call` for a paged command, but Ok is only the `rows` of the page: the list
    /// the command returned before it was paged. Pass `limit` and `offset` to move.
    pub fn rows(&mut self, name: &str, input: Value) -> Result<Value, String> {
        self.call(name, input).map(|mut page| {
            assert!(
                page["rows"].is_array() && page.get("next_offset").is_some(),
                "{name} should reply with a page, not {page}"
            );
            page["rows"].take()
        })
    }

    /// Like `call`, but the command must fail. Returns the error `code` and its
    /// `details` (JSON null when the error has none).
    pub fn call_err(&mut self, name: &str, input: Value) -> (String, Value) {
        match self.run(name, input) {
            Ok(reply) => panic!("{name} should have failed but replied: {reply}"),
            Err(error) => (error.code.to_string(), error.details.unwrap_or(Value::Null)),
        }
    }

    // The shared part of `call` and `call_err`: the full error, not just its code.
    pub fn run(&mut self, name: &str, input: Value) -> Result<Value, ApiError> {
        let body = self.envelope(name, input);
        self.backup_warning = None;
        let store = self
            .store
            .as_mut()
            .expect("the shop is stopped; call start() first");
        // The money commands report a daily-backup problem here, beside their reply.
        let mut warning = None;
        // This is the same mapping as src/commands.rs, minus Tauri.
        let result = match name {
            "auth_login" => reply(auth_commands::auth_login(store, body)),
            "auth_me" => reply(auth_commands::auth_me(store, body)),
            "auth_logout" => reply(auth_commands::auth_logout(store, body)),
            "auth_change_password" => reply(auth_commands::auth_change_password(store, body)),
            "auth_reset_password" => reply(auth_commands::auth_reset_password(store, body)),
            "auth_activity" => reply(auth_commands::auth_activity(store, body)),
            "auth_lock" => reply(auth_commands::auth_lock(store, body)),
            "auth_unlock" => reply(auth_commands::auth_unlock(store, body)),
            "auth_recover" => reply(auth_commands::auth_recover(store, body)),
            "recovery_code_get" => reply(auth_commands::recovery_code_get(store, body)),
            "recovery_code_create" => reply(auth_commands::recovery_code_create(store, body)),
            "users_list" => reply(staff_commands::users_list(store, body)),
            "user_create" => reply(staff_commands::user_create(store, body)),
            "user_update" => reply(staff_commands::user_update(store, body)),
            "products_list" => reply(catalog_commands::products_list(store, body)),
            "variants_list" => reply(catalog_commands::variants_list(store, body)),
            "product_save" => reply(catalog_commands::product_save(store, body)),
            "product_set_active" => reply(catalog_commands::product_set_active(store, body)),
            "product_delete" => reply(catalog_commands::product_delete(store, body)),
            "variant_delete" => reply(catalog_commands::variant_delete(store, body)),
            "settings_get" => reply(settings_commands::settings_get(store, body)),
            "settings_save" => reply(settings_commands::settings_save(store, body)),
            "audit_list" => reply(audit_commands::audit_list(store, body)),
            "sales_list" => reply(sales_commands::sales_list(store, body)),
            "sale_create" => reply(sales_commands::sale_create(store, body, &mut warning)),
            "sale_return" => reply(sales_commands::sale_return(store, body, &mut warning)),
            "sale_cancel" => reply(sales_commands::sale_cancel(store, body, &mut warning)),
            "debts_list" => reply(debt_commands::debts_list(store, body)),
            "debt_get" => reply(debt_commands::debt_get(store, body)),
            "debt_create" => reply(debt_commands::debt_create(store, body, &mut warning)),
            "debt_update" => reply(debt_commands::debt_update(store, body, &mut warning)),
            "debt_delete" => reply(debt_commands::debt_delete(store, body, &mut warning)),
            "debt_payment_create" => reply(debt_commands::debt_payment_create(
                store,
                body,
                &mut warning,
            )),
            "customer_payment_create" => reply(debt_commands::customer_payment_create(
                store,
                body,
                &mut warning,
            )),
            "debts_outstanding" => reply(debt_commands::debts_outstanding(store, body)),
            "customer_ledger" => reply(debt_commands::customer_ledger(store, body)),
            "customers_list" => reply(safqa::customers::customers_list(store, body)),
            "customer_create" => reply(safqa::customers::customer_create(store, body)),
            "customer_update" => reply(safqa::customers::customer_update(store, body)),
            "customer_merge" => reply(safqa::customers::customer_merge(store, body)),
            "debt_payment_move" => reply(safqa::customers::debt_payment_move(store, body)),
            "debt_payment_reverse" => reply(safqa::customers::debt_payment_reverse(store, body)),
            "register_current" => reply(register_commands::register_current(store, body)),
            "register_sessions" => reply(register_commands::register_sessions(store, body)),
            "register_movements" => reply(register_commands::register_movements(store, body)),
            "register_open" => reply(register_commands::register_open(store, body, &mut warning)),
            "register_close" => reply(register_commands::register_close(store, body, &mut warning)),
            "register_count_fix" => reply(register_commands::register_count_fix(store, body)),
            "cash_movement_create" => reply(register_commands::cash_movement_create(
                store,
                body,
                &mut warning,
            )),
            "payments_history" => reply(report_commands::payments_history(store, body)),
            "sales_report" => reply(report_commands::sales_report(store, body)),
            "document_image" => reply(document_commands::document_image(store, body)),
            "printers_list" => reply(print_commands::printers_list(store, body)),
            // Like the window: read under the Store, then print without it.
            "print_document" => {
                reply(print_commands::print_prepare(store, body).and_then(|job| job.send()))
            }
            "operation_lookup" => reply(operation_commands::operation_lookup(store, body)),
            "pending_operations_load" => {
                reply(operation_commands::pending_operations_load(store, body))
            }
            "pending_operations_save" => {
                reply(operation_commands::pending_operations_save(store, body))
            }
            "app_status" => {
                reply(dto::decode::<PublicEnvelope<Empty>>(body).and_then(|_| store.status()))
            }
            "recovery_retry" => reply(
                dto::decode::<PublicEnvelope<Empty>>(body).and_then(|_| store.recovery_retry()),
            ),
            "setup_create" => reply(maintenance_commands::setup_create(store, body)),
            "import_apply" => reply(maintenance_commands::import_apply(store, body)),
            "backup_location_get" => reply(maintenance_commands::backup_location_get(store, body)),
            "backup_location_set" => {
                match maintenance_commands::backup_location_begin(store, body)? {
                    None => reply(Ok(None::<String>)),
                    Some(_) => {
                        panic!("use shop.select_second_backup_folder for the folder dialog")
                    }
                }
            }
            "daily_copies_list" => reply(maintenance_commands::daily_copies_list(store, body)),
            "failure_log_list" => reply(failure_log::failure_log_list(store, body)),
            "restore_prepare" => match maintenance_commands::restore_prepare_begin(store, body)? {
                RestorePreparation::DailyCopy(candidate) => reply(Ok(candidate)),
                RestorePreparation::PickFile(_) => {
                    panic!("use shop.restore_prepare_from for the file dialog")
                }
            },
            "restore_apply" => reply(maintenance_commands::restore_apply(store, body)),
            "candidate_discard" => reply(maintenance_commands::candidate_discard(store, body)),
            // These open a file dialog in the real window, so a test uses a helper that
            // picks the file itself: backup_to or import_prepare_from.
            "import_prepare" | "backup_create" => {
                panic!("{name} opens a file dialog: use shop.backup_to or shop.import_prepare_from")
            }
            other => panic!("unknown command: {other}"),
        };
        self.backup_warning =
            warning.map(|warning| serde_json::to_value(warning).expect("warning is JSON"));
        result
    }

    // Wrap the input the way the window does for this kind of command.
    fn envelope(&self, name: &str, mut input: Value) -> Value {
        if PUBLIC.contains(&name) {
            return json!({"input": input});
        }
        if DUAL_MODE.contains(&name) {
            if let (Some(id), Some(object)) = (&self.session_id, input.as_object_mut()) {
                object.entry("session_id").or_insert(json!(id));
            }
            return json!({"input": input});
        }
        // With nobody logged in, send an id that matches no session.
        let id = self
            .session_id
            .clone()
            .unwrap_or_else(|| Uuid::nil().to_string());
        json!({"request": {"session_id": id, "input": input}})
    }

    /// The owner creates cashier `username` / `password1`. The cashier signs in, picks
    /// `password2`, and the owner signs back in. Needs the owner logged in.
    pub fn add_cashier(&mut self, username: &str) {
        self.call(
            "user_create",
            json!({"username": username, "password": "password1", "role": "user"}),
        )
        .expect("user_create");
        self.login(username, "password1");
        let changed = self
            .call(
                "auth_change_password",
                json!({"current": "password1", "new_password": "password2"}),
            )
            .expect("cashier changes password");
        self.set_session(Some(session_id_of(&changed)));
        self.login(OWNER, OWNER_PASSWORD);
    }

    /// Create a product with sizes (name, price) and return the size IDs in order.
    pub fn product(&mut self, name: &str, sizes: &[(&str, &str)]) -> Vec<i64> {
        let variants: Vec<Value> = sizes
            .iter()
            .map(|(size, price)| json!({"id": null, "name": size, "price": price, "is_active": true}))
            .collect();
        let saved = self
            .call(
                "product_save",
                json!({"id": null, "name": name, "category": "", "is_active": true, "variants": variants}),
            )
            .expect("product_save");
        saved["variants"]
            .as_array()
            .expect("variants")
            .iter()
            .map(|variant| variant["id"].as_i64().expect("variant id"))
            .collect()
    }

    /// Open the cash drawer with the starting cash and return the drawer ID.
    pub fn open_drawer(&mut self, opening_float: &str) -> i64 {
        let opened = self
            .call(
                "register_open",
                json!({"client_reference": Uuid::new_v4().to_string(), "opening_float": opening_float}),
            )
            .expect("register_open");
        opened["session"]["id"].as_i64().expect("drawer id")
    }

    /// One sale with a fresh reference. `lines` are (size ID, quantity, expected price).
    /// Returns the whole `sale_create` reply: `{sale, cash_attached, duplicate}`.
    pub fn sell(
        &mut self,
        lines: &[(i64, i64, &str)],
        paid: &str,
        method: &str,
        customer: Option<&str>,
    ) -> Value {
        self.try_sell(lines, paid, method, customer)
            .unwrap_or_else(|code| panic!("sale_create failed: {code}"))
    }

    pub fn sell_cash(&mut self, lines: &[(i64, i64, &str)], paid: &str, received: &str) -> Value {
        let mut input = sale_input(&Uuid::new_v4().to_string(), lines, paid, "cash", None);
        input["cash_received"] = json!(received);
        self.call("sale_create", input)
            .unwrap_or_else(|code| panic!("sale_create failed: {code}"))
    }

    /// Like `sell`, but returns the error code instead of panicking.
    pub fn try_sell(
        &mut self,
        lines: &[(i64, i64, &str)],
        paid: &str,
        method: &str,
        customer: Option<&str>,
    ) -> Result<Value, String> {
        let reference = Uuid::new_v4().to_string();
        self.call(
            "sale_create",
            sale_input(&reference, lines, paid, method, customer),
        )
    }

    /// A manual debt (for example "Ahmad borrowed 50") with a fresh reference.
    /// Returns the whole `debt_create` reply: `{debt, duplicate}`.
    pub fn debt(&mut self, customer: &str, amount: &str) -> Value {
        self.call(
            "debt_create",
            json!({
                "client_reference": Uuid::new_v4().to_string(),
                "customer_name": customer,
                "original_amount": amount,
            }),
        )
        .expect("debt_create")
    }

    /// Receive a payment on a debt with a fresh reference.
    /// Returns the whole `debt_payment_create` reply: `{payment, debt, sale, duplicate}`.
    pub fn receive(&mut self, debt_id: i64, amount: &str, method: &str) -> Value {
        let reference = Uuid::new_v4().to_string();
        self.call(
            "debt_payment_create",
            payment_input(&reference, debt_id, amount, method),
        )
        .expect("debt_payment_create")
    }

    /// One payment from a customer, spread over their open debts, with a fresh reference.
    /// Returns the whole `customer_payment_create` reply.
    pub fn pay_customer(&mut self, customer_id: &Value, amount: &str, method: &str) -> Value {
        let reference = Uuid::new_v4().to_string();
        self.call(
            "customer_payment_create",
            customer_payment_input(&reference, customer_id, amount, method),
        )
        .expect("customer_payment_create")
    }

    /// Ask whether this pending request was saved, like the window after a lost reply.
    pub fn lookup(&mut self, command: &str, request: &Value) -> Result<Value, String> {
        self.call(
            "operation_lookup",
            json!({
                "client_reference": request["client_reference"],
                "command": command,
                "request": request,
            }),
        )
    }

    pub fn cancel(&mut self, id: &Value) -> Result<Value, String> {
        self.call("sale_cancel", cancel_input(id))
    }

    /// The sales report for today.
    pub fn today_report(&mut self) -> Value {
        self.call("sales_report", json!({"preset": "today"}))
            .expect("sales_report")
    }

    // The three helpers below do what the window does around its file dialog: ask to
    // start, "pick" the file we give them, then finish. Ok is the JSON reply (the dialog
    // result is never "cancelled"); Err is the error code.

    /// Back up the shop into `path`, like the owner choosing it in the Save dialog.
    /// Needs the owner logged in. Returns `{path, sha256, schema_version, created_at}`.
    pub fn select_second_backup_folder(&mut self, path: &Path) -> Result<Value, String> {
        let body = self.envelope("backup_location_set", json!({}));
        let store = self.running();
        let Some(selection) = maintenance_commands::backup_location_begin(store, body)
            .map_err(|error| error.code.to_owned())?
        else {
            panic!("expected the folder dialog");
        };
        reply(maintenance_commands::complete_backup_location(
            store,
            selection,
            Ok(Some(path.to_owned())),
        ))
        .map_err(|error| error.code.to_owned())
    }

    pub fn backup_to(&mut self, path: &Path) -> Result<Value, String> {
        let body = self.envelope("backup_create", json!({}));
        let store = self.running();
        let done = maintenance_commands::backup_create_begin(store, body).and_then(|selection| {
            maintenance_commands::complete_backup_selection(
                store,
                selection,
                Ok(Some(path.to_path_buf())),
            )
        });
        reply(done).map_err(|error| error.code.to_string())
    }

    /// Prepare a restore from the backup file at `path`, like the Open dialog.
    /// Returns the candidate (`candidate_id`, backup date, ...) to hand to `restore_apply`.
    pub fn restore_prepare_from(&mut self, path: &Path) -> Result<Value, String> {
        let body = self.envelope("restore_prepare", json!({}));
        let store = self.running();
        let done =
            maintenance_commands::restore_prepare_begin(store, body).and_then(|preparation| {
                let RestorePreparation::PickFile(selection) = preparation else {
                    panic!("expected the restore file dialog");
                };
                candidate::complete_restore_selection(store, selection, Some(path.to_path_buf()))
            });
        reply(done).map_err(|error| error.code.to_string())
    }

    pub fn make_daily_copy(&mut self, created_at: &str) -> PathBuf {
        let now = UtcMicros::parse(created_at).expect("test clock time");
        let store = self.running();
        let database = store.database.as_ref().expect("shop database");
        let DailyBackup::Created { backup, .. } =
            ensure_daily_backup(database, &store.paths, now).expect("create daily copy")
        else {
            panic!("expected a new daily copy");
        };
        PathBuf::from(backup.path)
    }

    /// Prepare bringing in the old shop database at `path` (only on a shop that has not
    /// been set up). Returns the candidate to hand to `import_apply`.
    pub fn import_prepare_from(&mut self, path: &Path) -> Result<Value, String> {
        let body = self.envelope("import_prepare", json!({}));
        let store = self.running();
        let done = maintenance_commands::import_prepare_begin(store, body).and_then(|selection| {
            candidate::complete_legacy_import_selection(store, selection, Some(path.to_path_buf()))
        });
        reply(done).map_err(|error| error.code.to_string())
    }

    // The running app, for the dialog helpers above.
    fn running(&mut self) -> &mut Store {
        self.store
            .as_mut()
            .expect("the shop is stopped; call start() first")
    }
}

fn listen_for_backup_events(store: &mut Store, events: &Arc<Mutex<Vec<Value>>>) {
    let events = Arc::clone(events);
    store.backup_events = Some(Arc::new(move |warning| {
        events
            .lock()
            .expect("backup events")
            .push(serde_json::to_value(warning).expect("warning is JSON"));
    }));
}

/// The JSON that `sale_create` takes. `lines` are (size ID, quantity, expected price).
/// A test uses this directly when it must send the same reference twice.
pub fn sale_input(
    reference: &str,
    lines: &[(i64, i64, &str)],
    paid: &str,
    method: &str,
    customer: Option<&str>,
) -> Value {
    let lines: Vec<Value> = lines
        .iter()
        .map(|(variant, quantity, price)| {
            json!({"variant": variant, "quantity": quantity, "expected_unit_price": price})
        })
        .collect();
    let mut input = json!({
        "client_reference": reference,
        "lines": lines,
        "method": method,
        "amount_paid": paid,
    });
    if let Some(name) = customer {
        input["customer_name"] = json!(name);
    }
    input
}

/// The JSON that `debt_payment_create` takes.
pub fn payment_input(reference: &str, debt_id: i64, amount: &str, method: &str) -> Value {
    json!({
        "client_reference": reference,
        "debt": debt_id,
        "amount": amount,
        "method": method,
    })
}

/// The JSON that `customer_payment_create` takes.
pub fn customer_payment_input(
    reference: &str,
    customer_id: &Value,
    amount: &str,
    method: &str,
) -> Value {
    json!({
        "client_reference": reference,
        "customer_id": customer_id,
        "amount": amount,
        "method": method,
    })
}

fn session_id_of(session: &Value) -> String {
    session["session_id"]
        .as_str()
        .expect("reply has a session_id")
        .to_owned()
}

// Same JSON the window gets on success; the whole error on failure.
fn reply<T: Serialize>(result: ApiResult<T>) -> Result<Value, ApiError> {
    result.map(|ok| serde_json::to_value(ok).expect("reply is JSON"))
}
