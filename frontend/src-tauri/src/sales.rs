//! Sales history projections use the caller's transaction.
#![cfg(windows)]

use rusqlite::{Row, Statement, Transaction, TransactionBehavior, params};

use crate::{
    checkout::check_tender,
    dto::{
        CancelledTotals, Id, MAX_SAFE_ID, Method, OperationResult, Page, Paging, Sale,
        SaleFilter, SaleItem, SalePayment, SaleStatus, SalesListSummary, SalesPage,
    },
    error::{ApiError, Result},
    money::{Money, format_cents},
    operations::{SALE_CREATE, decode_saved_result},
    period_rule::{kept_sale, voided, within},
    search::literal_search_term,
    state::{Gate, Store},
    time::{self, Period, UtcMicros},
};

// The last column says whether the sale was on credit: a debt is linked to it (the `debts_sale`
// index answers that). A debt that is linked to a sale can never be deleted, so it stays true.
pub(crate) const SALE_HEADERS: &str = "SELECT s.id, s.order_number, s.occurred_at, s.total_cents,
    s.status, s.method, s.amount_paid_cents, s.remaining_cents, s.created_by, u.username,
    s.is_cancelled, s.client_reference, s.notes, receipt.response_json, s.cash_received_cents,
    EXISTS(SELECT 1 FROM debts d WHERE d.sale_id=s.id)
    FROM sales s LEFT JOIN users u ON u.id=s.created_by
    LEFT JOIN operation_receipts receipt ON receipt.client_reference=s.client_reference
        AND receipt.command='sale_create'";

// The filters that do not look at the date, written for a sale `s`. `person` is the SQL text of the
// user name the search is matched with: the sale's seller for the sales, and the person who did the
// return for the returns. The order number and the customer are always those of the sale.
fn sale_match(person: &str) -> String {
    format!(
        "(?3 IS NULL OR s.status=?3) AND (?4 IS NULL OR s.method=?4)
      AND (?5 IS NULL OR s.is_cancelled=?5)
      AND (?7 IS NULL OR EXISTS(SELECT 1 FROM debts d WHERE d.sale_id=s.id)=?7)
      AND (?6 IS NULL OR instr(CAST(s.order_number AS TEXT), lower(?6)) > 0
                      OR instr(lower({person}), lower(?6)) > 0
                      OR EXISTS(SELECT 1 FROM debts d LEFT JOIN customers c ON c.id=d.customer_id WHERE d.sale_id=s.id
                                AND (instr(fold(c.name), fold(?6)) > 0 OR instr(c.phone, ?6) > 0
                                     OR instr(fold(d.customer_name), fold(?6)) > 0))
                      OR EXISTS(SELECT 1 FROM sale_receipt_texts rt WHERE rt.sale_id=s.id
                                AND (instr(fold(rt.customer_name), fold(?6)) > 0 OR instr(rt.customer_phone, ?6) > 0)))"
    )
}

// The filters shared by the page and the summary. The date bounds use `time::range_sql`, so that
// SQLite can search the `sales_occurred` index for the range, even when an end is open.
fn sale_filters() -> String {
    format!(
        "{}
      AND {}",
        time::range_sql("s.occurred_at"),
        sale_match("u.username")
    )
}

// What the sales the filters find add up to, by the rule of the sales report (`period_rule`). A sale
// made and cancelled inside the period is no sale of it: it is not an order and adds no sales, and
// is counted apart, with what it came to, as the report's cancelled orders are. A sale cancelled
// after the period, or one cancelled with no record of when (an old one is taken as cancelled when
// it was made), is judged the same way as in the report. `bounded` is false when the period has
// neither a start nor an end. The columns: how many sales the filters find, how many of them count,
// their total, how many were made and cancelled in the period and what those came to.
fn summary_sql(bounded: bool) -> String {
    let filters = sale_filters();
    let voided = voided("s", bounded);
    format!(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN {voided} THEN 0 ELSE 1 END), 0),
                COALESCE(SUM(CASE WHEN {voided} THEN 0 ELSE s.total_cents END), 0),
                COALESCE(SUM(CASE WHEN {voided} THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN {voided} THEN s.total_cents ELSE 0 END), 0)
         FROM sales s LEFT JOIN users u ON u.id=s.created_by
         WHERE {filters}"
    )
}

