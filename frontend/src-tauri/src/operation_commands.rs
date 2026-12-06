#![cfg(windows)]

use serde_json::Value;

use std::path::PathBuf;
use uuid::Uuid;

use crate::{
    dto::{self, AuthEnvelope, Empty, OperationLookup, PendingOperationsSave, Reference},
    error::{ApiError, Result},
    operations,
    state::{Gate, Store},
};

pub fn operation_lookup(store: &Store, body: Value) -> Result<OperationLookup> {
    let request = dto::decode::<AuthEnvelope<Reference>>(body)?.request;
    operations::lookup(store, &request.session_id, &request.input)
}

/// Bigger than any real list of unconfirmed requests.
const PENDING_LIMIT: usize = 1024 * 1024;

/// One file per dataset and person, outside the shop database, so a restore never rolls it back.
fn pending_file(store: &Store, session_id: &str) -> Result<PathBuf> {
    let generation = store.generation(session_id)?;
    let actor = store.authorize(&generation, Gate::Staff)?;
    let epoch = Uuid::parse_str(&generation.dataset_epoch).map_err(|_| ApiError::internal())?;
    Ok(store
        .paths
        .root
        .join("pending-requests")
        .join(format!("{epoch}-{}.json", actor.id.value())))
}

/// The requests this person sent whose outcome is still unknown, as the window saved them.
pub fn pending_operations_load(store: &Store, body: Value) -> Result<Option<String>> {
    let request = dto::decode::<AuthEnvelope<Empty>>(body)?.request;
    let path = pending_file(store, &request.session_id)?;
    Ok(crate::local_storage::read(&path, PENDING_LIMIT as u64)?.filter(|text| !text.is_empty()))
}

/// Replace the saved list. Returns only after the file is flushed to disk, so the window may
/// send a request once this answers.
pub fn pending_operations_save(store: &Store, body: Value) -> Result<()> {
    let request = dto::decode::<AuthEnvelope<PendingOperationsSave>>(body)?.request;
    let value = request.input.value.unwrap_or_default();
    if value.len() > PENDING_LIMIT {
        return Err(ApiError::validation(
            "value",
            "The pending list is too large.",
        ));
    }
    let path = pending_file(store, &request.session_id)?;
    std::fs::create_dir_all(path.parent().ok_or_else(ApiError::internal)?)?;
    crate::local_storage::write(&path, &value)
}
