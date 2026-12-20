//! Register operations. Callers hold Store exclusion throughout.
#![cfg(windows)]

use rusqlite::{
    OptionalExtension, Row, Transaction, TransactionBehavior, params, params_from_iter,
};
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    daily_backup::{self, CopyKind, Pruning, PruningWarnings},
    db::Paths,
    dto::{
        CashKind, CashMovementCreate, CashMovementCreated, Id, MAX_SAFE_ID, MovementFilter,
        MovementKind, OperationResult, PosUser, Receipt, RegisterClose, RegisterClosed,
        RegisterCountFix, RegisterCountFixed, RegisterCurrent, RegisterMovement, RegisterOpen,
        RegisterOpened, RegisterSession, RegisterStatus, RegisterSummary,
    },
    error::{ApiError, Result},
    failure_log,
    money::{MAX_CENTS, Money, format_cents},
    operations::{self, CASH_MOVEMENT_CREATE, REGISTER_OPEN},
    printing::{
        RECEIPT_WIDTH, receipt_centered, receipt_minute, receipt_row, receipt_title,
        receipt_typed_lines,
    },
    settings,
    state::{Gate, Store},
    time::UtcMicros,
};

// Every condition and ordering added to this select must name its columns with the `s.` prefix:
// the users table has `id` too.
const SESSION_SELECT: &str = "SELECT s.id, s.status, s.opened_at, s.closed_at,
    s.opening_float_cents, s.closing_count_cents, s.expected_total_cents, s.difference_cents,
    s.opened_by, s.closed_by, s.opening_note, s.closing_note,
    opener.username, closer.username, s.opening_difference_cents
    FROM register_sessions s
    LEFT JOIN users opener ON opener.id = s.opened_by
    LEFT JOIN users closer ON closer.id = s.closed_by";
// Every condition and ordering added to this select must name its columns with the `m.` prefix:
// the sales table has `id` and `occurred_at` too. The last column is the receipt number of the
// movement's sale, which is not its row number after a restore.
const MOVEMENT_SELECT: &str = "SELECT m.id, m.session_id, m.kind, m.amount_cents, m.reason,
    m.sale_id, m.sale_payment_id, m.debt_payment_id, m.method, m.created_by, m.occurred_at,
    sale.order_number
    FROM register_movements m
    LEFT JOIN sales sale ON sale.id = m.sale_id";

#[derive(Serialize)]
#[serde(untagged)]
pub enum RegisterBackupWarning {
    Failed { code: &'static str },
    Secondary { secondary_code: &'static str },
    Pruning(PruningWarnings),
}

#[derive(Serialize)]
struct OpenRequest<'a> {
    actor_id: Id,
    opening_float: Money,
    note: &'a str,
}

fn open_request_json(actor_id: Id, opening_float: Money, note: &str) -> Result<String> {
    serde_json::to_string(&OpenRequest {
        actor_id,
        opening_float,
        note,
    })
    .map_err(|_| ApiError::internal())
}

fn check_open_text(reference: &str, note: &str) -> Result<()> {
    validate_reference(reference)?;
    if note.chars().take(4001).count() > 4000 {
        return Err(ApiError::validation("note", "Use at most 4000 characters."));
    }
    Ok(())
}

/// The request text `operations` compares when a reference is seen again.
pub(crate) fn canonical_open(input: &RegisterOpen, actor: Id) -> Result<String> {
    let note = input.note.trim();
    check_open_text(&input.client_reference, note)?;
    open_request_json(actor, input.opening_float, note)
}

/// The caller can dispatch the redacted warning after releasing Store exclusion.
pub fn open(
    store: &Store,
    session_id: &str,
    input: &RegisterOpen,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<RegisterOpened> {
    *backup_warning = None;
    let reference = input.client_reference.as_str();
    let note = input.note.trim();
    let (preflight, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        Gate::Staff,
    )?;
    check_open_text(reference, note)?;
    let (_, replay) = check_open(&preflight, &actor, reference, input.opening_float, note)?;
    preflight.commit()?;
    if let Some(replay) = replay {
        return Ok(replay);
    }

    *backup_warning = daily_backup_warning(store)?;

    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Immediate,
        Gate::Staff,
    )?;
    let (request_json, replay) =
        check_open(&transaction, &actor, reference, input.opening_float, note)?;
    if let Some(replay) = replay {
        transaction.commit()?;
        return Ok(replay);
    }

    let now = UtcMicros::now();
    let previous_count = last_counted_total(&transaction)?;
    let opening_difference =
        previous_count.map(|count| input.opening_float.cents() - count.cents());
    let id: i64 = transaction.query_row(
        "INSERT INTO register_sessions(status, opened_at, opening_float_cents, opened_by, opening_note,
             opening_difference_cents)
         VALUES('open', ?1, ?2, ?3, ?4, ?5) RETURNING id",
        params![now.value(), input.opening_float.cents(), actor.id.value(), note, opening_difference],
        |row| row.get(0),
    )?;
    let session = session_by_id(&transaction, id)?.ok_or_else(storage_error)?;
    let details = json!({
        "opening_float": input.opening_float,
        "last_counted_total": previous_count,
        "opening_difference": session.opening_difference,
    })
    .to_string();
    if transaction.execute(
        "INSERT INTO audit_log(user_id, action, entity_type, entity_id, occurred_at, details_json)
         VALUES(?1, 'create', 'register_session', ?2, ?3, ?4)",
        params![actor.id.value(), id, now.value(), details],
    )? != 1
    {
        return Err(storage_error());
    }
    let result = RegisterOpened {
        session,
        duplicate: false,
    };
    operations::save(
        &transaction,
        REGISTER_OPEN,
        reference,
        actor.id,
        &request_json,
        &result,
        now,
    )?;
    transaction.commit()?;
    Ok(result)
}

