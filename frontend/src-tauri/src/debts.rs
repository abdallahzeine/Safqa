//! Debt history projections use the caller's transaction.
#![cfg(windows)]

use std::collections::{HashMap, HashSet};

use rusqlite::{Row, Statement, Transaction, TransactionBehavior, params};

use crate::{
    dto::{
        ById, Customer, CustomerLedger, Debt, DebtFilter, DebtPayment, DebtStatus, Empty, Id,
        LedgerEntry, LedgerItem, MAX_SAFE_ID, Method, Outstanding, Page, Paging,
    },
    error::{ApiError, Result},
    money::{Money, format_cents},
    sales::{SALE_ITEMS, read_item},
    search::literal_search_term,
    state::{Gate, Store},
    time::UtcMicros,
};

// A debt on a cancelled sale (the old shop could leave one open) reads as cancelled.
// The saved row is not changed.
const DEBT_HEADERS: &str = "SELECT id, customer_name, sale_id, original_amount_cents,
    remaining_balance_cents, status, notes, created_by, created_at, updated_at, customer_id, phone
    FROM (SELECT d.id, c.name AS customer_name, d.sale_id, d.original_amount_cents,
        d.remaining_balance_cents,
        CASE WHEN EXISTS(SELECT 1 FROM sales s WHERE s.id=d.sale_id AND s.is_cancelled=1)
             THEN 'cancelled' ELSE d.status END AS status,
        d.notes, d.created_by, d.created_at, d.updated_at, d.customer_id, c.phone
        FROM debts d JOIN customers c ON c.id=d.customer_id)";

// One page of the debts the filters find, in the order asked for. With no filter and the default
// order the `debts_created` index gives the order, so the page is read without sorting the table.
fn page_sql(order: &str) -> String {
    format!(
        "{DEBT_HEADERS}
         WHERE (?1 IS NULL OR instr(fold(customer_name), fold(?1)) > 0 OR instr(phone, ?1)>0)
           AND (?2 IS NULL OR status=?2)
         ORDER BY {order}, id ASC LIMIT ?3 OFFSET ?4"
    )
}

pub fn debts_list(store: &Store, session_id: &str, input: &DebtFilter) -> Result<Page<Debt>> {
    let paging = Paging::new(input.limit.as_ref(), input.offset.as_ref())?;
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
        let mut headers = transaction.prepare(&page_sql(order))?;
        let mut rows = headers.query(params![
            search,
            status,
            paging.fetch_limit(),
            paging.sql_offset()
        ])?;
        let mut projector = DebtProjector::prepare(&transaction)?;
        let mut debts = Vec::new();
        while let Some(row) = rows.next()? {
            debts.push(projector.project(row)?);
        }
        debts
    };
    transaction.commit()?;
    Ok(Page::cut(debts, paging))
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
            "SELECT c.id, c.name, remaining_balance_cents, c.phone
             FROM debts d JOIN customers c ON c.id=d.customer_id WHERE status='open' AND remaining_balance_cents > 0
               AND NOT EXISTS(SELECT 1 FROM sales s WHERE s.id=d.sale_id AND s.is_cancelled=1)",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let id = stored(Id::new(row.get(0)?))?;
            let customer_name: String = row.get(1)?;
            let balance = stored(Money::from_cents(row.get(2)?).and_then(Money::positive))?;
            let phone: Option<String> = row.get(3)?;
            let (_, total, count, _) =
                groups
                    .entry(id.value())
                    .or_insert((customer_name, 0i128, 0u64, phone));
            *total = total
                .checked_add(i128::from(balance.cents()))
                .ok_or_else(storage_error)?;
            *count = count.checked_add(1).ok_or_else(storage_error)?;
        }
    }
    transaction.commit()?;

    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_unstable_by(
        |(id_a, (name_a, total_a, _, _)), (id_b, (name_b, total_b, _, _))| {
            total_b
                .cmp(total_a)
                .then_with(|| {
                    name_a
                        .to_ascii_lowercase()
                        .cmp(&name_b.to_ascii_lowercase())
                })
                .then_with(|| id_a.cmp(id_b))
        },
    );
    groups
        .into_iter()
        .map(|(id, (customer_name, total, count, customer_phone))| {
            Ok(Outstanding {
                customer_id: Id::new(id)?,
                customer_phone,
                customer_name,
                total_outstanding: format_cents(total),
                count,
            })
        })
        .collect()
}