// What the returns and the cancels made in the period took back, by the same rule as the report's
// `returns.total`: each counts in the period it happened in, whenever its sale was made, unless that
// sale was made and cancelled inside the period. The sale has to match the filters that do not look
// at the date, and the person the search names is the one who did the return (a cashier filter of
// the report gives a return to the person who did it). The returns are read from the date index.
fn returned_sql(bounded: bool) -> String {
    let matching = sale_match("a.username");
    let period = within("r.occurred_at", bounded);
    let kept = kept_sale("r.sale_id", bounded);
    format!(
        "SELECT COALESCE(SUM(r.value_cents), 0)
         FROM sale_returns r JOIN sales s ON s.id=r.sale_id JOIN users a ON a.id=r.actor_id
         WHERE {period} AND {kept} AND {matching}"
    )
}

// Only ids: no receipt text and no child rows are read for the rows that are sorted or skipped.
fn page_ids_sql(order: &str) -> String {
    let filters = sale_filters();
    format!(
        "SELECT s.id FROM sales s LEFT JOIN users u ON u.id=s.created_by
         WHERE {filters}
         ORDER BY {order}, s.id ASC LIMIT ?8 OFFSET ?9"
    )
}

pub fn sales_list(
    store: &Store,
    session_id: &str,
    input: &SaleFilter,
    now: UtcMicros,
) -> Result<SalesPage> {
    let paging = Paging::new(input.limit.as_ref(), input.offset.as_ref())?;
    let order = match input.ordering.as_deref().unwrap_or("-occurred_at") {
        "occurred_at" => "s.occurred_at ASC",
        "-occurred_at" => "s.occurred_at DESC",
        "order_number" => "s.order_number ASC",
        "-order_number" => "s.order_number DESC",
        "total" => "s.total_cents ASC",
        "-total" => "s.total_cents DESC",
        _ => return Err(ApiError::validation("ordering", "Invalid ordering.")),
    };

    let search = literal_search_term(input.search.as_deref());
    let status = input.status.map(|status| match status {
        SaleStatus::Paid => "paid",
        SaleStatus::Partial => "partial",
        SaleStatus::Debt => "debt",
    });
    let method = input.method.map(|method| match method {
        Method::Cash => "cash",
        Method::Card => "card",
        Method::Other => "other",
    });

    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        Gate::Staff,
    )?;
    let bounds = time::resolve(
        &Period {
            preset: input.preset,
            from_date: input.from_date.clone(),
            to_date: input.to_date.clone(),
        },
        now,
        crate::settings::shop_clock(&transaction)?,
    )?;
    // The first page also says what the whole list adds up to. It runs first: a list with no
    // sale at all needs no page query. Only the owner gets the totals: a cashier who picked
    // Today and Cash could add the float to them and type an exact blind count.
    let (summary, any_sale) = if paging.offset == 0 && actor.is_admin {
        // A period with neither a start nor an end is All time.
        let bounded = bounds.from_inclusive.is_some() || bounds.to_exclusive.is_some();
        let binds = params![
            bounds.from_inclusive,
            bounds.to_exclusive,
            status,
            method,
            input.is_cancelled,
            search,
            input.on_credit,
        ];
        let totals = transaction.query_row(&summary_sql(bounded), binds, |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })?;
        let returned_cents =
            transaction.query_row(&returned_sql(bounded), binds, |row| row.get::<_, i64>(0))?;
        let (found, counted, total_cents, cancelled, cancelled_cents) = totals;
        let net_cents = i128::from(total_cents) - i128::from(returned_cents);
        let summary = SalesListSummary {
            order_count: u64::try_from(counted).map_err(|_| storage_error())?,
            total_sales: format_cents(i128::from(total_cents)),
            returned_total: format_cents(i128::from(returned_cents)),
            net_sales: format_cents(net_cents),
            cancelled: CancelledTotals {
                count: u64::try_from(cancelled).map_err(|_| storage_error())?,
                total: format_cents(i128::from(cancelled_cents)),
            },
        };
        (Some(summary), found > 0)
    } else {
        (None, true)
    };

    let page = if any_sale {
        // Step one: only the ids of the page, in order, so nothing heavy is read for the rows
        // that are sorted or skipped.
        let ids = {
            let mut statement = transaction.prepare(&page_ids_sql(order))?;
            let mut rows = statement.query(params![
                bounds.from_inclusive,
                bounds.to_exclusive,
                status,
                method,
                input.is_cancelled,
                search,
                input.on_credit,
                paging.fetch_limit(),
                paging.sql_offset(),
            ])?;
            let mut ids = Vec::new();
            while let Some(row) = rows.next()? {
                ids.push(row.get::<_, i64>(0)?);
            }
            Page::cut(ids, paging)
        };
        // Step two: the full sale (header with its receipt text, items, payments, returns) for
        // the ids of the page only.
        let mut header = transaction.prepare(&format!("{SALE_HEADERS} WHERE s.id=?1"))?;
        let mut projector = SaleProjector::prepare(&transaction)?;
        let mut sales = Vec::with_capacity(ids.rows.len());
        for id in &ids.rows {
            let mut rows = header.query([id])?;
            let row = rows.next()?.ok_or_else(storage_error)?;
            sales.push(projector.project(row)?);
        }
        Page {
            rows: sales,
            next_offset: ids.next_offset,
        }
    } else {
        Page {
            rows: Vec::new(),
            next_offset: None,
        }
    };
    transaction.commit()?;
    Ok(SalesPage { page, summary })
}

