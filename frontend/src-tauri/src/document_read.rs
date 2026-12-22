//! Read what one document needs in a single snapshot, then build it (see `documents.rs`).
#![cfg(windows)]

use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};

use crate::{
    customer_payments,
    debts::{attach_sale_items, project_customer_ledger},
    documents::{
        self, Doc, PaidDebt, PaymentReceipt, ReceiptBalance, ReceiptSale, ReturnReceipt, ShopText,
    },
    dto::{
        CustomerPaymentCreated, DocumentImage, DocumentKind, DocumentRequest, Id, Language, Method,
        OperationResult, ReportInput, Sale,
    },
    error::{ApiError, Result},
    money::Money,
    operations, receipt_texts,
    register::{cashier_session, session_with_summary, validate_reference},
    render::{self, Paper},
    reports::report_for,
    sales::read_sale,
    settings::{self, ShopSettings},
    state::{Gate, Store},
    time::UtcMicros,
};

// Receipts, return receipts and payment receipts are open to cashiers, like the sale details
// (`sales_list`) and the debt payment they record (`customer_payment_create`). So is the drawer
// close-out, but only for the shift `cashier_session` gives them. The spec gives the owner the
// sales reports and the customer statements, so those two and the test print (the owner's
// printer settings) are owner-only. `sales_report` follows the same rule.
fn gate(kind: DocumentKind) -> Gate {
    match kind {
        DocumentKind::Receipt
        | DocumentKind::ReturnReceipt
        | DocumentKind::PaymentReceipt
        | DocumentKind::Closeout => Gate::Staff,
        DocumentKind::Statement | DocumentKind::Report | DocumentKind::Test => Gate::Admin,
    }
}

pub struct RenderableDocument {
    pub doc: Doc,
    pub paper: Paper,
    pub rtl: bool,
    /// The shop's printer; `None` is the Windows default printer.
    pub printer: Option<String>,
}