/// The drawer reasons the app writes by itself (not typed by a person).
#[derive(Clone, Copy)]
pub(crate) enum ReasonKind {
    /// Cash given back when a sale is cancelled. The argument is the order number.
    CancelRefund,
    ReturnRefund,
    /// Cash received on a debt. The argument is the customer's name.
    DebtCollection,
}

/// The reason text in the shop's language: "en" is English, anything else is Arabic.
pub(crate) fn system_reason(
    kind: ReasonKind,
    language: &str,
    arg: impl std::fmt::Display,
) -> String {
    match (kind, language) {
        (ReasonKind::CancelRefund, "en") => format!("Cancelled sale #{arg}"),
        (ReasonKind::CancelRefund, _) => format!("إلغاء البيع #{arg}"),
        (ReasonKind::ReturnRefund, "en") => format!("Returned items from sale #{arg}"),
        (ReasonKind::ReturnRefund, _) => format!("مرتجع من البيع #{arg}"),
        (ReasonKind::DebtCollection, "en") => format!("Debt collection: {arg}"),
        (ReasonKind::DebtCollection, _) => format!("تحصيل دين: {arg}"),
    }
}

/// The shop's language setting ("ar" or "en"), read inside the transaction that writes the
/// movement. A missing setting means the default shop language, Arabic.
pub(crate) fn shop_language(transaction: &Transaction<'_>) -> Result<String> {
    Ok(settings::saved_language(transaction)?.unwrap_or_else(|| "ar".into()))
}

pub(crate) fn validate_reference(reference: &str) -> Result<()> {
    if Uuid::parse_str(reference).is_ok_and(|id| {
        id.get_version_num() == 4
            && id.get_variant() == uuid::Variant::RFC4122
            && id.to_string() == reference
    }) {
        return Ok(());
    }
    Err(ApiError::validation(
        "client_reference",
        "Use a canonical UUID v4.",
    ))
}

pub(crate) fn daily_backup_warning(store: &Store) -> Result<Option<RegisterBackupWarning>> {
    backup_warning(store, false)
}

const DAILY_COPY_RETRY_WAIT_MICROS: i64 = 10 * 60 * 1_000_000;

fn daily_copy_waits(store: &Store, now: UtcMicros) -> bool {
    store.daily_backup_failed_at.get().is_some_and(|failed_at| {
        failed_at <= now && now.value() - failed_at.value() < DAILY_COPY_RETRY_WAIT_MICROS
    })
}

fn backup_warning(store: &Store, after_close: bool) -> Result<Option<RegisterBackupWarning>> {
    let database = store.database.as_ref().ok_or_else(storage_error)?;
    let now = UtcMicros::now();
    if !after_close && daily_copy_waits(store, now) {
        return Ok(None);
    }
    let copy = daily_backup::write_copy(
        database,
        &store.paths,
        now,
        if after_close {
            CopyKind::ShiftClose
        } else {
            CopyKind::Daily
        },
        Pruning::Background(store.backup_events.as_ref()),
    );
    let Err(error) = copy else {
        if !after_close {
            store.daily_backup_failed_at.set(None);
        }
        return Ok(None);
    };
    failure_log::record(
        &store.paths,
        now,
        "daily_backup_failed",
        error.code,
        error.message,
    );
    let warning = RegisterBackupWarning::Failed { code: error.code };
    if after_close {
        return Ok(Some(warning));
    }
    store.daily_backup_failed_at.set(Some(now));
    if let Some(events) = &store.backup_events {
        events(&warning);
    }
    Ok(None)
}

fn check_open(
    transaction: &Transaction<'_>,
    actor: &PosUser,
    reference: &str,
    opening_float: Money,
    note: &str,
) -> Result<(String, Option<RegisterOpened>)> {
    let request_json = open_request_json(actor.id, opening_float, note)?;
    let replay = operations::retry(transaction, actor, REGISTER_OPEN, reference, &request_json)?;
    if let Some(saved) = replay {
        let OperationResult::Register(mut replay) = saved else {
            return Err(storage_error());
        };
        let session = &replay.session;
        if replay.duplicate
            || !matches!(session.status, RegisterStatus::Open)
            || session.opened_by != Some(actor.id)
            || session.opening_float != opening_float
            || session.opening_note != note
            || session.closed_at.is_some()
            || session.closed_by.is_some()
            || session.closing_count.is_some()
            || session.expected_total.is_some()
            || session.difference.is_some()
            || !session.closing_note.is_empty()
        {
            return Err(storage_error());
        }
        replay.duplicate = true;
        return Ok((request_json, Some(replay)));
    }
    if open_exists(transaction)? {
        return Err(ApiError::new(
            "register_already_open",
            "A cash session is already open.",
        ));
    }
    Ok((request_json, None))
}

fn open_exists(transaction: &Transaction<'_>) -> Result<bool> {
    Ok(transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM register_sessions WHERE status = 'open')",
        [],
        |row| row.get(0),
    )?)
}

