#![cfg(windows)]

use rusqlite::{Transaction, TransactionBehavior, params};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{path::PathBuf, time::SystemTime};
use uuid::Uuid;

use crate::{
    checkout, customer_payments, debt_payments, debt_writes,
    dto::{
        CashMovementCreated, CustomerPaymentCreated, DebtCreated, DebtPaymentCreated, Id,
        OperationLookup, OperationResult, PendingOperationsSave, PosUser, Reference,
        RegisterOpened, SaleCancelled, SaleCreated,
    },
    error::{ApiError, Result},
    register,
    state::{Gate, Store},
    time::UtcMicros,
};

pub(crate) const SALE_CANCEL: &str = "sale_cancel";
pub(crate) const SALE_RETURN: &str = "sale_return";
pub(crate) const SALE_CREATE: &str = "sale_create";
pub(crate) const DEBT_CREATE: &str = "debt_create";
pub(crate) const DEBT_PAYMENT_CREATE: &str = "debt_payment_create";
pub(crate) const CUSTOMER_PAYMENT_CREATE: &str = "customer_payment_create";
pub(crate) const REGISTER_OPEN: &str = "register_open";
pub(crate) const CASH_MOVEMENT_CREATE: &str = "cash_movement_create";

pub fn lookup(store: &Store, session_id: &str, input: &Reference) -> Result<OperationLookup> {
    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        Gate::Staff,
    )?;
    let result = match receipt(&transaction, &actor, input)? {
        Some(saved) => saved,
        None => legacy_or_absent(&transaction, &actor, &input.client_reference)?,
    };
    transaction.commit()?;
    Ok(result)
}

/// Bigger than any real list of unconfirmed requests.
const PENDING_LIMIT: usize = 1024 * 1024;

/// One file per dataset and person, outside the shop database, so a restore never rolls it back.
fn pending_file(store: &Store, session_id: &str) -> Result<PathBuf> {
    let generation = store.generation(session_id)?;
    let actor = store.authorize(&generation, Gate::Staff)?;
    let epoch = Uuid::parse_str(&generation.dataset_epoch).map_err(|_| ApiError::internal())?;
    Ok(store
        .paths
        .root
        .join("pending-requests")
        .join(format!("{epoch}-{}.json", actor.id.value())))
}

/// The requests this person sent whose outcome is still unknown, as the window saved them.
pub fn pending_load(store: &Store, session_id: &str) -> Result<Option<String>> {
    let path = pending_file(store, session_id)?;
    Ok(crate::local_storage::read(&path, PENDING_LIMIT as u64)?.filter(|text| !text.is_empty()))
}

/// Replace the saved list. Returns only after the file is flushed to disk, so the window may
/// send a request once this answers.
pub fn pending_save(store: &Store, session_id: &str, input: &PendingOperationsSave) -> Result<()> {
    let value = input.value.as_deref().unwrap_or_default();
    if value.len() > PENDING_LIMIT {
        return Err(ApiError::validation(
            "value",
            "The pending list is too large.",
        ));
    }
    let path = pending_file(store, session_id)?;
    std::fs::create_dir_all(path.parent().ok_or_else(ApiError::internal)?)?;
    crate::local_storage::write(&path, value)
}

/// How long another person's unconfirmed list is worth mentioning.
const PENDING_RECENT_MICROS: i128 = 7 * 24 * 60 * 60 * 1_000_000;

/// Whether someone else on this dataset has requests waiting, saved in the past week. It reads
/// only file names and sizes and times, so it never tells who, what or how much.
pub fn pending_others(store: &Store, session_id: &str) -> Result<bool> {
    let own = pending_file(store, session_id)?;
    let (Some(folder), Some((epoch, actor))) = (
        own.parent(),
        own.file_stem()
            .and_then(|name| name.to_str())
            .and_then(|name| name.rsplit_once('-')),
    ) else {
        return Err(ApiError::internal());
    };
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    let oldest = i128::from(UtcMicros::now().value()) - PENDING_RECENT_MICROS;
    let prefix = format!("{epoch}-");
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(user) = name
            .to_str()
            .and_then(|name| name.strip_prefix(&prefix))
            .and_then(|name| name.strip_suffix(".json"))
        else {
            continue;
        };
        // Exactly as `pending_file` writes a user id.
        if user == actor
            || user.starts_with('0')
            || !user.bytes().all(|byte| byte.is_ascii_digit())
            || user.parse().ok().and_then(|id| Id::new(id).ok()).is_none()
        {
            continue;
        }
        // Not followed: a link is not a plain file. One that has just gone is not waiting.
        let Ok(found) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if found.is_file()
            && found.len() > 0
            && found.modified().is_ok_and(|at| unix_micros(at) >= oldest)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn unix_micros(at: SystemTime) -> i128 {
    match at.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => after.as_micros() as i128,
        Err(before) => -(before.duration().as_micros() as i128),
    }
}

