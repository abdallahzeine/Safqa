//! Read a customer statement and its receipt settings in one owner-only snapshot.
#![cfg(windows)]

use rusqlite::TransactionBehavior;

use crate::{
    debts::project_customer_ledger,
    dto::{Customer, Receipt},
    error::Result,
    printing::{RECEIPT_WIDTH, compose_debt_statement},
    register::receipt_settings,
    settings,
    state::{Gate, Store},
    time::UtcMicros,
};

pub fn debt_statement(store: &Store, session_id: &str, input: &Customer) -> Result<Receipt> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Admin)?;
    let ledger = project_customer_ledger(&transaction, input.customer_id, &input.customer)?;
    let texts = receipt_settings(&transaction, &store.paths)?;
    let zone = settings::shop_clock(&transaction)?.zone;
    transaction.commit()?;

    Ok(Receipt {
        receipt: compose_debt_statement(
            &ledger,
            texts.each_ref().map(String::as_str),
            UtcMicros::now(),
            zone,
        )?,
        width: RECEIPT_WIDTH as u32,
        printed: false,
    })
}
