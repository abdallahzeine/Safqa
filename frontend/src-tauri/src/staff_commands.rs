//! Strict staff command boundaries; callers hold Store through decoding and service work.
#![cfg(windows)]

use crate::{
    dto::{self, AuthEnvelope, CreateUser, Empty, PosUser, UpdateUser},
    error::Result,
    staff,
    state::Store,
};
use serde_json::Value;

pub fn users_list(store: &Store, body: Value) -> Result<Vec<PosUser>> {
    let request = dto::decode::<AuthEnvelope<Empty>>(body)?.request;
    staff::list(store, &request.session_id)
}

pub fn user_create(store: &mut Store, body: Value) -> Result<PosUser> {
    let request = dto::decode::<AuthEnvelope<CreateUser>>(body)?.request;
    staff::create(store, &request.session_id, &request.input)
}

pub fn user_update(store: &mut Store, body: Value) -> Result<PosUser> {
    let request = dto::decode::<AuthEnvelope<UpdateUser>>(body)?.request;
    staff::update(store, &request.session_id, &request.input)
}