/// A reply that says whether it answers a repeat of a request.
pub(crate) trait Reply: Serialize {
    fn mark_duplicate(&mut self);
}

macro_rules! replies {
    ($($reply:ty),*) => {$(
        impl Reply for $reply {
            fn mark_duplicate(&mut self) {
                self.duplicate = true;
            }
        }
    )*};
}

replies!(
    SaleCreated,
    SaleCancelled,
    DebtCreated,
    DebtPaymentCreated,
    CustomerPaymentCreated,
    RegisterOpened,
    CashMovementCreated,
    crate::customers::CorrectionResult
);

/// A write the window may send again with the same `client_reference` after losing the reply.
/// `run_recorded` is the only code that orders its steps.
pub(crate) trait Recorded {
    /// The reply: `duplicate` is false as written, true when a repeat gets it back.
    type Output: Reply;
    /// What `check` works out for `write`.
    type Prepared;

    const GATE: Gate;

    fn command(&self) -> &'static str;
    fn reference(&self) -> &str;

    /// The request as saved and compared when the reference is seen again, for this person. A
    /// refusal that must come before any saved result is looked at (input that is not valid, who
    /// may ask) belongs here. The reference itself is already known to be a UUID v4.
    fn request_json(&self, actor: &PosUser) -> Result<String>;

    /// The saved result of an earlier send, if it is the one this request made. The result is
    /// `storage_error` when anything else was saved under the reference.
    fn replayed(&self, saved: OperationResult, actor: &PosUser) -> Result<Self::Output>;

    /// A read-only look at whether the request can be done now. It runs before the daily copy, so
    /// a request refused here never makes one, and again inside the write transaction.
    fn check(
        &self,
        transaction: &Transaction<'_>,
        actor: &PosUser,
    ) -> Result<Check<Self::Output, Self::Prepared>>;

    /// The domain write, in the transaction that saves the receipt. Nothing is committed here.
    fn write(
        &self,
        transaction: &Transaction<'_>,
        actor: &PosUser,
        prepared: Self::Prepared,
        now: UtcMicros,
    ) -> Result<Self::Output>;

    /// Runs once the receipt is saved and before the commit, for an effect outside the database
    /// that must not outlive a write that was not saved. If it fails nothing is committed.
    fn before_commit(&self, _result: &Self::Output) -> Result<()> {
        Ok(())
    }
}

/// What `Recorded::check` found.
pub(crate) enum Check<T, P> {
    /// The answer is already known and nothing needs writing: no daily copy, no receipt.
    Settled(T),
    Ready(P),
}

/// Run a recorded write: the one place that owns the order of its steps.
///
/// 1. In a read-only transaction: the reference must be a UUID v4, and a repeat of an earlier send
///    gets the saved result (`duplicate` true) back. Otherwise the request is checked.
/// 2. Only then is the daily copy made, outside any write transaction, so a request that is
///    refused, or one that is a repeat, never makes one.
/// 3. In a write transaction: the repeat and the check again, the write, and its receipt, which
///    commit together.
pub(crate) fn run_recorded<R: Recorded>(
    store: &Store,
    session_id: &str,
    write: &R,
) -> Result<R::Output> {
    let (preflight, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        R::GATE,
    )?;
    register::validate_reference(write.reference())?;
    let request_json = write.request_json(&actor)?;
    if let Some(saved) = replay(write, &preflight, &actor, &request_json)? {
        preflight.commit()?;
        return Ok(saved);
    }
    if let Check::Settled(answer) = write.check(&preflight, &actor)? {
        preflight.commit()?;
        return Ok(answer);
    }
    preflight.commit()?;

    register::daily_backup_warning(store)?;

    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Immediate,
        R::GATE,
    )?;
    let request_json = write.request_json(&actor)?;
    if let Some(saved) = replay(write, &transaction, &actor, &request_json)? {
        transaction.commit()?;
        return Ok(saved);
    }
    let prepared = match write.check(&transaction, &actor)? {
        Check::Settled(answer) => {
            transaction.commit()?;
            return Ok(answer);
        }
        Check::Ready(prepared) => prepared,
    };
    let now = UtcMicros::now();
    let result = write.write(&transaction, &actor, prepared, now)?;
    save(
        &transaction,
        write.command(),
        write.reference(),
        actor.id,
        &request_json,
        &result,
        now,
    )?;
    write.before_commit(&result)?;
    transaction.commit()?;
    Ok(result)
}