/// The caller can dispatch the redacted warning after releasing Store exclusion.
pub fn close(
    store: &Store,
    session_id: &str,
    input: &RegisterClose,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<RegisterClosed> {
    *backup_warning = None;
    let id = input.id.value();
    let note = input.note.trim();
    let counted = input.counted_total;
    let (preflight, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let target = check_close(&preflight, id, counted, note)?;
    preflight.commit()?;
    if let CloseTarget::Replay(replay) = target {
        return Ok(replay);
    }

    *backup_warning = daily_backup_warning(store)?;
    let (transaction, actor) =
        store.authorized_transaction(session_id, TransactionBehavior::Immediate, Gate::Staff)?;
    let session = match check_close(&transaction, id, counted, note)? {
        CloseTarget::Open(session) => session,
        CloseTarget::Replay(replay) => {
            transaction.commit()?;
            return Ok(replay);
        }
    };

    let totals = movement_totals(&transaction, session.id)?;
    let opening = session.opening_float;
    let expected = close_cents("expected", totals.expected(opening)?)?;
    let difference = close_cents(
        "difference",
        i128::from(counted.cents()) - i128::from(expected),
    )?;
    let now = UtcMicros::now();
    let closed_at = close_time(&transaction, &session, now)?;
    if transaction.execute(
        "UPDATE register_sessions
         SET status='closed', expected_total_cents=?1, closing_count_cents=?2,
             difference_cents=?3, closed_at=?4, closed_by=?5, closing_note=?6
         WHERE id=?7 AND status='open'",
        params![
            expected,
            counted.cents(),
            difference,
            closed_at.value(),
            actor.value(),
            note,
            id
        ],
    )? != 1
    {
        return Err(storage_error());
    }
    let details = json!({
        "opening": opening,
        "expected": format_cents(i128::from(expected)),
        "counted": counted,
        "difference": format_cents(i128::from(difference)),
    })
    .to_string();
    if transaction.execute(
        "INSERT INTO audit_log(user_id, action, entity_type, entity_id, occurred_at, details_json)
         VALUES(?1, 'update', 'register_session', ?2, ?3, ?4)",
        params![actor.value(), id, now.value(), details],
    )? != 1
    {
        return Err(storage_error());
    }

    let session = session_by_id(&transaction, id)?.ok_or_else(storage_error)?;
    let summary = totals.summary(&session)?;
    transaction.commit()?;
    *backup_warning = backup_warning_after_close(store).or(backup_warning.take());
    Ok(RegisterClosed {
        session,
        summary,
        duplicate: false,
    })
}

/// When a shift ends: now, but never before the shift began or before the last cash saved in it.
/// The PC clock can be moved back while a shift is open, and an earlier close would show a shift
/// that ends before it began or before its own last cash. (The shift's report does not read this
/// time: it holds the rows linked to the shift.) A replayed close does not come here: it returns
/// the time saved the first time.
fn close_time(
    transaction: &Transaction<'_>,
    session: &RegisterSession,
    now: UtcMicros,
) -> Result<UtcMicros> {
    let latest: Option<i64> = transaction.query_row(
        "SELECT MAX(occurred_at) FROM register_movements WHERE session_id = ?1",
        [session.id.value()],
        |row| row.get(0),
    )?;
    let latest = latest
        .map(UtcMicros::new)
        .transpose()
        .map_err(|_| storage_error())?;
    Ok(now.max(session.opened_at).max(latest.unwrap_or(session.opened_at)))
}

fn backup_warning_after_close(store: &Store) -> Option<RegisterBackupWarning> {
    backup_warning(store, true).ok().flatten()
}

enum CloseTarget {
    Open(RegisterSession),
    Replay(RegisterClosed),
}

fn check_close(
    transaction: &Transaction<'_>,
    id: i64,
    counted: Money,
    note: &str,
) -> Result<CloseTarget> {
    let session = session_by_id(transaction, id)?
        .ok_or_else(|| ApiError::new("not_found", "Cash session was not found."))?;
    if matches!(session.status, RegisterStatus::Closed) {
        if session.closing_count != Some(counted) || session.closing_note.trim() != note {
            return Err(ApiError::new(
                "register_closed",
                "The cash session is closed.",
            ));
        }
        let summary = movement_totals(transaction, session.id)?.summary(&session)?;
        return Ok(CloseTarget::Replay(RegisterClosed {
            session,
            summary,
            duplicate: true,
        }));
    }
    if note.chars().take(4001).count() > 4000 {
        return Err(ApiError::validation("note", "Use at most 4000 characters."));
    }
    Ok(CloseTarget::Open(session))
}

fn close_cents(field: &str, cents: i128) -> Result<i64> {
    i64::try_from(cents)
        .ok()
        .filter(|cents| (-MAX_CENTS..=MAX_CENTS).contains(cents))
        .ok_or_else(|| ApiError::validation(field, "Amount is out of range."))
}

fn validate_reason(reason: &str) -> Result<&str> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(ApiError::validation("reason", "Enter a reason."));
    }
    if reason.chars().take(4001).count() > 4000 {
        return Err(ApiError::validation(
            "reason",
            "Use at most 4000 characters.",
        ));
    }
    Ok(reason)
}

