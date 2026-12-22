//! Every ordinary command, in one table. An ordinary command decodes its JSON body, runs one
//! domain function while the caller holds the Store, and serializes the reply. The desktop
//! window (`commands.rs`) and the test shop (`tests/common`) both call `execute`, so the tests
//! run the same routes the window does.
#![cfg(windows)]

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    audit, auth,
    cancellation::{self, Adjustment},
    candidate, catalog, checkout, customer_payments, customers, debt_payments, debt_writes, debts,
    document_read,
    dto::{
        self, AuthEnvelope, CandidateDiscard, DailyCopiesList, Empty, ImportApply, PublicEnvelope,
        RegisterCurrentInput, RestoreApply,
    },
    error::{ApiError, Result},
    failure_log, maintenance_commands, operations, print_commands, recovery, register, reports,
    sales, settings, setup, staff,
    state::Store,
    time::UtcMicros,
};

/// The commands `execute` does not route. Each lets go of the Store around a native dialog or
/// the printer, or must answer when the Store cannot be locked, so `commands.rs` writes it by
/// hand and the test shop has its own helper.
pub const NOT_ROUTED: &[&str] = &[
    "app_status",
    "import_prepare",
    "backup_create",
    "backup_location_set",
    "restore_prepare",
    "print_document",
];