pub fn customer_ledger(
    store: &Store,
    session_id: &str,
    input: &Customer,
) -> Result<CustomerLedger> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let mut ledger = project_customer_ledger(&transaction, input.customer_id, &input.customer)?;
    attach_sale_items(&transaction, &mut ledger)?;
    transaction.commit()?;
    Ok(ledger)
}

// Each debt that came from a sale gets that sale's items, for the customer panel, which then
// needs no list of every sale, and for the statement. One query reads the items of all the
// customer's sales and how many of each came back.
pub(crate) fn attach_sale_items(
    transaction: &Transaction<'_>,
    ledger: &mut CustomerLedger,
) -> Result<()> {
    let Some(customer) = ledger.customer_id else {
        return Ok(());
    };
    let mut by_sale: HashMap<i64, Vec<LedgerItem>> = HashMap::new();
    {
        // The old shop could cancel a sale without saving return lines, so a cancelled sale has
        // all of it back whatever the lines say.
        let sales = "SELECT sale_id FROM debts WHERE customer_id=?1 AND sale_id IS NOT NULL";
        let mut statement = transaction.prepare(&format!(
            "SELECT item.*,
                 CASE WHEN EXISTS(SELECT 1 FROM sales s WHERE s.id=item.sale_id AND s.is_cancelled=1)
                      THEN item.quantity ELSE COALESCE(back.quantity, 0) END
             FROM ({SALE_ITEMS} WHERE sale_id IN ({sales})) AS item
             LEFT JOIN (SELECT l.item_id, SUM(l.quantity) AS quantity
                 FROM sale_returns r JOIN sale_return_lines l ON l.return_id=r.id
                 WHERE r.sale_id IN ({sales}) GROUP BY l.item_id) AS back ON back.item_id=item.id
             ORDER BY item.sale_id, item.id"
        ))?;
        let mut rows = statement.query([customer.value()])?;
        while let Some(row) = rows.next()? {
            let item = read_item(row)?;
            let returned_quantity: u32 = row.get(9)?;
            if returned_quantity > item.quantity {
                return Err(storage_error());
            }
            by_sale
                .entry(item.sale.value())
                .or_default()
                .push(LedgerItem {
                    id: item.id,
                    product_name: item.product_name,
                    variant_name: item.variant_name,
                    unit_price: item.unit_price,
                    quantity: item.quantity,
                    returned_quantity,
                    line_total: item.line_total,
                });
        }
    }
    for entry in &mut ledger.entries {
        if let LedgerEntry::Debt {
            sale_id: Some(sale),
            items,
            ..
        } = entry
        {
            *items = by_sale.get(&sale.value()).cloned().unwrap_or_default();
        }
    }
    Ok(())
}

