//! Payment history and sales report projections.
#![cfg(windows)]

use rusqlite::{OptionalExtension, Row, Transaction, TransactionBehavior, params};
use std::{cmp::Reverse, collections::BTreeMap};

use crate::{
    dto::{
        BestSeller, CancelledTotals, CashierTotals, CheckoutSplit, Collections, Id, ManualDebts,
        Method, Page, PaymentFilter, PaymentKind, PaymentsFilter, Paging, ReportInput,
        ReportPerson, ReportShift, ReturnTotals, SaleStatus, SalesReport, SalesSummary,
        UnifiedPayment,
    },
    error::{ApiError, Result},
    money::{Money, average_cents, format_cents},
    period_rule::Span,
    settings,
    state::{Gate, Store},
    time::{self, DateBounds, Period, ShopClock, UtcMicros},
};

// One page of the payment list, newest first. The list is two kinds of payment: those made on a
// sale and those made on a hand-added debt. Each kind is first read newest first from its own date
// index and cut to the rows any page up to this one could need (`?4`, the page's end plus one).
// The two are then merged, ordered and cut to the page (`?5` rows from `?6`). The date bounds
// are written so SQLite can search the index for the range even when an end is open. A debt
// payment comes before a sale payment made at the same time.
fn payments_page_sql() -> String {
    let range = time::range_sql("p.occurred_at");
    format!(
        "SELECT kind, payment_id, amount_cents, method, occurred_at, parent_id,
                customer_name, order_number, recorded_by, cancelled
         FROM (
             SELECT * FROM (
                 SELECT 'sale' AS kind, p.id AS payment_id, p.amount_cents, p.method,
                        p.occurred_at, s.id AS parent_id, '' AS customer_name,
                        s.order_number, p.recorded_by, s.is_cancelled OR dp.reversed_at IS NOT NULL AS cancelled
                 FROM sale_payments p JOIN sales s ON s.id=p.sale_id
                 LEFT JOIN debt_payments dp ON dp.id=p.debt_payment_id
                 WHERE {range}
                   AND (?3 IS NULL OR p.method=?3)
                 ORDER BY p.occurred_at DESC, p.id ASC LIMIT ?4)
             UNION ALL
             SELECT * FROM (
                 SELECT 'debt', p.id, p.amount_cents, p.method, p.occurred_at, d.id,
                        c.name, NULL, p.recorded_by, d.status='cancelled' OR p.reversed_at IS NOT NULL
                 FROM debt_payments p JOIN debts d ON d.id=p.debt_id
                 JOIN customers c ON c.id=d.customer_id
                 WHERE d.sale_id IS NULL
                   AND {range}
                   AND (?3 IS NULL OR p.method=?3)
                 ORDER BY p.occurred_at DESC, p.id ASC LIMIT ?4)
         )
         ORDER BY occurred_at DESC, kind ASC, payment_id ASC LIMIT ?5 OFFSET ?6"
    )
}

pub fn payments_history(
    store: &Store,
    session_id: &str,
    input: &PaymentsFilter,
    now: UtcMicros,
) -> Result<Page<UnifiedPayment>> {
    let paging = Paging::new(input.limit.as_ref(), input.offset.as_ref())?;
    let method = match input.method {
        None | Some(PaymentFilter::All) => None,
        Some(PaymentFilter::Cash) => Some("cash"),
        Some(PaymentFilter::Card) => Some("card"),
        Some(PaymentFilter::Other) => Some("other"),
    };

    // Owner only: the payments of a day by method are the cash a cashier counting blind must not learn.
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Admin)?;
    let bounds = time::resolve(
        &Period {
            preset: input.preset,
            from_date: input.from_date.clone(),
            to_date: input.to_date.clone(),
        },
        now,
        settings::load(&transaction)?.clock,
    )?;
    let payments = {
        let mut statement = transaction.prepare(&payments_page_sql())?;
        let mut rows = statement.query(params![
            bounds.from_inclusive,
            bounds.to_exclusive,
            method,
            // Neither kind needs more rows than the page's end plus the one that says more follow.
            paging.sql_offset().saturating_add(paging.fetch_limit()),
            paging.fetch_limit(),
            paging.sql_offset(),
        ])?;
        let mut payments = Vec::new();
        while let Some(row) = rows.next()? {
            payments.push(project_payment(row)?);
        }
        payments
    };
    transaction.commit()?;
    Ok(Page::cut(payments, paging))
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
    input: &ReportInput,
    now: UtcMicros,
) -> Result<SalesReport> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Admin)?;
    let clock = settings::load(&transaction)?.clock;
    let report = report_for(&transaction, input, now, clock)?;
    transaction.commit()?;
    Ok(report)
}