fn replay<R: Recorded>(
    write: &R,
    transaction: &Transaction<'_>,
    actor: &PosUser,
    request_json: &str,
) -> Result<Option<R::Output>> {
    let Some(saved) = retry(
        transaction,
        actor,
        write.command(),
        write.reference(),
        request_json,
    )?
    else {
        return Ok(None);
    };
    let mut result = write.replayed(saved, actor)?;
    result.mark_duplicate();
    Ok(Some(result))
}

fn retry(
    transaction: &Transaction<'_>,
    actor: &PosUser,
    command: &str,
    reference: &str,
    request_json: &str,
) -> Result<Option<OperationResult>> {
    let mut statement = transaction.prepare(
        "SELECT actor_id, command, request_json, response_json, created_at
         FROM operation_receipts WHERE client_reference=?1",
    )?;
    let mut rows = statement.query([reference])?;
    let Some(row) = rows.next()? else {
        return legacy_or_absent(transaction, actor, reference)
            .map(|_| None)
            .map_err(|error| {
                if error.code == "forbidden" {
                    reference_conflict()
                } else {
                    error
                }
            });
    };
    if row.get::<_, i64>(0)? != actor.id.value()
        || row.get::<_, String>(1)? != command
        || row.get::<_, String>(2)? != request_json
    {
        return Err(reference_conflict());
    }
    let response: String = row.get(3)?;
    let result = decode_saved_result(command, &response)?;
    if let OperationResult::Cash(cash) = &result {
        if cash.movement.occurred_at.value() != row.get::<_, i64>(4)? {
            return Err(storage_error());
        }
    }
    Ok(Some(result))
}

fn save(
    transaction: &Transaction<'_>,
    command: &str,
    reference: &str,
    actor: Id,
    request_json: &str,
    result: &impl Serialize,
    now: UtcMicros,
) -> Result<()> {
    let response = serde_json::to_string(result).map_err(|_| ApiError::internal())?;
    if transaction.execute(
        "INSERT INTO operation_receipts(client_reference, command, actor_id, request_json, response_json, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![reference, command, actor.value(), request_json, response, now.value()],
    )? != 1
    {
        return Err(storage_error());
    }
    Ok(())
}

fn receipt(
    transaction: &Transaction<'_>,
    actor: &PosUser,
    input: &Reference,
) -> Result<Option<OperationLookup>> {
    let mut statement = transaction.prepare(
        "SELECT actor_id, command, response_json, request_json
         FROM operation_receipts WHERE client_reference=?1",
    )?;
    let mut rows = statement.query([&input.client_reference])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let owner: i64 = row.get(0)?;
    require_owner(actor, Some(owner))?;
    let command: String = row.get(1)?;
    let request_json: String = row.get(3)?;
    // The same three things `retry` compares.
    if owner != actor.id.value()
        || command != input.command
        || canonical_request(input, actor.id).as_deref() != Some(request_json.as_str())
    {
        return Ok(Some(OperationLookup::Mismatch));
    }
    let response: String = row.get(2)?;
    let result = decode_result(&command, &response)?;
    Ok(Some(OperationLookup::Committed { command, result }))
}

