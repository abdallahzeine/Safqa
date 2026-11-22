//! Strict JSON boundaries shared by native callers and the Tauri adapters.
//! The caller holds Store throughout decoding and the accepted auth service.

use crate::{
    auth,
    dto::{self, AuthEnvelope, AuthSession, Empty, PublicEnvelope},
    error::Result,
    state::Store,
};
use serde_json::Value;

pub fn auth_login(store: &mut Store, body: Value) -> Result<AuthSession> {
    let input = dto::decode::<PublicEnvelope<dto::Login>>(body)?.input;
    auth::login(store, &input)
}

pub fn auth_me(store: &mut Store, body: Value) -> Result<AuthSession> {
    let _input = dto::decode::<PublicEnvelope<Empty>>(body)?.input;
    auth::me(store)
}

pub fn auth_logout(store: &mut Store, body: Value) -> Result<()> {
    let request = dto::decode::<AuthEnvelope<Empty>>(body)?.request;
    auth::logout(store, &request.session_id)
}

pub fn auth_change_password(store: &mut Store, body: Value) -> Result<AuthSession> {
    let request = dto::decode::<AuthEnvelope<dto::ChangePassword>>(body)?.request;
    auth::change_password(store, &request.session_id, &request.input)
}

pub fn auth_reset_password(store: &mut Store, body: Value) -> Result<dto::PasswordReset> {
    let request = dto::decode::<AuthEnvelope<dto::ResetPassword>>(body)?.request;
    auth::reset_password(store, &request.session_id, &request.input)
}