pub fn count_fix(
    store: &Store,
    session_id: &str,
    input: &RegisterCountFix,
) -> Result<RegisterCountFixed> {
    let (transaction, actor) = store.authorized_write_with_actor(session_id, Gate::Admin)?;
    let id = input.id.value();
    let session = session_by_id(&transaction, id)?
        .ok_or_else(|| ApiError::new("not_found", "Cash session was not found."))?;
    if matches!(session.status, RegisterStatus::Open) {
        return Err(ApiError::validation(
            "id",
            "Only a closed drawer's count can be fixed.",
        ));
    }
    let reason = validate_reason(&input.reason)?;
    let counted = input.counted_total;
    if session.closing_count == Some(counted) {
        return Ok(RegisterCountFixed {
            session,
            duplicate: true,
        });
    }

    let expected: i64 = transaction
        .query_row(
            "SELECT expected_total_cents FROM register_sessions WHERE id = ?1",
            [id],
            |row| row.get::<_, Option<i64>>(0),
        )?
        .ok_or_else(storage_error)?;
    let difference = close_cents(
        "difference",
        i128::from(counted.cents()) - i128::from(expected),
    )?;
    if transaction.execute(
        "UPDATE register_sessions
         SET closing_count_cents=?1, difference_cents=?2
         WHERE id=?3 AND status='closed'",
        params![counted.cents(), difference, id],
    )? != 1
    {
        return Err(storage_error());
    }

    let mut details = serde_json::Map::new();
    details.insert("count_fix".into(), json!(true));
    details.insert("counted_before".into(), json!(session.closing_count));
    details.insert("counted".into(), json!(counted));
    details.insert("difference_before".into(), json!(session.difference));
    details.insert("difference".into(), json!(format_cents(i128::from(difference))));
    details.insert("reason".into(), json!(reason));

    let next: Option<(i64, i64, Option<i64>)> = transaction
        .query_row(
            "SELECT id, opening_float_cents, opening_difference_cents
             FROM register_sessions WHERE id > ?1 ORDER BY id LIMIT 1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    if let Some((next_id, next_float, Some(old_opening_diff))) = next {
        let new_opening_diff = close_cents(
            "opening_difference",
            i128::from(next_float) - i128::from(counted.cents()),
        )?;
        if new_opening_diff != old_opening_diff {
            if transaction.execute(
                "UPDATE register_sessions SET opening_difference_cents=?1 WHERE id=?2",
                params![new_opening_diff, next_id],
            )? != 1
            {
                return Err(storage_error());
            }
            details.insert("next_session".into(), json!(next_id));
            details.insert(
                "next_opening_difference_before".into(),
                json!(format_cents(i128::from(old_opening_diff))),
            );
            details.insert(
                "next_opening_difference".into(),
                json!(format_cents(i128::from(new_opening_diff))),
            );
        }
    }

    let now = UtcMicros::now();
    if transaction.execute(
        "INSERT INTO audit_log(user_id, action, entity_type, entity_id, occurred_at, details_json)
         VALUES(?1, 'update', 'register_session', ?2, ?3, ?4)",
        params![
            actor.id.value(),
            id,
            now.value(),
            serde_json::Value::Object(details).to_string()
        ],
    )? != 1
    {
        return Err(storage_error());
    }

    let updated = session_by_id(&transaction, id)?.ok_or_else(storage_error)?;
    transaction.commit()?;
    Ok(RegisterCountFixed {
        session: updated,
        duplicate: false,
    })
}

#[derive(Serialize)]
struct CashMovementRequest<'a> {
    actor_id: Id,
    session: Id,
    kind: &'static str,
    amount: Money,
    reason: &'a str,
}

impl<'a> CashMovementRequest<'a> {
    fn normalize(input: &'a CashMovementCreate, actor_id: Id) -> Result<Self> {
        validate_reference(&input.client_reference)?;
        let amount = input.amount.positive()?;
        let reason = validate_reason(&input.reason)?;
        Ok(Self {
            actor_id,
            session: input.session,
            kind: match input.kind {
                CashKind::CashIn => "cash_in",
                CashKind::CashOut => "cash_out",
            },
            amount,
            reason,
        })
    }

    fn canonical_json(&self) -> Result<String> {
        serde_json::to_string(self).map_err(|_| ApiError::internal())
    }
}

/// The request text `operations` compares when a reference is seen again.
pub(crate) fn canonical_cash_movement(input: &CashMovementCreate, actor: Id) -> Result<String> {
    CashMovementRequest::normalize(input, actor)?.canonical_json()
}

/// The caller can dispatch the redacted warning after releasing Store exclusion.
pub fn cash_movement_create(
    store: &Store,
    session_id: &str,
    input: &CashMovementCreate,
    backup_warning: &mut Option<RegisterBackupWarning>,
) -> Result<CashMovementCreated> {
    *backup_warning = None;
    let (preflight, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        Gate::Staff,
    )?;
    let reference = input.client_reference.as_str();
    let mut request = CashMovementRequest::normalize(input, actor.id)?;
    let amount = request.amount;
    let (_, replay) = check_cash_movement(&preflight, &actor, reference, &request)?;
    preflight.commit()?;
    if let Some(replay) = replay {
        return Ok(replay);
    }

    *backup_warning = daily_backup_warning(store)?;
    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Immediate,
        Gate::Staff,
    )?;
    request.actor_id = actor.id;
    let (request_json, replay) = check_cash_movement(&transaction, &actor, reference, &request)?;
    if let Some(replay) = replay {
        transaction.commit()?;
        return Ok(replay);
    }

    if request.kind == "cash_in" {
        ensure_drawer_capacity(&transaction, request.session, amount.cents(), "amount")?;
    }
    let now = UtcMicros::now();
    let id: i64 = transaction.query_row(
        "INSERT INTO register_movements(
            session_id, kind, amount_cents, reason, method, created_by, occurred_at,
            sale_id, sale_payment_id, debt_payment_id)
         VALUES(?1, ?2, ?3, ?4, 'cash', ?5, ?6, NULL, NULL, NULL) RETURNING id",
        params![
            request.session.value(),
            request.kind,
            request.amount.cents(),
            request.reason,
            actor.id.value(),
            now.value()
        ],
        |row| row.get(0),
    )?;
    let movement =
        transaction.query_row(&format!("{MOVEMENT_SELECT} WHERE m.id = ?1"), [id], |row| {
            Ok(project_movement(row))
        })??;
    let details = json!({
        "kind": request.kind,
        "amount": request.amount,
        "session_id": request.session,
        "reason": request.reason,
    })
    .to_string();
    if transaction.execute(
        "INSERT INTO audit_log(user_id, action, entity_type, entity_id, occurred_at, details_json)
         VALUES(?1, 'create', 'register_movement', ?2, ?3, ?4)",
        params![actor.id.value(), id, now.value(), details],
    )? != 1
    {
        return Err(storage_error());
    }
    let result = CashMovementCreated {
        movement,
        duplicate: false,
    };
    operations::save(
        &transaction,
        CASH_MOVEMENT_CREATE,
        reference,
        actor.id,
        &request_json,
        &result,
        now,
    )?;
    transaction.commit()?;
    Ok(result)
}

