//! Read what one document needs in a single snapshot, then build it (see `documents.rs`).
#![cfg(windows)]

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};

use crate::{
    customer_payments,
    debts::project_customer_ledger,
    document_texts::language_of,
    documents::{self, Doc, PaymentReceipt, ReceiptSale, ReturnReceipt, ShopText},
    dto::{DocumentGet, DocumentKind, Id, Language, RegisterStatus, ReportInput, Sale},
    error::{ApiError, Result},
    money::Money,
    receipt_texts,
    register::{receipt_settings, session_with_summary, shop_language, validate_reference},
    render::Paper,
    reports::report_for,
    sales::read_sale,
    settings,
    state::{Gate, Store},
    time::UtcMicros,
};

// Receipts, return receipts, payment receipts and the drawer close-out are open to cashiers,
// like the sale details (`sales_list`), the debt payment they record (`customer_payment_create`)
// and the drawer close-out (`register_receipt`) they mirror. The spec gives the owner the sales
// reports and the customer statements, so those two and the test print (the owner's printer
// settings) are owner-only. `debt_statement` and `sales_report` follow the same rule.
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
}

pub fn document_for_render_with<T>(
    store: &Store,
    session_id: &str,
    input: &DocumentGet,
    now: UtcMicros,
    also: impl FnOnce(&Transaction<'_>) -> Result<T>,
) -> Result<(RenderableDocument, T)> {
    let (doc, (paper, rtl, extra)) =
        document_with(store, session_id, input, now, |transaction, language| {
            let paper = match settings::paper_width(transaction)? {
                "58" => Paper::Mm58,
                _ => Paper::Mm80,
            };
            let rtl = matches!(language, Language::Ar);
            let extra = also(transaction)?;
            Ok((paper, rtl, extra))
        })?;
    Ok((RenderableDocument { doc, paper, rtl }, extra))
}

pub fn document_get(
    store: &Store,
    session_id: &str,
    input: &DocumentGet,
    now: UtcMicros,
) -> Result<Doc> {
    Ok(document_with(store, session_id, input, now, |_, _| Ok(()))?.0)
}

/// The document `document_get` builds, plus whatever `also` reads in the same snapshot, given
/// the shop's language. Printing uses it to read the printer settings with the document.
pub fn document_with<T>(
    store: &Store,
    session_id: &str,
    input: &DocumentGet,
    now: UtcMicros,
    also: impl FnOnce(&Transaction<'_>, Language) -> Result<T>,
) -> Result<(Doc, T)> {
    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        gate(input.kind),
    )?;
    let language = language_of(&shop_language(&transaction)?);
    let clock = settings::shop_clock(&transaction)?;
    let zone = clock.zone;
    // The currency as it is now. A saved receipt text keeps the shop's words, not the currency,
    // so a reprint names the currency of the day it is printed.
    let currency = settings::shop_currency(&transaction)?;
    let [name, header, footer] = receipt_settings(&transaction, &store.paths)?;
    let today = ShopText {
        name,
        header,
        footer,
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
            documents::receipt_doc(&receipt, &shop, language, &currency, zone)?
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
            documents::return_doc(&receipt, &shop, language, &currency, zone)?
        }
        DocumentKind::PaymentReceipt => {
            // The receipt is read back from the payment saved under its reference, so it needs
            // no table of its own and prints the same every time.
            let reference = input.client_reference.as_deref().ok_or_else(|| {
                ApiError::validation("client_reference", "Choose what to show.")
            })?;
            validate_reference(reference)?;
            let payment = customer_payments::saved(&transaction, reference)?;
            let cashier = username(&transaction, payment.recorded_by)?;
            let receipt = PaymentReceipt {
                payment: &payment,
                cashier: cashier.as_deref(),
            };
            documents::payment_receipt_doc(&receipt, &today, language, &currency, zone)?
        }
        DocumentKind::Closeout => {
            let (session, summary) = session_with_summary(&transaction, required_id(input)?)?
                .ok_or_else(|| ApiError::new("not_found", "Cash session was not found."))?;
            if matches!(session.status, RegisterStatus::Open) && !actor.is_admin {
                return Err(ApiError::new("forbidden", "Owner permission is required."));
            }
            documents::closeout_doc(&session, &summary, &today, language, &currency, zone)?
        }
        DocumentKind::Statement => {
            let ledger = project_customer_ledger(
                &transaction,
                input.customer_id,
                input.customer.as_deref().unwrap_or_default(),
            )?;
            documents::statement_doc(&ledger, &today, language, &currency, zone)?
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
            documents::report_doc(&report, &today, language, &currency, zone, now)?
        }
        DocumentKind::Test => documents::test_doc(
            &today.name,
            language,
            now,
            zone,
            settings::paper_width(&transaction)?,
        )?,
    };
    let extra = also(&transaction, language)?;
    transaction.commit()?;
    Ok((doc, extra))
}

fn required_id(input: &DocumentGet) -> Result<Id> {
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