pub(crate) fn project_customer_ledger(
    transaction: &Transaction<'_>,
    customer_id: Option<Id>,
    customer: &str,
) -> Result<CustomerLedger> {
    let (customer_id, customer_name, customer_phone) = if let Some(id) = customer_id {
        let (name, phone) = crate::customers::identity(transaction, id)?;
        (Some(id), name, phone)
    } else {
        if customer.trim().is_empty() {
            return Err(ApiError::validation("customer", "Enter a customer name."));
        }
        let id = crate::customers::legacy_customer(transaction, customer)?;
        let phone = id
            .map(|id| crate::customers::identity(transaction, id))
            .transpose()?
            .and_then(|(_, phone)| phone);
        (id, customer.trim_matches(' ').to_owned(), phone)
    };
    let mut entries = Vec::new();
    let mut debt_count = 0u64;
    let mut payment_count = 0u64;
    let mut return_count = 0u64;
    {
        // A debt on a cancelled sale (the old shop could leave one open) reads as cancelled, so
        // no screen, total or statement treats it as owed. The saved row is not changed.
        let mut statement = transaction.prepare(
            "SELECT d.id, d.original_amount_cents, d.remaining_balance_cents,
                    CASE WHEN s.is_cancelled=1 THEN 'cancelled' ELSE d.status END,
                    d.created_at, d.sale_id, s.order_number, d.notes
             FROM debts d LEFT JOIN sales s ON s.id = d.sale_id
             WHERE d.customer_id=?1",
        )?;
        let mut rows = statement.query([customer_id.map(Id::value)])?;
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
                items: Vec::new(),
            });
            debt_count = debt_count.checked_add(1).ok_or_else(storage_error)?;
        }
    }
    {
        let mut statement = transaction.prepare(
            "SELECT p.id, p.amount_cents, p.method, p.occurred_at, p.debt_id, p.recorded_by, p.reversed_at
             FROM debts d JOIN debt_payments p ON p.debt_id = d.id
             WHERE d.customer_id=?1",
        )?;
        let mut rows = statement.query([customer_id.map(Id::value)])?;
        while let Some(row) = rows.next()? {
            entries.push(LedgerEntry::Payment {
                id: stored(Id::new(row.get(0)?))?,
                amount: stored(Money::from_cents(row.get(1)?).and_then(Money::positive))?,
                method: payment_method(row, 2)?,
                occurred_at: stored(UtcMicros::new(row.get(3)?))?,
                debt_id: stored(Id::new(row.get(4)?))?,
                recorded_by: optional_id(row, 5)?,
                reversed_at: reversal_time(row, 6)?,
            });
            payment_count = payment_count.checked_add(1).ok_or_else(storage_error)?;
        }
    }
    {
        // Each return that lowered the debt of one of this customer's sales, a whole-sale
        // cancellation included. A sale holds one debt, but if one ever held two for this
        // customer the return is listed once, against the first.
        let mut statement = transaction.prepare(
            "SELECT r.id, r.debt_reduced_cents, r.occurred_at, d.id, r.sale_id, s.order_number, r.is_cancel
             FROM debts d
             JOIN sale_returns r ON r.sale_id = d.sale_id
             JOIN sales s ON s.id = r.sale_id
             WHERE d.customer_id=?1 AND r.debt_reduced_cents > 0
               AND d.id = (SELECT MIN(id) FROM debts WHERE sale_id = d.sale_id AND customer_id = ?1)",
        )?;
        let mut rows = statement.query([customer_id.map(Id::value)])?;
        while let Some(row) = rows.next()? {
            let order_number = row.get::<_, i64>(5)?;
            if !(1..=MAX_SAFE_ID).contains(&order_number) {
                return Err(storage_error());
            }
            entries.push(LedgerEntry::Return {
                id: stored(Id::new(row.get(0)?))?,
                amount: stored(Money::from_cents(row.get(1)?).and_then(Money::positive))?,
                occurred_at: stored(UtcMicros::new(row.get(2)?))?,
                debt_id: stored(Id::new(row.get(3)?))?,
                sale_id: stored(Id::new(row.get(4)?))?,
                order_number: order_number as u64,
                is_cancel: row.get(6)?,
            });
            return_count = return_count.checked_add(1).ok_or_else(storage_error)?;
        }
    }
    // At one instant a debt comes first, then its payments, then its returns.
    entries.sort_unstable_by_key(|entry| match entry {
        LedgerEntry::Debt {
            occurred_at, id, ..
        } => (*occurred_at, 0, id.value()),
        LedgerEntry::Payment {
            occurred_at, id, ..
        } => (*occurred_at, 1, id.value()),
        LedgerEntry::Return {
            occurred_at, id, ..
        } => (*occurred_at, 2, id.value()),
    });
    let totals = ledger_totals(&entries)?;
    Ok(CustomerLedger {
        customer_id,
        customer_name,
        customer_phone,
        entries,
        total_debts: format_cents(totals.debts),
        total_paid: format_cents(totals.paid),
        total_returned: format_cents(totals.returned),
        total_remaining: format_cents(totals.remaining),
        debt_count,
        payment_count,
        return_count,
    })
}

struct LedgerTotals {
    debts: i128,
    paid: i128,
    returned: i128,
    remaining: i128,
}

