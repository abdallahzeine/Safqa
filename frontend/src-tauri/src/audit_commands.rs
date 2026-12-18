//! Strict audit boundary. The caller holds Store through decoding and service work.
#![cfg(windows)]

use serde_json::Value;

use crate::{
    audit,
    dto::{self, AuditEntry, AuditFilter, AuthEnvelope, Page},
    error::Result,
    state::Store,
};

pub fn audit_list(store: &Store, body: Value) -> Result<Page<AuditEntry>> {
    let request = dto::decode::<AuthEnvelope<AuditFilter>>(body)?.request;
    audit::list(store, &request.session_id, &request.input)
}