/// The report for a period or one shift of the drawer, optionally for one person. A period holds
/// what was saved in its hours. A shift holds what was saved while it was open, whatever the PC
/// clock said.
pub(crate) fn report_for(
    transaction: &Transaction<'_>,
    input: &ReportInput,
    now: UtcMicros,
    clock: ShopClock,
) -> Result<SalesReport> {
    let (bounds, shift) = match input.shift_id {
        Some(id) => {
            if input.preset.is_some() || input.from_date.is_some() || input.to_date.is_some() {
                return Err(ApiError::validation(
                    "shift_id",
                    "Use a shift or a period.",
                ));
            }
            let shift = read_shift(transaction, id)?;
            // The header shows the shift from its open to its close, the close included. A close
            // saved before the open (the PC clock was moved back while the shift was open, before
            // closing took that into account) shows the shift ending where it began. The rows of
            // the report do not come from these times: they are the rows linked to the shift.
            let to = shift
                .closed_at
                .map(|at| {
                    at.max(shift.opened_at)
                        .value()
                        .checked_add(1)
                        .ok_or_else(storage_error)
                })
                .transpose()?;
            (
                time::bounds(Some(shift.opened_at.value()), to, "shift")?,
                Some(shift),
            )
        }
        None => (
            time::resolve(
                &Period {
                    preset: input.preset,
                    from_date: input.from_date.clone(),
                    to_date: input.to_date.clone(),
                },
                now,
                clock,
            )?,
            None,
        ),
    };
    let cashier = input
        .cashier_id
        .map(|id| read_person(transaction, id))
        .transpose()?;
    project_sales_report(transaction, bounds, cashier, shift).map_err(|_| storage_error())
}

fn read_shift(transaction: &Transaction<'_>, id: Id) -> Result<ReportShift> {
    transaction
        .query_row(
            "SELECT s.opened_at, s.closed_at, u.username FROM register_sessions s
             LEFT JOIN users u ON u.id=s.opened_by WHERE s.id=?1",
            [id.value()],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| ApiError::new("not_found", "Cash session was not found."))
        .and_then(|(opened, closed, username)| {
            Ok(ReportShift {
                id,
                opened_at: stored(UtcMicros::new(opened))?,
                closed_at: stored(closed.map(UtcMicros::new).transpose())?,
                opened_by_username: username,
            })
        })
}

fn read_person(transaction: &Transaction<'_>, id: Id) -> Result<ReportPerson> {
    transaction
        .query_row(
            "SELECT username FROM users WHERE id=?1",
            [id.value()],
            |row| row.get(0),
        )
        .optional()?
        .map(|username| ReportPerson { id, username })
        .ok_or_else(|| ApiError::new("not_found", "User was not found."))
}

pub(crate) fn project_sales_report(
    transaction: &Transaction<'_>,
    bounds: DateBounds,
    cashier: Option<ReportPerson>,
    shift: Option<ReportShift>,
) -> Result<SalesReport> {
    let scope = Scope::new(
        &bounds,
        cashier.as_ref().map(|person| person.id.value()),
        shift.as_ref().map(|shift| shift.id.value()),
    );
    let sales = sale_totals(transaction, &scope)?;
    let returns = return_totals(transaction, &scope)?;
    let (total_items_sold, best_sellers) = sale_items(transaction, &scope)?;
    // Only the money collected on a sale's debt. What the sale took at checkout is a sale
    // (see `checkout_split`), not a collection. A sale voided in the period has neither. A payment
    // reversed in the period it was made in is left out, and one made before the period and
    // reversed in it is taken off (so a period can collect less than nothing). A shift reads
    // the same way with "the shift" in place of "the period".
    let sale_payments = collection_cents(
        transaction,
        &scope,
        &scope.sql.sale_collections,
        &scope.sql.sale_reversals,
    )?;
    let debt_payments = collection_cents(
        transaction,
        &scope,
        &scope.sql.debt_collections,
        &scope.sql.debt_reversals,
    )?;
    let collections_total = sale_payments
        .checked_add(debt_payments)
        .ok_or_else(storage_error)?;
    let manual_debts = manual_debt_totals(transaction, &scope)?;
    let split = checkout_split(&sales.checkout_rows);
    let by_cashier = cashier_totals(transaction, &scope)?;
    let cashiers = every_person(transaction)?;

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
            count: sales.cancelled_count,
            total: format_cents(sales.cancelled_total),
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
        cashier,
        shift,
        by_cashier,
        cashiers,
    })
}