/// Reuse the indexed child statements with headers selected from `SALE_HEADERS`.
pub(crate) struct SaleProjector<'db> {
    returns: crate::cancellation::ReturnProjector<'db>,
    items: Statement<'db>,
    payments: Statement<'db>,
}

impl<'db> SaleProjector<'db> {
    pub(crate) fn prepare(transaction: &'db Transaction<'_>) -> Result<Self> {
        Ok(Self {
            returns: crate::cancellation::ReturnProjector::prepare(transaction)?,
            items: transaction.prepare(&format!("{SALE_ITEMS} WHERE sale_id=?1 ORDER BY id ASC"))?,
            payments: transaction.prepare(
                "SELECT p.id, p.sale_id, p.amount_cents, p.method, p.occurred_at, p.recorded_by,
                    p.debt_payment_id,
                    p.method='cash' AND (
                        EXISTS(SELECT 1 FROM register_movements m
                               WHERE m.sale_payment_id=p.id AND m.kind='sale' AND m.method='cash'
                                 AND (m.sale_id IS NULL OR m.sale_id=p.sale_id))
                        OR EXISTS(SELECT 1 FROM register_movements m
                                  WHERE m.debt_payment_id=p.debt_payment_id
                                    AND m.kind='debt_payment' AND m.method='cash'
                                    AND (m.sale_id IS NULL OR m.sale_id=p.sale_id)))
                 FROM sale_payments p WHERE p.sale_id=?1
                   AND NOT EXISTS(SELECT 1 FROM debt_payments dp WHERE dp.id=p.debt_payment_id AND dp.reversed_at IS NOT NULL)
                 ORDER BY p.occurred_at DESC, p.id ASC",
            )?,
        })
    }

    pub(crate) fn project(&mut self, header: &Row<'_>) -> Result<Sale> {
        let id = stored_id(header, 0)?;
        let order_number: i64 = header.get(1)?;
        if !(1..=MAX_SAFE_ID).contains(&order_number) {
            return Err(storage_error());
        }
        let status = match header.get::<_, String>(4)?.as_str() {
            "paid" => SaleStatus::Paid,
            "partial" => SaleStatus::Partial,
            "debt" => SaleStatus::Debt,
            _ => return Err(storage_error()),
        };
        let is_cancelled = match header.get::<_, i64>(10)? {
            0 => false,
            1 => true,
            _ => return Err(storage_error()),
        };
        let cash_received = header
            .get::<_, Option<i64>>(14)?
            .map(Money::from_cents)
            .transpose()
            .map_err(|_| storage_error())?;
        let mut sale = Sale {
            id,
            order_number: order_number as u64,
            occurred_at: instant(header, 2)?,
            total: money(header, 3)?,
            status,
            method: method(header, 5)?,
            amount_paid: money(header, 6)?,
            cash_received,
            change: None,
            remaining: money(header, 7)?,
            created_by: optional_id(header, 8)?,
            created_by_username: header.get(9)?,
            is_cancelled,
            on_credit: header.get(15)?,
            client_reference: header.get(11)?,
            notes: header.get(12)?,
            items: Vec::new(),
            payments: Vec::new(),
            returns: self.returns.read(id)?,
        };
        let receipt: Option<String> = header.get(13)?;
        let checkout_payment = checkout_payment_id(&sale, receipt.as_deref())?;

        let mut items = self.items.query([id.value()])?;
        while let Some(row) = items.next()? {
            sale.items.push(read_item(row)?);
        }

        let mut payments = self.payments.query([id.value()])?;
        let mut checkout_paid = Money::ZERO;
        while let Some(row) = payments.next()? {
            let payment_id = stored_id(row, 0)?;
            let method = method(row, 3)?;
            let mirror = optional_id(row, 6)?;
            let attached: bool = row.get(7)?;
            let amount = money(row, 2)?.positive().map_err(|_| storage_error())?;
            // Debt collections increase the sale's amount_paid, but checkout change is fixed.
            if cash_received.is_some() && mirror.is_none() {
                checkout_paid = amount;
            }
            let cash_attached = if method != Method::Cash {
                None
            } else if attached {
                Some(true)
            } else if mirror.is_some() || checkout_payment == Some(payment_id) {
                Some(false)
            } else {
                None
            };
            sale.payments.push(SalePayment {
                id: payment_id,
                sale: stored_id(row, 1)?,
                amount,
                method,
                occurred_at: instant(row, 4)?,
                recorded_by: optional_id(row, 5)?,
                cash_attached,
            });
        }
        // With nothing paid at checkout no cash changed hands, even if an old row has a tender.
        sale.change = if checkout_paid == Money::ZERO {
            None
        } else {
            check_tender(sale.method, checkout_paid, cash_received).map_err(|_| storage_error())?
        };
        let debt_reduced = sale
            .returns
            .iter()
            .map(|entry| entry.debt_reduced.cents())
            .sum::<i64>();
        sale.remaining = Money::from_cents(sale.remaining.cents() - debt_reduced)
            .map_err(|_| storage_error())?;
        Ok(sale)
    }
}

