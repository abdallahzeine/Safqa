//! Whole-sale cancellation and its current-shift cash refund.
#![cfg(windows)]

use rusqlite::{Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

use crate::{
    dto::{ById, Id, Sale, SaleCancelled},
    error::{ApiError, Result},
    money::Money,
    register::{
        ReasonKind, RegisterBackupWarning, daily_backup_warning, shop_language, system_reason,
    },
    sales::{SALE_HEADERS, SaleProjector},
    state::{Gate, Store},
    time::UtcMicros,
};

struct Cancellation {
    sale: Sale,
    debts: Vec<Id>,
    refund: Option<(Id, Money)>,
}

pub fn sale_cancel(
    store: &Store,
    session_id: &str,
    input: &ById,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<SaleCancelled> {
    *backup_warning = None;
    let (preflight, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Admin)?;
    let checked = prepare(&preflight, input.id)?;
    preflight.commit()?;
    if checked.sale.is_cancelled {
        return Ok(SaleCancelled {
            sale: checked.sale,
            duplicate: true,
        });
    }

    *backup_warning = daily_backup_warning(store)?;

    let (transaction, actor) =
        store.authorized_transaction(session_id, TransactionBehavior::Immediate, Gate::Admin)?;
    let mut checked = prepare(&transaction, input.id)?;
    let duplicate = checked.sale.is_cancelled;
    if !duplicate {
        write_cancellation(&transaction, &checked, actor, UtcMicros::now())?;
        checked.sale.is_cancelled = true;
    }
    transaction.commit()?;
    Ok(SaleCancelled {
        sale: checked.sale,
        duplicate,
    })
}

fn prepare(transaction: &Transaction<'_>, id: Id) -> Result<Cancellation> {
    let mut header = transaction.prepare(&format!("{SALE_HEADERS} WHERE s.id=?1"))?;
    let mut headers = header.query([id.value()])?;
    let row = headers
        .next()?
        .ok_or_else(|| ApiError::new("not_found", "Sale was not found."))?;
    let sale = SaleProjector::prepare(transaction)?.project(row)?;
    if sale.is_cancelled {
        return Ok(Cancellation {
            sale,
            debts: Vec::new(),
            refund: None,
        });
    }

    // Only cash that went into a drawer comes out of one. Cash taken with no drawer open is
    // given back with no movement.
    let cash = sale
        .payments
        .iter()
        .filter(|payment| payment.cash_attached == Some(true))
        .try_fold(Money::ZERO, |sum, payment| sum.checked_add(payment.amount))
        .map_err(|_| storage_error())?;
    let refund = if cash == Money::ZERO {
        None
    } else {
        let mut statement =
            transaction.prepare("SELECT id FROM register_sessions WHERE status='open'")?;
        let mut sessions = statement.query([])?;
        let open = sessions.next()?.ok_or_else(|| {
            ApiError::new(
                "register_required",
                "Open a cash session to refund this sale.",
            )
        })?;
        let session = stored_id(open.get(0)?)?;
        if sessions.next()?.is_some() {
            return Err(storage_error());
        }
        Some((session, cash))
    };

    let mut statement = transaction.prepare(
        "SELECT id FROM debts WHERE sale_id=?1 AND status IN ('open','paid') ORDER BY id",
    )?;
    let debts = statement
        .query_map([id.value()], |row| row.get(0))?
        .map(|id| stored_id(id?))
        .collect::<Result<_>>()?;
    Ok(Cancellation {
        sale,
        debts,
        refund,
    })
}

fn write_cancellation(
    transaction: &Transaction<'_>,
    cancellation: &Cancellation,
    actor: Id,
    now: UtcMicros,
) -> Result<()> {
    let sale_id = cancellation.sale.id.value();
    let order_number = cancellation.sale.order_number;
    let actor = actor.value();
    let now = now.value();
    if transaction.execute("UPDATE sales SET is_cancelled=1 WHERE id=?1", [sale_id])? != 1 {
        return Err(storage_error());
    }
    let mut audit = transaction.prepare(
        "INSERT INTO audit_log(user_id, action, entity_type, entity_id, occurred_at, details_json)
         VALUES(?1, 'cancel', ?2, ?3, ?4, ?5)",
    )?;
    let mut write_audit = |entity: &str, id: i64, details: Value| -> Result<()> {
        if audit.execute(params![actor, entity, id, now, details.to_string()])? != 1 {
            return Err(storage_error());
        }
        Ok(())
    };
    write_audit("sale", sale_id, json!({ "order_number": order_number }))?;

    let mut update_debt = transaction.prepare(
        "UPDATE debts SET status='cancelled', remaining_balance_cents=0, updated_at=?1 WHERE id=?2",
    )?;
    for debt in &cancellation.debts {
        if update_debt.execute(params![now, debt.value()])? != 1 {
            return Err(storage_error());
        }
        write_audit(
            "debt",
            debt.value(),
            json!({ "sale_id": sale_id, "voided": true }),
        )?;
    }

    if let Some((session, cash)) = cancellation.refund {
        let language = shop_language(transaction)?;
        if transaction.execute(
            "INSERT INTO register_movements(session_id, kind, amount_cents, reason, sale_id,
                                            method, created_by, occurred_at)
             VALUES(?1, 'cash_out', ?2, ?3, ?4, 'cash', ?5, ?6)",
            params![
                session.value(),
                cash.cents(),
                system_reason(ReasonKind::CancelRefund, &language, order_number),
                sale_id,
                actor,
                now
            ],
        )? != 1
        {
            return Err(storage_error());
        }
    }
    Ok(())
}

fn stored_id(id: i64) -> Result<Id> {
    Id::new(id).map_err(|_| storage_error())
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}
