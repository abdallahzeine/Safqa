//! Sales history projections use the caller's transaction.
#![cfg(windows)]

use rusqlite::{Row, Statement, Transaction, TransactionBehavior, params};

use crate::{
    checkout::check_tender,
    dto::{
        Id, MAX_SAFE_ID, Method, OperationResult, Sale, SaleFilter, SaleItem, SalePayment,
        SaleStatus,
    },
    error::{ApiError, Result},
    money::Money,
    operations::{SALE_CREATE, decode_saved_result},
    search::literal_search_term,
    state::{Gate, Store},
    time::{self, Period, UtcMicros},
};

pub(crate) const SALE_HEADERS: &str = "SELECT s.id, s.order_number, s.occurred_at, s.total_cents,
    s.status, s.method, s.amount_paid_cents, s.remaining_cents, s.created_by, u.username,
    s.is_cancelled, s.client_reference, s.notes, receipt.response_json, s.cash_received_cents
    FROM sales s LEFT JOIN users u ON u.id=s.created_by
    LEFT JOIN operation_receipts receipt ON receipt.client_reference=s.client_reference
        AND receipt.command='sale_create'";

pub fn sales_list(
    store: &Store,
    session_id: &str,
    input: &SaleFilter,
    now: UtcMicros,
) -> Result<Vec<Sale>> {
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

    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let bounds = time::resolve(
        &Period {
            preset: input.preset,
            from_date: input.from_date.clone(),
            to_date: input.to_date.clone(),
        },
        now,
        crate::settings::shop_clock(&transaction)?,
    )?;
    let sales = {
        let mut statement = transaction.prepare(&format!(
            "{SALE_HEADERS}
             WHERE (?1 IS NULL OR s.occurred_at >= ?1) AND (?2 IS NULL OR s.occurred_at < ?2)
               AND (?3 IS NULL OR s.status=?3) AND (?4 IS NULL OR s.method=?4)
               AND (?5 IS NULL OR s.is_cancelled=?5)
               AND (?6 IS NULL OR instr(CAST(s.order_number AS TEXT), lower(?6)) > 0
                               OR instr(lower(u.username), lower(?6)) > 0
                               OR EXISTS(SELECT 1 FROM debts d JOIN customers c ON c.id=d.customer_id WHERE d.sale_id=s.id
                                         AND (instr(lower(c.name), lower(?6)) > 0 OR instr(c.phone, ?6)>0)))
             ORDER BY {order}, s.id ASC"
        ))?;
        let mut rows = statement.query(params![
            bounds.from_inclusive,
            bounds.to_exclusive,
            status,
            method,
            input.is_cancelled,
            search,
        ])?;
        let mut projector = SaleProjector::prepare(&transaction)?;
        let mut sales = Vec::new();
        while let Some(row) = rows.next()? {
            sales.push(projector.project(row)?);
        }
        sales
    };
    transaction.commit()?;
    Ok(sales)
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
            items: transaction.prepare(
                "SELECT id, sale_id, product_id, product_name, variant_id, variant_name,
                    unit_price_cents, quantity, line_total_cents
                 FROM sale_items WHERE sale_id=?1 ORDER BY id ASC",
            )?,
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
            let quantity = row.get(7)?;
            if !(1..=100_000).contains(&quantity) {
                return Err(storage_error());
            }
            sale.items.push(SaleItem {
                id: stored_id(row, 0)?,
                sale: stored_id(row, 1)?,
                product: stored_id(row, 2)?,
                product_name: row.get(3)?,
                variant: optional_id(row, 4)?,
                variant_name: row.get(5)?,
                unit_price: money(row, 6)?,
                quantity,
                line_total: money(row, 8)?,
            });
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
