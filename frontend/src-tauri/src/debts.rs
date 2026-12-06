//! Debt history projections use the caller's transaction.
#![cfg(windows)]

use std::collections::HashMap;

use rusqlite::{Row, Statement, Transaction, TransactionBehavior, params};

use crate::{
    dto::{
        ById, Customer, CustomerLedger, Debt, DebtFilter, DebtPayment, DebtStatus, Empty, Id,
        LedgerEntry, MAX_SAFE_ID, Method, Outstanding,
    },
    error::{ApiError, Result},
    money::{Money, format_cents},
    search::literal_search_term,
    state::{Gate, Store},
    time::UtcMicros,
};

// A debt on a cancelled sale (the old shop could leave one open) reads as cancelled.
// The saved row is not changed.
const DEBT_HEADERS: &str = "SELECT id, customer_name, sale_id, original_amount_cents,
    remaining_balance_cents, status, notes, created_by, created_at, updated_at
    FROM (SELECT d.id, d.customer_name, d.sale_id, d.original_amount_cents,
        d.remaining_balance_cents,
        CASE WHEN EXISTS(SELECT 1 FROM sales s WHERE s.id=d.sale_id AND s.is_cancelled=1)
             THEN 'cancelled' ELSE d.status END AS status,
        d.notes, d.created_by, d.created_at, d.updated_at
        FROM debts d)";

pub fn debts_list(store: &Store, session_id: &str, input: &DebtFilter) -> Result<Vec<Debt>> {
    let order = match input.ordering.as_deref().unwrap_or("-created_at") {
        "created_at" => "created_at ASC",
        "-created_at" => "created_at DESC",
        "original_amount" => "original_amount_cents ASC",
        "-original_amount" => "original_amount_cents DESC",
        "remaining_balance" => "remaining_balance_cents ASC",
        "-remaining_balance" => "remaining_balance_cents DESC",
        "customer_name" => "customer_name ASC",
        "-customer_name" => "customer_name DESC",
        _ => return Err(ApiError::validation("ordering", "Invalid ordering.")),
    };
    let search = literal_search_term(input.search.as_deref());
    let status = input.status.map(|status| match status {
        DebtStatus::Open => "open",
        DebtStatus::Paid => "paid",
        DebtStatus::Cancelled => "cancelled",
    });

    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let debts = {
        let mut headers = transaction.prepare(&format!(
            "{DEBT_HEADERS}
             WHERE (?1 IS NULL OR instr(lower(customer_name), lower(?1)) > 0)
               AND (?2 IS NULL OR status=?2)
             ORDER BY {order}, id ASC"
        ))?;
        let mut rows = headers.query(params![search, status])?;
        let mut projector = DebtProjector::prepare(&transaction)?;
        let mut debts = Vec::new();
        while let Some(row) = rows.next()? {
            debts.push(projector.project(row)?);
        }
        debts
    };
    transaction.commit()?;
    Ok(debts)
}

pub fn debt_get(store: &Store, session_id: &str, input: &ById) -> Result<Debt> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let debt = project_debt(&transaction, input.id)?;
    transaction.commit()?;
    debt.ok_or_else(|| ApiError::new("not_found", "Debt was not found."))
}

pub fn debts_outstanding(
    store: &Store,
    session_id: &str,
    _input: &Empty,
) -> Result<Vec<Outstanding>> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let mut groups = HashMap::new();
    {
        let mut statement = transaction.prepare(
            "SELECT lower(trim(customer_name)), customer_name, remaining_balance_cents
             FROM debts d WHERE status='open' AND remaining_balance_cents > 0
               AND NOT EXISTS(SELECT 1 FROM sales s WHERE s.id=d.sale_id AND s.is_cancelled=1)",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let normalized: String = row.get(0)?;
            let customer_name: String = row.get(1)?;
            let balance = stored(Money::from_cents(row.get(2)?).and_then(Money::positive))?;
            let (display_name, total, count) = groups
                .entry(normalized)
                .or_insert_with(|| (customer_name.clone(), 0i128, 0u64));
            // String order matches SQLite BINARY for the stored UTF-8 names.
            if customer_name < *display_name {
                *display_name = customer_name;
            }
            *total = total
                .checked_add(i128::from(balance.cents()))
                .ok_or_else(storage_error)?;
            *count = count.checked_add(1).ok_or_else(storage_error)?;
        }
    }
    transaction.commit()?;

    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_unstable_by(|(name_a, (_, total_a, _)), (name_b, (_, total_b, _))| {
        total_b.cmp(total_a).then_with(|| name_a.cmp(name_b))
    });
    Ok(groups
        .into_iter()
        .map(|(_, (customer_name, total, count))| Outstanding {
            customer_name,
            total_outstanding: format_cents(total),
            count,
        })
        .collect())
}