/// The text `retry` would compare for the pending request, built by the same code
/// that built it when saving. None when it is not a valid request for this reference.
fn canonical_request(input: &Reference, actor: Id) -> Option<String> {
    fn decode<T: DeserializeOwned>(request: &Value) -> Option<T> {
        serde_json::from_value(request.clone()).ok()
    }
    let request = &input.request;
    if request.get("client_reference")?.as_str()? != input.client_reference {
        return None;
    }
    register::validate_reference(&input.client_reference).ok()?;
    match input.command.as_str() {
        SALE_RETURN => crate::cancellation::Adjustment::returned(&decode(request)?)
            .ok()?
            .canonical(actor),
        SALE_CANCEL => {
            crate::cancellation::Adjustment::cancelled(&decode(request)?).canonical(actor)
        }
        SALE_CREATE => checkout::canonical_request(&decode(request)?, actor),
        DEBT_CREATE => debt_writes::canonical_request(&decode(request)?, actor),
        DEBT_PAYMENT_CREATE => debt_payments::canonical_request(&decode(request)?, actor),
        CUSTOMER_PAYMENT_CREATE => customer_payments::canonical_request(&decode(request)?, actor),
        REGISTER_OPEN => register::canonical_open(&decode(request)?, actor),
        CASH_MOVEMENT_CREATE => register::canonical_cash_movement(&decode(request)?, actor),
        command => return crate::customers::canonical(command, request, actor),
    }
    .ok()
}

fn legacy_or_absent(
    transaction: &Transaction<'_>,
    actor: &PosUser,
    reference: &str,
) -> Result<OperationLookup> {
    let mut statement =
        transaction.prepare("SELECT created_by, id FROM sales WHERE client_reference=?1")?;
    let mut rows = statement.query([reference])?;
    let Some(row) = rows.next()? else {
        return Ok(OperationLookup::Absent);
    };
    require_owner(actor, row.get(0)?)?;
    let sale_id = Id::new(row.get(1)?).map_err(|_| storage_error())?;
    let mut error = ApiError::new(
        "legacy_reference_unverifiable",
        "The original operation cannot be verified.",
    );
    error.details = Some(json!({ "sale_id": sale_id }));
    Err(error)
}

fn require_owner(actor: &PosUser, owner: Option<i64>) -> Result<()> {
    if actor.is_admin || owner == Some(actor.id.value()) {
        return Ok(());
    }
    Err(ApiError::new(
        "forbidden",
        "Permission is required to view this operation.",
    ))
}

fn decode_result(command: &str, response: &str) -> Result<OperationResult> {
    let mut result = decode_saved_result(command, response)?;
    let duplicate = match &mut result {
        OperationResult::Return(result) => &mut result.duplicate,
        OperationResult::Sale(result) => &mut result.duplicate,
        OperationResult::Debt(result) => &mut result.duplicate,
        OperationResult::Payment(result) => &mut result.duplicate,
        OperationResult::CustomerPayment(result) => &mut result.duplicate,
        OperationResult::Register(result) => &mut result.duplicate,
        OperationResult::Cash(result) => &mut result.duplicate,
        OperationResult::CustomerCorrection(result) => &mut result.duplicate,
    };
    *duplicate = true;
    Ok(result)
}

pub(crate) fn decode_saved_result(command: &str, response: &str) -> Result<OperationResult> {
    let result = match command {
        SALE_RETURN | SALE_CANCEL => {
            serde_json::from_str::<Box<_>>(response).map(OperationResult::Return)
        }
        SALE_CREATE => serde_json::from_str(response).map(OperationResult::Sale),
        DEBT_CREATE => serde_json::from_str(response).map(OperationResult::Debt),
        DEBT_PAYMENT_CREATE => serde_json::from_str(response).map(OperationResult::Payment),
        CUSTOMER_PAYMENT_CREATE => {
            serde_json::from_str(response).map(OperationResult::CustomerPayment)
        }
        REGISTER_OPEN => serde_json::from_str(response).map(OperationResult::Register),
        CASH_MOVEMENT_CREATE => serde_json::from_str(response).map(OperationResult::Cash),
        crate::customers::MERGE | crate::customers::MOVE | crate::customers::REVERSE => {
            serde_json::from_str(response).map(OperationResult::CustomerCorrection)
        }
        _ => return Err(storage_error()),
    }
    .map_err(|_| storage_error())?;

    // Require the saved projection, including object shapes and explicit null fields. A receipt
    // saved before a field existed has no such key: see `is_saved_form_of`.
    let saved: Value = serde_json::from_str(response).map_err(|_| storage_error())?;
    let current = serde_json::to_value(&result).map_err(|_| storage_error())?;
    if !is_saved_form_of(&saved, &current) {
        return Err(storage_error());
    }

    Ok(result)
}

