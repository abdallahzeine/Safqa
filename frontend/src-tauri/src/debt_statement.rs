//! Read a customer statement and its receipt settings in one Staff snapshot.
#![cfg(windows)]

use rusqlite::TransactionBehavior;
use serde::Serialize;

use crate::{
    debts::project_customer_ledger,
    dto::{Customer, Receipt},
    error::Result,
    printing::{RECEIPT_WIDTH, compose_debt_statement},
    register::receipt_settings,
    state::{Gate, Store},
    time::UtcMicros,
};

#[derive(Clone, Serialize)]
pub struct DebtStatementNotice {
    fallback_keys: Vec<&'static str>,
}

pub fn debt_statement(
    store: &Store,
    session_id: &str,
    input: &Customer,
) -> Result<(Receipt, Option<DebtStatementNotice>)> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let ledger = project_customer_ledger(&transaction, &input.customer)?;
    let (settings, fallback_keys) = receipt_settings(&transaction)?;
    transaction.commit()?;

    let receipt = Receipt {
        receipt: compose_debt_statement(
            &ledger,
            settings.each_ref().map(String::as_str),
            UtcMicros::now(),
        )?,
        width: RECEIPT_WIDTH as u32,
        printed: false,
    };
    let notice = (!fallback_keys.is_empty()).then_some(DebtStatementNotice { fallback_keys });
    Ok((receipt, notice))
}