pub fn customer_ledger(
    store: &Store,
    session_id: &str,
    input: &Customer,
) -> Result<CustomerLedger> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let ledger = project_customer_ledger(&transaction, &input.customer)?;
    transaction.commit()?;
    Ok(ledger)
}

pub(crate) fn project_customer_ledger(
    transaction: &Transaction<'_>,
    customer: &str,
) -> Result<CustomerLedger> {
    if customer.trim().is_empty() {
        return Err(ApiError::validation("customer", "Enter a customer name."));
    }
    let mut entries = Vec::new();
    let mut debt_count = 0u64;
    let mut payment_count = 0u64;
    let mut total_remaining = 0i128;
    {
        // A debt on a cancelled sale (the old shop could leave one open) reads as cancelled, so
        // no screen, total or statement treats it as owed. The saved row is not changed.
        let mut statement = transaction.prepare(
            "SELECT d.id, d.original_amount_cents, d.remaining_balance_cents,
                    CASE WHEN s.is_cancelled=1 THEN 'cancelled' ELSE d.status END,
                    d.created_at, d.sale_id, s.order_number, d.notes
             FROM debts d LEFT JOIN sales s ON s.id = d.sale_id
             WHERE lower(trim(d.customer_name)) = lower(trim(?1))",
        )?;
        let mut rows = statement.query([customer])?;
        while let Some(row) = rows.next()? {
            let status = debt_status(row, 3)?;
            let remaining_balance = stored(Money::from_cents(row.get(2)?))?;
            let sale_id = optional_id(row, 5)?;
            let order_number = match (sale_id, row.get::<_, Option<i64>>(6)?) {
                (None, None) => None,
                (Some(_), Some(number)) if (1..=MAX_SAFE_ID).contains(&number) => {
                    Some(number as u64)
                }
                _ => return Err(storage_error()),
            };
            entries.push(LedgerEntry::Debt {
                id: stored(Id::new(row.get(0)?))?,
                amount: stored(Money::from_cents(row.get(1)?))?,
                remaining_balance,
                status,
                occurred_at: stored(UtcMicros::new(row.get(4)?))?,
                sale_id,
                order_number,
                notes: row.get(7)?,
            });
            if status == DebtStatus::Open && remaining_balance.cents() > 0 {
                total_remaining = total_remaining
                    .checked_add(i128::from(remaining_balance.cents()))
                    .ok_or_else(storage_error)?;
            }
            debt_count = debt_count.checked_add(1).ok_or_else(storage_error)?;
        }
    }
    {
        let mut statement = transaction.prepare(
            "SELECT p.id, p.amount_cents, p.method, p.occurred_at, p.debt_id, p.recorded_by
             FROM debts d JOIN debt_payments p ON p.debt_id = d.id
             WHERE lower(trim(d.customer_name)) = lower(trim(?1))",
        )?;
        let mut rows = statement.query([customer])?;
        while let Some(row) = rows.next()? {
            entries.push(LedgerEntry::Payment {
                id: stored(Id::new(row.get(0)?))?,
                amount: stored(Money::from_cents(row.get(1)?).and_then(Money::positive))?,
                method: payment_method(row, 2)?,
                occurred_at: stored(UtcMicros::new(row.get(3)?))?,
                debt_id: stored(Id::new(row.get(4)?))?,
                recorded_by: optional_id(row, 5)?,
            });
            payment_count = payment_count.checked_add(1).ok_or_else(storage_error)?;
        }
    }
    entries.sort_unstable_by_key(|entry| match entry {
        LedgerEntry::Debt {
            occurred_at, id, ..
        } => (*occurred_at, 0, id.value()),
        LedgerEntry::Payment {
            occurred_at, id, ..
        } => (*occurred_at, 1, id.value()),
    });
    Ok(CustomerLedger {
        // Echo SQLite's space-only trim so tabs and NBSP remain part of the key.
        customer_name: customer.trim_matches(' ').to_owned(),
        entries,
        total_remaining: format_cents(total_remaining),
        debt_count,
        payment_count,
    })
}