pub fn document_for_render_with<T>(
    store: &Store,
    session_id: &str,
    input: &DocumentRequest,
    now: UtcMicros,
    also: impl FnOnce(&Transaction<'_>) -> Result<T>,
) -> Result<(RenderableDocument, T)> {
    let (doc, (paper, rtl, printer, extra)) =
        document_with(store, session_id, input, now, |transaction, shop| {
            let paper = match shop.paper_width {
                "58" => Paper::Mm58,
                _ => Paper::Mm80,
            };
            let rtl = matches!(shop.language, Language::Ar);
            let extra = also(transaction)?;
            Ok((paper, rtl, shop.printer_name.clone(), extra))
        })?;
    Ok((
        RenderableDocument {
            doc,
            paper,
            rtl,
            printer,
        },
        extra,
    ))
}

/// The preview of one document: the paper drawn from it, and the lines it was drawn from, read
/// and built once.
pub fn document_image(
    store: &Store,
    session_id: &str,
    input: &DocumentRequest,
    now: UtcMicros,
) -> Result<DocumentImage> {
    let (renderable, ()) = document_for_render_with(store, session_id, input, now, |_| Ok(()))?;
    let image = render::render_doc(&renderable.doc, renderable.paper, renderable.rtl);
    Ok(DocumentImage {
        width: image.width,
        height: image.height,
        bits: encode_bits(&image.bits)?,
        doc: renderable.doc,
    })
}

fn encode_bits(bits: &[u8]) -> Result<String> {
    let length = base64::encoded_len(bits.len(), true).ok_or_else(ApiError::internal)?;
    let mut encoded = vec![0; length];
    let written = STANDARD
        .encode_slice(bits, &mut encoded)
        .map_err(|_| ApiError::internal())?;
    encoded.truncate(written);
    String::from_utf8(encoded).map_err(|_| ApiError::internal())
}

/// The document `input` names, plus whatever `also` reads in the same snapshot, given the shop's
/// settings. Printing uses it to read the printer and the paper with the document.
pub fn document_with<T>(
    store: &Store,
    session_id: &str,
    input: &DocumentRequest,
    now: UtcMicros,
    also: impl FnOnce(&Transaction<'_>, &ShopSettings) -> Result<T>,
) -> Result<(Doc, T)> {
    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        gate(input.kind),
    )?;
    let shop_settings = settings::load_logged(&transaction, &store.paths)?;
    let language = shop_settings.language;
    let clock = shop_settings.clock;
    let zone = clock.zone;
    // The currency as it is now. A saved receipt text keeps the shop's words, not the currency,
    // so a reprint names the currency of the day it is printed.
    let currency = shop_settings.currency.as_str();
    let today = ShopText {
        name: shop_settings.shop_name.clone(),
        header: shop_settings.receipt_header.clone(),
        footer: shop_settings.receipt_footer.clone(),
    };
    // A receipt reads the texts saved when it was made, when there are any.
    let saved_shop = |saved: &receipt_texts::SavedTexts| ShopText {
        name: saved.shop_name.clone(),
        header: saved.header.clone(),
        footer: saved.footer.clone(),
    };

    let doc = match input.kind {
        DocumentKind::Receipt => {
            let sale = read_sale(&transaction, required_id(input)?)?;
            let (paid, current_customer) = checkout_facts(&transaction, &sale)?;
            let saved = receipt_texts::for_sale(&transaction, sale.id.value())?;
            let shop = saved.as_ref().map_or(today, saved_shop);
            let cashier = saved.as_ref().map_or_else(
                || sale.created_by_username.clone(),
                |saved| saved.cashier.clone(),
            );
            let customer = saved.map_or(current_customer, |saved| saved.customer);
            let receipt = ReceiptSale {
                sale: &sale,
                cashier: cashier.as_deref(),
                customer: customer.as_deref(),
                paid,
            };
            documents::receipt_doc(&receipt, &shop, language, currency, zone)?
        }
        DocumentKind::ReturnReceipt => {
            let id = required_id(input)?;
            let missing = || ApiError::new("not_found", "Return was not found.");
            let sale_id = transaction
                .query_row(
                    "SELECT sale_id FROM sale_returns WHERE id=?1",
                    [id.value()],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(missing)?;
            let sale = read_sale(&transaction, Id::new(sale_id)?)?;
            let entry = sale
                .returns
                .iter()
                .find(|entry| entry.id == id)
                .ok_or_else(missing)?;
            let saved = receipt_texts::for_return(&transaction, id.value())?;
            let shop = saved.as_ref().map_or(today, saved_shop);
            let (cashier, customer) = match saved {
                Some(saved) => (saved.cashier, saved.customer),
                None => (
                    username(&transaction, entry.actor)?,
                    sale_customer(&transaction, sale.id)?,
                ),
            };
            let receipt = ReturnReceipt {
                sale: &sale,
                entry,
                cashier: cashier.as_deref(),
                customer: customer.as_deref(),
            };
            documents::return_doc(&receipt, &shop, language, currency, zone)?
        }
        DocumentKind::PaymentReceipt => {
            // The receipt is read back from the payment as it was saved, so it needs no table of
            // its own and prints the same every time.
            let (mut receipt, taken_by) = payment_receipt(&transaction, input)?;
            receipt.cashier = match taken_by {
                Some(user) => username(&transaction, user)?,
                None => None,
            };
            documents::payment_receipt_doc(&receipt, &today, language, currency, zone)?
        }
        DocumentKind::Closeout => {
            let id = required_id(input)?;
            // Asked first, so a refusal does not say whether there is such a shift.
            if !actor.is_admin
                && cashier_session(&transaction, actor.id)?.is_none_or(|shift| shift.id != id)
            {
                return Err(ApiError::new("forbidden", "Owner permission is required."));
            }
            let (session, summary) = session_with_summary(&transaction, &store.paths, id)?
                .ok_or_else(|| ApiError::new("not_found", "Cash session was not found."))?;
            documents::closeout_doc(&session, &summary, &today, language, currency, zone)?
        }
        DocumentKind::Statement => {
            let mut ledger = project_customer_ledger(
                &transaction,
                input.customer_id,
                input.customer.as_deref().unwrap_or_default(),
            )?;
            attach_sale_items(&transaction, &mut ledger)?;
            documents::statement_doc(&ledger, &today, language, currency, zone)?
        }
        DocumentKind::Report => {
            let scope = ReportInput {
                preset: input.preset,
                from_date: input.from_date.clone(),
                to_date: input.to_date.clone(),
                cashier_id: input.cashier_id,
                shift_id: input.shift_id,
            };
            let report = report_for(&transaction, &scope, now, clock)?;
            documents::report_doc(&report, &today, language, currency, zone, now)?
        }
        DocumentKind::Test => {
            documents::test_doc(&today.name, language, now, zone, shop_settings.paper_width)?
        }
    };
    let extra = also(&transaction, &shop_settings)?;
    transaction.commit()?;
    Ok((doc, extra))
}

/// What a payment receipt prints, and the user who took the payment (the caller finds their name).
///
/// The payment is named by the `client_reference` it was saved under (what the banner after a
/// payment has) or by its own `id` (a row of the customer's ledger), never both. Either way a
/// payment over several debts prints the one receipt it was made with, the same text every time,
/// as long as every part of it is still as it was saved. A payment on one debt, a part that is the
/// only one left standing, and an old payment with nothing saved about it print as a receipt for
/// that one payment, read from the ledger as it is now. A reversed payment prints nothing.
fn payment_receipt(
    transaction: &Transaction<'_>,
    input: &DocumentRequest,
) -> Result<(PaymentReceipt, Option<Id>)> {
    match (input.client_reference.as_deref(), input.id) {
        (Some(reference), None) => {
            validate_reference(reference)?;
            match customer_payments::saved(transaction, reference) {
                Ok(saved) if customer_payments::is_in_force(transaction, &saved)? => {
                    Ok(whole_payment(&saved))
                }
                Ok(_) => Err(payment_changed()),
                // Not made over several debts: it may be a payment made on one debt.
                Err(error) if error.code == "not_found" => {
                    let id: Option<i64> = transaction
                        .query_row(
                            "SELECT id FROM debt_payments WHERE client_reference=?1",
                            [reference],
                            |row| row.get(0),
                        )
                        .optional()?;
                    single_payment(
                        transaction,
                        stored(Id::new(id.ok_or_else(payment_missing)?))?,
                    )
                }
                Err(error) => Err(error),
            }
        }
        (None, Some(id)) => {
            let reference: Option<Option<String>> = transaction
                .query_row(
                    "SELECT client_reference FROM debt_payments WHERE id=?1",
                    [id.value()],
                    |row| row.get(0),
                )
                .optional()?;
            let reference = reference.ok_or_else(payment_missing)?;
            let saved = match reference.as_deref() {
                Some(reference) => customer_payments::saved_with_part(transaction, reference)?,
                None => None,
            };
            match saved {
                Some(saved)
                    if saved.payments.iter().any(|line| line.id == id)
                        && customer_payments::is_in_force(transaction, &saved)? =>
                {
                    Ok(whole_payment(&saved))
                }
                _ => single_payment(transaction, id),
            }
        }
        (Some(_), Some(_)) => Err(ApiError::validation("id", "Choose one payment.")),
        (None, None) => Err(ApiError::validation(
            "client_reference",
            "Choose what to show.",
        )),
    }
}

fn whole_payment(saved: &CustomerPaymentCreated) -> (PaymentReceipt, Option<Id>) {
    (
        PaymentReceipt::of_customer_payment(saved, None),
        Some(saved.recorded_by),
    )
}

/// The receipt of one payment row, from what the ledger says of it now: the customer and the debt
/// it sits on, the amount, method and time it was taken.
fn single_payment(transaction: &Transaction<'_>, id: Id) -> Result<(PaymentReceipt, Option<Id>)> {
    #[allow(clippy::type_complexity)]
    let (debt, amount, method, at, taken_by, reversed_at, reference, name, phone, order): (
        i64,
        i64,
        String,
        i64,
        Option<i64>,
        Option<i64>,
        Option<String>,
        String,
        Option<String>,
        Option<i64>,
    ) = transaction
        .query_row(
            "SELECT p.debt_id, p.amount_cents, p.method, p.occurred_at, p.recorded_by, p.reversed_at,
                    p.client_reference, c.name, c.phone, s.order_number
             FROM debt_payments p
             JOIN debts d ON d.id=p.debt_id
             JOIN customers c ON c.id=d.customer_id
             LEFT JOIN sales s ON s.id=d.sale_id
             WHERE p.id=?1",
            [id.value()],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(payment_missing)?;
    if reversed_at.is_some() {
        return Err(payment_changed());
    }
    let debt = stored(Id::new(debt))?;
    let amount = stored(Money::from_cents(amount))?;
    let method = match method.as_str() {
        "cash" => Method::Cash,
        "card" => Method::Card,
        "other" => Method::Other,
        _ => return Err(storage_error()),
    };
    let taken_by = stored(taken_by.map(Id::new).transpose())?;
    let order_number = order
        .map(|number| u64::try_from(number).map_err(|_| storage_error()))
        .transpose()?;
    let balance = match left_after(transaction, id, debt, reference.as_deref())? {
        Some(after) => ReceiptBalance::Debt { after },
        None => ReceiptBalance::Unknown,
    };
    let receipt = PaymentReceipt {
        customer_name: name,
        customer_phone: phone,
        occurred_at: stored(UtcMicros::new(at))?,
        cashier: None,
        debts: vec![PaidDebt {
            order_number,
            amount,
        }],
        amount,
        method,
        balance,
    };
    Ok((receipt, taken_by))
}

/// What the debt had left right after this payment, when that was saved with it and the payment
/// still sits on that debt. A payment moved to another debt, and an old one with nothing saved,
/// have no such number, and the receipt leaves the line out.
fn left_after(
    transaction: &Transaction<'_>,
    payment: Id,
    debt: Id,
    reference: Option<&str>,
) -> Result<Option<Money>> {
    let Some(reference) = reference else {
        return Ok(None);
    };
    let own: Option<(String, String)> = transaction
        .query_row(
            "SELECT command, response_json FROM operation_receipts WHERE client_reference=?1",
            [reference],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((command, response)) = own {
        if command != operations::DEBT_PAYMENT_CREATE {
            return Ok(None);
        }
        return Ok(
            match operations::decode_saved_result(&command, &response)? {
                OperationResult::Payment(saved)
                    if saved.payment.id == payment && saved.debt.id == debt =>
                {
                    Some(saved.debt.remaining_balance)
                }
                _ => None,
            },
        );
    }
    // Not saved under its own reference: it may be one part of a payment over several debts.
    Ok(customer_payments::saved_with_part(transaction, reference)?
        .and_then(|saved| {
            saved
                .payments
                .into_iter()
                .find(|line| line.id == payment && line.debt == debt)
        })
        .map(|line| line.remaining))
}

fn payment_missing() -> ApiError {
    ApiError::new("not_found", "Payment was not found.")
}

/// A payment that was reversed, or a payment over several debts that was partly reversed or moved,
/// no longer says what its receipt said, so that receipt is not printed.
fn payment_changed() -> ApiError {
    ApiError::new(
        "payment_changed",
        "This payment was reversed or changed, so it has no receipt.",
    )
}

fn stored<T>(value: Result<T>) -> Result<T> {
    value.map_err(|_| storage_error())
}

fn required_id(input: &DocumentRequest) -> Result<Id> {
    input
        .id
        .ok_or_else(|| ApiError::validation("id", "Choose what to show."))
}

// What the receipt needs that the sale does not carry: what was paid at checkout (the sale's
// paid amount grows when a debt is collected later) and the customer who owes the rest.
fn checkout_facts(transaction: &Transaction<'_>, sale: &Sale) -> Result<(Money, Option<String>)> {
    let paid: i64 = transaction.query_row(
        "SELECT s.amount_paid_cents - COALESCE((SELECT SUM(p.amount_cents) FROM sale_payments p
                JOIN debt_payments dp ON dp.id=p.debt_payment_id
                WHERE p.sale_id=s.id AND dp.reversed_at IS NULL), 0)
         FROM sales s WHERE s.id=?1",
        [sale.id.value()],
        |row| row.get(0),
    )?;
    let paid = Money::from_cents(paid)
        .ok()
        .filter(|paid| paid.cents() <= sale.total.cents())
        .ok_or_else(storage_error)?;
    Ok((paid, sale_customer(transaction, sale.id)?))
}

fn username(transaction: &Transaction<'_>, user: Id) -> Result<Option<String>> {
    Ok(transaction
        .query_row(
            "SELECT username FROM users WHERE id=?1",
            [user.value()],
            |row| row.get(0),
        )
        .optional()?)
}

fn sale_customer(transaction: &Transaction<'_>, sale: Id) -> Result<Option<String>> {
    Ok(transaction.query_row(
            "SELECT CASE WHEN c.phone IS NULL THEN c.name ELSE c.name || ' · ' || c.phone END
             FROM debts d JOIN customers c ON c.id=d.customer_id WHERE d.sale_id=?1 ORDER BY d.id LIMIT 1",
            [sale.value()],
            |row| row.get(0),
        ).optional()?)
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}
