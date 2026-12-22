//! Blocking internal authentication services. Callers hold the Store exclusion;
//! desktop adapters must later schedule these through AppState::blocking.

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use uuid::Uuid;

use crate::{
    dto::{
        AuthSession, ChangePassword, Id, Login, OwnPassword, PasswordReset, PosUser, ResetPassword,
        Role,
    },
    error::{ApiError, Result},
    password,
    state::{Gate, Mode, Session, Store},
    time::UtcMicros,
};

const FREE_TRIES: i64 = 5;
const FIRST_WAIT_MICROS: i64 = 30 * 1_000_000;
const LONGEST_WAIT_MICROS: i64 = 15 * 60 * 1_000_000;

/// A name as it is saved and looked up: no spaces at the ends, and one space between words.
/// Only the ordinary space counts; `setup::validated_username` refuses the other kinds.
pub(crate) fn normalized_username(username: &str) -> String {
    let words: Vec<&str> = username
        .split(' ')
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ")
}

fn invalid_credentials() -> ApiError {
    ApiError::new("invalid_credentials", "Invalid username or password.")
}

fn password_wait(retry_at: i64, now: i64) -> ApiError {
    let mut error = ApiError::new(
        "too_many_attempts",
        "Too many wrong passwords. Wait before trying again.",
    );
    let seconds = (retry_at.saturating_sub(now).saturating_add(999_999) / 1_000_000).max(1);
    error.details = Some(serde_json::json!({ "retry_after_seconds": seconds }));
    error
}

