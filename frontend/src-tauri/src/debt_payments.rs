//! Collect a debt and save its original result in the same transaction.
#![cfg(windows)]

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    debts::project_debt,
    dto::{
        DebtPayment, DebtPaymentCreate, DebtPaymentCreated, DebtStatus, Id, Method,
        OperationResult, PosUser, Sale,
    },
    error::{ApiError, Result},
    money::Money,
    operations::{self, DEBT_PAYMENT_CREATE},
    register::{
        ReasonKind, RegisterBackupWarning, daily_backup_warning, ensure_drawer_capacity,
        shop_language, system_reason, validate_reference,
    },
    sales::{SALE_HEADERS, SaleProjector},
    state::{Gate, Store},
    time::UtcMicros,
};

#[derive(Serialize)]
struct PaymentRequest {
    actor_id: Id,
    debt: Id,
    amount: Money,
    method: Method,
}

pub fn debt_payment_create(
    store: &Store,
    session_id: &str,
    input: &DebtPaymentCreate,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<DebtPaymentCreated> {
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
    prepare_collection(&preflight, input)?;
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
    let collection = prepare_collection(&transaction, input)?;
    let now = UtcMicros::now();
    let result = collect(&transaction, input, collection, actor.id, now)?;
    operations::save(
        &transaction,
        DEBT_PAYMENT_CREATE,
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
pub(crate) fn canonical_request(input: &DebtPaymentCreate, actor: Id) -> Result<String> {
    serde_json::to_string(&PaymentRequest {
        actor_id: actor,
        debt: input.debt,
        amount: input.amount,
        method: input.method,
    })
    .map_err(|_| ApiError::internal())
}

fn check_retry(
    transaction: &Transaction<'_>,
    actor: &PosUser,
    input: &DebtPaymentCreate,
) -> Result<(String, Option<DebtPaymentCreated>)> {
    let canonical = canonical_request(input, actor.id)?;
    let replay = operations::retry(
        transaction,
        actor,
        DEBT_PAYMENT_CREATE,
        &input.client_reference,
        &canonical,
    )?;
    let saved = match replay {
        None => None,
        Some(OperationResult::Payment(mut saved))
            if !saved.duplicate
                && saved.payment.debt == input.debt
                && saved.payment.amount == input.amount
                && saved.payment.method == input.method
                && saved.payment.recorded_by == Some(actor.id)
                && saved.debt.id == input.debt
                && saved.debt.sale == saved.sale.as_ref().map(|sale| sale.id) =>
        {
            saved.duplicate = true;
            Some(saved)
        }
        Some(_) => return Err(storage_error()),
    };
    Ok((canonical, saved))
}

struct Collection {
    customer_name: String,
    remaining: Money,
    sale: Option<SaleBalance>,
    session: Option<Id>,
}

struct SaleBalance {
    id: Id,
    paid: Money,
    remaining: Money,
}

fn prepare_collection(
    transaction: &Transaction<'_>,
    input: &DebtPaymentCreate,
) -> Result<Collection> {
    let amount = input.amount.positive()?;
    let debt = project_debt(transaction, input.debt)?
        .ok_or_else(|| ApiError::new("not_found", "Debt was not found."))?;
    if debt.status == DebtStatus::Cancelled {
        return Err(ApiError::new(
            "cancelled",
            "Cannot collect a cancelled debt.",
        ));
    }
    let sale = debt
        .sale
        .map(|id| project_sale(transaction, id))
        .transpose()?;
    if sale.as_ref().is_some_and(|sale| sale.is_cancelled) {
        return Err(ApiError::new(
            "cancelled",
            "Cannot collect on a cancelled sale.",
        ));
    }
    if amount > debt.remaining_balance {
        return Err(ApiError::new(
            "overpayment",
            "Payment exceeds the remaining debt balance.",
        ));
    }
    let remaining = Money::from_cents(debt.remaining_balance.cents() - amount.cents())
        .map_err(|_| storage_error())?;
    let sale = sale
        .map(|sale| {
            if sale.total.cents() != sale.amount_paid.cents() + sale.remaining.cents()
                || amount > sale.remaining
            {
                return Err(ApiError::new(
                    "inconsistent_balance",
                    "The linked sale balance is inconsistent.",
                ));
            }
            Ok(SaleBalance {
                id: sale.id,
                paid: sale
                    .amount_paid
                    .checked_add(amount)
                    .map_err(|_| storage_error())?,
                remaining: Money::from_cents(sale.remaining.cents() - amount.cents())
                    .map_err(|_| storage_error())?,
            })
        })
        .transpose()?;
    let session = if input.method == Method::Cash {
        transaction
            .query_row(
                "SELECT id FROM register_sessions WHERE status='open'",
                [],
                |row| row.get(0),
            )
            .optional()?
            .map(Id::new)
            .transpose()
            .map_err(|_| storage_error())?
    } else {
        None
    };
    Ok(Collection {
        customer_name: debt.customer_name,
        remaining,
        sale,
        session,
    })
}

fn collect(
    transaction: &Transaction<'_>,
    input: &DebtPaymentCreate,
    collection: Collection,
    actor: Id,
    now: UtcMicros,
) -> Result<DebtPaymentCreated> {
    let debt_id = input.debt.value();
    let amount = input.amount.cents();
    let actor = actor.value();
    let time = now.value();
    let method = match input.method {
        Method::Cash => "cash",
        Method::Card => "card",
        Method::Other => "other",
    };
    if let Some(session) = collection.session {
        ensure_drawer_capacity(transaction, session.value(), amount, "amount")?;
    }
    let payment_id: i64 = transaction.query_row(
        "INSERT INTO debt_payments(debt_id, amount_cents, method, occurred_at, recorded_by, client_reference)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6) RETURNING id",
        params![debt_id, amount, method, time, actor, input.client_reference],
        |row| row.get(0),
    )?;
    let remaining = collection.remaining;
    let status = if remaining == Money::ZERO {
        "paid"
    } else {
        "open"
    };
    if transaction.execute(
        "UPDATE debts SET remaining_balance_cents=?1, status=?2, updated_at=?3 WHERE id=?4",
        params![remaining.cents(), status, time, debt_id],
    )? != 1
    {
        return Err(storage_error());
    }
    if let Some(sale) = &collection.sale {
        let status = if sale.remaining == Money::ZERO {
            "paid"
        } else {
            "partial"
        };
        if transaction.execute(
            "UPDATE sales SET amount_paid_cents=?1, remaining_cents=?2, status=?3 WHERE id=?4",
            params![
                sale.paid.cents(),
                sale.remaining.cents(),
                status,
                sale.id.value()
            ],
        )? != 1
        {
            return Err(storage_error());
        }
        if transaction.execute(
            "INSERT INTO sale_payments(sale_id, amount_cents, method, occurred_at, recorded_by, debt_payment_id)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![sale.id.value(), amount, method, time, actor, payment_id],
        )? != 1
        {
            return Err(storage_error());
        }
    }
    if let Some(session) = collection.session {
        let language = shop_language(transaction)?;
        let reason = system_reason(
            ReasonKind::DebtCollection,
            &language,
            &collection.customer_name,
        );
        if transaction.execute(
            "INSERT INTO register_movements(session_id, kind, amount_cents, reason, debt_payment_id,
                 method, created_by, occurred_at)
             VALUES(?1, 'debt_payment', ?2, ?3, ?4, 'cash', ?5, ?6)",
            params![session.value(), amount, reason.trim_end(), payment_id, actor, time],
        )? != 1
        {
            return Err(storage_error());
        }
    }

    let mut audit = transaction.prepare(
        "INSERT INTO audit_log(user_id, action, entity_type, entity_id, occurred_at, details_json)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let mut write_audit = |action: &str, entity: &str, id: i64, details: Value| -> Result<()> {
        if audit.execute(params![
            actor,
            action,
            entity,
            id,
            time,
            details.to_string()
        ])? != 1
        {
            return Err(storage_error());
        }
        Ok(())
    };
    write_audit(
        "payment",
        "debt",
        debt_id,
        json!({"amount": input.amount, "method": input.method, "remaining": remaining}),
    )?;
    if let Some(sale) = &collection.sale {
        write_audit(
            "payment",
            "sale",
            sale.id.value(),
            json!({"amount": input.amount, "remaining": sale.remaining, "via_debt": true}),
        )?;
    }
    if input.method == Method::Cash && collection.session.is_none() {
        write_audit(
            "update",
            "debt",
            debt_id,
            json!({"cash_attach_missed": true, "amount": input.amount}),
        )?;
    }

    let debt = project_debt(transaction, input.debt)?.ok_or_else(storage_error)?;
    let payment = debt
        .payments
        .iter()
        .find(|payment| payment.id.value() == payment_id)
        .ok_or_else(storage_error)?;
    let payment = DebtPayment {
        id: payment.id,
        debt: payment.debt,
        amount: payment.amount,
        method: payment.method,
        occurred_at: payment.occurred_at,
        recorded_by: payment.recorded_by,
        cash_attached: payment.cash_attached,
    };
    let sale = collection
        .sale
        .map(|sale| project_sale(transaction, sale.id))
        .transpose()?;
    Ok(DebtPaymentCreated {
        payment,
        debt,
        sale,
        duplicate: false,
    })
}

fn project_sale(transaction: &Transaction<'_>, id: Id) -> Result<Sale> {
    let mut header = transaction.prepare(&format!("{SALE_HEADERS} WHERE s.id=?1"))?;
    let mut rows = header.query([id.value()])?;
    SaleProjector::prepare(transaction)?.project(rows.next()?.ok_or_else(storage_error)?)
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}
