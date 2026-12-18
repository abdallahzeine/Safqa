//! Strict register boundary. The caller holds Store through decoding and service work.
#![cfg(windows)]

use serde_json::Value;

use crate::{
    dto::{
        self, AuthEnvelope, ById, CashMovementCreate, CashMovementCreated, Empty, MovementFilter,
        Receipt, RegisterClose, RegisterClosed, RegisterCountFix, RegisterCountFixed,
        RegisterCurrent, RegisterCurrentInput, RegisterMovement, RegisterOpen, RegisterOpened,
        RegisterSession,
    },
    error::Result,
    register::{self, RegisterBackupWarning},
    state::Store,
};

pub fn register_current(store: &Store, body: Value) -> Result<RegisterCurrent> {
    let request = dto::decode::<AuthEnvelope<RegisterCurrentInput>>(body)?.request;
    register::current(store, &request.session_id, request.input.blind)
}

pub fn register_sessions(store: &Store, body: Value) -> Result<Vec<RegisterSession>> {
    let request = dto::decode::<AuthEnvelope<Empty>>(body)?.request;
    register::sessions(store, &request.session_id)
}

pub fn register_movements(store: &Store, body: Value) -> Result<Vec<RegisterMovement>> {
    let request = dto::decode::<AuthEnvelope<MovementFilter>>(body)?.request;
    register::movements(store, &request.session_id, &request.input)
}

pub fn register_open(
    store: &Store,
    body: Value,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<RegisterOpened> {
    *backup_warning = None;
    let request = dto::decode::<AuthEnvelope<RegisterOpen>>(body)?.request;
    register::open(store, &request.session_id, &request.input, backup_warning)
}

pub fn register_close(
    store: &Store,
    body: Value,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<RegisterClosed> {
    *backup_warning = None;
    let request = dto::decode::<AuthEnvelope<RegisterClose>>(body)?.request;
    register::close(store, &request.session_id, &request.input, backup_warning)
}

pub fn register_count_fix(store: &Store, body: Value) -> Result<RegisterCountFixed> {
    let request = dto::decode::<AuthEnvelope<RegisterCountFix>>(body)?.request;
    register::count_fix(store, &request.session_id, &request.input)
}

pub fn cash_movement_create(
    store: &Store,
    body: Value,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<CashMovementCreated> {
    *backup_warning = None;
    let request = dto::decode::<AuthEnvelope<CashMovementCreate>>(body)?.request;
    register::cash_movement_create(store, &request.session_id, &request.input, backup_warning)
}

pub fn register_receipt(store: &Store, body: Value) -> Result<Receipt> {
    let request = dto::decode::<AuthEnvelope<ById>>(body)?.request;
    register::receipt(store, &request.session_id, request.input.id)
}
