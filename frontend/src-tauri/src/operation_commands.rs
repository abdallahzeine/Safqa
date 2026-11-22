#![cfg(windows)]

use serde_json::Value;

use crate::{
    dto::{self, AuthEnvelope, OperationLookup, Reference},
    error::Result,
    operations,
    state::Store,
};

pub fn operation_lookup(store: &Store, body: Value) -> Result<OperationLookup> {
    let request = dto::decode::<AuthEnvelope<Reference>>(body)?.request;
    operations::lookup(store, &request.session_id, &request.input)
}
