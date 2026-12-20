//! What a receipt says besides the sale itself, saved when the sale or the return is made, so a
//! reprint reads like the first print: the shop name, header and footer, the cashier and the
//! customer. Sales and returns from before this was saved have no row and print today's values.
#![cfg(windows)]

use rusqlite::{OptionalExtension, Transaction, params};

use crate::{error::Result, settings};

/// The texts saved with one sale or return.
pub struct SavedTexts {
    pub shop_name: String,
    pub header: String,
    pub footer: String,
    pub cashier: Option<String>,
    /// "name · phone", or the name alone.
    pub customer: Option<String>,
}

fn save(
    transaction: &Transaction<'_>,
    table: &str,
    key: &str,
    id: i64,
    actor: i64,
    customer: Option<i64>,
) -> Result<()> {
    let shop = settings::load(transaction)?;
    transaction.execute(
        &format!(
            "INSERT INTO {table}({key}, shop_name, receipt_header, receipt_footer, cashier_name,
                 customer_name, customer_phone)
             VALUES(?1, ?2, ?3, ?4, (SELECT username FROM users WHERE id=?5),
                 (SELECT name FROM customers WHERE id=?6), (SELECT phone FROM customers WHERE id=?6))"
        ),
        params![
            id,
            shop.shop_name,
            shop.receipt_header,
            shop.receipt_footer,
            actor,
            customer
        ],
    )?;
    Ok(())
}

/// Save the texts of a new sale, with the customer who owes part of it.
pub(crate) fn save_for_sale(
    transaction: &Transaction<'_>,
    sale_id: i64,
    actor: i64,
    customer: Option<i64>,
) -> Result<()> {
    save(transaction, "sale_receipt_texts", "sale_id", sale_id, actor, customer)
}

/// Save the texts of a new return, with the sale's customer as the account reads now.
pub(crate) fn save_for_return(
    transaction: &Transaction<'_>,
    return_id: i64,
    sale_id: i64,
    actor: i64,
) -> Result<()> {
    let customer = sale_customer_id(transaction, sale_id)?;
    save(transaction, "return_receipt_texts", "return_id", return_id, actor, customer)
}

fn sale_customer_id(transaction: &Transaction<'_>, sale_id: i64) -> Result<Option<i64>> {
    Ok(transaction
        .query_row(
            "SELECT customer_id FROM debts WHERE sale_id=?1 ORDER BY id LIMIT 1",
            [sale_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

fn saved(transaction: &Transaction<'_>, table: &str, key: &str, id: i64) -> Result<Option<SavedTexts>> {
    Ok(transaction
        .query_row(
            &format!(
                "SELECT shop_name, receipt_header, receipt_footer, cashier_name, customer_name,
                    customer_phone FROM {table} WHERE {key}=?1"
            ),
            [id],
            |row| {
                let name: Option<String> = row.get(4)?;
                let phone: Option<String> = row.get(5)?;
                Ok(SavedTexts {
                    shop_name: row.get(0)?,
                    header: row.get(1)?,
                    footer: row.get(2)?,
                    cashier: row.get(3)?,
                    customer: name.map(|name| customer_label(name, phone)),
                })
            },
        )
        .optional()?)
}

/// The texts saved with a sale, if any.
pub(crate) fn for_sale(transaction: &Transaction<'_>, sale_id: i64) -> Result<Option<SavedTexts>> {
    saved(transaction, "sale_receipt_texts", "sale_id", sale_id)
}

/// The texts saved with a return, if any.
pub(crate) fn for_return(
    transaction: &Transaction<'_>,
    return_id: i64,
) -> Result<Option<SavedTexts>> {
    saved(transaction, "return_receipt_texts", "return_id", return_id)
}

/// "Ali · 0791", or "Ali" with no phone.
pub(crate) fn customer_label(name: String, phone: Option<String>) -> String {
    match phone {
        Some(phone) => format!("{name} · {phone}"),
        None => name,
    }
}