fn check_cash_movement(
    transaction: &Transaction<'_>,
    actor: &PosUser,
    reference: &str,
    request: &CashMovementRequest<'_>,
) -> Result<(String, Option<CashMovementCreated>)> {
    // Only the owner takes cash out of the drawer. This comes before the replay and before the
    // "enough cash" check: a retry gets the same refusal, and a refusal never says what the drawer
    // holds, which a cashier counting blind must not learn.
    if request.kind == "cash_out" && !actor.is_admin {
        return Err(ApiError::new("forbidden", "Owner permission is required."));
    }
    let request_json = request.canonical_json()?;
    if let Some(saved) = operations::retry(
        transaction,
        actor,
        CASH_MOVEMENT_CREATE,
        reference,
        &request_json,
    )? {
        let OperationResult::Cash(mut replay) = saved else {
            return Err(storage_error());
        };
        let movement = &replay.movement;
        if replay.duplicate
            || movement.session != request.session
            || !matches!(
                (request.kind, movement.kind),
                ("cash_in", MovementKind::CashIn) | ("cash_out", MovementKind::CashOut)
            )
            || movement.amount != request.amount
            || movement.reason != request.reason
            || movement.created_by != Some(actor.id)
            || movement.method != "cash"
            || movement.sale.is_some()
            || movement.sale_payment.is_some()
            || movement.debt_payment.is_some()
        {
            return Err(storage_error());
        }
        replay.duplicate = true;
        return Ok((request_json, Some(replay)));
    }

    let status: Option<String> = transaction
        .query_row(
            "SELECT status FROM register_sessions WHERE id = ?1",
            [request.session.value()],
            |row| row.get(0),
        )
        .optional()?;
    match status.as_deref() {
        Some("open") => {
            if request.kind == "cash_out" {
                ensure_drawer_cash(transaction, request.session, request.amount)?;
            }
            Ok((request_json, None))
        }
        Some("closed") if open_exists(transaction)? => Err(ApiError::new(
            "register_closed",
            "The cash session is closed.",
        )),
        Some("closed") => Err(drawer_required()),
        None => Err(ApiError::new("not_found", "Cash session was not found.")),
        _ => Err(storage_error()),
    }
}

pub fn current(store: &Store, session_id: &str, blind: bool) -> Result<RegisterCurrent> {
    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        Gate::Staff,
    )?;
    let result = project(&transaction, blind || !actor.is_admin)?;
    transaction.commit()?;
    Ok(result)
}

/// A closed drawer whose saved expected total no longer matches its movements still prints the
/// saved total; the difference goes to the failure log.
pub fn receipt(store: &Store, session_id: &str, id: Id) -> Result<Receipt> {
    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        Gate::Staff,
    )?;
    let session = session_by_id(&transaction, id.value())
        .map_err(|_| storage_error())?
        .ok_or_else(|| ApiError::new("not_found", "Cash session was not found."))?;
    if matches!(session.status, RegisterStatus::Open) && !actor.is_admin {
        return Err(ApiError::new("forbidden", "Owner permission is required."));
    }
    let totals = movement_totals(&transaction, session.id).map_err(|_| storage_error())?;
    let recomputed = format_cents(totals.expected(session.opening_float)?);
    let expected = match session.status {
        RegisterStatus::Open => Some(recomputed.as_str()),
        RegisterStatus::Closed => session.expected_total.as_deref(),
    };
    if let (RegisterStatus::Closed, Some(saved)) = (&session.status, expected)
        && saved != recomputed
    {
        failure_log::record(
            &store.paths,
            UtcMicros::now(),
            "register_receipt",
            "closed_expected_mismatch",
            &format!(
                "session={} saved={saved} recomputed={recomputed}",
                session.id.value()
            ),
        );
    }
    let settings = receipt_settings(&transaction, &store.paths)?;
    let zone = settings::shop_clock(&transaction)?.zone;
    let receipt = Receipt {
        receipt: compose_receipt(
            &session,
            &totals,
            expected,
            settings.each_ref().map(String::as_str),
            zone,
        )?,
        width: RECEIPT_WIDTH as u32,
        printed: false,
    };
    transaction.commit().map_err(|_| storage_error())?;
    Ok(receipt)
}

/// One drawer session with its cash totals, for the close-out document. `None` when there is
/// no such session.
pub(crate) fn session_with_summary(
    transaction: &Transaction<'_>,
    id: Id,
) -> Result<Option<(RegisterSession, RegisterSummary)>> {
    let Some(session) = session_by_id(transaction, id.value())? else {
        return Ok(None);
    };
    let summary = movement_totals(transaction, session.id)?.summary(&session)?;
    Ok(Some((session, summary)))
}

/// Shop name, receipt header and footer. A missing or invalid one prints its default, and the
/// keys that did are written to the failure log.
pub(crate) fn receipt_settings(
    transaction: &Transaction<'_>,
    paths: &Paths,
) -> Result<[String; 3]> {
    let mut fallback_keys = Vec::new();
    let shop = receipt_setting(transaction, "shop_name", "صفقة", &mut fallback_keys)?;
    let header = receipt_setting(transaction, "receipt_header", "صفقة", &mut fallback_keys)?;
    let footer = receipt_setting(
        transaction,
        "receipt_footer",
        "شكراً لكم",
        &mut fallback_keys,
    )?;
    if !fallback_keys.is_empty() {
        failure_log::record(
            paths,
            UtcMicros::now(),
            "receipt_settings",
            "default_used",
            &fallback_keys.join(","),
        );
    }
    Ok([shop, header, footer])
}

