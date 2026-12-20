use rusqlite::{OptionalExtension, Transaction, params};

use crate::{
    debt_payments::debt_collection_reason,
    debts::project_debt,
    dto::{Debt, DebtStatus, Id, Method},
    error::{ApiError, Result},
    money::Money,
    register::{ensure_drawer_cash, open_shift_id, require_open_drawer},
    time::UtcMicros,
};

pub(crate) fn apply(
    tx: &Transaction<'_>,
    payment_id: Id,
    destination: Option<Id>,
    actor: Id,
    reason: &str,
    now: UtcMicros,
) -> Result<Id> {
    let source: i64 = tx
        .query_row(
            "SELECT debt_id FROM debt_payments WHERE id=?1",
            [payment_id.value()],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| ApiError::new("not_found", "Payment was not found."))?;
    let source = open_account_debt(tx, Id::new(source)?)?;
    let payment = source
        .payments
        .iter()
        .find(|payment| payment.id == payment_id)
        .ok_or_else(ApiError::internal)?;
    if payment.reversed_at.is_some() || destination == Some(source.id) {
        return Err(ApiError::validation(
            "id",
            "Choose an active payment and a different debt.",
        ));
    }
    let destination = destination
        .map(|id| open_account_debt(tx, id))
        .transpose()?;
    if destination
        .as_ref()
        .is_some_and(|debt| debt.remaining_balance < payment.amount)
    {
        return Err(ApiError::new(
            "overpayment",
            "Payment exceeds the remaining debt balance.",
        ));
    }

    let amount = payment.amount.cents();
    let same_sale = destination
        .as_ref()
        .is_some_and(|debt| debt.sale == source.sale);
    if !same_sale {
        if let Some(sale) = source.sale {
            let linked: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sale_payments WHERE debt_payment_id=?1 AND sale_id=?2 AND amount_cents=?3)",
                params![payment_id.value(), sale.value(), amount],
                |row| row.get(0),
            )?;
            if !linked {
                return Err(ApiError::new(
                    "inconsistent_balance",
                    "This payment could not be matched to its sale.",
                ));
            }
            check_prior_refunds(
                tx,
                sale,
                payment.method,
                amount,
                payment.cash_attached == Some(true),
            )?;
            change_sale(tx, sale, -amount)?;
        }
        if let Some(sale) = destination.as_ref().and_then(|debt| debt.sale) {
            change_sale(tx, sale, amount)?;
        }
    }
    change_debt(tx, &source, amount, now)?;
    if let Some(destination) = destination {
        change_debt(tx, &destination, -amount, now)?;
        tx.execute(
            "UPDATE debt_payments SET debt_id=?1 WHERE id=?2",
            params![destination.id.value(), payment_id.value()],
        )?;
        if payment.cash_attached == Some(true) {
            // The drawer record now reads as if the cash had been taken on the new debt: it
            // names that customer and, like a fresh payment's, links to no sale.
            let reason = debt_collection_reason(tx, &destination.customer_name)?;
            tx.execute(
                "UPDATE register_movements SET reason=?1, sale_id=NULL
                 WHERE debt_payment_id=?2 AND kind='debt_payment' AND method='cash'",
                params![reason, payment_id.value()],
            )?;
        }
        if !same_sale {
            if let Some(sale) = destination.sale {
                tx.execute(
                    "INSERT INTO sale_payments(sale_id,amount_cents,method,occurred_at,recorded_by,debt_payment_id)
                     SELECT ?1,amount_cents,method,occurred_at,recorded_by,id FROM debt_payments WHERE id=?2
                     ON CONFLICT(debt_payment_id) DO UPDATE SET sale_id=excluded.sale_id",
                    params![sale.value(), payment_id.value()],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM sale_payments WHERE debt_payment_id=?1",
                    [payment_id.value()],
                )?;
            }
        }
    } else {
        if payment.cash_attached == Some(true) {
            let drawer = require_open_drawer(tx)?;
            ensure_drawer_cash(tx, drawer, payment.amount)?;
            tx.execute(
                "INSERT INTO register_movements(session_id,kind,amount_cents,reason,debt_payment_id,method,created_by,occurred_at)
                 VALUES(?1,'cash_out',?2,?3,?4,'cash',?5,?6)",
                params![drawer.value(), amount, reason, payment_id.value(), actor.value(), now.value()],
            )?;
        }
        // The reversal belongs to the shift open now, if any: a card payment can be reversed
        // with the drawer closed.
        tx.execute(
            "UPDATE debt_payments SET reversed_at=?1, reversed_shift_id=?2 WHERE id=?3",
            params![
                now.value(),
                open_shift_id(tx)?.map(Id::value),
                payment_id.value()
            ],
        )?;
    }
    Ok(source.id)
}

