//! Payment history and sales report projections.
#![cfg(windows)]

use rusqlite::{Row, Transaction, TransactionBehavior, params};
use std::{cmp::Reverse, collections::BTreeMap};

use crate::{
    dto::{
        BestSeller, CancelledTotals, CheckoutSplit, Collections, Id, ManualDebts, Method,
        PaymentFilter, PaymentKind, PaymentsFilter, ReturnTotals, SaleStatus, SalesReport,
        SalesSummary, UnifiedPayment,
    },
    error::{ApiError, Result},
    money::{Money, average_cents, format_cents},
    state::{Gate, Store},
    time::{self, DateBounds, Period, UtcMicros},
};

pub fn payments_history(
    store: &Store,
    session_id: &str,
    input: &PaymentsFilter,
    now: UtcMicros,
) -> Result<Vec<UnifiedPayment>> {
    let bounds = time::resolve(
        &Period {
            preset: input.preset,
            from_date: input.from_date.clone(),
            to_date: input.to_date.clone(),
        },
        now,
    )?;
    let method = match input.method {
        None | Some(PaymentFilter::All) => None,
        Some(PaymentFilter::Cash) => Some("cash"),
        Some(PaymentFilter::Card) => Some("card"),
        Some(PaymentFilter::Other) => Some("other"),
    };

    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let payments = {
        let mut statement = transaction.prepare(
            "SELECT kind, payment_id, amount_cents, method, occurred_at, parent_id,
                    customer_name, order_number, recorded_by, cancelled
             FROM (
                 SELECT 'sale' AS kind, p.id AS payment_id, p.amount_cents, p.method,
                        p.occurred_at, s.id AS parent_id, '' AS customer_name,
                        s.order_number, p.recorded_by, s.is_cancelled OR dp.reversed_at IS NOT NULL AS cancelled
                 FROM sale_payments p JOIN sales s ON s.id=p.sale_id
                 LEFT JOIN debt_payments dp ON dp.id=p.debt_payment_id
                 UNION ALL
                 SELECT 'debt', p.id, p.amount_cents, p.method, p.occurred_at, d.id,
                        c.name, NULL, p.recorded_by, d.status='cancelled' OR p.reversed_at IS NOT NULL
                 FROM debt_payments p JOIN debts d ON d.id=p.debt_id
                 JOIN customers c ON c.id=d.customer_id
                 WHERE d.sale_id IS NULL
             )
             WHERE (?1 IS NULL OR occurred_at >= ?1) AND (?2 IS NULL OR occurred_at < ?2)
               AND (?3 IS NULL OR method=?3)
             ORDER BY occurred_at DESC, kind ASC, payment_id ASC",
        )?;
        let mut rows =
            statement.query(params![bounds.from_inclusive, bounds.to_exclusive, method])?;
        let mut payments = Vec::new();
        while let Some(row) = rows.next()? {
            payments.push(project_payment(row)?);
        }
        payments
    };
    transaction.commit()?;
    Ok(payments)
}

fn project_payment(row: &Row<'_>) -> Result<UnifiedPayment> {
    let wire_kind: String = row.get(0)?;
    let payment_id = stored(Id::new(row.get(1)?))?;
    let parent_id = stored(Id::new(row.get(5)?))?;
    let (kind, sale_id, debt_id, order_number) = match wire_kind.as_str() {
        "sale" => {
            let order_number = stored(Id::new(row.get(7)?))?.value() as u64;
            (PaymentKind::Sale, Some(parent_id), None, Some(order_number))
        }
        "debt" => (PaymentKind::Debt, None, Some(parent_id), None),
        _ => return Err(storage_error()),
    };
    let method = match row.get::<_, String>(3)?.as_str() {
        "cash" => Method::Cash,
        "card" => Method::Card,
        "other" => Method::Other,
        _ => return Err(storage_error()),
    };
    Ok(UnifiedPayment {
        id: format!("{wire_kind}-{}", payment_id.value()),
        kind,
        amount: stored(Money::from_cents(row.get(2)?).and_then(Money::positive))?,
        method,
        occurred_at: stored(UtcMicros::new(row.get(4)?))?,
        sale_id,
        debt_id,
        customer_name: row.get(6)?,
        order_number,
        recorded_by: stored(row.get::<_, Option<i64>>(8)?.map(Id::new).transpose())?,
        cancelled: row.get(9)?,
    })
}

fn stored<T>(value: Result<T>) -> Result<T> {
    value.map_err(|_| storage_error())
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}

pub fn sales_report(
    store: &Store,
    session_id: &str,
    period: &Period,
    now: UtcMicros,
) -> Result<SalesReport> {
    let bounds = time::resolve(period, now)?;
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let report = project_sales_report(&transaction, bounds).map_err(|_| storage_error())?;
    transaction.commit()?;
    Ok(report)
}

