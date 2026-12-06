#![cfg(windows)]

use rusqlite::{Transaction, TransactionBehavior, params};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::{
    checkout, debt_payments, debt_writes,
    dto::{Id, OperationLookup, OperationResult, PosUser, Reference},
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

pub(crate) fn retry(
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

pub(crate) fn save(
    transaction: &Transaction<'_>,
    command: &str,
    reference: &str,
    actor: Id,
    request_json: &str,
    result: &impl serde::Serialize,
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
        REGISTER_OPEN => serde_json::from_str(response).map(OperationResult::Register),
        CASH_MOVEMENT_CREATE => serde_json::from_str(response).map(OperationResult::Cash),
        crate::customers::MERGE | crate::customers::MOVE | crate::customers::REVERSE => {
            serde_json::from_str(response).map(OperationResult::CustomerCorrection)
        }
        _ => return Err(storage_error()),
    }
    .map_err(|_| storage_error())?;

    // Require the saved projection, including object shapes and explicit null fields.
    let mut saved: Value = serde_json::from_str(response).map_err(|_| storage_error())?;
    // Pre-tender receipts omit both fields. Keep their stored bytes and validate the rest.
    if matches!(command, SALE_CREATE | DEBT_PAYMENT_CREATE)
        && let Some(sale) = saved.get_mut("sale").and_then(Value::as_object_mut)
        && !sale.contains_key("cash_received")
        && !sale.contains_key("change")
    {
        sale.insert("cash_received".into(), Value::Null);
        sale.insert("change".into(), Value::Null);
    }
    if matches!(command, SALE_CREATE | DEBT_PAYMENT_CREATE)
        && let Some(sale) = saved.get_mut("sale").and_then(Value::as_object_mut)
    {
        sale.entry("returns").or_insert_with(|| json!([]));
    }
    if serde_json::to_value(&result).map_err(|_| storage_error())? != saved {
        return Err(storage_error());
    }

    Ok(result)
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
