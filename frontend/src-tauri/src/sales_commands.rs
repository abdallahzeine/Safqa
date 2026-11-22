//! Strict sales command boundary.
#![cfg(windows)]

use crate::{
    checkout,
    dto::{self, AuthEnvelope, Sale, SaleCreate, SaleCreated, SaleFilter},
    error::Result,
    register::RegisterBackupWarning,
    sales,
    state::Store,
    time::UtcMicros,
};
use serde_json::Value;

pub fn sales_list(store: &Store, body: Value) -> Result<Vec<Sale>> {
    let request = dto::decode::<AuthEnvelope<SaleFilter>>(body)?.request;
    sales::sales_list(store, &request.session_id, &request.input, UtcMicros::now())
}

pub fn sale_create(
    store: &Store,
    body: Value,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<SaleCreated> {
    *backup_warning = None;
    let request = dto::decode::<AuthEnvelope<SaleCreate>>(body)?.request;
    checkout::sale_create(store, &request.session_id, &request.input, backup_warning)
}

pub fn sale_cancel(
    store: &Store,
    body: Value,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<crate::dto::SaleCancelled> {
    *backup_warning = None;
    let request = dto::decode::<AuthEnvelope<crate::dto::ById>>(body)?.request;
    crate::cancellation::sale_cancel(store, &request.session_id, &request.input, backup_warning)
}
