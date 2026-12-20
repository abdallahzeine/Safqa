//! Atomic sale creation and immutable checkout retry.
#![cfg(windows)]

use rusqlite::{Transaction, TransactionBehavior, params};
use serde::{Serialize, Serializer};
use serde_json::{Value, json};

use crate::{
    dto::{Id, MAX_SAFE_ID, Method, OperationResult, PosUser, SaleCreate, SaleCreated, Variant},
    error::{ApiError, Result},
    money::Money,
    operations::{self, SALE_CREATE},
    register::{
        RegisterBackupWarning, daily_backup_warning, ensure_drawer_capacity, open_shift_id,
        require_open_drawer, validate_reference,
    },
    sales::{SALE_HEADERS, SaleProjector},
    state::{Gate, Store},
    time::UtcMicros,
};

#[derive(Serialize)]
struct CheckoutLine {
    variant: Id,
    quantity: u32,
    expected_unit_price: Money,
}

/// The request text lists the lines by variant, so the same sale sent again in another order is
/// the same request, and a request saved before the cart order was kept still matches.
fn by_variant<S: Serializer>(
    lines: &[CheckoutLine],
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    let mut sorted: Vec<&CheckoutLine> = lines.iter().collect();
    sorted.sort_unstable_by_key(|line| line.variant.value());
    serializer.collect_seq(sorted)
}

#[derive(Serialize)]
struct CheckoutRequest<'a> {
    actor_id: Id,
    // In cart order, the order the cashier rang the items up and the order they are saved in.
    #[serde(serialize_with = "by_variant")]
    lines: Vec<CheckoutLine>,
    method: Method,
    amount_paid: Money,
    // Omitted tender keeps the canonical JSON of requests saved before schema v2.
    #[serde(skip_serializing_if = "Option::is_none")]
    cash_received: Option<Money>,
    customer_name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    customer_id: Option<Id>,
    notes: &'a str,
}

impl<'a> CheckoutRequest<'a> {
    fn normalize(input: &'a SaleCreate, actor_id: Id) -> Result<Self> {
        validate_reference(&input.client_reference)?;
        let customer_name = input.customer_name.trim();
        let notes = input.notes.trim();
        if customer_name.chars().take(256).count() > 255 {
            return Err(ApiError::validation(
                "customer_name",
                "Use at most 255 characters.",
            ));
        }
        if notes.chars().take(4001).count() > 4000 {
            return Err(ApiError::validation(
                "notes",
                "Use at most 4000 characters.",
            ));
        }
        if input.lines.is_empty() {
            return Err(ApiError::validation(
                "lines",
                "At least one sale line is required.",
            ));
        }
        let mut lines = Vec::with_capacity(input.lines.len());
        for line in &input.lines {
            if !(1..=100_000).contains(&line.quantity) {
                return Err(ApiError::validation(
                    "lines",
                    "Quantity must be between 1 and 100000.",
                ));
            }
            if line.expected_unit_price == Money::ZERO {
                return Err(ApiError::validation(
                    "lines",
                    "Expected unit price must be positive.",
                ));
            }
            lines.push(CheckoutLine {
                variant: line.variant,
                quantity: line.quantity,
                expected_unit_price: line.expected_unit_price,
            });
        }
        let mut variants: Vec<i64> = lines.iter().map(|line| line.variant.value()).collect();
        variants.sort_unstable();
        if variants.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(ApiError::validation(
                "lines",
                "Sale variants must be distinct.",
            ));
        }
        Ok(Self {
            actor_id,
            lines,
            method: input.method,
            amount_paid: input.amount_paid,
            cash_received: input.cash_received,
            customer_name,
            customer_id: input.customer_id,
            notes,
        })
    }

    fn canonical_json(&self) -> Result<String> {
        serde_json::to_string(self).map_err(|_| ApiError::internal())
    }
}

/// The request text `operations` compares when a reference is seen again.
pub(crate) fn canonical_request(input: &SaleCreate, actor: Id) -> Result<String> {
    CheckoutRequest::normalize(input, actor)?.canonical_json()
}

