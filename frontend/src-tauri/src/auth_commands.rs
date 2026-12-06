//! Strict JSON boundaries shared by native callers and the Tauri adapters.
//! The caller holds Store throughout decoding and the accepted auth service.

use crate::{
    auth,
    dto::{self, AuthEnvelope, AuthSession, Empty, PublicEnvelope},
    error::Result,
    recovery,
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

pub fn auth_activity(store: &mut Store, body: Value) -> Result<()> {
    let request = dto::decode::<AuthEnvelope<Empty>>(body)?.request;
    auth::activity(store, &request.session_id)
}

pub fn auth_lock(store: &mut Store, body: Value) -> Result<()> {
    let request = dto::decode::<AuthEnvelope<Empty>>(body)?.request;
    auth::lock(store, &request.session_id)
}

pub fn auth_unlock(store: &mut Store, body: Value) -> Result<AuthSession> {
    let request = dto::decode::<AuthEnvelope<dto::OwnPassword>>(body)?.request;
    auth::unlock(store, &request.session_id, &request.input)
}

pub fn auth_recover(store: &mut Store, body: Value) -> Result<dto::Recovered> {
    let input = dto::decode::<PublicEnvelope<dto::Recover>>(body)?.input;
    recovery::recover(store, &input)
}

pub fn recovery_code_get(store: &mut Store, body: Value) -> Result<dto::RecoveryCodeStatus> {
    let request = dto::decode::<AuthEnvelope<Empty>>(body)?.request;
    recovery::status(store, &request.session_id)
}

pub fn recovery_code_create(store: &mut Store, body: Value) -> Result<dto::RecoveryCodeCreated> {
    let request = dto::decode::<AuthEnvelope<dto::OwnPassword>>(body)?.request;
    recovery::create(store, &request.session_id, &request.input)
}