pub(crate) fn project_sales_report(
    transaction: &Transaction<'_>,
    bounds: DateBounds,
) -> Result<SalesReport> {
    let sales = sale_totals(transaction, &bounds)?;
    let returns = return_totals(transaction, &bounds)?;
    let (total_items_sold, best_sellers) = sale_items(transaction, &bounds)?;
    // Only the money collected on a sale's debt. What the sale took at checkout is a sale
    // (see `checkout_split`), not a collection.
    let sale_payments = collection_cents(
        transaction,
        &bounds,
        "SELECT p.amount_cents
         FROM sale_payments p JOIN sales s ON s.id=p.sale_id
         WHERE (s.is_cancelled=0 OR EXISTS(SELECT 1 FROM sale_returns r WHERE r.sale_id=s.id AND r.is_cancel=1))
           AND EXISTS(SELECT 1 FROM debt_payments dp WHERE dp.id=p.debt_payment_id AND dp.reversed_at IS NULL)
           AND (?1 IS NULL OR p.occurred_at >= ?1) AND (?2 IS NULL OR p.occurred_at < ?2)",
    )?;
    let debt_payments = collection_cents(
        transaction,
        &bounds,
        "SELECT p.amount_cents
         FROM debt_payments p JOIN debts d ON d.id=p.debt_id
         WHERE d.sale_id IS NULL AND p.reversed_at IS NULL
           AND (?1 IS NULL OR p.occurred_at >= ?1) AND (?2 IS NULL OR p.occurred_at < ?2)",
    )?;
    let collections_total = sale_payments
        .checked_add(debt_payments)
        .ok_or_else(storage_error)?;
    let manual_debts = manual_debt_totals(transaction, &bounds)?;
    let split = checkout_split(&sales.checkout_rows);

    Ok(SalesReport {
        period_label: bounds.period_label,
        from_date: bounds.from_date,
        to_date: bounds.to_date,
        summary: SalesSummary {
            total_sales: format_cents(sales.total),
            order_count: sales.count,
            average_order: format_cents(average_cents(sales.total, sales.count)?),
            total_items_sold,
            total_paid: format_cents(sales.paid),
            total_remaining: format_cents(sales.remaining),
        },
        cancelled: CancelledTotals {
            count: sales.cancelled_count + returns.cancelled_count,
            total: format_cents(sales.cancelled_total + returns.cancelled_total),
        },
        net_sales: format_cents(sales.total - returns.total),
        returns: ReturnTotals {
            count: returns.count,
            total: format_cents(returns.total),
            debt_reduced: format_cents(returns.debt),
            cash: format_cents(returns.cash),
            card: format_cents(returns.card),
            other: format_cents(returns.other),
        },
        best_sellers,
        split: CheckoutSplit {
            cash: format_cents(split.cash),
            card: format_cents(split.card),
            other: format_cents(split.other),
            pay_later: format_cents(split.pay_later),
        },
        by_status: format_shares(sales.by_status),
        collections: Collections {
            debt_payments: format_cents(debt_payments),
            sale_payments: format_cents(sale_payments),
            total: format_cents(collections_total),
        },
        manual_debts,
    })
}

#[derive(Default)]
struct ReturnCents {
    count: u64,
    total: i128,
    debt: i128,
    cash: i128,
    card: i128,
    other: i128,
    cancelled_count: u64,
    cancelled_total: i128,
}

fn return_totals(transaction: &Transaction<'_>, bounds: &DateBounds) -> Result<ReturnCents> {
    let mut statement = transaction.prepare(
        "SELECT is_cancel, value_cents, debt_reduced_cents, cash_cents, card_cents, other_cents
         FROM sale_returns
         WHERE (?1 IS NULL OR occurred_at >= ?1) AND (?2 IS NULL OR occurred_at < ?2)",
    )?;
    let mut rows = statement.query(params![bounds.from_inclusive, bounds.to_exclusive])?;
    let mut totals = ReturnCents::default();
    while let Some(row) = rows.next()? {
        let value = read_cents(row, 1)?;
        add_count(&mut totals.count, 1)?;
        add_cents(&mut totals.total, value)?;
        add_cents(&mut totals.debt, read_cents(row, 2)?)?;
        add_cents(&mut totals.cash, read_cents(row, 3)?)?;
        add_cents(&mut totals.card, read_cents(row, 4)?)?;
        add_cents(&mut totals.other, read_cents(row, 5)?)?;
        if row.get::<_, bool>(0)? {
            add_count(&mut totals.cancelled_count, 1)?;
            add_cents(&mut totals.cancelled_total, value)?;
        }
    }
    Ok(totals)
}