/// The same three texts without writing to the failure log, for saving with a sale.
pub(crate) fn receipt_settings_quiet(transaction: &Transaction<'_>) -> Result<[String; 3]> {
    let mut ignored = Vec::new();
    Ok([
        receipt_setting(transaction, "shop_name", "صفقة", &mut ignored)?,
        receipt_setting(transaction, "receipt_header", "صفقة", &mut ignored)?,
        receipt_setting(transaction, "receipt_footer", "شكراً لكم", &mut ignored)?,
    ])
}

fn receipt_setting(
    transaction: &Transaction<'_>,
    key: &'static str,
    default: &'static str,
    fallback_keys: &mut Vec<&'static str>,
) -> Result<String> {
    let value: Option<String> = transaction
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()
        .map_err(|_| storage_error())?;
    if let Some(value) = value
        && let Ok(validated) = settings::validated_value(key, &value)
    {
        return Ok(validated);
    }
    fallback_keys.push(key);
    Ok(default.into())
}

fn compose_receipt(
    session: &RegisterSession,
    totals: &MovementTotals,
    expected: Option<&str>,
    [shop, header, footer]: [&str; 3],
    zone: chrono_tz::Tz,
) -> Result<String> {
    let mut text = String::new();
    receipt_title(&mut text, shop, header);
    receipt_centered(&mut text, "Z-REPORT");
    let separator = "=".repeat(RECEIPT_WIDTH) + "\n";
    let subsection = "-".repeat(RECEIPT_WIDTH) + "\n";
    text.push_str(&separator);

    let status = match session.status {
        RegisterStatus::Open => "open",
        RegisterStatus::Closed => "closed",
    };
    let actor = |id: Option<Id>| id.map_or_else(|| "-".into(), |id| id.value().to_string());
    let closed = session
        .closed_at
        .map(|at| receipt_minute(at, zone))
        .transpose()?;
    receipt_row(
        &mut text,
        "Session:",
        &format!("#{} ({status})", session.id.value()),
    );
    receipt_row(&mut text, "Opened:", &receipt_minute(session.opened_at, zone)?);
    let opener = actor(session.opened_by);
    receipt_row(
        &mut text,
        "Opened by:",
        session.opened_by_username.as_deref().unwrap_or(&opener),
    );
    let closer = actor(session.closed_by);
    receipt_row(
        &mut text,
        "Closed by:",
        session.closed_by_username.as_deref().unwrap_or(&closer),
    );
    receipt_row(&mut text, "Closed:", closed.as_deref().unwrap_or("-"));
    text.push_str(&subsection);

    receipt_row(&mut text, "Opening:", &session.opening_float.to_string());
    if let Some(difference) = &session.opening_difference {
        receipt_row(&mut text, "Opening difference:", difference);
    }
    receipt_row(
        &mut text,
        &format!("Cash sales ({}):", totals.sales_cash_count),
        &format_cents(totals.sales_cash_total),
    );
    receipt_row(
        &mut text,
        &format!("Debt collections ({}):", totals.debt_cash_count),
        &format_cents(totals.debt_cash_total),
    );
    receipt_row(&mut text, "Cash In:", &format_cents(totals.cash_in_total));
    receipt_row(&mut text, "Cash Out:", &format_cents(totals.cash_out_total));
    text.push_str(&subsection);
    receipt_row(&mut text, "Expected:", expected.unwrap_or("-"));
    let counted = session.closing_count.map(|count| count.to_string());
    receipt_row(&mut text, "Counted:", counted.as_deref().unwrap_or("-"));
    receipt_row(
        &mut text,
        "Difference:",
        session.difference.as_deref().unwrap_or("-"),
    );
    text.push_str(&separator);
    receipt_typed_lines(&mut text, footer);
    Ok(text)
}

// Newest first by shift number, not by the PC clock: shifts run one at a time, so the highest id is
// the latest shift whatever the clock said when it opened (see `last_counted_total`).
pub fn sessions(store: &Store, session_id: &str) -> Result<Vec<RegisterSession>> {
    let (transaction, _) =
        store.authorized_transaction(session_id, TransactionBehavior::Deferred, Gate::Staff)?;
    let mut sessions = Vec::new();
    {
        let mut statement = transaction.prepare(&format!("{SESSION_SELECT} ORDER BY s.id DESC"))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            sessions.push(project_session(row)?);
        }
    }
    transaction.commit()?;
    Ok(sessions)
}

pub fn movements(
    store: &Store,
    session_id: &str,
    filter: &MovementFilter,
) -> Result<Vec<RegisterMovement>> {
    let (transaction, actor) = store.authorized_transaction_with_actor(
        session_id,
        TransactionBehavior::Deferred,
        Gate::Staff,
    )?;
    let shift_id = filter.session.map(Id::value);
    let query = match (actor.is_admin, shift_id.is_some()) {
        (true, true) => {
            format!(
                "{MOVEMENT_SELECT} WHERE m.session_id = ?1 ORDER BY m.occurred_at DESC, m.id DESC"
            )
        }
        (true, false) => format!("{MOVEMENT_SELECT} ORDER BY m.occurred_at DESC, m.id DESC"),
        (false, true) => format!(
            "{MOVEMENT_SELECT} JOIN register_sessions s ON s.id = m.session_id \
             WHERE m.session_id = ?1 AND s.status = 'closed' \
             ORDER BY m.occurred_at DESC, m.id DESC"
        ),
        (false, false) => format!(
            "{MOVEMENT_SELECT} JOIN register_sessions s ON s.id = m.session_id \
             WHERE s.status = 'closed' \
             ORDER BY m.occurred_at DESC, m.id DESC"
        ),
    };
    let mut movements = Vec::new();
    {
        let mut statement = transaction.prepare(&query)?;
        let mut rows = statement.query(params_from_iter(shift_id))?;
        while let Some(row) = rows.next()? {
            movements.push(project_movement(row)?);
        }
    }
    transaction.commit()?;
    Ok(movements)
}