struct PricedLine {
    variant: Variant,
    product_name: String,
    quantity: u32,
    line_total: Money,
}

struct PreparedSale {
    lines: Vec<PricedLine>,
    total: Money,
    remaining: Money,
    order_number: i64,
    drawer: Option<Id>,
}

pub(crate) fn check_tender(
    method: Method,
    amount_paid: Money,
    cash_received: Option<Money>,
) -> Result<Option<Money>> {
    let Some(received) = cash_received else {
        return Ok(None);
    };
    if method != Method::Cash {
        let mut error = ApiError::validation("cash_received", "Use cash received for cash sales.");
        error.details = Some(json!({ "field": "cash_received" }));
        return Err(error);
    }
    if received < amount_paid {
        let short_by = Money::from_cents(amount_paid.cents() - received.cents())?;
        let mut error = ApiError::new("cash_short", "Cash received is less than the amount paid.");
        error.details = Some(json!({ "short_by": short_by }));
        return Err(error);
    }
    Money::from_cents(received.cents() - amount_paid.cents()).map(Some)
}

/// Run under Store exclusion. The caller can dispatch a redacted backup warning after release.
pub fn sale_create(
    store: &Store,
    session_id: &str,
    input: &SaleCreate,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<SaleCreated> {
    *backup_warning = None;
    let reference = &input.client_reference;
    let (preflight, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        Gate::Staff,
    )?;
    let mut request = CheckoutRequest::normalize(input, actor.id)?;
    let canonical = request.canonical_json()?;
    let replay = retry(&preflight, &actor, reference, &canonical)?;
    if replay.is_none() {
        prepare_sale(&preflight, &request)?;
    }
    preflight.commit()?;
    if let Some(replay) = replay {
        return Ok(replay);
    }

    *backup_warning = daily_backup_warning(store)?;

    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Immediate,
        Gate::Staff,
    )?;
    request.actor_id = actor.id;
    let canonical = request.canonical_json()?;
    if let Some(replay) = retry(&transaction, &actor, reference, &canonical)? {
        transaction.commit()?;
        return Ok(replay);
    }

    let mut prepared = prepare_sale(&transaction, &request)?;
    prepared.order_number = crate::local_storage::order_mark(&store.paths, &transaction)?
        .checked_add(1)
        .filter(|number| *number <= crate::dto::MAX_SAFE_ID)
        .ok_or_else(storage_error)?;
    let now = UtcMicros::now();
    let result = write_sale(&transaction, reference, &request, &prepared, now)?;
    operations::save(
        &transaction,
        SALE_CREATE,
        reference,
        actor.id,
        &canonical,
        &result,
        now,
    )?;
    crate::local_storage::reserve_order_mark(&store.paths, prepared.order_number)?;
    transaction.commit()?;
    Ok(result)
}

fn retry(
    transaction: &Transaction<'_>,
    actor: &PosUser,
    reference: &str,
    canonical: &str,
) -> Result<Option<SaleCreated>> {
    match operations::retry(transaction, actor, SALE_CREATE, reference, canonical)? {
        None => Ok(None),
        Some(OperationResult::Sale(mut saved))
            if !saved.duplicate
                && saved.sale.created_by == Some(actor.id)
                && saved.sale.client_reference.as_deref() == Some(reference) =>
        {
            saved.duplicate = true;
            Ok(Some(saved))
        }
        Some(_) => Err(storage_error()),
    }
}

