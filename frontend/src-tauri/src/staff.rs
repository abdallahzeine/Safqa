//! Blocking staff services. Callers hold Store exclusion throughout the operation.
#![cfg(windows)]

use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use crate::{
    dto::{CreateUser, Id, PosUser, Role, UpdateUser},
    error::{ApiError, Result},
    password, setup,
    state::{Gate, Store},
    time::UtcMicros,
};

fn admin(store: &Store, session_id: &str) -> Result<PosUser> {
    let expected = store.generation(session_id)?;
    let actor = store.authorize(&expected, Gate::Admin)?;
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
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
    Ok(actor)
}

fn project(row: &rusqlite::Row<'_>) -> Result<PosUser> {
    let role = match row.get::<_, Option<String>>(2)?.as_deref() {
        Some("admin") => Role::Admin,
        Some("user") => Role::User,
        _ => {
            return Err(ApiError::new(
                "recovery_required",
                "Storage recovery is required.",
            ));
        }
    };
    let must_change_password = row
        .get::<_, Option<bool>>(4)?
        .ok_or_else(|| ApiError::new("recovery_required", "Storage recovery is required."))?;
    Ok(PosUser {
        id: Id::new(row.get(0)?)?,
        username: row.get(1)?,
        role,
        is_active: row.get(3)?,
        must_change_password,
        is_admin: row.get::<_, bool>(5)? || role == Role::Admin,
    })
}

/// List every account without normalizing imported names or hiding inactive users.
pub fn list(store: &Store, session_id: &str) -> Result<Vec<PosUser>> {
    admin(store, session_id)?;
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
    let mut statement = database.connection.prepare(
        "SELECT u.id,u.username,p.role,u.is_active,p.must_change_password,u.is_superuser \
         FROM users u LEFT JOIN user_profiles p ON p.user_id=u.id \
         ORDER BY u.username COLLATE BINARY,u.id",
    )?;
    let mut rows = statement.query([])?;
    let mut users = Vec::new();
    while let Some(row) = rows.next()? {
        users.push(project(row)?);
    }
    Ok(users)
}

