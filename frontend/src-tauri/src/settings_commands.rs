//! Strict settings boundaries. Callers hold Store through decoding and service work.
#![cfg(windows)]

use serde_json::Value;

use crate::{
    dto::{self, AuthEnvelope, Empty, Setting, SettingsSave},
    error::Result,
    settings,
    state::Store,
};

pub fn settings_get(store: &Store, body: Value) -> Result<Vec<Setting>> {
    let request = dto::decode::<AuthEnvelope<Empty>>(body)?.request;
    settings::get(store, &request.session_id)
}

pub fn settings_save(store: &Store, body: Value) -> Result<Vec<Setting>> {
    let request = dto::decode::<AuthEnvelope<SettingsSave>>(body)?.request;
    settings::save(store, &request.session_id, &request.input)
}