// The count of the shift before the next one. Shifts run one at a time, so the last closed shift is
// the one with the highest id, whatever the PC clock said when it closed.
fn last_counted_total(transaction: &Transaction<'_>) -> Result<Option<Money>> {
    let count: Option<i64> = transaction
        .query_row(
            "SELECT closing_count_cents FROM register_sessions
             WHERE status = 'closed' ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    count
        .map(Money::from_cents)
        .transpose()
        .map_err(|_| storage_error())
}

fn project(transaction: &Transaction<'_>, blind: bool) -> Result<RegisterCurrent> {
    let last_counted_total = last_counted_total(transaction)?;
    let mut statement = transaction.prepare(&format!("{SESSION_SELECT} WHERE s.status = ?1"))?;
    let mut rows = statement.query(["open"])?;
    let Some(row) = rows.next()? else {
        return Ok(RegisterCurrent {
            session: None,
            summary: None,
            last_counted_total,
        });
    };
    let session = project_session(row)?;
    let summary = if blind {
        None
    } else {
        Some(movement_totals(transaction, session.id)?.summary(&session)?)
    };
    Ok(RegisterCurrent {
        session: Some(session),
        summary,
        last_counted_total,
    })
}

fn session_by_id(transaction: &Transaction<'_>, id: i64) -> Result<Option<RegisterSession>> {
    transaction
        .query_row(&format!("{SESSION_SELECT} WHERE s.id = ?1"), [id], |row| {
            Ok(project_session(row))
        })
        .optional()?
        .transpose()
}

fn project_session(row: &Row<'_>) -> Result<RegisterSession> {
    let status = match row.get_ref(1)?.as_str().map_err(|_| storage_error())? {
        "open" => RegisterStatus::Open,
        "closed" => RegisterStatus::Closed,
        _ => return Err(storage_error()),
    };
    Ok(RegisterSession {
        id: Id::new(row.get(0)?).map_err(|_| storage_error())?,
        status,
        opened_at: UtcMicros::new(row.get(2)?).map_err(|_| storage_error())?,
        closed_at: row
            .get::<_, Option<i64>>(3)?
            .map(UtcMicros::new)
            .transpose()
            .map_err(|_| storage_error())?,
        opening_float: Money::from_cents(row.get(4)?).map_err(|_| storage_error())?,
        closing_count: row
            .get::<_, Option<i64>>(5)?
            .map(Money::from_cents)
            .transpose()
            .map_err(|_| storage_error())?,
        expected_total: row
            .get::<_, Option<i64>>(6)?
            .map(|cents| format_cents(i128::from(cents))),
        difference: row
            .get::<_, Option<i64>>(7)?
            .map(|cents| format_cents(i128::from(cents))),
        opened_by: optional_id(row, 8)?,
        opened_by_username: row.get(12)?,
        closed_by: optional_id(row, 9)?,
        closed_by_username: row.get(13)?,
        opening_difference: row
            .get::<_, Option<i64>>(14)?
            .map(|cents| format_cents(i128::from(cents))),
        opening_note: row.get(10)?,
        closing_note: row.get(11)?,
    })
}

fn project_movement(row: &Row<'_>) -> Result<RegisterMovement> {
    let kind = match row.get_ref(2)?.as_str().map_err(|_| storage_error())? {
        "sale" => MovementKind::Sale,
        "debt_payment" => MovementKind::DebtPayment,
        "cash_in" => MovementKind::CashIn,
        "cash_out" => MovementKind::CashOut,
        _ => return Err(storage_error()),
    };
    let sale = optional_id(row, 5)?;
    // A movement with a sale has that sale's receipt number; one with none has neither.
    let order_number = match (sale, row.get::<_, Option<i64>>(11)?) {
        (None, None) => None,
        (Some(_), Some(number)) if (1..=MAX_SAFE_ID).contains(&number) => Some(number as u64),
        _ => return Err(storage_error()),
    };
    Ok(RegisterMovement {
        id: Id::new(row.get(0)?).map_err(|_| storage_error())?,
        session: Id::new(row.get(1)?).map_err(|_| storage_error())?,
        kind,
        amount: Money::from_cents(row.get(3)?)
            .and_then(Money::positive)
            .map_err(|_| storage_error())?,
        reason: row.get(4)?,
        sale,
        order_number,
        sale_payment: optional_id(row, 6)?,
        debt_payment: optional_id(row, 7)?,
        method: row.get(8)?,
        created_by: optional_id(row, 9)?,
        occurred_at: UtcMicros::new(row.get(10)?).map_err(|_| storage_error())?,
    })
}

fn optional_id(row: &Row<'_>, column: usize) -> Result<Option<Id>> {
    row.get::<_, Option<i64>>(column)?
        .map(Id::new)
        .transpose()
        .map_err(|_| storage_error())
}

#[derive(Default)]
struct MovementTotals {
    sales_cash_total: i128,
    sales_cash_count: u64,
    debt_cash_total: i128,
    debt_cash_count: u64,
    cash_in_total: i128,
    cash_out_total: i128,
}

impl MovementTotals {
    fn expected(&self, opening: Money) -> Result<i128> {
        i128::from(opening.cents())
            .checked_add(self.sales_cash_total)
            .and_then(|total| total.checked_add(self.debt_cash_total))
            .and_then(|total| total.checked_add(self.cash_in_total))
            .and_then(|total| total.checked_sub(self.cash_out_total))
            .ok_or_else(storage_error)
    }

    fn summary(&self, session: &RegisterSession) -> Result<RegisterSummary> {
        let expected = match session.status {
            RegisterStatus::Open => format_cents(self.expected(session.opening_float)?),
            RegisterStatus::Closed if session.difference.is_some() => {
                session.expected_total.clone().ok_or_else(storage_error)?
            }
            RegisterStatus::Closed => return Err(storage_error()),
        };
        Ok(RegisterSummary {
            opening: session.opening_float.to_string(),
            sales_cash_total: format_cents(self.sales_cash_total),
            sales_cash_count: self.sales_cash_count,
            debt_cash_total: format_cents(self.debt_cash_total),
            debt_cash_count: self.debt_cash_count,
            cash_in_total: format_cents(self.cash_in_total),
            cash_out_total: format_cents(self.cash_out_total),
            expected,
            counted: session.closing_count.map(|count| count.to_string()),
            difference: session.difference.clone(),
        })
    }
}

fn drawer_required() -> ApiError {
    ApiError::new("register_required", "Open the drawer first.")
}

/// The shift that is open now, or none. A sale, return, cancel, debt payment, payment reversal or
/// hand-added debt saved now is linked to it (`shift_id` and its kin), and a shift's Sales Report
/// reads those links, so the PC clock does not decide which shift a row belongs to. Written with
/// the row, in the same transaction.
pub(crate) fn open_shift_id(transaction: &Transaction<'_>) -> Result<Option<Id>> {
    let id: Option<i64> = transaction
        .query_row(
            "SELECT id FROM register_sessions WHERE status = 'open'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    id.map(Id::new)
        .transpose()
        .map_err(|_| storage_error())
}

pub(crate) fn require_open_drawer(transaction: &Transaction<'_>) -> Result<Id> {
    open_shift_id(transaction)?.ok_or_else(drawer_required)
}

fn expected_cash(transaction: &Transaction<'_>, id: Id) -> Result<i128> {
    let session = session_by_id(transaction, id.value())?.ok_or_else(storage_error)?;
    movement_totals(transaction, session.id)?.expected(session.opening_float)
}

pub(crate) fn ensure_drawer_cash(
    transaction: &Transaction<'_>,
    id: Id,
    amount: Money,
) -> Result<()> {
    if i128::from(amount.cents()) > expected_cash(transaction, id)? {
        return Err(ApiError::new(
            "insufficient_drawer_cash",
            "The drawer does not have enough cash.",
        ));
    }
    Ok(())
}

pub(crate) fn ensure_drawer_capacity(
    transaction: &Transaction<'_>,
    session_id: Id,
    added_cents: i64,
    field: &str,
) -> Result<()> {
    let expected = expected_cash(transaction, session_id)?;
    if expected > i128::from(MAX_CENTS) - i128::from(added_cents) {
        return Err(ApiError::validation(
            field,
            "The cash drawer total would be out of range.",
        ));
    }
    Ok(())
}

/// Only cash rows are money in the drawer. The legacy import warning uses the same rule.
fn movement_totals(transaction: &Transaction<'_>, id: Id) -> Result<MovementTotals> {
    let mut statement = transaction.prepare(
        "SELECT kind, amount_cents FROM register_movements
         WHERE session_id = ?1 AND method = 'cash'",
    )?;
    let mut rows = statement.query([id.value()])?;
    let mut totals = MovementTotals::default();
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let amount_cents: i64 = row.get(1)?;
        let total = match kind.as_str() {
            "sale" => {
                totals.sales_cash_count += 1;
                &mut totals.sales_cash_total
            }
            "debt_payment" => {
                totals.debt_cash_count += 1;
                &mut totals.debt_cash_total
            }
            "cash_in" => &mut totals.cash_in_total,
            "cash_out" => &mut totals.cash_out_total,
            _ => return Err(storage_error()),
        };
        *total = total
            .checked_add(i128::from(amount_cents))
            .ok_or_else(storage_error)?;
    }

    Ok(totals)
}

fn storage_error() -> ApiError {
    ApiError::new("storage_error", "Storage is unavailable.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_session(closed_by: Option<Id>, closed_by_username: Option<&str>) -> RegisterSession {
        let at = UtcMicros::parse("2026-06-15T09:00:00.000000Z").unwrap();
        RegisterSession {
            id: Id::new(1).unwrap(),
            status: RegisterStatus::Closed,
            opened_at: at,
            closed_at: Some(at),
            opening_float: Money::ZERO,
            closing_count: Some(Money::ZERO),
            expected_total: Some("0.00".into()),
            difference: Some("0.00".into()),
            opened_by: Some(Id::new(1).unwrap()),
            opened_by_username: Some("owner".into()),
            closed_by,
            closed_by_username: closed_by_username.map(str::to_owned),
            opening_difference: None,
            opening_note: String::new(),
            closing_note: String::new(),
        }
    }

    fn row_value(text: &str, label: &str) -> String {
        text.lines()
            .find_map(|line| line.strip_prefix(label))
            .unwrap_or_else(|| panic!("missing {label} in:\n{text}"))
            .trim()
            .to_owned()
    }

    #[test]
    fn compose_receipt_prints_closer_username_then_id_then_dash() {
        let totals = MovementTotals::default();
        let headers = ["Test", "", ""];
        let zone = chrono_tz::Asia::Damascus;

        let named = compose_receipt(
            &sample_session(Some(Id::new(7).unwrap()), Some("sara")),
            &totals,
            Some("0.00"),
            headers,
            zone,
        )
        .unwrap();
        assert_eq!(row_value(&named, "Closed by:"), "sara");

        let by_id = compose_receipt(
            &sample_session(Some(Id::new(7).unwrap()), None),
            &totals,
            Some("0.00"),
            headers,
            zone,
        )
        .unwrap();
        assert_eq!(row_value(&by_id, "Closed by:"), "7");

        let missing = compose_receipt(
            &sample_session(None, None),
            &totals,
            Some("0.00"),
            headers,
            zone,
        )
        .unwrap();
        assert_eq!(row_value(&missing, "Closed by:"), "-");
    }
}