fn open_account_debt(tx: &Transaction<'_>, id: Id) -> Result<Debt> {
    let debt =
        project_debt(tx, id)?.ok_or_else(|| ApiError::new("not_found", "Debt was not found."))?;
    if debt.status == DebtStatus::Cancelled {
        return Err(ApiError::new(
            "cancelled",
            "Cannot correct a payment on a cancelled debt.",
        ));
    }
    Ok(debt)
}

fn change_debt(tx: &Transaction<'_>, debt: &Debt, delta: i64, now: UtcMicros) -> Result<()> {
    let balance = Money::from_cents(debt.remaining_balance.cents() + delta)?;
    tx.execute(
        "UPDATE debts SET remaining_balance_cents=?1,
                status=CASE WHEN ?1=0 THEN 'paid' ELSE 'open' END, updated_at=?2 WHERE id=?3",
        params![balance.cents(), now.value(), debt.id.value()],
    )?;
    Ok(())
}

fn change_sale(tx: &Transaction<'_>, id: Id, paid_delta: i64) -> Result<()> {
    let changed = tx.execute(
        "UPDATE sales SET amount_paid_cents=amount_paid_cents+?1, remaining_cents=remaining_cents-?1
         WHERE id=?2 AND amount_paid_cents+?1>=0
           AND remaining_cents-?1>=COALESCE((SELECT SUM(debt_reduced_cents) FROM sale_returns WHERE sale_id=?2),0)
           AND amount_paid_cents+remaining_cents=total_cents",
        params![paid_delta, id.value()],
    )?;
    if changed != 1 {
        return Err(ApiError::new(
            "inconsistent_balance",
            "The linked sale balance is inconsistent.",
        ));
    }
    crate::sales::refresh_sale_status(tx, id)?;
    Ok(())
}

fn check_prior_refunds(
    tx: &Transaction<'_>,
    sale_id: Id,
    method: Method,
    amount: i64,
    attached: bool,
) -> Result<()> {
    let sale = crate::debt_payments::project_sale(tx, sale_id)?;
    let listed: i64 = sale.payments.iter().map(|p| p.amount.cents()).sum();
    let unlisted = if sale.method == method {
        (sale.amount_paid.cents() - listed).max(0)
    } else {
        0
    };
    let paid: i64 = sale
        .payments
        .iter()
        .filter(|p| p.method == method)
        .map(|p| p.amount.cents())
        .sum();
    let refunded: i64 = sale
        .returns
        .iter()
        .map(|entry| match method {
            Method::Cash => entry.refund_cash.cents(),
            Method::Card => entry.refund_card.cents(),
            Method::Other => entry.refund_other.cents(),
        })
        .sum();
    let attached_paid: i64 = sale
        .payments
        .iter()
        .filter(|p| p.cash_attached == Some(true))
        .map(|p| p.amount.cents())
        .sum();
    let attached_refunded: i64 = sale
        .returns
        .iter()
        .map(|entry| entry.drawer_cash.cents())
        .sum();
    if paid + unlisted - amount < refunded
        || (attached && attached_paid - amount < attached_refunded)
    {
        return Err(ApiError::validation(
            "id",
            "This payment is needed to cover an earlier refund.",
        ));
    }
    Ok(())
}