/// The columns `read_item` reads. Every sale's items come from this one text, with a `WHERE`
/// and an `ORDER BY` of the caller's: the sales list and the customer ledger show the same item.
pub(crate) const SALE_ITEMS: &str = "SELECT id, sale_id, product_id, product_name, variant_id,
    variant_name, unit_price_cents, quantity, line_total_cents FROM sale_items";

pub(crate) fn read_item(row: &Row<'_>) -> Result<SaleItem> {
    let quantity = row.get(7)?;
    if !(1..=100_000).contains(&quantity) {
        return Err(storage_error());
    }
    Ok(SaleItem {
        id: stored_id(row, 0)?,
        sale: stored_id(row, 1)?,
        product: stored_id(row, 2)?,
        product_name: row.get(3)?,
        variant: optional_id(row, 4)?,
        variant_name: row.get(5)?,
        unit_price: money(row, 6)?,
        quantity,
        line_total: money(row, 8)?,
    })
}

pub(crate) fn refresh_sale_status(transaction: &Transaction<'_>, id: Id) -> Result<()> {
    transaction.execute(
        "UPDATE sales
         SET status = CASE
             WHEN remaining_cents - COALESCE((SELECT SUM(debt_reduced_cents) FROM sale_returns WHERE sale_id = sales.id), 0) = 0 THEN 'paid'
             WHEN amount_paid_cents = 0 THEN 'debt'
             ELSE 'partial'
         END
         WHERE id = ?1 AND is_cancelled = 0",
        [id.value()],
    )?;
    Ok(())
}

pub(crate) fn read_sale(transaction: &Transaction<'_>, id: Id) -> Result<Sale> {
    let mut statement = transaction.prepare(&format!("{SALE_HEADERS} WHERE s.id=?1"))?;
    let mut rows = statement.query([id.value()])?;
    let row = rows
        .next()?
        .ok_or_else(|| ApiError::new("not_found", "Sale was not found."))?;
    SaleProjector::prepare(transaction)?.project(row)
}

fn checkout_payment_id(sale: &Sale, receipt: Option<&str>) -> Result<Option<Id>> {
    let Some(receipt) = receipt else {
        return Ok(None);
    };
    // The immutable checkout result identifies the initial payment even after later collections.
    let OperationResult::Sale(saved) = decode_saved_result(SALE_CREATE, receipt)? else {
        return Err(storage_error());
    };
    if saved.sale.id == sale.id
        && saved.sale.client_reference == sale.client_reference
        && let [payment] = saved.sale.payments.as_slice()
        && payment.sale == sale.id
        && payment.method == Method::Cash
    {
        return Ok(Some(payment.id));
    }
    Ok(None)
}

fn stored_id(row: &Row<'_>, column: usize) -> Result<Id> {
    Id::new(row.get(column)?).map_err(|_| storage_error())
}

fn optional_id(row: &Row<'_>, column: usize) -> Result<Option<Id>> {
    row.get::<_, Option<i64>>(column)?
        .map(Id::new)
        .transpose()
        .map_err(|_| storage_error())
}