// The one place an account's totals are worked out. The panel and the statement both print what
// the ledger carries from here, so they cannot disagree.
// A debt that reads as cancelled is listed but not counted, and neither are the payments and
// returns on it. A reversed payment is listed but not counted. So for every debt this app made,
// debts - paid - returned = remaining.
fn ledger_totals(entries: &[LedgerEntry]) -> Result<LedgerTotals> {
    let counted: HashSet<i64> = entries
        .iter()
        .filter_map(|entry| match entry {
            LedgerEntry::Debt { id, status, .. } if *status != DebtStatus::Cancelled => {
                Some(id.value())
            }
            _ => None,
        })
        .collect();
    let mut totals = LedgerTotals {
        debts: 0,
        paid: 0,
        returned: 0,
        remaining: 0,
    };
    let add = |total: &mut i128, amount: Money| {
        *total = total
            .checked_add(i128::from(amount.cents()))
            .ok_or_else(storage_error)?;
        Ok::<_, ApiError>(())
    };
    for entry in entries {
        match entry {
            LedgerEntry::Debt {
                id,
                amount,
                remaining_balance,
                status,
                ..
            } if counted.contains(&id.value()) => {
                add(&mut totals.debts, *amount)?;
                if *status == DebtStatus::Open {
                    add(&mut totals.remaining, *remaining_balance)?;
                }
            }
            LedgerEntry::Payment {
                amount,
                debt_id,
                reversed_at: None,
                ..
            } if counted.contains(&debt_id.value()) => add(&mut totals.paid, *amount)?,
            LedgerEntry::Return {
                amount, debt_id, ..
            } if counted.contains(&debt_id.value()) => add(&mut totals.returned, *amount)?,
            _ => {}
        }
    }
    Ok(totals)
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
                          AND (m.sale_id IS NULL OR m.sale_id=?2)), p.reversed_at
                 FROM debt_payments p WHERE p.debt_id=?1 ORDER BY p.occurred_at DESC, p.id ASC",
            )?,
        })
    }

    fn project(&mut self, row: &Row<'_>) -> Result<Debt> {
        let mut debt = Debt {
            id: stored(Id::new(row.get(0)?))?,
            customer_name: row.get(1)?,
            customer_id: optional_id(row, 10)?,
            customer_phone: row.get(11)?,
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
                reversed_at: reversal_time(row, 8)?,
            });
        }
        Ok(debt)
    }
}

fn reversal_time(row: &Row<'_>, column: usize) -> Result<Option<UtcMicros>> {
    stored(
        row.get::<_, Option<i64>>(column)?
            .map(UtcMicros::new)
            .transpose(),
    )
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations::MIGRATIONS;

    // The plan of the page query with no filter given (every filter NULL) and 51 rows from offset 0.
    fn plan(connection: &rusqlite::Connection, order: &str) -> Vec<String> {
        use rusqlite::types::Value;
        let values = [Value::Null, Value::Null, Value::Integer(51), Value::Integer(0)];
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {}", page_sql(order)))
            .expect("the query is valid SQL");
        statement
            .query_map(rusqlite::params_from_iter(values), |row| row.get::<_, String>(3))
            .expect("the plan")
            .map(|detail| detail.expect("a plan line"))
            .collect()
    }

    // The point of the `debts_created` index: the newest-first page reads the debts in index
    // order and stops after the page, and does not sort every debt ever made.
    #[test]
    fn the_newest_first_page_reads_the_created_index_and_does_not_sort_every_debt() {
        let connection = rusqlite::Connection::open_in_memory().expect("memory database");
        crate::search::register_sql_functions(&connection).expect("register fold");
        for migration in MIGRATIONS {
            connection
                .execute_batch(migration.sql)
                .expect("the schema applies");
        }
        for order in ["created_at DESC", "created_at ASC"] {
            let lines = plan(&connection, order);
            assert!(
                lines.iter().any(|line| line == "SCAN d USING INDEX debts_created"),
                "{order}: {lines:?}"
            );
            assert!(
                !lines.iter().any(|line| line == "USE TEMP B-TREE FOR ORDER BY"),
                "{order}: {lines:?}"
            );
        }
    }
}
