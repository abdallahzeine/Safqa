//! Item returns and whole-sale cancellations share the same settlement.
#![cfg(windows)]

use std::collections::BTreeMap;

use rusqlite::{Transaction, TransactionBehavior, params};
use serde_json::json;

use crate::{
    dto::{
        Id, Method, OperationResult, PosUser, ReturnQuantity, ReturnedLine, Sale, SaleCancelInput,
        SaleCancelled, SaleReturn, SaleReturnInput,
    },
    error::{ApiError, Result},
    money::Money,
    operations::{self, SALE_CANCEL, SALE_RETURN},
    register::{
        ReasonKind, RegisterBackupWarning, daily_backup_warning, ensure_drawer_cash,
        open_shift_id, require_open_drawer, system_reason, validate_reference,
    },
    sales::read_sale,
    settings,
    state::{Gate, Store},
    time::UtcMicros,
};

pub(crate) struct Adjustment<'a> {
    id: Id,
    quantities: Option<BTreeMap<Id, u32>>,
    reason: &'a str,
    reference: &'a str,
    cash: Option<Money>,
}

impl<'a> Adjustment<'a> {
    pub(crate) fn returned(input: &'a SaleReturnInput) -> Result<Self> {
        let mut quantities = BTreeMap::new();
        for ReturnQuantity { item_id, quantity } in &input.lines {
            if !(1..=100_000).contains(quantity) || quantities.insert(*item_id, *quantity).is_some()
            {
                return Err(ApiError::validation(
                    "lines",
                    "Use a positive quantity once per sale line.",
                ));
            }
        }
        if quantities.is_empty() {
            return Err(ApiError::validation(
                "lines",
                "Select at least one item to return.",
            ));
        }
        Ok(Self {
            id: input.id,
            quantities: Some(quantities),
            reason: input.reason.trim(),
            reference: &input.client_reference,
            cash: input.refund_cash,
        })
    }

    pub(crate) fn cancelled(input: &'a SaleCancelInput) -> Self {
        Self {
            id: input.id,
            quantities: None,
            reason: input.reason.trim(),
            reference: &input.client_reference,
            cash: input.refund_cash,
        }
    }

    fn command(&self) -> &'static str {
        if self.quantities.is_none() {
            SALE_CANCEL
        } else {
            SALE_RETURN
        }
    }

    pub(crate) fn canonical(&self, actor: Id) -> Result<String> {
        validate_reference(self.reference)?;
        if !(1..=120).contains(&self.reason.chars().count()) || self.reason.contains('\0') {
            return Err(ApiError::validation(
                "reason",
                "Enter a reason of 1 to 120 characters.",
            ));
        }
        Ok(json!({
            "actor_id": actor, "id": self.id, "lines": self.quantities,
            "reason": self.reason, "refund_cash": self.cash,
        })
        .to_string())
    }

    fn replay(
        &self,
        transaction: &Transaction<'_>,
        actor: &PosUser,
        canonical: &str,
    ) -> Result<Option<SaleCancelled>> {
        match operations::retry(
            transaction,
            actor,
            self.command(),
            self.reference,
            canonical,
        )? {
            None => Ok(None),
            Some(OperationResult::Return(mut result)) => {
                result.duplicate = true;
                Ok(Some(*result))
            }
            Some(_) => Err(ApiError::internal()),
        }
    }
}