/// Run the command `command` on `body` (the JSON the window sends) and return the JSON reply.
/// The caller holds `store` for the whole call. The body is decoded before the Store is used, so
/// one that does not fit the command is refused as `validation` and changes nothing. A name
/// that is not in the table answers `internal` and never panics, because a panic here would
/// poison the lock.
pub fn execute(store: &mut Store, command: &str, body: Value) -> Result<Value> {
    match command {
        "auth_login" => public(body, |i| auth::login(store, i)),
        "auth_me" => public(body, |_: &Empty| auth::me(store)),
        "auth_logout" => authed(body, |s, _: &Empty| auth::logout(store, s)),
        "auth_change_password" => authed(body, |s, i| auth::change_password(store, s, i)),
        "auth_reset_password" => authed(body, |s, i| auth::reset_password(store, s, i)),
        "auth_activity" => authed(body, |s, _: &Empty| auth::activity(store, s)),
        "auth_lock" => authed(body, |s, _: &Empty| auth::lock(store, s)),
        "auth_unlock" => authed(body, |s, i| auth::unlock(store, s, i)),
        "auth_recover" => public(body, |i| recovery::recover(store, i)),
        "recovery_code_get" => authed(body, |s, _: &Empty| recovery::status(store, s)),
        "recovery_code_create" => authed(body, |s, i| recovery::create(store, s, i)),
        "users_list" => authed(body, |s, _: &Empty| staff::list(store, s)),
        "user_create" => authed(body, |s, i| staff::create(store, s, i)),
        "user_update" => authed(body, |s, i| staff::update(store, s, i)),
        "products_list" => authed(body, |s, i| catalog::products_list(store, s, i)),
        "variants_list" => authed(body, |s, i| catalog::variants_list(store, s, i)),
        "product_save" => authed(body, |s, i| catalog::product_save(store, s, i)),
        "product_set_active" => authed(body, |s, i| catalog::product_set_active(store, s, i)),
        "product_delete" => authed(body, |s, i| catalog::product_delete(store, s, i)),
        "variant_delete" => authed(body, |s, i| catalog::variant_delete(store, s, i)),
        "settings_get" => authed(body, |s, _: &Empty| settings::get(store, s)),
        "settings_save" => authed(body, |s, i| settings::save(store, s, i)),
        "audit_list" => authed(body, |s, i| audit::list(store, s, i)),
        "sales_list" => authed(body, |s, i| {
            sales::sales_list(store, s, i, UtcMicros::now())
        }),
        "sale_create" => authed(body, |s, i| checkout::sale_create(store, s, i)),
        "sale_cancel" => authed(body, |s, i| {
            cancellation::adjust(store, s, &Adjustment::cancelled(i))
        }),
        "sale_return" => authed(body, |s, i| {
            cancellation::adjust(store, s, &Adjustment::returned(i)?)
        }),
        "debts_list" => authed(body, |s, i| debts::debts_list(store, s, i)),
        "debt_get" => authed(body, |s, i| debts::debt_get(store, s, i)),
        "debt_create" => authed(body, |s, i| debt_writes::debt_create(store, s, i)),
        "debt_update" => authed(body, |s, i| debt_writes::debt_update(store, s, i)),
        "debt_delete" => authed(body, |s, i| debt_writes::debt_delete(store, s, i)),
        "debt_payment_create" => {
            authed(body, |s, i| debt_payments::debt_payment_create(store, s, i))
        }
        "customer_payment_create" => authed(body, |s, i| {
            customer_payments::customer_payment_create(store, s, i)
        }),
        "debts_outstanding" => authed(body, |s, i| debts::debts_outstanding(store, s, i)),
        "customer_ledger" => authed(body, |s, i| debts::customer_ledger(store, s, i)),
        // These decode their own body.
        "customers_list" => reply(customers::customers_list(store, body)),
        "customer_create" => reply(customers::customer_create(store, body)),
        "customer_update" => reply(customers::customer_update(store, body)),
        "customer_merge" => reply(customers::customer_merge(store, body)),
        "debt_payment_move" => reply(customers::debt_payment_move(store, body)),
        "debt_payment_reverse" => reply(customers::debt_payment_reverse(store, body)),
        "register_current" => authed(body, |s, i: &RegisterCurrentInput| {
            register::current(store, s, i.blind)
        }),
        "register_sessions" => authed(body, |s, _: &Empty| register::sessions(store, s)),
        "register_movements" => authed(body, |s, i| register::movements(store, s, i)),
        "register_open" => authed(body, |s, i| register::open(store, s, i)),
        "register_close" => authed(body, |s, i| register::close(store, s, i)),
        "register_count_fix" => authed(body, |s, i| register::count_fix(store, s, i)),
        "cash_movement_create" => authed(body, |s, i| register::cash_movement_create(store, s, i)),
        "payments_history" => authed(body, |s, i| {
            reports::payments_history(store, s, i, UtcMicros::now())
        }),
        "sales_report" => authed(body, |s, i| {
            reports::sales_report(store, s, i, UtcMicros::now())
        }),
        "document_image" => authed(body, |s, i| {
            document_read::document_image(store, s, i, UtcMicros::now())
        }),
        "printers_list" => authed(body, |s, _: &Empty| print_commands::printers_list(store, s)),
        "operation_lookup" => authed(body, |s, i| operations::lookup(store, s, i)),
        "pending_operations_load" => {
            authed(body, |s, _: &Empty| operations::pending_load(store, s))
        }
        "pending_operations_save" => authed(body, |s, i| operations::pending_save(store, s, i)),
        "pending_operations_others" => {
            authed(body, |s, _: &Empty| operations::pending_others(store, s))
        }
        "recovery_retry" => public(body, |_: &Empty| store.recovery_retry()),
        "setup_create" => public(body, |i| setup::setup_create(store, i)),
        "import_apply" => public(body, |i: &ImportApply| {
            candidate::apply_legacy_import(
                store,
                &i.candidate_id,
                Some(&i.username),
                Some(&i.password),
            )
        }),
        "backup_location_get" => authed(body, |s, _: &Empty| {
            maintenance_commands::backup_location_get(store, s)
        }),
        "backup_status" => authed(body, |s, _: &Empty| {
            maintenance_commands::backup_status(store, s)
        }),
        "daily_copies_list" => public(body, |i: &DailyCopiesList| {
            candidate::list_daily_copies(store, i.session_id.as_deref())
        }),
        // Decodes its own body, like the customer commands.
        "failure_log_list" => reply(failure_log::failure_log_list(store, body)),
        "restore_apply" => public(body, |i: &RestoreApply| {
            candidate::apply_restore(
                store,
                &i.candidate_id,
                i.session_id.as_deref(),
                i.username.as_deref(),
                i.password.as_deref(),
                i.confirm_staff_changes,
            )
        }),
        "candidate_discard" => public(body, |i: &CandidateDiscard| {
            candidate::discard_candidate(store, &i.candidate_id, i.session_id.as_deref())
        }),
        _ => Err(ApiError::internal()),
    }
}

/// A command that needs no sign-in: the body is `{"input": ...}`.
fn public<I: DeserializeOwned, O: Serialize>(
    body: Value,
    run: impl FnOnce(&I) -> Result<O>,
) -> Result<Value> {
    let envelope = dto::decode::<PublicEnvelope<I>>(body)?;
    reply(run(&envelope.input))
}

/// A command for a signed-in person: the body is `{"request": {"session_id": ..., "input": ...}}`.
fn authed<I: DeserializeOwned, O: Serialize>(
    body: Value,
    run: impl FnOnce(&str, &I) -> Result<O>,
) -> Result<Value> {
    let request = dto::decode::<AuthEnvelope<I>>(body)?.request;
    reply(run(&request.session_id, &request.input))
}

fn reply<O: Serialize>(result: Result<O>) -> Result<Value> {
    serde_json::to_value(result?).map_err(|_| ApiError::internal())
}