pub(crate) fn project_debt(transaction: &Transaction<'_>, id: Id) -> Result<Option<Debt>> {
    let mut headers = transaction.prepare(&format!("{DEBT_HEADERS} WHERE id=?1"))?;
    let mut rows = headers.query([id.value()])?;
    rows.next()?
        .map(|row| DebtProjector::prepare(transaction)?.project(row))
        .transpose()
}

struct DebtProjector<'db> {
    payments: Statement<'db>,
}

impl<'db> DebtProjector<'db> {
    fn prepare(transaction: &'db Transaction<'_>) -> Result<Self> {
        Ok(Self {
            payments: transaction.prepare(
                "SELECT p.id, p.debt_id, p.amount_cents, p.method, p.occurred_at, p.recorded_by,
                    p.client_reference IS NOT NULL,
                    p.method='cash' AND EXISTS(
                        SELECT 1 FROM register_movements m
                        WHERE m.debt_payment_id=p.id AND m.kind='debt_payment' AND m.method='cash'
                          AND (m.sale_id IS NULL OR m.sale_id=?2))
                 FROM debt_payments p WHERE p.debt_id=?1 ORDER BY p.occurred_at DESC, p.id ASC",
            )?,
        })
    }

    fn project(&mut self, row: &Row<'_>) -> Result<Debt> {
        let mut debt = Debt {
            id: stored(Id::new(row.get(0)?))?,
            customer_name: row.get(1)?,
            sale: optional_id(row, 2)?,
            original_amount: stored(Money::from_cents(row.get(3)?))?,
            remaining_balance: stored(Money::from_cents(row.get(4)?))?,
            status: debt_status(row, 5)?,
            notes: row.get(6)?,
            created_by: optional_id(row, 7)?,
            created_at: stored(UtcMicros::new(row.get(8)?))?,
            updated_at: stored(UtcMicros::new(row.get(9)?))?,
            payments: Vec::new(),
        };
        let mut payments = self
            .payments
            .query(params![debt.id.value(), debt.sale.map(Id::value)])?;
        while let Some(row) = payments.next()? {
            let method = payment_method(row, 3)?;
            let known_new: bool = row.get(6)?;
            let attached: bool = row.get(7)?;
            // Import leaves references NULL. New payments must persist their reference here.
            let cash_attached = if method == Method::Cash && (attached || known_new) {
                Some(attached)
            } else {
                None
            };
            debt.payments.push(DebtPayment {
                id: stored(Id::new(row.get(0)?))?,
                debt: stored(Id::new(row.get(1)?))?,
                amount: stored(Money::from_cents(row.get(2)?).and_then(Money::positive))?,
                method,
                occurred_at: stored(UtcMicros::new(row.get(4)?))?,
                recorded_by: optional_id(row, 5)?,
                cash_attached,
            });
        }
        Ok(debt)
    }
}

fn debt_status(row: &Row<'_>, column: usize) -> Result<DebtStatus> {
    match row.get::<_, String>(column)?.as_str() {
        "open" => Ok(DebtStatus::Open),
        "paid" => Ok(DebtStatus::Paid),
        "cancelled" => Ok(DebtStatus::Cancelled),
        _ => Err(storage_error()),
    }
}

fn payment_method(row: &Row<'_>, column: usize) -> Result<Method> {
    match row.get::<_, String>(column)?.as_str() {
        "cash" => Ok(Method::Cash),
        "card" => Ok(Method::Card),
        "other" => Ok(Method::Other),
        _ => Err(storage_error()),
    }
}

fn optional_id(row: &Row<'_>, column: usize) -> Result<Option<Id>> {
    stored(row.get::<_, Option<i64>>(column)?.map(Id::new).transpose())
}

fn stored<T>(value: Result<T>) -> Result<T> {
    value.map_err(|_| storage_error())
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}