pub(crate) fn adjust(
    store: &Store,
    session_id: &str,
    input: &Adjustment<'_>,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<SaleCancelled> {
    *backup_warning = None;
    let (preflight, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        Gate::Admin,
    )?;
    let canonical = input.canonical(actor.id)?;
    if let Some(saved) = input.replay(&preflight, &actor, &canonical)? {
        preflight.commit()?;
        return Ok(saved);
    }
    let sale = read_sale(&preflight, input.id)?;
    if sale.is_cancelled && input.quantities.is_none() {
        preflight.commit()?;
        return Ok(already_cancelled(sale));
    }
    prepare(&preflight, &sale, input)?;
    preflight.commit()?;

    *backup_warning = daily_backup_warning(store)?;
    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Immediate,
        Gate::Admin,
    )?;
    let canonical = input.canonical(actor.id)?;
    let result = if let Some(saved) = input.replay(&transaction, &actor, &canonical)? {
        saved
    } else {
        let sale = read_sale(&transaction, input.id)?;
        if sale.is_cancelled && input.quantities.is_none() {
            already_cancelled(sale)
        } else {
            let prepared = prepare(&transaction, &sale, input)?;
            let now = UtcMicros::now();
            let result = write(&transaction, &sale, input, prepared, actor.id, now)?;
            operations::save(
                &transaction,
                input.command(),
                input.reference,
                actor.id,
                &canonical,
                &result,
                now,
            )?;
            result
        }
    };
    transaction.commit()?;
    Ok(result)
}

fn already_cancelled(sale: Sale) -> SaleCancelled {
    let return_entry = sale.returns.iter().find(|entry| entry.is_cancel).cloned();
    SaleCancelled {
        sale,
        return_entry,
        duplicate: true,
    }
}

struct Settlement {
    lines: Vec<ReturnedLine>,
    total: Money,
    debt: i64,
    cash: i64,
    card: i64,
    other: i64,
    drawer_cash: Money,
    drawer: Option<Id>,
}

fn prepare(
    transaction: &Transaction<'_>,
    sale: &Sale,
    input: &Adjustment<'_>,
) -> Result<Settlement> {
    if sale.is_cancelled {
        return Err(ApiError::new("cancelled", "This sale was cancelled."));
    }
    let mut already_returned = BTreeMap::<Id, u32>::new();
    for line in sale.returns.iter().flat_map(|entry| &entry.lines) {
        *already_returned.entry(line.item_id).or_default() += line.quantity;
    }
    let mut lines = Vec::new();
    let mut total = Money::ZERO;
    for item in &sale.items {
        let remaining = item
            .quantity
            .saturating_sub(already_returned.get(&item.id).copied().unwrap_or(0));
        let quantity = input.quantities.as_ref().map_or(remaining, |selected| {
            selected.get(&item.id).copied().unwrap_or(0)
        });
        if quantity > remaining {
            return Err(ApiError::validation(
                "lines",
                "Quantity exceeds the remaining sale quantity.",
            ));
        }
        if quantity > 0 {
            let value = item.unit_price.checked_mul(quantity)?;
            total = total.checked_add(value)?;
            lines.push(ReturnedLine {
                item_id: item.id,
                quantity,
                value,
            });
        }
    }
    if lines.is_empty()
        || input
            .quantities
            .as_ref()
            .is_some_and(|selected| selected.len() != lines.len())
    {
        return Err(ApiError::validation(
            "lines",
            "Select remaining quantities from this sale.",
        ));
    }

    let open_debt: i64 = transaction.query_row(
        "SELECT COALESCE(SUM(remaining_balance_cents), 0) FROM debts WHERE sale_id=?1 AND status='open'",
        [sale.id.value()], |row| row.get(0),
    )?;
    let debt = total.cents().min(open_debt).min(sale.remaining.cents());
    let refund = total.cents() - debt;
    let mut cash = 0;
    let mut card = 0;
    let mut other = 0;
    let mut drawer_cash = 0;
    for payment in &sale.payments {
        let amount = payment.amount.cents();
        match payment.method {
            Method::Cash => {
                cash += amount;
                if payment.cash_attached == Some(true) {
                    drawer_cash += amount;
                }
            }
            Method::Card => card += amount,
            Method::Other => other += amount,
        }
    }
    // Some imported checkout money has no corresponding payment row.
    let unlisted = (sale.amount_paid.cents() - cash - card - other).max(0);
    match sale.method {
        Method::Cash => cash += unlisted,
        Method::Card => card += unlisted,
        Method::Other => other += unlisted,
    }
    for entry in &sale.returns {
        cash -= entry.refund_cash.cents();
        card -= entry.refund_card.cents();
        other -= entry.refund_other.cents();
        drawer_cash -= entry.drawer_cash.cents();
    }
    let legacy_refund = (refund - cash - card).max(0);
    let cash_refund = input
        .cash
        .map_or((refund - legacy_refund).min(cash), Money::cents);
    let card_refund = refund - legacy_refund - cash_refund;
    if !(0..=cash).contains(&cash_refund)
        || !(0..=card).contains(&card_refund)
        || legacy_refund > other
    {
        return Err(ApiError::validation(
            "refund_cash",
            "Refunds cannot exceed what was paid by each method.",
        ));
    }
    let drawer_cash = Money::from_cents(cash_refund.min(drawer_cash))?;
    let drawer = if drawer_cash == Money::ZERO {
        None
    } else {
        let drawer = require_open_drawer(transaction)?;
        ensure_drawer_cash(transaction, drawer, drawer_cash)?;
        Some(drawer)
    };
    Ok(Settlement {
        lines,
        total,
        debt,
        cash: cash_refund,
        card: card_refund,
        other: legacy_refund,
        drawer_cash,
        drawer,
    })
}

