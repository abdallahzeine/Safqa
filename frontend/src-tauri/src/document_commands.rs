//! Strict document command boundary.
#![cfg(windows)]

use serde_json::Value;

use crate::{
    document_read,
    documents::Doc,
    dto::{self, AuthEnvelope, DocumentGet},
    error::Result,
    state::Store,
    time::UtcMicros,
};

pub fn document_get(store: &Store, body: Value) -> Result<Doc> {
    let request = dto::decode::<AuthEnvelope<DocumentGet>>(body)?.request;
    document_read::document_get(store, &request.session_id, &request.input, UtcMicros::now())
}