fn prepare_sale(
    transaction: &Transaction<'_>,
    request: &CheckoutRequest<'_>,
) -> Result<PreparedSale> {
    check_tender(request.method, request.amount_paid, request.cash_received)?;
    // Only for a new sale: reading an old one with such a tender must not fail.
    if request.method == Method::Cash
        && request.amount_paid == Money::ZERO
        && request
            .cash_received
            .is_some_and(|cash| cash != Money::ZERO)
    {
        let mut error =
            ApiError::validation("cash_received", "Cash received needs an amount paid.");
        error.details = Some(json!({ "field": "cash_received" }));
        return Err(error);
    }
    let mut catalog = transaction.prepare(
        "SELECT v.product_id, v.name, v.price_cents, v.sort_order, p.name
         FROM product_variants v JOIN products p ON p.id=v.product_id
         WHERE v.id=?1 AND v.is_active=1 AND p.is_active=1",
    )?;
    let mut unsellable = Vec::new();
    let mut priced = Vec::with_capacity(request.lines.len());
    for line in &request.lines {
        let mut rows = catalog.query([line.variant.value()])?;
        let Some(row) = rows.next()? else {
            unsellable.push(line.variant);
            continue;
        };
        let variant = Variant {
            id: line.variant,
            product: Id::new(row.get(0)?).map_err(|_| storage_error())?,
            name: row.get(1)?,
            price: Money::from_cents(row.get(2)?)
                .and_then(Money::positive)
                .map_err(|_| storage_error())?,
            is_active: true,
            sort_order: row.get(3)?,
        };
        priced.push(PricedLine {
            variant,
            product_name: row.get(4)?,
            quantity: line.quantity,
            line_total: Money::ZERO,
        });
    }
    if !unsellable.is_empty() {
        // The lines are in cart order, so are these.
        let mut error = ApiError::new("not_sellable", "A sale variant is no longer available.");
        error.details = Some(json!({ "variants": unsellable }));
        return Err(error);
    }

    let changed: Vec<_> = priced
        .iter()
        .zip(&request.lines)
        .filter(|(priced, line)| priced.variant.price != line.expected_unit_price)
        .map(|(priced, _)| &priced.variant)
        .collect();
    if !changed.is_empty() {
        let mut error = ApiError::new("price_changed", "Sale prices have changed.");
        error.details = Some(json!({ "variants": changed }));
        return Err(error);
    }
    let mut total = Money::ZERO;
    for line in &mut priced {
        line.line_total = line.variant.price.checked_mul(line.quantity)?;
        total = total.checked_add(line.line_total)?;
    }
    if request.amount_paid > total {
        return Err(ApiError::new(
            "overpayment",
            "Payment exceeds the sale total.",
        ));
    }
    let remaining = Money::from_cents(total.cents() - request.amount_paid.cents())?;
    if remaining != Money::ZERO && request.customer_id.is_none() && request.customer_name.is_empty()
    {
        return Err(ApiError::validation(
            "customer_name",
            "Enter a customer name for the balance.",
        ));
    }
    if remaining != Money::ZERO {
        let id = match request.customer_id {
            Some(id) => Some(id),
            None => crate::customers::legacy_customer(transaction, request.customer_name)?,
        };
        if let Some(id) = id {
            crate::customers::check_credit(transaction, id, remaining)?;
        }
    }
    let last: i64 = transaction.query_row(
        "SELECT COALESCE(MAX(order_number), 0) FROM sales",
        [],
        |row| row.get(0),
    )?;
    let order_number = last
        .checked_add(1)
        .filter(|number| (1..=MAX_SAFE_ID).contains(number))
        .ok_or_else(storage_error)?;
    let drawer = if request.method == Method::Cash && request.amount_paid != Money::ZERO {
        Some(require_open_drawer(transaction)?)
    } else {
        None
    };
    Ok(PreparedSale {
        lines: priced,
        total,
        remaining,
        order_number,
        drawer,
    })
}

