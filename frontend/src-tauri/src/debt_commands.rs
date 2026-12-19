//! Strict debt command boundary.
#![cfg(windows)]

use crate::{
    customer_payments, debt_payments, debt_statement, debt_writes, debts,
    dto::{
        self, AuthEnvelope, ById, Customer, CustomerLedger, CustomerPaymentCreate,
        CustomerPaymentCreated, Debt, DebtCreate, DebtCreated, DebtFilter, DebtPaymentCreate,
        DebtPaymentCreated, DebtUpdate, DeleteResult, Empty, Outstanding, Page, Receipt,
    },
    error::Result,
    register::RegisterBackupWarning,
    state::Store,
};
use serde_json::Value;

pub fn debts_list(store: &Store, body: Value) -> Result<Page<Debt>> {
    let request = dto::decode::<AuthEnvelope<DebtFilter>>(body)?.request;
    debts::debts_list(store, &request.session_id, &request.input)
}

pub fn debt_get(store: &Store, body: Value) -> Result<Debt> {
    let request = dto::decode::<AuthEnvelope<ById>>(body)?.request;
    debts::debt_get(store, &request.session_id, &request.input)
}

pub fn debt_create(
    store: &Store,
    body: Value,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<DebtCreated> {
    *backup_warning = None;
    let request = dto::decode::<AuthEnvelope<DebtCreate>>(body)?.request;
    debt_writes::debt_create(store, &request.session_id, &request.input, backup_warning)
}

pub fn debt_update(
    store: &Store,
    body: Value,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<Debt> {
    *backup_warning = None;
    let request = dto::decode::<AuthEnvelope<DebtUpdate>>(body)?.request;
    debt_writes::debt_update(store, &request.session_id, &request.input, backup_warning)
}

pub fn debt_delete(
    store: &Store,
    body: Value,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<DeleteResult> {
    *backup_warning = None;
    let request = dto::decode::<AuthEnvelope<ById>>(body)?.request;
    debt_writes::debt_delete(store, &request.session_id, &request.input, backup_warning)
}

pub fn debt_payment_create(
    store: &Store,
    body: Value,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<DebtPaymentCreated> {
    *backup_warning = None;
    let request = dto::decode::<AuthEnvelope<DebtPaymentCreate>>(body)?.request;
    debt_payments::debt_payment_create(store, &request.session_id, &request.input, backup_warning)
}

pub fn customer_payment_create(
    store: &Store,
    body: Value,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<CustomerPaymentCreated> {
    *backup_warning = None;
    let request = dto::decode::<AuthEnvelope<CustomerPaymentCreate>>(body)?.request;
    customer_payments::customer_payment_create(
        store,
        &request.session_id,
        &request.input,
        backup_warning,
    )
}

pub fn debts_outstanding(store: &Store, body: Value) -> Result<Vec<Outstanding>> {
    let request = dto::decode::<AuthEnvelope<Empty>>(body)?.request;
    debts::debts_outstanding(store, &request.session_id, &request.input)
}

pub fn customer_ledger(store: &Store, body: Value) -> Result<CustomerLedger> {
    let request = dto::decode::<AuthEnvelope<Customer>>(body)?.request;
    debts::customer_ledger(store, &request.session_id, &request.input)
}

pub fn debt_statement(store: &Store, body: Value) -> Result<Receipt> {
    let request = dto::decode::<AuthEnvelope<Customer>>(body)?.request;
    debt_statement::debt_statement(store, &request.session_id, &request.input)
}
