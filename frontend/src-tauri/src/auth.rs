//! Blocking internal authentication services. Callers hold the Store exclusion;
//! desktop adapters must later schedule these through AppState::blocking.

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use uuid::Uuid;

use crate::{
    dto::{AuthSession, ChangePassword, Id, Login, PasswordReset, PosUser, ResetPassword, Role},
    error::{ApiError, Result},
    password,
    state::{Gate, Mode, Session, Store},
    time::UtcMicros,
};

fn invalid_credentials() -> ApiError {
    ApiError::new("invalid_credentials", "Invalid username or password.")
}

fn ready(store: &Store) -> Result<()> {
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

/// Authenticate exact, unnormalized credentials. Only a required hash migration
/// writes storage; commit must succeed before publishing the memory session.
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
            [&input.username],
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
    let verification = password::verify_password(&input.password, &row.2);
    if !verification.verified {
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
    transaction.commit()?;
    // Upgrading an old hash is optional. Without today's verified copy, sign in without it (the
    // failure is logged and shown) so the owner can still reach the failure log and restore.
    #[cfg(windows)]
    let may_write = !verification.needs_rehash || store.before_write().is_ok();
    #[cfg(not(windows))]
    let may_write = true;
    if verification.needs_rehash && may_write {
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
    store.session.set(Some(Session {
        user_id: user.id,
        generation,
    }));
    Ok(AuthSession {
        session_id: generation.to_string(),
        user,
    })
}

/// Inspect only the current memory session, reloading SelfUser authorization.
pub fn me(store: &mut Store) -> Result<AuthSession> {
    ready(store)?;
    let session_id = store
        .session
        .get()
        .ok_or_else(|| ApiError::new("unauthenticated", "Sign in to continue."))?
        .generation
        .to_string();
    let expected = store.generation(&session_id)?;
    let user = store.authorize(&expected, Gate::SelfUser)?;
    Ok(AuthSession { session_id, user })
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
    if !password::verify_password(&input.current, &current_hash).verified {
        return Err(invalid_credentials());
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
    store.session.set(Some(Session {
        user_id: user.id,
        generation,
    }));
    Ok(AuthSession {
        session_id: generation.to_string(),
        user,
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
