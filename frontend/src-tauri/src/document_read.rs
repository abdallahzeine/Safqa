//! Read what one document needs in a single snapshot, then build it (see `documents.rs`).
#![cfg(windows)]

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};

use crate::{
    debts::project_customer_ledger,
    document_format::check_offset,
    document_texts::language_of,
    documents::{self, Doc, ReceiptSale, ShopText},
    dto::{DocumentGet, DocumentKind, Id, Language, Sale},
    error::{ApiError, Result},
    money::Money,
    register::{receipt_settings, session_with_summary, shop_language},
    reports::project_sales_report,
    sales::read_sale,
    settings,
    state::{Gate, Store},
    time::{self, Period, UtcMicros},
};

// Each document is as open as the read command it mirrors: sale details (`sales_list`), the
// drawer close-out (`register_receipt`), the statement (`debt_statement`) and `sales_report`.
// A test print belongs to the owner's printer settings.
fn gate(kind: DocumentKind) -> Gate {
    match kind {
        DocumentKind::Receipt
        | DocumentKind::ReturnReceipt
        | DocumentKind::Closeout
        | DocumentKind::Statement
        | DocumentKind::Report => Gate::Staff,
        DocumentKind::Test => Gate::Admin,
    }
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
    let offset = input.utc_offset_minutes;
    check_offset(offset)?;
    let (transaction, _) = store.authorized_transaction(
        session_id,
        TransactionBehavior::Deferred,
        gate(input.kind),
    )?;
    let language = language_of(&shop_language(&transaction)?);
    let [name, header, footer] = receipt_settings(&transaction, &store.paths)?;
    let shop = ShopText {
        name,
        header,
        footer,
    };

    let doc = match input.kind {
        DocumentKind::Receipt => {
            let sale = read_sale(&transaction, required_id(input)?)?;
            let (paid, customer) = checkout_facts(&transaction, &sale)?;
            let receipt = ReceiptSale {
                sale: &sale,
                customer: customer.as_deref(),
                paid,
            };
            documents::receipt_doc(&receipt, &shop, language, offset)?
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
            documents::return_doc(&sale, entry, &shop, language, offset)?
        }
        DocumentKind::Closeout => {
            let (session, summary) = session_with_summary(&transaction, required_id(input)?)?
                .ok_or_else(|| ApiError::new("not_found", "Cash session was not found."))?;
            documents::closeout_doc(&session, &summary, &shop, language, offset)?
        }
        DocumentKind::Statement => {
            let customer = input
                .customer
                .as_deref()
                .ok_or_else(|| ApiError::validation("customer", "Enter a customer name."))?;
            let ledger = project_customer_ledger(&transaction, customer)?;
            documents::statement_doc(&ledger, &shop, language, offset)?
        }
        DocumentKind::Report => {
            let period = Period {
                preset: input.preset,
                from_date: input.from_date.clone(),
                to_date: input.to_date.clone(),
            };
            let report = project_sales_report(&transaction, time::resolve(&period, now)?)
                .map_err(|_| storage_error())?;
            documents::report_doc(&report, &period, &shop, language)?
        }
        DocumentKind::Test => documents::test_doc(
            &shop.name,
            language,
            now,
            offset,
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
                WHERE p.sale_id=s.id AND p.debt_payment_id IS NOT NULL), 0)
         FROM sales s WHERE s.id=?1",
        [sale.id.value()],
        |row| row.get(0),
    )?;
    let paid = Money::from_cents(paid)
        .ok()
        .filter(|paid| paid.cents() <= sale.total.cents())
        .ok_or_else(storage_error)?;
    let customer = transaction
        .query_row(
            "SELECT customer_name FROM debts WHERE sale_id=?1 ORDER BY id LIMIT 1",
            [sale.id.value()],
            |row| row.get(0),
        )
        .optional()?;
    Ok((paid, customer))
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}