// What every report query is limited to, and the text of those queries. `from` and `to` are `?1` and
// `?2`: the first instant and the end of a period, or, for a shift, the shift's id and nothing.
struct Scope {
    from: Option<i64>,
    to: Option<i64>,
    person: Option<i64>,
    sql: ReportSql,
}

impl Scope {
    fn new(bounds: &DateBounds, person: Option<i64>, shift: Option<i64>) -> Self {
        if let Some(shift) = shift {
            return Self {
                from: Some(shift),
                to: None,
                person,
                sql: ReportSql::new(Span::Shift),
            };
        }
        let (from, to) = (bounds.from_inclusive, bounds.to_exclusive);
        Self {
            from,
            to,
            person,
            // A report with no bound at all is All time.
            sql: ReportSql::new(Span::Period {
                bounded: from.is_some() || to.is_some(),
            }),
        }
    }

    fn query<'s>(
        &self,
        statement: &'s mut rusqlite::Statement<'_>,
    ) -> rusqlite::Result<rusqlite::Rows<'s>> {
        statement.query(params![self.from, self.to, self.person])
    }
}

// Every query of the report, with `?1` the first instant (or the shift), `?2` the end and `?3` the
// person.
struct ReportSql {
    sale_totals: String,
    return_totals: String,
    sale_items: String,
    sale_collections: String,
    debt_collections: String,
    sale_reversals: String,
    debt_reversals: String,
    manual_debts: String,
    cashier_sales: String,
    cashier_collections: String,
    cashier_returns: String,
}

// Who reversed a payment, from the audit entry the reversal wrote (`dp` is the payment). The
// payment has no column for it.
const REVERSED_BY: &str = "(SELECT a.user_id FROM audit_log a
                            WHERE a.entity_type='debt_payment' AND a.entity_id=dp.id
                              AND a.action='debt_payment_reverse')";

