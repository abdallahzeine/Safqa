//! One payment from a customer, spread over their open debts and saved all together or not at all.
//!
//! The cashier takes one amount. It pays the customer's open debts one after another, oldest first
//! (the order the customer's ledger lists them in), until it is used up. Every part is written by
//! `debt_payments::pay_debt`, the same code that takes a payment on a single debt, inside one
//! transaction. If any part is refused, nothing is saved. The operation receipt is written in that
//! same transaction, so a replay of the same reference returns the saved result and writes nothing.
#![cfg(windows)]

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use serde::Serialize;

use crate::{
    debt_payments::{Payment, pay_debt},
    debts::project_customer_ledger,
    dto::{
        CustomerLedger, CustomerPaymentCreate, CustomerPaymentCreated, CustomerPaymentLine,
        DebtStatus, Id, LedgerEntry, Method, OperationResult, PosUser,
    },
    error::{ApiError, Result},
    money::{Money, format_cents},
    operations::{self, CUSTOMER_PAYMENT_CREATE},
    register::{
        RegisterBackupWarning, daily_backup_warning, require_open_drawer, validate_reference,
    },
    state::{Gate, Store},
    time::UtcMicros,
};

#[derive(Serialize)]
struct PaymentRequest {
    actor_id: Id,
    customer_id: Id,
    amount: Money,
    method: Method,
}

pub fn customer_payment_create(
    store: &Store,
    session_id: &str,
    input: &CustomerPaymentCreate,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<CustomerPaymentCreated> {
    *backup_warning = None;
    let (preflight, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        Gate::Staff,
    )?;
    let reference = input.client_reference.as_str();
    validate_reference(reference)?;
    let (_, replay) = check_retry(&preflight, &actor, input)?;
    if let Some(saved) = replay {
        preflight.commit()?;
        return Ok(saved);
    }
    plan(&preflight, input)?;
    preflight.commit()?;

    *backup_warning = daily_backup_warning(store)?;
    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Immediate,
        Gate::Staff,
    )?;
    let (canonical, replay) = check_retry(&transaction, &actor, input)?;
    if let Some(saved) = replay {
        transaction.commit()?;
        return Ok(saved);
    }
    let plan = plan(&transaction, input)?;
    let now = UtcMicros::now();
    // Any error from here on drops the transaction, which takes back every part already written.
    let result = collect(&transaction, input, &plan, actor.id, now)?;
    operations::save(
        &transaction,
        CUSTOMER_PAYMENT_CREATE,
        reference,
        actor.id,
        &canonical,
        &result,
        now,
    )?;
    transaction.commit()?;
    Ok(result)
}

/// The request text `operations` compares when a reference is seen again.
pub(crate) fn canonical_request(input: &CustomerPaymentCreate, actor: Id) -> Result<String> {
    serde_json::to_string(&PaymentRequest {
        actor_id: actor,
        customer_id: input.customer_id,
        amount: input.amount,
        method: input.method,
    })
    .map_err(|_| ApiError::internal())
}

fn check_retry(
    transaction: &Transaction<'_>,
    actor: &PosUser,
    input: &CustomerPaymentCreate,
) -> Result<(String, Option<CustomerPaymentCreated>)> {
    let canonical = canonical_request(input, actor.id)?;
    let replay = operations::retry(
        transaction,
        actor,
        CUSTOMER_PAYMENT_CREATE,
        &input.client_reference,
        &canonical,
    )?;
    let saved = match replay {
        None => None,
        Some(OperationResult::CustomerPayment(mut saved))
            if !saved.duplicate
                && saved.customer_id == input.customer_id
                && saved.amount == input.amount
                && saved.method == input.method
                && saved.recorded_by == actor.id =>
        {
            saved.duplicate = true;
            Some(saved)
        }
        Some(_) => return Err(storage_error()),
    };
    Ok((canonical, saved))
}