#[derive(Default)]
struct SaleTotals {
    total: i128,
    paid: i128,
    remaining: i128,
    count: u64,
    cancelled_total: i128,
    cancelled_count: u64,
    checkout_rows: Vec<CheckoutRow>,
    by_status: BTreeMap<SaleStatus, i128>,
}

/// One active sale, as it stood when it was rung up.
pub struct CheckoutRow {
    pub method: Method,
    /// What the customer paid at checkout (later debt collections are not in it).
    pub amount_paid: i128,
    /// What was left unpaid at checkout.
    pub remaining: i128,
}

/// Cents taken at checkout, by how they were paid. `pay_later` is what was left unpaid.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SplitCents {
    pub cash: i128,
    pub card: i128,
    pub other: i128,
    pub pay_later: i128,
}

/// The split of the active sales of a period: cash, card and other are the amounts paid at
/// checkout, and pay later is the sum of what was left unpaid. Together they are the total of
/// those sales. Debt collections never enter it.
pub fn checkout_split(rows: &[CheckoutRow]) -> SplitCents {
    let mut split = SplitCents::default();
    for row in rows {
        let slot = match row.method {
            Method::Cash => &mut split.cash,
            Method::Card => &mut split.card,
            Method::Other => &mut split.other,
        };
        *slot += row.amount_paid;
        split.pay_later += row.remaining;
    }
    split
}