impl ReportSql {
    fn new(span: Span) -> Self {
        // A payment on a sale's debt is the debt payment `dp`: the sale payment written with it
        // has the same time and no shift link of its own.
        // The money collected on a sale's debt and on a hand-added debt, whatever columns are read.
        // A payment made in the span counts there, unless it was reversed in that same span. One
        // reversed after the span was money collected in it. A sale that was voided in the span
        // has none: the payments went with it.
        let sale_collections = |columns: &str| {
            format!(
                "SELECT {columns}
                 FROM sale_payments p JOIN sales s ON s.id=p.sale_id
                      JOIN debt_payments dp ON dp.id=p.debt_payment_id
                 WHERE {} AND {} AND NOT {} AND (?3 IS NULL OR p.recorded_by=?3)",
                span.within("p.occurred_at", "dp.shift_id"),
                span.not_undone("dp"),
                span.voided("s")
            )
        };
        let debt_collections = |columns: &str| {
            format!(
                "SELECT {columns}
                 FROM debt_payments p JOIN debts d ON d.id=p.debt_id
                 WHERE d.sale_id IS NULL AND {} AND {} AND (?3 IS NULL OR p.recorded_by=?3)",
                span.within("p.occurred_at", "p.shift_id"),
                span.not_undone("p")
            )
        };
        // A payment made before the span and reversed in it is money taken back in it, by the
        // person who reversed it. `dp` is the payment.
        let sale_reversals = |columns: &str| {
            format!(
                "SELECT {columns}
                 FROM debt_payments dp JOIN sale_payments p ON p.debt_payment_id=dp.id
                 WHERE {} AND (?3 IS NULL OR {REVERSED_BY}=?3)",
                span.taken_back("dp")
            )
        };
        let debt_reversals = |columns: &str| {
            format!(
                "SELECT {columns}
                 FROM debt_payments dp JOIN debts d ON d.id=dp.debt_id
                 WHERE d.sale_id IS NULL AND {} AND (?3 IS NULL OR {REVERSED_BY}=?3)",
                span.taken_back("dp")
            )
        };
        // The person, the method, the amount and +1 for a collection or -1 for a reversal.
        let collected = "p.recorded_by, p.method, p.amount_cents, 1";
        let reversed = format!("{REVERSED_BY}, dp.method, dp.amount_cents, -1");
        Self {
            // `amount_paid_cents` grows when a debt is collected, so the checkout part is what is
            // left after taking every collection on that sale away. `remaining_cents` shrinks
            // when a debt is collected but not when a return takes money off the debt, so what is
            // still owed is what is left after the returns' `debt_reduced_cents` are taken off.
            // The cancel (`is_cancel`) is not taken off: a sale cancelled after the span was
            // a sale of it, owing what it owed. The first column is 1 for a sale voided in the
            // span, which is only counted as cancelled.
            sale_totals: format!(
                "SELECT {}, total_cents, amount_paid_cents,
                        remaining_cents - (SELECT COALESCE(SUM(r.debt_reduced_cents), 0) FROM sale_returns r
                                           WHERE r.sale_id=sales.id AND r.is_cancel=0),
                        method, status,
                        (SELECT COALESCE(SUM(p.amount_cents), 0) FROM sale_payments p
                         JOIN debt_payments dp ON dp.id=p.debt_payment_id
                         WHERE p.sale_id=sales.id AND dp.reversed_at IS NULL)
                 FROM sales
                 WHERE {} AND (?3 IS NULL OR created_by=?3)",
                span.voided("sales"),
                span.within("occurred_at", "sales.shift_id")
            ),
            // Every return of the span, and every cancel of a sale made before it: its sale was
            // not voided in the span.
            return_totals: format!(
                "SELECT value_cents, debt_reduced_cents, cash_cents, card_cents, other_cents
                 FROM sale_returns
                 WHERE {} AND (?3 IS NULL OR actor_id=?3) AND {}",
                span.within("occurred_at", "sale_returns.shift_id"),
                span.kept_sale("sale_returns.sale_id")
            ),
            // The units sold, and the units taken back as negative ones (their sum is the net).
            sale_items: format!(
                "SELECT i.product_id, i.variant_id, i.product_name, i.variant_name,
                        i.quantity, i.line_total_cents
                 FROM sale_items i JOIN sales s ON s.id=i.sale_id
                 WHERE {} AND NOT {} AND (?3 IS NULL OR s.created_by=?3)
                 UNION ALL
                 SELECT i.product_id, i.variant_id, i.product_name, i.variant_name,
                        -l.quantity, l.value_cents
                 FROM sale_return_lines l JOIN sale_returns r ON r.id=l.return_id
                      JOIN sale_items i ON i.id=l.item_id
                 WHERE {} AND (?3 IS NULL OR r.actor_id=?3) AND {}",
                span.within("s.occurred_at", "s.shift_id"),
                span.voided("s"),
                span.within("r.occurred_at", "r.shift_id"),
                span.kept_sale("r.sale_id")
            ),
            sale_collections: sale_collections("p.amount_cents"),
            debt_collections: debt_collections("p.amount_cents"),
            sale_reversals: sale_reversals("dp.amount_cents"),
            debt_reversals: debt_reversals("dp.amount_cents"),
            manual_debts: format!(
                "SELECT original_amount_cents FROM debts
                 WHERE sale_id IS NULL AND {} AND (?3 IS NULL OR created_by=?3)",
                span.within("created_at", "hand_added_shift_id")
            ),
            cashier_sales: format!(
                "SELECT created_by, total_cents, method, amount_paid_cents -
                        (SELECT COALESCE(SUM(p.amount_cents), 0) FROM sale_payments p
                         JOIN debt_payments dp ON dp.id=p.debt_payment_id
                         WHERE p.sale_id=sales.id AND dp.reversed_at IS NULL)
                 FROM sales
                 WHERE {} AND NOT {} AND (?3 IS NULL OR created_by=?3)",
                span.within("occurred_at", "sales.shift_id"),
                span.voided("sales")
            ),
            cashier_collections: format!(
                "{} UNION ALL {} UNION ALL {} UNION ALL {}",
                sale_collections(collected),
                debt_collections(collected),
                sale_reversals(&reversed),
                debt_reversals(&reversed)
            ),
            cashier_returns: format!(
                "SELECT actor_id, value_cents, cash_cents, card_cents FROM sale_returns
                 WHERE {} AND (?3 IS NULL OR actor_id=?3) AND {}",
                span.within("occurred_at", "sale_returns.shift_id"),
                span.kept_sale("sale_returns.sale_id")
            ),
        }
    }