fn money(row: &Row<'_>, column: usize) -> Result<Money> {
    Money::from_cents(row.get(column)?).map_err(|_| storage_error())
}

fn instant(row: &Row<'_>, column: usize) -> Result<UtcMicros> {
    UtcMicros::new(row.get(column)?).map_err(|_| storage_error())
}

fn method(row: &Row<'_>, column: usize) -> Result<Method> {
    match row.get::<_, String>(column)?.as_str() {
        "cash" => Ok(Method::Cash),
        "card" => Ok(Method::Card),
        "other" => Ok(Method::Other),
        _ => Err(storage_error()),
    }
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations::MIGRATIONS;

    // The plan with no filter given (every bound NULL) and, for a page, 51 rows from offset 0.
    fn plan(connection: &rusqlite::Connection, sql: &str, binds: usize) -> Vec<String> {
        use rusqlite::types::Value;
        let mut values = vec![Value::Null; 7];
        values.extend([Value::Integer(51), Value::Integer(0)]);
        values.truncate(binds);
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .expect("the query is valid SQL");
        statement
            .query_map(rusqlite::params_from_iter(values), |row| row.get::<_, String>(3))
            .expect("the plan")
            .map(|detail| detail.expect("a plan line"))
            .collect()
    }

    // The point of writing the bounds with COALESCE: every list and the summary read only the
    // range asked for, and not every sale ever made.
    #[test]
    fn the_page_and_the_summary_search_the_date_index() {
        let connection = rusqlite::Connection::open_in_memory().expect("memory database");
        crate::search::register_sql_functions(&connection).expect("register fold");
        for migration in MIGRATIONS {
            connection
                .execute_batch(migration.sql)
                .expect("the schema applies");
        }
        let range = "SEARCH s USING INDEX sales_occurred (occurred_at>? AND occurred_at<?)";

        for order in ["s.occurred_at DESC", "s.total_cents DESC", "s.order_number ASC"] {
            let lines = plan(&connection, &page_ids_sql(order), 9);
            assert!(
                lines.iter().any(|line| line == range),
                "{order}: {lines:?}"
            );
        }
        // The summary of a period reads the sales and the returns of it from their date indexes, and
        // no table is read from its first row, however it is joined.
        let returns_range =
            "SEARCH r USING INDEX sale_returns_occurred (occurred_at>? AND occurred_at<?)";
        for (name, sql, wanted) in [
            ("the sales of the summary", summary_sql(true), range),
            ("the returns of the summary", returned_sql(true), returns_range),
        ] {
            let lines = plan(&connection, &sql, 7);
            assert!(lines.iter().any(|line| line == wanted), "{name}: {lines:?}");
            assert!(
                !lines.iter().any(|line| line.starts_with("SCAN ")),
                "{name} reads a whole table: {lines:?}"
            );
        }
    }

    // "On credit" is asked of every sale by its id: it must read the debts of that one sale from
    // the `debts_sale` index, in the header and in the filter, and never scan the debts table.
    #[test]
    fn on_credit_reads_the_debts_of_one_sale_from_the_index() {
        let connection = rusqlite::Connection::open_in_memory().expect("memory database");
        crate::search::register_sql_functions(&connection).expect("register fold");
        for migration in MIGRATIONS {
            connection
                .execute_batch(migration.sql)
                .expect("the schema applies");
        }
        let header = format!("{SALE_HEADERS} WHERE s.id=?1");
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {header}"))
            .expect("the query is valid SQL");
        let lines: Vec<String> = statement
            .query_map([1], |row| row.get::<_, String>(3))
            .expect("the plan")
            .map(|detail| detail.expect("a plan line"))
            .collect();
        assert!(
            lines.iter().any(|line| line.contains("debts_sale")),
            "{lines:?}"
        );
        assert!(
            !lines.iter().any(|line| line.contains("SCAN d")),
            "{lines:?}"
        );

        let mut values = vec![rusqlite::types::Value::Null; 6];
        values.push(rusqlite::types::Value::Integer(1));
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {}", summary_sql(true)))
            .expect("the query is valid SQL");
        let lines: Vec<String> = statement
            .query_map(rusqlite::params_from_iter(values), |row| row.get::<_, String>(3))
            .expect("the plan")
            .map(|detail| detail.expect("a plan line"))
            .collect();
        assert!(
            lines.iter().any(|line| line.contains("debts_sale")),
            "{lines:?}"
        );
        assert!(
            !lines.iter().any(|line| line.contains("SCAN d")),
            "{lines:?}"
        );
    }
}