fn sale_totals(transaction: &Transaction<'_>, bounds: &DateBounds) -> Result<SaleTotals> {
    // `amount_paid_cents` grows when a debt is collected, so the checkout part is what is
    // left after taking every collection on that sale away.
    let mut statement = transaction.prepare(
        "SELECT is_cancelled AND NOT EXISTS(SELECT 1 FROM sale_returns r WHERE r.sale_id=sales.id AND r.is_cancel=1),
                total_cents, amount_paid_cents, remaining_cents, method, status,
                (SELECT COALESCE(SUM(p.amount_cents), 0) FROM sale_payments p
                 JOIN debt_payments dp ON dp.id=p.debt_payment_id
                 WHERE p.sale_id=sales.id AND dp.reversed_at IS NULL)
         FROM sales
         WHERE (?1 IS NULL OR occurred_at >= ?1) AND (?2 IS NULL OR occurred_at < ?2)",
    )?;
    let mut rows = statement.query(params![bounds.from_inclusive, bounds.to_exclusive])?;
    let mut totals = SaleTotals::default();
    while let Some(row) = rows.next()? {
        let total = read_cents(row, 1)?;
        match row.get::<_, i64>(0)? {
            0 => {
                let method = match row.get::<_, String>(4)?.as_str() {
                    "cash" => Method::Cash,
                    "card" => Method::Card,
                    "other" => Method::Other,
                    _ => return Err(storage_error()),
                };
                let status = match row.get::<_, String>(5)?.as_str() {
                    "paid" => SaleStatus::Paid,
                    "partial" => SaleStatus::Partial,
                    "debt" => SaleStatus::Debt,
                    _ => return Err(storage_error()),
                };
                add_count(&mut totals.count, 1)?;
                add_cents(&mut totals.total, total)?;
                add_cents(&mut totals.paid, read_cents(row, 2)?)?;
                add_cents(&mut totals.remaining, read_cents(row, 3)?)?;
                add_cents(totals.by_status.entry(status).or_default(), total)?;
                let amount_paid = read_cents(row, 2)? - read_cents(row, 6)?;
                if !(0..=total).contains(&amount_paid) {
                    return Err(storage_error());
                }
                totals.checkout_rows.push(CheckoutRow {
                    method,
                    amount_paid,
                    remaining: total - amount_paid,
                });
            }
            1 => {
                add_count(&mut totals.cancelled_count, 1)?;
                add_cents(&mut totals.cancelled_total, total)?;
            }
            _ => return Err(storage_error()),
        }
    }
    Ok(totals)
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct ItemSnapshot {
    product_id: i64,
    variant_id: Option<i64>,
    product_name: String,
    variant_name: String,
}

fn sale_items(
    transaction: &Transaction<'_>,
    bounds: &DateBounds,
) -> Result<(u64, Vec<BestSeller>)> {
    let mut statement = transaction.prepare(
        "SELECT i.product_id, i.variant_id, i.product_name, i.variant_name,
                i.quantity, i.line_total_cents
         FROM sale_items i JOIN sales s ON s.id=i.sale_id
         WHERE (s.is_cancelled=0 OR EXISTS(SELECT 1 FROM sale_returns r WHERE r.sale_id=s.id AND r.is_cancel=1))
           AND (?1 IS NULL OR s.occurred_at >= ?1) AND (?2 IS NULL OR s.occurred_at < ?2)
         UNION ALL
         SELECT i.product_id, i.variant_id, i.product_name, i.variant_name,
                -l.quantity, l.value_cents
         FROM sale_return_lines l JOIN sale_returns r ON r.id=l.return_id
              JOIN sale_items i ON i.id=l.item_id
         WHERE (?1 IS NULL OR r.occurred_at >= ?1) AND (?2 IS NULL OR r.occurred_at < ?2)",
    )?;
    let mut rows = statement.query(params![bounds.from_inclusive, bounds.to_exclusive])?;
    let mut total_quantity = 0;
    let mut groups = BTreeMap::<ItemSnapshot, (i64, i128)>::new();
    while let Some(row) = rows.next()? {
        let snapshot = ItemSnapshot {
            product_id: Id::new(row.get(0)?)?.value(),
            variant_id: row
                .get::<_, Option<i64>>(1)?
                .map(Id::new)
                .transpose()?
                .map(Id::value),
            product_name: row.get(2)?,
            variant_name: row.get(3)?,
        };
        let quantity: i64 = row.get(4)?;
        if quantity == 0 || !(-100_000..=100_000).contains(&quantity) {
            return Err(storage_error());
        }
        let (group_quantity, revenue) = groups.entry(snapshot).or_default();
        if quantity > 0 {
            add_count(&mut total_quantity, quantity as u64)?;
        }
        *group_quantity = group_quantity
            .checked_add(quantity)
            .ok_or_else(storage_error)?;
        add_cents(revenue, read_cents(row, 5)? * i128::from(quantity.signum()))?;
    }

    let mut ranked: Vec<_> = groups.into_iter().collect();
    ranked.sort_unstable_by(|(left, (l_qty, l_revenue)), (right, (r_qty, r_revenue))| {
        (Reverse(l_qty), Reverse(l_revenue), left).cmp(&(Reverse(r_qty), Reverse(r_revenue), right))
    });
    let best_sellers = ranked
        .into_iter()
        .filter(|(_, (quantity, revenue))| *quantity != 0 || *revenue != 0)
        .take(10)
        .map(|(snapshot, (quantity_sold, revenue))| {
            Ok(BestSeller {
                product_id: Id::new(snapshot.product_id)?,
                variant_id: snapshot.variant_id.map(Id::new).transpose()?,
                product_name: snapshot.product_name,
                variant_name: snapshot.variant_name,
                quantity_sold,
                revenue: format_cents(revenue),
            })
        })
        .collect::<Result<_>>()?;
    Ok((total_quantity, best_sellers))
}

fn collection_cents(transaction: &Transaction<'_>, bounds: &DateBounds, sql: &str) -> Result<i128> {
    let mut statement = transaction.prepare(sql)?;
    let mut rows = statement.query(params![bounds.from_inclusive, bounds.to_exclusive])?;
    let mut total = 0;
    while let Some(row) = rows.next()? {
        let amount = Money::from_cents(row.get(0)?)?.positive()?;
        add_cents(&mut total, i128::from(amount.cents()))?;
    }
    Ok(total)
}

fn manual_debt_totals(transaction: &Transaction<'_>, bounds: &DateBounds) -> Result<ManualDebts> {
    let mut statement = transaction.prepare(
        "SELECT original_amount_cents FROM debts
         WHERE sale_id IS NULL
           AND (?1 IS NULL OR created_at >= ?1) AND (?2 IS NULL OR created_at < ?2)",
    )?;
    let mut rows = statement.query(params![bounds.from_inclusive, bounds.to_exclusive])?;
    let mut count = 0;
    let mut total = 0;
    while let Some(row) = rows.next()? {
        add_count(&mut count, 1)?;
        add_cents(&mut total, read_cents(row, 0)?)?;
    }
    Ok(ManualDebts {
        count,
        total: format_cents(total),
    })
}

fn format_shares<K: Ord>(shares: BTreeMap<K, i128>) -> BTreeMap<K, String> {
    shares
        .into_iter()
        .map(|(key, value)| (key, format_cents(value)))
        .collect()
}

fn read_cents(row: &Row<'_>, column: usize) -> Result<i128> {
    Ok(i128::from(Money::from_cents(row.get(column)?)?.cents()))
}

fn add_cents(total: &mut i128, cents: i128) -> Result<()> {
    *total = total.checked_add(cents).ok_or_else(storage_error)?;
    Ok(())
}

fn add_count(total: &mut u64, count: u64) -> Result<()> {
    *total = total.checked_add(count).ok_or_else(storage_error)?;
    Ok(())
}