/// The saved payment behind a payment receipt: what `customer_payment_create` replied when it was
/// made, found by its reference. Nothing else saved under a reference is a payment receipt.
pub(crate) fn saved(
    transaction: &Transaction<'_>,
    reference: &str,
) -> Result<CustomerPaymentCreated> {
    let found: Option<(String, String)> = transaction
        .query_row(
            "SELECT command, response_json FROM operation_receipts WHERE client_reference=?1",
            [reference],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (command, response) = found
        .filter(|(command, _)| command == CUSTOMER_PAYMENT_CREATE)
        .ok_or_else(|| ApiError::new("not_found", "Payment was not found."))?;
    match operations::decode_saved_result(&command, &response)? {
        OperationResult::CustomerPayment(saved) => Ok(saved),
        _ => Err(storage_error()),
    }
}

/// The saved customer payment that a payment row is one part of, found by the row's own
/// reference (`<payment reference>:<part number>`, see `collect`). None for any other payment: one
/// made on a single debt, one imported from the old shop, or one whose reference was not saved
/// as a customer payment.
pub(crate) fn saved_with_part(
    transaction: &Transaction<'_>,
    part_reference: &str,
) -> Result<Option<CustomerPaymentCreated>> {
    let Some((reference, _)) = part_reference.rsplit_once(':') else {
        return Ok(None);
    };
    match saved(transaction, reference) {
        Ok(saved) => Ok(Some(saved)),
        Err(error) if error.code == "not_found" => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether every part of a saved customer payment is still as it was saved: not reversed, not
/// moved to another debt. Only then is its saved receipt still true.
pub(crate) fn is_in_force(
    transaction: &Transaction<'_>,
    saved: &CustomerPaymentCreated,
) -> Result<bool> {
    for line in &saved.payments {
        let standing: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM debt_payments
                WHERE id=?1 AND debt_id=?2 AND amount_cents=?3 AND reversed_at IS NULL)",
            rusqlite::params![line.id.value(), line.debt.value(), line.amount.cents()],
            |row| row.get(0),
        )?;
        if !standing {
            return Ok(false);
        }
    }
    Ok(true)
}

/// What the payment will do, worked out from the customer's ledger before anything is written.
struct Plan {
    /// The debts it pays and how much each gets, oldest first.
    parts: Vec<(Id, Money)>,
    /// The customer's open balance before the payment, in cents.
    balance_before: i128,
}

fn plan(transaction: &Transaction<'_>, input: &CustomerPaymentCreate) -> Result<Plan> {
    let amount = input.amount.positive()?;
    let ledger = project_customer_ledger(transaction, Some(input.customer_id), "")?;
    let (open, balance_before) = open_debts(&ledger)?;
    // A customer with nothing open owes nothing, so any amount is more than they owe.
    if i128::from(amount.cents()) > balance_before {
        return Err(ApiError::new(
            "overpayment",
            "Payment exceeds the remaining debt balance.",
        ));
    }
    let mut left = amount.cents();
    let mut parts = Vec::new();
    for (debt, remaining) in open {
        if left == 0 {
            break;
        }
        let portion = left.min(remaining.cents());
        parts.push((debt, Money::from_cents(portion).map_err(|_| storage_error())?));
        left -= portion;
    }
    if left != 0 {
        return Err(storage_error());
    }
    if input.method == Method::Cash {
        require_open_drawer(transaction)?;
    }
    Ok(Plan {
        parts,
        balance_before,
    })
}

/// The customer's open debts, oldest first as the ledger lists them, and what they add up to.
/// The sum must be the ledger's own `total_remaining`: a debt on a cancelled sale is not in it.
fn open_debts(ledger: &CustomerLedger) -> Result<(Vec<(Id, Money)>, i128)> {
    let mut open = Vec::new();
    let mut total = 0i128;
    for entry in &ledger.entries {
        if let LedgerEntry::Debt {
            id,
            remaining_balance,
            status: DebtStatus::Open,
            ..
        } = entry
        {
            if *remaining_balance == Money::ZERO {
                continue;
            }
            total += i128::from(remaining_balance.cents());
            open.push((*id, *remaining_balance));
        }
    }
    if format_cents(total) != ledger.total_remaining {
        return Err(storage_error());
    }
    Ok((open, total))
}

fn collect(
    transaction: &Transaction<'_>,
    input: &CustomerPaymentCreate,
    plan: &Plan,
    actor: Id,
    now: UtcMicros,
) -> Result<CustomerPaymentCreated> {
    let mut payments = Vec::new();
    let mut every_part_in_the_drawer = true;
    for (index, (debt, portion)) in plan.parts.iter().enumerate() {
        // Each payment row keeps its own reference, built from this payment's.
        let reference = format!("{}:{}", input.client_reference, index + 1);
        let part = pay_debt(
            transaction,
            &Payment {
                debt: *debt,
                amount: *portion,
                method: input.method,
                reference: &reference,
            },
            actor,
            now,
        )?;
        every_part_in_the_drawer &= part.payment.cash_attached == Some(true);
        payments.push(CustomerPaymentLine {
            id: part.payment.id,
            debt: part.debt.id,
            sale: part.sale.as_ref().map(|sale| sale.id),
            order_number: part.sale.as_ref().map(|sale| sale.order_number),
            amount: part.payment.amount,
            remaining: part.debt.remaining_balance,
        });
    }

    // The books must agree with the arithmetic before this is allowed to commit.
    let ledger = project_customer_ledger(transaction, Some(input.customer_id), "")?;
    let (_, balance_after) = open_debts(&ledger)?;
    if balance_after != plan.balance_before - i128::from(input.amount.cents()) {
        return Err(storage_error());
    }
    let (customer_name, customer_phone) = (ledger.customer_name, ledger.customer_phone);
    Ok(CustomerPaymentCreated {
        customer_id: input.customer_id,
        customer_name,
        customer_phone,
        amount: input.amount,
        method: input.method,
        balance_before: format_cents(plan.balance_before),
        balance_after: format_cents(balance_after),
        occurred_at: now,
        recorded_by: actor,
        cash_attached: (input.method == Method::Cash).then_some(every_part_in_the_drawer),
        payments,
        duplicate: false,
    })
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}