    // Every query by name, for the plan test. The pattern names every field, so a query that is
    // added cannot be left out of the test.
    #[cfg(test)]
    fn named(&self) -> Vec<(&'static str, &str)> {
        let Self {
            sale_totals,
            return_totals,
            sale_items,
            sale_collections,
            debt_collections,
            sale_reversals,
            debt_reversals,
            manual_debts,
            cashier_sales,
            cashier_collections,
            cashier_returns,
        } = self;
        vec![
            ("sale totals", sale_totals),
            ("return totals", return_totals),
            ("sale items and returned lines", sale_items),
            ("collections on sales", sale_collections),
            ("collections on hand-added debts", debt_collections),
            ("reversals on sales", sale_reversals),
            ("reversals on hand-added debts", debt_reversals),
            ("hand-added debts", manual_debts),
            ("cashier sales", cashier_sales),
            ("cashier collections", cashier_collections),
            ("cashier returns", cashier_returns),
        ]
    }
}

#[derive(Default)]
struct PersonCents {
    order_count: u64,
    total_sales: i128,
    return_count: u64,
    returns_total: i128,
    cash_taken: i128,
    card_taken: i128,
    cash_refunded: i128,
    card_refunded: i128,
}

fn cashier_totals(transaction: &Transaction<'_>, scope: &Scope) -> Result<Vec<CashierTotals>> {
    let mut people = BTreeMap::<Option<i64>, PersonCents>::new();
    {
        let mut statement = transaction.prepare(&scope.sql.cashier_sales)?;
        let mut rows = scope.query(&mut statement)?;
        while let Some(row) = rows.next()? {
            let person = people.entry(row.get(0)?).or_default();
            add_count(&mut person.order_count, 1)?;
            add_cents(&mut person.total_sales, read_cents(row, 1)?)?;
            let paid = i128::from(row.get::<_, i64>(3)?);
            take(person, &row.get::<_, String>(2)?, paid)?;
        }
    }
    {
        let mut statement = transaction.prepare(&scope.sql.cashier_collections)?;
        let mut rows = scope.query(&mut statement)?;
        while let Some(row) = rows.next()? {
            let person = people.entry(row.get(0)?).or_default();
            // A reversal takes money back from the person who reversed it.
            let sign = i128::from(row.get::<_, i64>(3)?);
            take(
                person,
                &row.get::<_, String>(1)?,
                read_cents(row, 2)? * sign,
            )?;
        }
    }
    {
        let mut statement = transaction.prepare(&scope.sql.cashier_returns)?;
        let mut rows = scope.query(&mut statement)?;
        while let Some(row) = rows.next()? {
            let person = people.entry(row.get(0)?).or_default();
            add_count(&mut person.return_count, 1)?;
            add_cents(&mut person.returns_total, read_cents(row, 1)?)?;
            add_cents(&mut person.cash_refunded, read_cents(row, 2)?)?;
            add_cents(&mut person.card_refunded, read_cents(row, 3)?)?;
        }
    }
    let names: BTreeMap<i64, String> = every_person(transaction)?
        .into_iter()
        .map(|person| (person.id.value(), person.username))
        .collect();
    let mut rows = people
        .into_iter()
        .map(|(id, cents)| {
            let username = id.and_then(|id| names.get(&id).cloned());
            Ok(CashierTotals {
                user_id: id.filter(|_| username.is_some()).map(Id::new).transpose()?,
                username,
                order_count: cents.order_count,
                total_sales: format_cents(cents.total_sales),
                return_count: cents.return_count,
                returns_total: format_cents(cents.returns_total),
                cash_taken: format_cents(cents.cash_taken),
                card_taken: format_cents(cents.card_taken),
                cash_refunded: format_cents(cents.cash_refunded),
                card_refunded: format_cents(cents.card_refunded),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    rows.sort_by(|left, right| {
        (left.username.is_none(), &left.username, left.user_id)
            .cmp(&(right.username.is_none(), &right.username, right.user_id))
    });
    Ok(rows)
}

// Money a person took, by method (a negative amount is a payment they reversed). "Other" is only in
// old imported data and has no column.
fn take(person: &mut PersonCents, method: &str, cents: i128) -> Result<()> {
    match method {
        "cash" => add_cents(&mut person.cash_taken, cents),
        "card" => add_cents(&mut person.card_taken, cents),
        "other" => Ok(()),
        _ => Err(storage_error()),
    }
}

fn every_person(transaction: &Transaction<'_>) -> Result<Vec<ReportPerson>> {
    let mut statement =
        transaction.prepare("SELECT id, username FROM users ORDER BY username, id")?;
    let mut rows = statement.query([])?;
    let mut people = Vec::new();
    while let Some(row) = rows.next()? {
        people.push(ReportPerson {
            id: Id::new(row.get(0)?)?,
            username: row.get(1)?,
        });
    }
    Ok(people)
}

#[derive(Default)]
struct ReturnCents {
    count: u64,
    total: i128,
    debt: i128,
    cash: i128,
    card: i128,
    other: i128,
}

// The returns and cancels made in the period, except those of a sale that was made and cancelled in
// it (a voided sale is no sale of the period, so nothing came back from it). The sale a return or a
// cancel was made on can be from an earlier period: it is a deduction in this one.
fn return_totals(transaction: &Transaction<'_>, scope: &Scope) -> Result<ReturnCents> {
    let mut statement = transaction.prepare(&scope.sql.return_totals)?;
    let mut rows = scope.query(&mut statement)?;
    let mut totals = ReturnCents::default();
    while let Some(row) = rows.next()? {
        add_count(&mut totals.count, 1)?;
        add_cents(&mut totals.total, read_cents(row, 0)?)?;
        add_cents(&mut totals.debt, read_cents(row, 1)?)?;
        add_cents(&mut totals.cash, read_cents(row, 2)?)?;
        add_cents(&mut totals.card, read_cents(row, 3)?)?;
        add_cents(&mut totals.other, read_cents(row, 4)?)?;
    }
    Ok(totals)
}

// What the sales of the period came to. Only the sales that were not voided in the period (made
// and cancelled inside it) are in `total`, `paid`, `remaining`, `count`, `checkout_rows` and
// `by_status`; the voided ones are only counted, with what they were worth, in `cancelled_count`
// and `cancelled_total`. A sale cancelled after the period is one of them.
#[derive(Default)]
struct SaleTotals {
    total: i128,
    paid: i128,
    // What the sales still leave owing, less what their returns took off the debt.
    remaining: i128,
    count: u64,
    cancelled_total: i128,
    cancelled_count: u64,
    checkout_rows: Vec<CheckoutRow>,
    by_status: BTreeMap<SaleStatus, i128>,
}

/// One counted sale, as it stood when it was rung up.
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

/// The split of the counted sales of a period: cash, card and other are the amounts paid at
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

fn sale_totals(transaction: &Transaction<'_>, scope: &Scope) -> Result<SaleTotals> {
    let mut statement = transaction.prepare(&scope.sql.sale_totals)?;
    let mut rows = scope.query(&mut statement)?;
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

// The net units sold (the units sold less the units returned) and the best sellers (only groups
// with net units above zero, ranked by net units then net revenue, top 10). A sale voided in the
// period, and the returns made on it, are in neither. A cancel of an earlier sale takes its units
// back like a return does.
fn sale_items(transaction: &Transaction<'_>, scope: &Scope) -> Result<(i64, Vec<BestSeller>)> {
    let mut statement = transaction.prepare(&scope.sql.sale_items)?;
    let mut rows = scope.query(&mut statement)?;
    let mut total_quantity = 0i64;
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
        total_quantity = total_quantity
            .checked_add(quantity)
            .ok_or_else(storage_error)?;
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
        .filter(|(_, (quantity, _))| *quantity > 0)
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

// What the period collected: the payments made in it, less the ones made before it and reversed in
// it. Both queries read one amount, always positive.
fn collection_cents(
    transaction: &Transaction<'_>,
    scope: &Scope,
    collected: &str,
    reversed: &str,
) -> Result<i128> {
    let sum = |sql: &str| -> Result<i128> {
        let mut statement = transaction.prepare(sql)?;
        let mut rows = scope.query(&mut statement)?;
        let mut total = 0;
        while let Some(row) = rows.next()? {
            let amount = Money::from_cents(row.get(0)?)?.positive()?;
            add_cents(&mut total, i128::from(amount.cents()))?;
        }
        Ok(total)
    };
    sum(collected)?
        .checked_sub(sum(reversed)?)
        .ok_or_else(storage_error)
}

fn manual_debt_totals(transaction: &Transaction<'_>, scope: &Scope) -> Result<ManualDebts> {
    let mut statement = transaction.prepare(&scope.sql.manual_debts)?;
    let mut rows = scope.query(&mut statement)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations::MIGRATIONS;

    fn migrated() -> rusqlite::Connection {
        let connection = rusqlite::Connection::open_in_memory().expect("memory database");
        for migration in MIGRATIONS {
            connection
                .execute_batch(migration.sql)
                .expect("the schema applies");
        }
        connection
    }

    // The plan of a report query asked for the period 1 to 2, for nobody in particular.
    fn report_plan(connection: &rusqlite::Connection, sql: &str) -> Vec<String> {
        use rusqlite::types::Value;
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .expect("the query is valid SQL");
        let values = [Value::Integer(1), Value::Integer(2), Value::Null];
        statement
            .query_map(rusqlite::params_from_iter(values), |row| row.get::<_, String>(3))
            .expect("the plan")
            .map(|detail| detail.expect("a plan line"))
            .collect()
    }

    // The point of the shared date bounds: a report for a day, a week, a month or a shift reads
    // the sales, returns and payments of that period from a date index, and no table is read
    // from its first row.
    #[test]
    fn every_query_of_a_report_with_a_period_searches_a_date_index() {
        let connection = migrated();
        for (name, sql) in ReportSql::new(Span::Period { bounded: true }).named() {
            let lines = report_plan(&connection, sql);
            let wanted: &[&str] = match name {
                "sale totals" | "cashier sales" => {
                    &["SEARCH sales USING INDEX sales_occurred (occurred_at>? AND occurred_at<?)"]
                }
                "return totals" | "cashier returns" => &[
                    "SEARCH sale_returns USING INDEX sale_returns_occurred (occurred_at>? AND occurred_at<?)",
                ],
                "sale items and returned lines" => &[
                    "SEARCH s USING INDEX sales_occurred (occurred_at>? AND occurred_at<?)",
                    "SEARCH r USING INDEX sale_returns_occurred (occurred_at>? AND occurred_at<?)",
                ],
                "collections on sales" => &[
                    "SEARCH p USING INDEX sale_payments_occurred (occurred_at>? AND occurred_at<?)",
                ],
                // Only the hand-added debts are read, and the range then picks among their payments.
                "collections on hand-added debts" => &[
                    "SEARCH d USING COVERING INDEX debts_sale (sale_id=?)",
                    "SEARCH p USING INDEX debt_payments_debt (debt_id=? AND occurred_at>? AND occurred_at<?)",
                ],
                "hand-added debts" => &["SEARCH debts USING INDEX debts_sale (sale_id=?)"],
                "cashier collections" => &[
                    "SEARCH p USING INDEX sale_payments_occurred (occurred_at>? AND occurred_at<?)",
                    "SEARCH p USING INDEX debt_payments_debt (debt_id=? AND occurred_at>? AND occurred_at<?)",
                    "SEARCH dp USING INDEX debt_payments_occurred (occurred_at<?)",
                    "SEARCH dp USING INDEX debt_payments_debt (debt_id=? AND occurred_at<?)",
                ],
                // Only the payments made before the period are read, and the reversal time then
                // picks among them. No index holds the reversal time, so a period with no start
                // (which has nothing before it) reads none of them.
                "reversals on sales" => {
                    &["SEARCH dp USING INDEX debt_payments_occurred (occurred_at<?)"]
                }
                "reversals on hand-added debts" => &[
                    "SEARCH d USING COVERING INDEX debts_sale (sale_id=?)",
                    "SEARCH dp USING INDEX debt_payments_debt (debt_id=? AND occurred_at<?)",
                ],
                other => panic!("no plan is expected for the query {other}"),
            };
            for line in wanted {
                assert!(lines.iter().any(|found| found == line), "{name}: {line}: {lines:?}");
            }
            assert!(
                !lines.iter().any(|line| line.starts_with("SCAN ")),
                "{name} reads a whole table: {lines:?}"
            );
        }
    }

    // The point of the shift links: a shift's report reads its sales, returns and payments from a
    // shift index, and no table is read from its first row.
    #[test]
    fn every_query_of_a_shift_report_searches_a_shift_index() {
        let connection = migrated();
        for (name, sql) in ReportSql::new(Span::Shift).named() {
            let lines = report_plan(&connection, sql);
            let wanted: &[&str] = match name {
                "sale totals" | "cashier sales" => {
                    &["SEARCH sales USING INDEX sales_shift (shift_id=?)"]
                }
                "return totals" | "cashier returns" => {
                    &["SEARCH sale_returns USING INDEX sale_returns_shift (shift_id=?)"]
                }
                "sale items and returned lines" => &[
                    "SEARCH s USING INDEX sales_shift (shift_id=?)",
                    "SEARCH r USING INDEX sale_returns_shift (shift_id=?)",
                ],
                "collections on sales" => {
                    &["SEARCH dp USING INDEX debt_payments_shift (shift_id=?)"]
                }
                "collections on hand-added debts" => {
                    &["SEARCH p USING INDEX debt_payments_shift (shift_id=?)"]
                }
                "reversals on sales" | "reversals on hand-added debts" => {
                    &["SEARCH dp USING INDEX debt_payments_reversed_shift (reversed_shift_id=?)"]
                }
                "hand-added debts" => {
                    &["SEARCH debts USING INDEX debts_hand_added_shift (hand_added_shift_id=?)"]
                }
                "cashier collections" => &[
                    "SEARCH dp USING INDEX debt_payments_shift (shift_id=?)",
                    "SEARCH p USING INDEX debt_payments_shift (shift_id=?)",
                    "SEARCH dp USING INDEX debt_payments_reversed_shift (reversed_shift_id=?)",
                ],
                other => panic!("no plan is expected for the query {other}"),
            };
            for line in wanted {
                assert!(lines.iter().any(|found| found == line), "{name}: {line}: {lines:?}");
            }
            assert!(
                !lines.iter().any(|line| line.starts_with("SCAN ")),
                "{name} reads a whole table: {lines:?}"
            );
        }
    }

    // A report with no period at all keeps the text of the old bounds: with every row to read,
    // the bounded text is slower.
    #[test]
    fn a_report_with_no_period_keeps_the_text_without_the_range_form() {
        use crate::time::bounds;
        let open = |period: &DateBounds| Scope::new(period, None, None).sql.sale_totals;
        let all_time = bounds(None, None, "allTime").expect("bounds");
        let from_only = bounds(Some(5), None, "custom").expect("bounds");
        let to_only = bounds(None, Some(5), "custom").expect("bounds");

        assert!(!open(&all_time).contains("COALESCE(?1"));
        assert!(open(&from_only).contains("COALESCE(?1"));
        assert!(open(&to_only).contains("COALESCE(?1"));
        for (name, sql) in ReportSql::new(Span::Period { bounded: false }).named() {
            assert!(!sql.contains("COALESCE(?1"), "{name}: {sql}");
        }
    }

    // The point of writing the date bounds with COALESCE: each kind of payment is searched in an
    // index for the range asked for only, and not read from the first payment ever made.
    #[test]
    fn each_kind_of_payment_is_searched_in_an_index_for_the_range_only() {
        use rusqlite::types::Value;
        let connection = rusqlite::Connection::open_in_memory().expect("memory database");
        for migration in MIGRATIONS {
            connection
                .execute_batch(migration.sql)
                .expect("the schema applies");
        }
        let values = [
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Integer(51),
            Value::Integer(51),
            Value::Integer(0),
        ];
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {}", payments_page_sql()))
            .expect("the query is valid SQL");
        let lines: Vec<String> = statement
            .query_map(rusqlite::params_from_iter(values), |row| row.get::<_, String>(3))
            .expect("the plan")
            .map(|detail| detail.expect("a plan line"))
            .collect();

        for range in [
            "SEARCH p USING INDEX sale_payments_occurred (occurred_at>? AND occurred_at<?)",
            "SEARCH p USING INDEX debt_payments_debt (debt_id=? AND occurred_at>? AND occurred_at<?)",
        ] {
            assert!(lines.iter().any(|line| line == range), "{range}: {lines:?}");
        }
        assert!(!lines.iter().any(|line| line == "SCAN p"), "{lines:?}");
    }
}