/// This user's wrong-password record: `None` without one, else its `retry_at`.
fn password_attempt(connection: &Connection, user_id: i64) -> Result<Option<Option<i64>>> {
    Ok(connection
        .query_row(
            "SELECT retry_at FROM password_attempts WHERE user_id=?1",
            [user_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// The wait error while the record's wait is still on, else `None`.
fn active_wait(attempt: Option<Option<i64>>) -> Option<ApiError> {
    let now = UtcMicros::now().value();
    match attempt {
        Some(Some(retry_at)) if retry_at > now => Some(password_wait(retry_at, now)),
        _ => None,
    }
}

/// Count one wrong password and log it, in one short write. `screen` says where it happened:
/// "login", "unlock", "change_password" or "recovery_code".
fn record_wrong_password(store: &Store, user_id: i64, screen: &str) -> Result<()> {
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
    if !database.connection.is_autocommit() {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    let transaction =
        Transaction::new_unchecked(&database.connection, TransactionBehavior::Immediate)?;
    count_wrong_password(&transaction, user_id, screen)?;
    transaction.commit()?;
    Ok(())
}

/// The signed-in user's current password, asked again inside a write that holds `transaction`
/// (change password, a new recovery code). It slows and logs wrong tries exactly as sign-in does:
/// while a wait is on the password is not even looked at, a wrong one is counted and logged and
/// then committed on its own, and a right one clears the count. Returns the transaction on
/// success. A refusal has already committed what it wrote, and nothing else is saved.
pub(crate) fn check_own_password<'a>(
    transaction: Transaction<'a>,
    user_id: i64,
    hash: &str,
    typed: &str,
    screen: &str,
) -> Result<Transaction<'a>> {
    if let Some(error) = active_wait(password_attempt(&transaction, user_id)?) {
        return Err(error);
    }
    if !password::verify_password(typed, hash).verified {
        count_wrong_password(&transaction, user_id, screen)?;
        transaction.commit()?;
        return Err(invalid_credentials());
    }
    clear_password_attempts(&transaction, user_id)?;
    Ok(transaction)
}

/// Add one wrong try to the user's count, start or double the wait, and write the activity-log
/// entry. The caller commits `transaction`.
fn count_wrong_password(transaction: &Transaction<'_>, user_id: i64, screen: &str) -> Result<()> {
    let failed: i64 = transaction
        .query_row(
            "SELECT failed_attempts FROM password_attempts WHERE user_id=?1",
            [user_id],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0)
        + 1;
    let now = UtcMicros::now().value();
    let wait = (failed >= FREE_TRIES).then(|| {
        let doublings = u32::try_from(failed - FREE_TRIES)
            .unwrap_or(u32::MAX)
            .min(10);
        (FIRST_WAIT_MICROS << doublings).min(LONGEST_WAIT_MICROS)
    });
    let retry_at = wait.map(|wait| now + wait);
    transaction.execute(
        "INSERT INTO password_attempts(user_id,failed_attempts,retry_at) VALUES(?1,?2,?3) \
         ON CONFLICT(user_id) DO UPDATE SET failed_attempts=excluded.failed_attempts, \
         retry_at=excluded.retry_at",
        params![user_id, failed, retry_at],
    )?;
    let mut details = serde_json::json!({"screen": screen, "failed_attempts": failed});
    if let Some(wait) = wait {
        details["wait_seconds"] = serde_json::json!(wait / 1_000_000);
    }
    transaction.execute(
        "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
         VALUES(NULL,'wrong_password','user',?1,?2,?3)",
        params![user_id, now, details.to_string()],
    )?;
    Ok(())
}

pub(crate) fn clear_password_attempts(
    transaction: &Transaction<'_>,
    user_id: i64,
) -> Result<()> {
    transaction.execute("DELETE FROM password_attempts WHERE user_id=?1", [user_id])?;
    Ok(())
}

fn clear_password_attempts_standalone(store: &Store, user_id: i64) -> Result<()> {
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
    if !database.connection.is_autocommit() {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    let transaction =
        Transaction::new_unchecked(&database.connection, TransactionBehavior::Immediate)?;
    clear_password_attempts(&transaction, user_id)?;
    transaction.commit()?;
    Ok(())
}

pub(crate) fn ready(store: &Store) -> Result<()> {
    match store.mode {
        Mode::Ready => {}
        Mode::Maintenance => {
            return Err(ApiError::new(
                "maintenance_in_progress",
                "Storage maintenance is in progress.",
            ));
        }
        _ => {
            return Err(ApiError::new(
                "recovery_required",
                "Storage recovery is required.",
            ));
        }
    }
    let database = store
        .database
        .as_ref()
        .ok_or_else(|| ApiError::new("recovery_required", "Storage recovery is required."))?;
    let epoch: Option<String> = database
        .connection
        .query_row(
            "SELECT value FROM app_meta WHERE key='dataset_epoch'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if store.dataset_epoch.as_deref() != Some(database.identity.dataset_epoch.as_str())
        || epoch.as_deref() != store.dataset_epoch.as_deref()
    {
        return Err(ApiError::new("stale_session", "Sign in again."));
    }
    Ok(())
}

/// Authenticate the name as `normalized_username` saves it, and the exact password. Only a
/// required hash migration writes storage; commit must succeed before publishing the memory session.
pub fn login(store: &mut Store, input: &Login) -> Result<AuthSession> {
    ready(store)?;
    if store.session.get().is_some() {
        return Err(ApiError::new(
            "already_authenticated",
            "Sign out before signing in again.",
        ));
    }
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
    // Own the transaction: never commit or roll back a caller's pending work.
    if !database.connection.is_autocommit() {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    let transaction = database.connection.unchecked_transaction()?;
    let row = transaction
        .query_row(
            "SELECT u.id,u.username,u.password_hash,p.role,p.must_change_password,u.is_superuser \
             FROM users u JOIN user_profiles p ON p.user_id=u.id \
             WHERE u.username=?1 AND u.is_active=1",
            [normalized_username(&input.username)],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, bool>(4)?,
                    row.get::<_, bool>(5)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(invalid_credentials)?;
    let role = match row.3.as_str() {
        "admin" => Role::Admin,
        "user" => Role::User,
        _ => return Err(invalid_credentials()),
    };
    let attempt = password_attempt(&transaction, row.0)?;
    transaction.commit()?;
    if let Some(error) = active_wait(attempt) {
        return Err(error);
    }
    let verification = password::verify_password(&input.password, &row.2);
    if !verification.verified {
        record_wrong_password(store, row.0, "login")?;
        return Err(invalid_credentials());
    }
    let user = PosUser {
        id: Id::new(row.0)?,
        username: row.1,
        role,
        is_active: true,
        must_change_password: row.4,
        is_admin: row.5 || role == Role::Admin,
    };
    if attempt.is_some() {
        clear_password_attempts_standalone(store, user.id.value())?;
    }
    #[cfg(windows)]
    let may_write = !verification.needs_rehash || store.before_write().is_ok();
    #[cfg(not(windows))]
    let may_write = true;
    if verification.needs_rehash && may_write {
        let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
        let transaction =
            Transaction::new_unchecked(&database.connection, TransactionBehavior::Immediate)?;
        let replacement = password::rehash_verified_password(&input.password, &row.2)?;
        let changed = transaction.execute(
            "UPDATE users SET password_hash=?1 WHERE id=?2 AND password_hash=?3",
            params![replacement, user.id.value(), row.2],
        )?;
        if changed != 1 {
            return Err(ApiError::new("storage_error", "Storage is unavailable."));
        }
        transaction.commit()?;
    }
    let generation = Uuid::new_v4();
    store.session.set(Some(Session::new(user.id, generation)));
    Ok(AuthSession {
        session_id: generation.to_string(),
        user,
        locked: false,
    })
}

/// Inspect only the current memory session, reloading SelfUser authorization.
/// Reports the idle lock without counting as activity.
pub fn me(store: &mut Store) -> Result<AuthSession> {
    ready(store)?;
    let session_id = store
        .session
        .get()
        .ok_or_else(|| ApiError::new("unauthenticated", "Sign in to continue."))?
        .generation
        .to_string();
    let expected = store.generation(&session_id)?;
    let user = store.authorize_ignoring_lock(&expected, Gate::SelfUser)?;
    let locked = store.session_is_locked()?;
    Ok(AuthSession {
        session_id,
        user,
        locked,
    })
}

/// The person at the till is still there: refresh the idle clock, or say it is locked.
pub fn activity(store: &mut Store, session_id: &str) -> Result<()> {
    ready(store)?;
    store.authorize(&store.generation(session_id)?, Gate::SelfUser)?;
    Ok(())
}

/// Lock the current session now. Locking a locked session is fine.
pub fn lock(store: &mut Store, session_id: &str) -> Result<()> {
    ready(store)?;
    store.generation(session_id)?;
    if let Some(session) = store.session.get() {
        store.session.set(Some(Session {
            locked: true,
            ..session
        }));
    }
    Ok(())
}

/// Open a locked session with the same person's password. The session id stays the same.
pub fn unlock(store: &mut Store, session_id: &str, input: &OwnPassword) -> Result<AuthSession> {
    ready(store)?;
    let expected = store.generation(session_id)?;
    let user = store.authorize_ignoring_lock(&expected, Gate::SelfUser)?;
    let (hash, attempt) = {
        let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
        if !database.connection.is_autocommit() {
            return Err(ApiError::new("storage_error", "Storage is unavailable."));
        }
        let transaction = database.connection.unchecked_transaction()?;
        let hash: String = transaction.query_row(
            "SELECT password_hash FROM users WHERE id=?1",
            [user.id.value()],
            |row| row.get(0),
        )?;
        let attempt = password_attempt(&transaction, user.id.value())?;
        transaction.commit()?;
        (hash, attempt)
    };
    if let Some(error) = active_wait(attempt) {
        return Err(error);
    }
    if !password::verify_password(&input.password, &hash).verified {
        record_wrong_password(store, user.id.value(), "unlock")?;
        return Err(invalid_credentials());
    }
    if attempt.is_some() {
        clear_password_attempts_standalone(store, user.id.value())?;
    }
    let session = store.session.get().ok_or_else(ApiError::internal)?;
    store.session.set(Some(Session {
        locked: false,
        last_active: UtcMicros::now().value(),
        ..session
    }));
    Ok(AuthSession {
        session_id: session_id.to_owned(),
        user,
        locked: false,
    })
}

/// Change only the authenticated user's credential, including a flagged user.
/// The caller holds Store exclusion; publish new authority only after commit.
pub fn change_password(
    store: &mut Store,
    session_id: &str,
    input: &ChangePassword,
) -> Result<AuthSession> {
    ready(store)?;
    store.authorize(&store.generation(session_id)?, Gate::SelfUser)?;
    #[cfg(windows)]
    store.before_write()?;
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
    if !database.connection.is_autocommit() {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    // Borrow this connection immutably so existing Store gates read inside our
    // owned transaction, with no competing writer between authorization and write.
    let transaction =
        Transaction::new_unchecked(&database.connection, TransactionBehavior::Immediate)?;
    ready(store)?;
    let expected = store.generation(session_id)?;
    let mut user = store.authorize(&expected, Gate::SelfUser)?;
    let current_hash: String = transaction.query_row(
        "SELECT password_hash FROM users WHERE id=?1",
        [user.id.value()],
        |row| row.get(0),
    )?;
    // A wrong current password is slowed and logged like a wrong password at sign-in.
    let transaction = check_own_password(
        transaction,
        user.id.value(),
        &current_hash,
        &input.current,
        "change_password",
    )?;
    if password::verify_password(&input.new_password, &current_hash).verified {
        return Err(ApiError::new(
            "same_password",
            "The new password must differ from the current one.",
        ));
    }
    let replacement = password::hash_password(&input.new_password)?;
    if transaction.execute(
        "UPDATE users SET password_hash=?1 WHERE id=?2 AND password_hash=?3",
        params![replacement, user.id.value(), current_hash],
    )? != 1
        || transaction.execute(
            "UPDATE user_profiles SET must_change_password=0 WHERE user_id=?1",
            [user.id.value()],
        )? != 1
    {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    transaction.execute(
        "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
         VALUES(?1,'update','user',?1,?2,?3)",
        params![
            user.id.value(),
            UtcMicros::now().value(),
            serde_json::json!({"password_changed": true}).to_string()
        ],
    )?;
    transaction.commit()?;
    user.must_change_password = false;
    let generation = Uuid::new_v4();
    store.session.set(Some(Session::new(user.id, generation)));
    Ok(AuthSession {
        session_id: generation.to_string(),
        user,
        locked: false,
    })
}

/// Reset a target credential under fresh Admin authority, including self reset.
/// The caller holds Store exclusion; clear self authority only after commit.
pub fn reset_password(
    store: &mut Store,
    session_id: &str,
    input: &ResetPassword,
) -> Result<PasswordReset> {
    ready(store)?;
    store.authorize(&store.generation(session_id)?, Gate::Admin)?;
    #[cfg(windows)]
    store.before_write()?;
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
    if !database.connection.is_autocommit() {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    let transaction =
        Transaction::new_unchecked(&database.connection, TransactionBehavior::Immediate)?;
    ready(store)?;
    let expected = store.generation(session_id)?;
    let actor = store.authorize(&expected, Gate::Admin)?;
    let row = transaction
        .query_row(
            "SELECT u.username,p.role,u.is_active,u.is_superuser \
             FROM users u JOIN user_profiles p ON p.user_id=u.id WHERE u.id=?1",
            [input.user_id.value()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(3)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| ApiError::new("not_found", "User not found."))?;
    let role = match row.1.as_str() {
        "admin" => Role::Admin,
        "user" => Role::User,
        _ => {
            return Err(ApiError::new(
                "recovery_required",
                "Storage recovery is required.",
            ));
        }
    };
    let user = PosUser {
        id: input.user_id,
        username: row.0,
        role,
        is_active: row.2,
        must_change_password: true,
        is_admin: row.3 || role == Role::Admin,
    };
    let replacement = password::hash_password(&input.new_password)?;
    if transaction.execute(
        "UPDATE users SET password_hash=?1 WHERE id=?2",
        params![replacement, user.id.value()],
    )? != 1
        || transaction.execute(
            "UPDATE user_profiles SET must_change_password=1 WHERE user_id=?1",
            [user.id.value()],
        )? != 1
    {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    clear_password_attempts(&transaction, user.id.value())?;
    if transaction.execute(
        "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
         VALUES(?1,'update','user',?2,?3,?4)",
        params![
            actor.id.value(),
            user.id.value(),
            UtcMicros::now().value(),
            serde_json::json!({"password_reset": true}).to_string()
        ],
    )? != 1
    {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    transaction.commit()?;
    let reauthenticate = actor.id == user.id;
    if reauthenticate {
        store.session.set(None);
    }
    Ok(PasswordReset {
        user,
        reauthenticate,
    })
}

/// Clear only the caller's current, freshly authorized session generation.
/// Repetition after the session is already absent succeeds without storage work.
pub fn logout(store: &mut Store, session_id: &str) -> Result<()> {
    if store.session.get().is_none() {
        return Ok(());
    }
    ready(store)?;
    store.generation(session_id)?;
    store.session.set(None);
    Ok(())
}