fn write(
    transaction: &Transaction<'_>,
    sale: &Sale,
    input: &Adjustment<'_>,
    settlement: Settlement,
    actor: Id,
    now: UtcMicros,
) -> Result<SaleCancelled> {
    let cancel = input.quantities.is_none();
    let sale_id = sale.id.value();
    let time = now.value();
    // The return or cancel belongs to the shift open now, if any: a card refund needs no open drawer.
    let shift = open_shift_id(transaction)?.map(Id::value);
    let id: i64 = transaction.query_row(
        "INSERT INTO sale_returns(sale_id, is_cancel, value_cents, debt_reduced_cents, cash_cents, card_cents, other_cents, drawer_cash_cents, reason, actor_id, occurred_at, client_reference, shift_id)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) RETURNING id",
        params![sale_id, cancel, settlement.total.cents(), settlement.debt, settlement.cash, settlement.card,
            settlement.other, settlement.drawer_cash.cents(), input.reason, actor.value(), time, input.reference,
            shift],
        |row| row.get(0),
    )?;
    crate::receipt_texts::save_for_return(transaction, id, sale_id, actor.value())?;
    for line in settlement.lines {
        transaction.execute(
            "INSERT INTO sale_return_lines(return_id, item_id, quantity, value_cents) VALUES(?1, ?2, ?3, ?4)",
            params![id, line.item_id.value(), line.quantity, line.value.cents()],
        )?;
    }

    let debts = {
        let mut statement = transaction.prepare(
            "SELECT id, remaining_balance_cents, status FROM debts WHERE sale_id=?1 AND status!='cancelled' ORDER BY id",
        )?;
        statement
            .query_map([sale_id], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut reduction = settlement.debt;
    for (debt_id, balance, status) in debts {
        if cancel {
            transaction.execute(
                "UPDATE debts SET status='cancelled', remaining_balance_cents=0, updated_at=?1 WHERE id=?2",
                params![time, debt_id],
            )?;
            transaction.execute(
                "INSERT INTO audit_log(user_id, action, entity_type, entity_id, occurred_at, details_json)
                 VALUES(?1, 'cancel', 'debt', ?2, ?3, ?4)",
                params![actor.value(), debt_id, time, json!({"sale_id": sale_id, "voided": true, "reason": input.reason}).to_string()],
            )?;
        } else if reduction > 0 && status == "open" {
            let applied = reduction.min(balance);
            let remaining = balance - applied;
            transaction.execute(
                "UPDATE debts SET remaining_balance_cents=?1, status=CASE WHEN ?1=0 THEN 'paid' ELSE 'open' END, updated_at=?2 WHERE id=?3",
                params![remaining, time, debt_id],
            )?;
            reduction -= applied;
        }
    }
    if cancel {
        transaction.execute("UPDATE sales SET is_cancelled=1 WHERE id=?1", [sale_id])?;
    } else if settlement.debt > 0 {
        crate::sales::refresh_sale_status(transaction, sale.id)?;
    }
    transaction.execute(
        "INSERT INTO audit_log(user_id, action, entity_type, entity_id, occurred_at, details_json)
         VALUES(?1, ?2, 'sale', ?3, ?4, ?5)",
        params![actor.value(), if cancel { "cancel" } else { "return" }, sale_id, time,
            json!({"order_number": sale.order_number, "return_id": id, "reason": input.reason, "total": settlement.total}).to_string()],
    )?;
    if let Some(drawer) = settlement.drawer {
        let reason = system_reason(
            if cancel {
                ReasonKind::CancelRefund
            } else {
                ReasonKind::ReturnRefund
            },
            settings::load(transaction)?.language,
            sale.order_number,
        );
        transaction.execute(
            "INSERT INTO register_movements(session_id, kind, amount_cents, reason, sale_id, method, created_by, occurred_at)
             VALUES(?1, 'cash_out', ?2, ?3, ?4, 'cash', ?5, ?6)",
            params![drawer.value(), settlement.drawer_cash.cents(), reason, sale_id, actor.value(), time],
        )?;
    }
    let sale = read_sale(transaction, sale.id)?;
    let return_entry = sale
        .returns
        .iter()
        .find(|entry| entry.id.value() == id)
        .cloned();
    Ok(SaleCancelled {
        sale,
        return_entry: Some(return_entry.ok_or_else(ApiError::internal)?),
        duplicate: false,
    })
}

pub(crate) struct ReturnProjector<'db> {
    entries: rusqlite::Statement<'db>,
    lines: rusqlite::Statement<'db>,
}

impl<'db> ReturnProjector<'db> {
    pub(crate) fn prepare(transaction: &'db Transaction<'_>) -> Result<Self> {
        Ok(Self {
            entries: transaction.prepare(
                "SELECT id, is_cancel, value_cents, debt_reduced_cents, cash_cents, card_cents, other_cents, drawer_cash_cents, reason, actor_id, occurred_at, client_reference
                 FROM sale_returns WHERE sale_id=?1 ORDER BY id",
            )?,
            lines: transaction.prepare(
                "SELECT item_id, quantity, value_cents FROM sale_return_lines WHERE return_id=?1 ORDER BY item_id",
            )?,
        })
    }

    pub(crate) fn read(&mut self, sale: Id) -> Result<Vec<SaleReturn>> {
        let mut rows = self.entries.query([sale.value()])?;
        let mut returns = Vec::new();
        while let Some(row) = rows.next()? {
            let id = Id::new(row.get(0)?)?;
            let mut line_rows = self.lines.query([id.value()])?;
            let mut lines = Vec::new();
            while let Some(line) = line_rows.next()? {
                lines.push(ReturnedLine {
                    item_id: Id::new(line.get(0)?)?,
                    quantity: line.get(1)?,
                    value: Money::from_cents(line.get(2)?)?,
                });
            }
            returns.push(SaleReturn {
                id,
                is_cancel: row.get(1)?,
                total: Money::from_cents(row.get(2)?)?,
                debt_reduced: Money::from_cents(row.get(3)?)?,
                refund_cash: Money::from_cents(row.get(4)?)?,
                refund_card: Money::from_cents(row.get(5)?)?,
                refund_other: Money::from_cents(row.get(6)?)?,
                drawer_cash: Money::from_cents(row.get(7)?)?,
                reason: row.get(8)?,
                actor: Id::new(row.get(9)?)?,
                occurred_at: UtcMicros::new(row.get(10)?)?,
                client_reference: row.get(11)?,
                lines,
            });
        }
        Ok(returns)
    }
}
