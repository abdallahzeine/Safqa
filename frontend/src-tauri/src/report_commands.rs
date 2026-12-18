//! Strict reporting command boundary.
#![cfg(windows)]

use crate::{
    dto::{self, AuthEnvelope, Page, PaymentsFilter, ReportInput, SalesReport, UnifiedPayment},
    error::Result,
    reports,
    state::Store,
    time::UtcMicros,
};
use serde_json::Value;

pub fn payments_history(store: &Store, body: Value) -> Result<Page<UnifiedPayment>> {
    let request = dto::decode::<AuthEnvelope<PaymentsFilter>>(body)?.request;
    reports::payments_history(store, &request.session_id, &request.input, UtcMicros::now())
}

pub fn sales_report(store: &Store, body: Value) -> Result<SalesReport> {
    let request = dto::decode::<AuthEnvelope<ReportInput>>(body)?.request;
    reports::sales_report(store, &request.session_id, &request.input, UtcMicros::now())
}