/// Create one flagged active account and its audit in an owned IMMEDIATE transaction.
/// Fresh Admin authorization and writes share this connection and transaction.
pub fn create(store: &mut Store, session_id: &str, input: &CreateUser) -> Result<PosUser> {
    admin(store, session_id)?;
    store.before_write()?;
    let database = store
        .database
        .as_ref()
        .ok_or_else(|| ApiError::new("recovery_required", "Storage recovery is required."))?;
    if !database.connection.is_autocommit() {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    let transaction =
        Transaction::new_unchecked(&database.connection, TransactionBehavior::Immediate)?;
    let actor = admin(store, session_id)?;
    let username = setup::validated_username(&input.username)?;
    let taken: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE username=?1 COLLATE BINARY)",
        [&username],
        |row| row.get(0),
    )?;
    if taken {
        return Err(ApiError::new(
            "username_taken",
            "Username is already taken.",
        ));
    }
    let hash = password::hash_password(&input.password)?;
    let role = match input.role {
        Role::Admin => "admin",
        Role::User => "user",
    };
    let now = UtcMicros::now().value();
    if transaction.execute(
        "INSERT INTO users(username,password_hash,is_staff,is_active,is_superuser,date_joined,last_login) \
         VALUES(?1,?2,0,1,0,?3,NULL)",
        params![username, hash, now],
    )? != 1
    {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    let id = Id::new(transaction.last_insert_rowid())?;
    if transaction.execute(
        "INSERT INTO user_profiles(user_id,role,must_change_password) VALUES(?1,?2,1)",
        params![id.value(), role],
    )? != 1
        || transaction.execute(
            "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
             VALUES(?1,'create','user',?2,?3,?4)",
            params![
                actor.id.value(),
                id.value(),
                now,
                serde_json::json!({"username": username, "role": role}).to_string()
            ],
        )? != 1
    {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    let mut statement = transaction.prepare(
        "SELECT u.id,u.username,p.role,u.is_active,p.must_change_password,u.is_superuser \
         FROM users u LEFT JOIN user_profiles p ON p.user_id=u.id WHERE u.id=?1",
    )?;
    let mut rows = statement.query([id.value()])?;
    let user = project(rows.next()?.ok_or_else(ApiError::internal)?)?;
    drop(rows);
    drop(statement);
    transaction.commit()?;
    Ok(user)
}

/// Update only changed role/activity fields and their audit under Store exclusion.
/// Authorization, usable-owner protection and writes share one owned IMMEDIATE
/// transaction. No Store authority changes, including after self-demotion.
pub fn update(store: &mut Store, session_id: &str, input: &UpdateUser) -> Result<PosUser> {
    admin(store, session_id)?;
    store.before_write()?;
    let database = store
        .database
        .as_ref()
        .ok_or_else(|| ApiError::new("recovery_required", "Storage recovery is required."))?;
    if !database.connection.is_autocommit() {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    let transaction =
        Transaction::new_unchecked(&database.connection, TransactionBehavior::Immediate)?;
    let actor = admin(store, session_id)?;
    let (current, superuser, usable) = {
        let mut statement = transaction.prepare(
            "SELECT u.id,u.username,p.role,u.is_active,p.must_change_password,u.is_superuser,u.password_hash \
             FROM users u LEFT JOIN user_profiles p ON p.user_id=u.id WHERE u.id=?1",
        )?;
        let mut rows = statement.query([input.id.value()])?;
        let row = rows
            .next()?
            .ok_or_else(|| ApiError::new("not_found", "User not found."))?;
        (
            project(row)?,
            row.get::<_, bool>(5)?,
            password::supported_usable_hash(&row.get::<_, String>(6)?),
        )
    };
    let role = input.role.unwrap_or(current.role);
    let active = input.is_active.unwrap_or(current.is_active);
    let role_changed = role != current.role;
    let active_changed = active != current.is_active;
    if actor.id == current.id && !active {
        return Err(ApiError::new(
            "self_deactivation",
            "You cannot deactivate yourself.",
        ));
    }
    if superuser && role_changed && role == Role::User {
        return Err(ApiError::validation(
            "role",
            "A superuser retains owner permission.",
        ));
    }
    if current.is_active
        && current.is_admin
        && usable
        && !(active && (superuser || role == Role::Admin))
    {
        let mut statement = transaction.prepare(
            "SELECT u.password_hash FROM users u JOIN user_profiles p ON p.user_id=u.id \
             WHERE u.id<>?1 AND u.is_active=1 AND (u.is_superuser=1 OR p.role='admin')",
        )?;
        let mut rows = statement.query([current.id.value()])?;
        let mut another_owner = false;
        while let Some(row) = rows.next()? {
            if password::supported_usable_hash(&row.get::<_, String>(0)?) {
                another_owner = true;
                break;
            }
        }
        if !another_owner {
            return Err(ApiError::new(
                "last_admin",
                "Keep an active owner with a usable password.",
            ));
        }
    }
    if !role_changed && !active_changed {
        transaction.commit()?;
        return Ok(current);
    }
    let mut details = serde_json::Map::new();
    if role_changed {
        let role = match role {
            Role::Admin => "admin",
            Role::User => "user",
        };
        if transaction.execute(
            "UPDATE user_profiles SET role=?1 WHERE user_id=?2",
            params![role, current.id.value()],
        )? != 1
        {
            return Err(ApiError::new("storage_error", "Storage is unavailable."));
        }
        details.insert("role".into(), role.into());
    }
    if active_changed {
        if transaction.execute(
            "UPDATE users SET is_active=?1 WHERE id=?2",
            params![active, current.id.value()],
        )? != 1
        {
            return Err(ApiError::new("storage_error", "Storage is unavailable."));
        }
        details.insert("is_active".into(), active.into());
    }
    if transaction.execute(
        "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
         VALUES(?1,'update','user',?2,?3,?4)",
        params![
            actor.id.value(),
            current.id.value(),
            UtcMicros::now().value(),
            serde_json::Value::Object(details).to_string()
        ],
    )? != 1
    {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    let mut statement = transaction.prepare(
        "SELECT u.id,u.username,p.role,u.is_active,p.must_change_password,u.is_superuser \
         FROM users u LEFT JOIN user_profiles p ON p.user_id=u.id WHERE u.id=?1",
    )?;
    let mut rows = statement.query([current.id.value()])?;
    let user = project(rows.next()?.ok_or_else(ApiError::internal)?)?;
    drop(rows);
    drop(statement);
    transaction.commit()?;
    Ok(user)
}