fn write_sale(
    transaction: &Transaction<'_>,
    reference: &str,
    request: &CheckoutRequest<'_>,
    prepared: &PreparedSale,
    now: UtcMicros,
) -> Result<SaleCreated> {
    let actor = request.actor_id.value();
    let time = now.value();
    let paid = request.amount_paid.cents();
    let remaining = prepared.remaining.cents();
    if let Some(drawer) = prepared.drawer {
        ensure_drawer_capacity(transaction, drawer, paid, "amount_paid")?;
    }
    let status = match (paid, remaining) {
        (_, 0) => "paid",
        (0, _) => "debt",
        _ => "partial",
    };
    let method = match request.method {
        Method::Cash => "cash",
        Method::Card => "card",
        Method::Other => "other",
    };
    // The shift this sale belongs to is the one open now, if any: a card sale needs no open drawer.
    let shift = open_shift_id(transaction)?.map(Id::value);
    let sale_id: i64 = transaction.query_row(
        "INSERT INTO sales(order_number, occurred_at, total_cents, status, method, amount_paid_cents,
             remaining_cents, created_by, is_cancelled, client_reference, notes, cash_received_cents,
             shift_id)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9, ?10, ?11, ?12) RETURNING id",
        params![prepared.order_number, time, prepared.total.cents(), status, method, paid,
                remaining, actor, reference, request.notes, request.cash_received.map(Money::cents),
                shift],
        |row| row.get(0),
    )?;
    {
        let mut insert_item = transaction.prepare(
            "INSERT INTO sale_items(sale_id, product_id, product_name, variant_id, variant_name,
                 unit_price_cents, quantity, line_total_cents)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        for line in &prepared.lines {
            if insert_item.execute(params![
                sale_id,
                line.variant.product.value(),
                line.product_name,
                line.variant.id.value(),
                line.variant.name,
                line.variant.price.cents(),
                line.quantity,
                line.line_total.cents()
            ])? != 1
            {
                return Err(storage_error());
            }
        }
    }

    let payment_id = if paid > 0 {
        Some(transaction.query_row(
            "INSERT INTO sale_payments(sale_id, amount_cents, method, occurred_at, recorded_by)
             VALUES(?1, ?2, ?3, ?4, ?5) RETURNING id",
            params![sale_id, paid, method, time, actor],
            |row| row.get::<_, i64>(0),
        )?)
    } else {
        None
    };
    let (debt_id, customer): (Option<i64>, Option<i64>) = if remaining > 0 {
        let customer_id = crate::customers::resolve(
            transaction,
            request.actor_id,
            request.customer_id,
            request.customer_name,
        )?;
        let (customer_name, _) = crate::customers::identity(transaction, customer_id)?;
        (
            Some(transaction.query_row(
                "INSERT INTO debts(customer_name, customer_id, sale_id, original_amount_cents, remaining_balance_cents,
                     status, notes, created_by, created_at, updated_at)
                 VALUES(?1, ?2, ?3, ?4, ?4, 'open', ?5, ?6, ?7, ?7) RETURNING id",
                params![customer_name, customer_id.value(), sale_id, remaining, request.notes, actor, time],
                |row| row.get(0),
            )?),
            Some(customer_id.value()),
        )
    } else {
        (None, None)
    };
    crate::receipt_texts::save_for_sale(transaction, sale_id, actor, customer)?;
    let cash_attached = if let Some(drawer) = prepared.drawer {
        let payment = payment_id.ok_or_else(storage_error)?;
        if transaction.execute(
            "INSERT INTO register_movements(session_id, kind, amount_cents, sale_id,
                 sale_payment_id, method, created_by, occurred_at)
             VALUES(?1, 'sale', ?2, ?3, ?4, 'cash', ?5, ?6)",
            params![drawer.value(), paid, sale_id, payment, actor, time],
        )? != 1
        {
            return Err(storage_error());
        }
        Some(true)
    } else {
        None
    };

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
        "create",
        "sale",
        sale_id,
        json!({
            "order_number": prepared.order_number,
            "total": prepared.total,
        }),
    )?;
    if let Some(id) = debt_id {
        write_audit(
            "create",
            "debt",
            id,
            json!({
                "customer_id": customer,
                "amount": prepared.remaining,
                "sale_id": sale_id,
            }),
        )?;
    }
    let mut header = transaction.prepare(&format!("{SALE_HEADERS} WHERE s.id=?1"))?;
    let mut headers = header.query([sale_id])?;
    let mut sale =
        SaleProjector::prepare(transaction)?.project(headers.next()?.ok_or_else(storage_error)?)?;
    match (sale.payments.as_mut_slice(), payment_id) {
        ([payment], Some(id)) if payment.id.value() == id => {
            payment.cash_attached = cash_attached;
        }
        ([], None) => {}
        _ => return Err(storage_error()),
    }
    Ok(SaleCreated {
        sale,
        cash_attached,
        duplicate: false,
    })
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}