/// Whether `saved` is what this app writes for `current`, the same result written today.
///
/// Everything `saved` has must match exactly: every value and type, every list length, and no key
/// that `current` lacks. The one thing it may do is leave a key out, at any depth. A receipt saved
/// by an older version has no key for a field added since; reading it filled that field with its
/// `serde` default (false, an empty list, null for an optional field), and `current` has the key.
/// So a field added to a saved result later, with a default, needs nothing done here: not a list
/// of fields, not a patch for the receipts that lack it. A field that is not optional and has no
/// default cannot be left out (the receipt would not have been read), and a key that is there
/// cannot be the wrong type for its field, or null when the field is not optional (the same).
fn is_saved_form_of(saved: &Value, current: &Value) -> bool {
    match (saved, current) {
        (Value::Object(saved), Value::Object(current)) => saved.iter().all(|(key, saved)| {
            current
                .get(key)
                .is_some_and(|current| is_saved_form_of(saved, current))
        }),
        (Value::Array(saved), Value::Array(current)) => {
            saved.len() == current.len()
                && saved
                    .iter()
                    .zip(current)
                    .all(|(saved, current)| is_saved_form_of(saved, current))
        }
        (saved, current) => saved == current,
    }
}

fn reference_conflict() -> ApiError {
    ApiError::new(
        "reference_conflict",
        "This reference is in use by another operation.",
    )
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    // A saved result as the app writes it today, with a field added after the first release of
    // each kind: a defaulted flag, a defaulted list, an optional name, a defaulted nested record.
    #[derive(Debug, Serialize, Deserialize)]
    struct Line {
        id: u32,
        #[serde(default)]
        gift: bool,
    }
    #[derive(Debug, Serialize, Deserialize)]
    struct Saved {
        id: u32,
        total: String,
        #[serde(default)]
        on_credit: bool,
        #[serde(default)]
        returns: Vec<Line>,
        cashier: Option<String>,
        lines: Vec<Line>,
        #[serde(default)]
        extra: Option<Line>,
    }

    fn written_today() -> Value {
        json!({
            "id": 7, "total": "10.00", "on_credit": true, "returns": [{"id": 1, "gift": true}],
            "cashier": "ali", "lines": [{"id": 2, "gift": false}, {"id": 3, "gift": true}],
            "extra": {"id": 9, "gift": true},
        })
    }

    // What an older version saved for the same result: the later fields are not there at all.
    fn written_long_ago() -> Value {
        json!({"id": 7, "total": "10.00", "lines": [{"id": 2}, {"id": 3}]})
    }

    fn rewritten(saved: &Value) -> Value {
        let read: Saved = serde_json::from_value(saved.clone()).expect("readable");
        serde_json::to_value(read).expect("writable")
    }

    #[test]
    fn a_result_saved_as_written_today_matches() {
        let saved = written_today();
        assert!(is_saved_form_of(&saved, &rewritten(&saved)));
    }

    #[test]
    fn a_result_saved_before_fields_were_added_matches_at_every_depth() {
        let saved = written_long_ago();
        let current = rewritten(&saved);
        // The re-written result has the later fields, the saved one has none of them.
        assert_eq!(current["on_credit"], false);
        assert_eq!(current["lines"][0]["gift"], false);
        assert!(is_saved_form_of(&saved, &current));
    }

    #[test]
    fn a_field_added_to_a_saved_result_needs_no_list_to_be_left_out() {
        // Each field of today's result, left out on its own, still matches whenever the result
        // can be read without it: the next field anyone adds with a default is covered.
        fn without(value: &Value, path: &[&str]) -> Value {
            let mut copy = value.clone();
            let mut at = &mut copy;
            for key in &path[..path.len() - 1] {
                at = match key.parse::<usize>() {
                    Ok(index) => &mut at[index],
                    Err(_) => &mut at[*key],
                };
            }
            match path[path.len() - 1].parse::<usize>() {
                Ok(index) => {
                    at.as_array_mut().expect("a list").remove(index);
                }
                Err(_) => {
                    at.as_object_mut()
                        .expect("a record")
                        .remove(path[path.len() - 1]);
                }
            }
            copy
        }
        let today = written_today();
        let paths: [&[&str]; 11] = [
            &["id"],
            &["total"],
            &["on_credit"],
            &["returns"],
            &["cashier"],
            &["lines"],
            &["extra"],
            &["lines", "0", "gift"],
            &["lines", "1", "id"],
            &["returns", "0", "gift"],
            &["extra", "gift"],
        ];
        let mut readable_without = Vec::new();
        for path in paths {
            let saved = without(&today, path);
            if serde_json::from_value::<Saved>(saved.clone()).is_ok() {
                readable_without.push(path.join("."));
                assert!(
                    is_saved_form_of(&saved, &rewritten(&saved)),
                    "without {path:?}"
                );
            }
        }
        // `id`, `total`, `lines` and a line's `id` cannot be left out; the rest can.
        assert_eq!(
            readable_without,
            [
                "on_credit",
                "returns",
                "cashier",
                "extra",
                "lines.0.gift",
                "returns.0.gift",
                "extra.gift"
            ]
        );
    }

    #[test]
    fn a_saved_result_that_differs_from_what_the_app_writes_is_refused() {
        let today = written_today();
        let current = rewritten(&today);
        let damaged = [
            ("a changed value", json!({"total": "11.00"})),
            ("a value written differently", json!({"total": "10"})),
            ("an extra field", json!({"discount": "1.00"})),
            ("null for a flag", json!({"on_credit": null})),
            ("text for a flag", json!({"on_credit": "true"})),
            ("a flag that differs", json!({"on_credit": false})),
            ("null for a list", json!({"returns": null})),
            (
                "a list of another length",
                json!({"lines": [{"id": 2, "gift": false}]}),
            ),
            ("a record for a list", json!({"lines": {"id": 2}})),
            (
                "an extra field in a line",
                json!({"lines": [{"id": 2, "gift": false, "tip": 1}, {"id": 3, "gift": true}]}),
            ),
            (
                "a changed value in a line",
                json!({"lines": [{"id": 2, "gift": true}, {"id": 3, "gift": true}]}),
            ),
        ];
        for (what, change) in damaged {
            let mut saved = today.clone();
            for (key, value) in change.as_object().expect("changes").clone() {
                saved[key] = value;
            }
            assert!(!is_saved_form_of(&saved, &current), "{what}");
        }
    }

    #[test]
    fn an_old_saved_result_with_one_field_changed_is_refused() {
        let current = rewritten(&written_long_ago());
        let mut saved = written_long_ago();
        saved["total"] = json!("11.00");
        assert!(!is_saved_form_of(&saved, &current));
        let mut saved = written_long_ago();
        saved["lines"][0]["tip"] = json!(1);
        assert!(!is_saved_form_of(&saved, &current));
        let mut saved = written_long_ago();
        saved["on_credit"] = json!(null);
        assert!(!is_saved_form_of(&saved, &current));
    }

    #[test]
    fn a_saved_register_opening_without_the_later_fields_is_read_and_a_damaged_one_is_not() {
        // The first release saved a drawer's opening without the opening difference or the names
        // of who opened and closed it.
        let old = json!({
            "session": {
                "id": 3, "status": "open", "opened_at": "2026-12-19T08:30:00.000000Z",
                "closed_at": null, "opening_float": "100.00", "closing_count": null,
                "expected_total": null, "difference": null, "opened_by": 1, "closed_by": null,
                "opening_note": "", "closing_note": ""
            },
            "duplicate": false,
        });
        let read = decode_saved_result(REGISTER_OPEN, &old.to_string()).expect("an old opening");
        let OperationResult::Register(opened) = read else {
            panic!("expected a register opening");
        };
        assert_eq!(opened.session.opening_float.to_string(), "100.00");

        let mut extra = old.clone();
        extra["session"]["float_note"] = json!("x");
        assert!(decode_saved_result(REGISTER_OPEN, &extra.to_string()).is_err());
        let mut written_differently = old.clone();
        written_differently["session"]["opening_float"] = json!("100");
        assert!(decode_saved_result(REGISTER_OPEN, &written_differently.to_string()).is_err());
        let mut no_float = old;
        no_float["session"]
            .as_object_mut()
            .unwrap()
            .remove("opening_float");
        assert!(decode_saved_result(REGISTER_OPEN, &no_float.to_string()).is_err());
    }
}
