//! The owner recovery code: made at setup or in Settings, used from "Forgot owner password".
//! Only an Argon2 hash of the code is stored. Callers hold Store exclusion throughout.

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use uuid::Uuid;

use crate::{
    auth::ready,
    dto::{Id, OwnPassword, Recover, Recovered, RecoveryCodeCreated, RecoveryCodeStatus},
    error::{ApiError, Result},
    password,
    state::{Gate, Store},
    time::UtcMicros,
};

// Crockford base 32: no I, L, O or U, so the code is easy to read back.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_CHARACTERS: usize = 16;
const FREE_TRIES: i64 = 3;
const FIRST_WAIT_MICROS: i64 = 30 * 1_000_000;
const LONGEST_WAIT_MICROS: i64 = 15 * 60 * 1_000_000;

/// A fresh code shown to the owner: 16 characters (80 random bits) in four groups of four.
pub(crate) fn new_code() -> String {
    // A version-4 UUID comes from the operating system's secure random source. Its bytes
    // 0..6 and 9..16 carry no version or variant bits.
    let uuid = Uuid::new_v4();
    let bytes = uuid.as_bytes();
    let random = bytes[..6].iter().chain(&bytes[9..13]);
    let bits = random.fold(0u128, |value, byte| (value << 8) | u128::from(*byte));
    let characters: Vec<char> = (0..CODE_CHARACTERS)
        .map(|index| char::from(ALPHABET[((bits >> (index * 5)) & 31) as usize]))
        .collect();
    characters
        .chunks(4)
        .map(|group| group.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-")
}

/// The code as typed, in canonical form. Case, spaces and dashes do not matter, and the
/// look-alike letters O, I and L read as 0, 1 and 1. `None` when it cannot be a code.
fn normalized(typed: &str) -> Option<String> {
    let code: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect();
    (code.len() == CODE_CHARACTERS && code.bytes().all(|b| ALPHABET.contains(&b))).then_some(code)
}

/// The stored hash of a code made by `new_code`.
pub(crate) fn hash_code(code: &str) -> Result<String> {
    password::hash_password(&normalized(code).ok_or_else(ApiError::internal)?)
}

/// Make `user` the code's owner with this hash, replacing any earlier code and wrong tries.
pub(crate) fn store_code(connection: &Connection, user: i64, hash: &str, now: i64) -> Result<()> {
    connection.execute(
        "INSERT INTO recovery_codes(id,user_id,code_hash,created_at,failed_attempts,retry_at) \
         VALUES(1,?1,?2,?3,0,NULL) ON CONFLICT(id) DO UPDATE SET user_id=excluded.user_id, \
         code_hash=excluded.code_hash, created_at=excluded.created_at, failed_attempts=0, \
         retry_at=NULL",
        params![user, hash, now],
    )?;
    Ok(())
}

fn unavailable() -> ApiError {
    ApiError::new(
        "recovery_unavailable",
        "This shop has no recovery code for an active owner.",
    )
}

fn wrong_code() -> ApiError {
    ApiError::new("invalid_recovery_code", "The recovery code is not right.")
}

fn wait(retry_at: i64, now: i64) -> ApiError {
    let mut error = ApiError::new(
        "too_many_attempts",
        "Too many wrong codes. Wait before trying again.",
    );
    let seconds = (retry_at - now + 999_999) / 1_000_000;
    error.details = Some(serde_json::json!({ "retry_after_seconds": seconds }));
    error
}

/// The shop's one recovery code, with who made it and whether it still works.
struct CurrentCode {
    owner: i64,
    username: String,
    code_hash: String,
    created_at: i64,
    failed_attempts: i64,
    retry_at: Option<i64>,
    /// The one rule for "this code works": the person who made it is still an active owner.
    /// `recover` refuses a code that fails it and `status` reports it, so they cannot disagree.
    works: bool,
}

fn current_code(connection: &Connection) -> Result<Option<CurrentCode>> {
    Ok(connection
        .query_row(
            "SELECT r.user_id,u.username,r.code_hash,r.created_at,r.failed_attempts,r.retry_at,\
             COALESCE(p.user_id IS NOT NULL AND u.is_active=1 \
             AND (p.role='admin' OR u.is_superuser=1),0) \
             FROM recovery_codes r JOIN users u ON u.id=r.user_id \
             LEFT JOIN user_profiles p ON p.user_id=u.id WHERE r.id=1",
            [],
            |row| {
                Ok(CurrentCode {
                    owner: row.get(0)?,
                    username: row.get(1)?,
                    code_hash: row.get(2)?,
                    created_at: row.get(3)?,
                    failed_attempts: row.get(4)?,
                    retry_at: row.get(5)?,
                    works: row.get(6)?,
                })
            },
        )
        .optional()?)
}

fn owned_transaction(store: &Store) -> Result<Transaction<'_>> {
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
    if !database.connection.is_autocommit() {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    Ok(Transaction::new_unchecked(
        &database.connection,
        TransactionBehavior::Immediate,
    )?)
}

/// "Forgot owner password": the code and a new password reset that owner's password,
/// use up the code and return a fresh one. Wrong codes wait longer after a few tries.
pub fn recover(store: &mut Store, input: &Recover) -> Result<Recovered> {
    ready(store)?;
    let new_hash = password::hash_password(&input.new_password)?;
    #[cfg(windows)]
    store.before_write()?;
    let transaction = owned_transaction(store)?;
    ready(store)?;
    let CurrentCode {
        owner,
        username,
        code_hash,
        failed_attempts: failed,
        retry_at,
        works,
        ..
    } = current_code(&transaction)?.ok_or_else(unavailable)?;
    if !works {
        return Err(unavailable());
    }
    let now = UtcMicros::now().value();
    if let Some(retry_at) = retry_at.filter(|at| *at > now) {
        return Err(wait(retry_at, now));
    }
    let right = normalized(&input.recovery_code)
        .is_some_and(|code| password::verify_password(&code, &code_hash).verified);
    if !right {
        let failed = failed + 1;
        let retry_at = (failed >= FREE_TRIES).then(|| {
            let doublings = u32::try_from(failed - FREE_TRIES)
                .unwrap_or(u32::MAX)
                .min(10);
            now + (FIRST_WAIT_MICROS << doublings).min(LONGEST_WAIT_MICROS)
        });
        transaction.execute(
            "UPDATE recovery_codes SET failed_attempts=?1,retry_at=?2 WHERE id=1",
            params![failed, retry_at],
        )?;
        transaction.commit()?;
        return Err(wrong_code());
    }

    let fresh = new_code();
    let fresh_hash = hash_code(&fresh)?;
    if transaction.execute(
        "UPDATE users SET password_hash=?1 WHERE id=?2",
        params![new_hash, owner],
    )? != 1
        || transaction.execute(
            "UPDATE user_profiles SET must_change_password=0 WHERE user_id=?1",
            [owner],
        )? != 1
    {
        return Err(ApiError::new("storage_error", "Storage is unavailable."));
    }
    store_code(&transaction, owner, &fresh_hash, now)?;
    crate::auth::clear_password_attempts(&transaction, owner)?;
    transaction.execute(
        "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
         VALUES(?1,'update','user',?1,?2,?3)",
        params![
            owner,
            now,
            serde_json::json!({"password_recovered": true}).to_string()
        ],
    )?;
    transaction.commit()?;
    // The old password is gone, so a sign-in made with it ends here.
    if store
        .session
        .get()
        .is_some_and(|session| session.user_id.value() == owner)
    {
        store.session.set(None);
    }
    Ok(Recovered {
        username,
        recovery_code: fresh,
    })
}

/// When the current code was made, for which owner, and whether `recover` would accept it
/// (`works`: its maker is still an active owner). Without a code: both null and `works` false.
pub fn status(store: &Store, session_id: &str) -> Result<RecoveryCodeStatus> {
    ready(store)?;
    store.authorize(&store.generation(session_id)?, Gate::Admin)?;
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
    Ok(match current_code(&database.connection)? {
        Some(code) => RecoveryCodeStatus {
            created_at: Some(
                UtcMicros::new(code.created_at)
                    .map_err(|_| ApiError::new("storage_error", "Storage is unavailable."))?,
            ),
            username: Some(code.username),
            works: code.works,
        },
        None => RecoveryCodeStatus {
            created_at: None,
            username: None,
            works: false,
        },
    })
}

/// The signed-in owner makes a new code with their password. It replaces the old one.
pub fn create(
    store: &mut Store,
    session_id: &str,
    input: &OwnPassword,
) -> Result<RecoveryCodeCreated> {
    ready(store)?;
    store.authorize(&store.generation(session_id)?, Gate::Admin)?;
    #[cfg(windows)]
    store.before_write()?;
    let transaction = owned_transaction(store)?;
    ready(store)?;
    let actor = store.authorize(&store.generation(session_id)?, Gate::Admin)?;
    let hash: String = transaction.query_row(
        "SELECT password_hash FROM users WHERE id=?1",
        [actor.id.value()],
        |row| row.get(0),
    )?;
    // A wrong password is slowed and logged like a wrong password at sign-in.
    let transaction = crate::auth::check_own_password(
        transaction,
        actor.id.value(),
        &hash,
        &input.password,
        "recovery_code",
    )?;
    let code = new_code();
    let code_hash = hash_code(&code)?;
    let now = UtcMicros::now();
    store_code(&transaction, actor.id.value(), &code_hash, now.value())?;
    audit_created(&transaction, actor.id, now)?;
    transaction.commit()?;
    Ok(RecoveryCodeCreated {
        recovery_code: code,
        created_at: now,
        username: actor.username,
    })
}

fn audit_created(transaction: &Transaction<'_>, actor: Id, now: UtcMicros) -> Result<()> {
    transaction.execute(
        "INSERT INTO audit_log(user_id,action,entity_type,entity_id,occurred_at,details_json) \
         VALUES(?1,'update','user',?1,?2,?3)",
        params![
            actor.value(),
            now.value(),
            serde_json::json!({"recovery_code_created": true}).to_string()
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_have_four_groups_and_read_back_in_any_case() {
        let code = new_code();
        assert_eq!(code.len(), 19);
        assert_eq!(code.matches('-').count(), 3);
        let canonical = code.replace('-', "");
        assert_eq!(normalized(&code.to_lowercase()), Some(canonical.clone()));
        assert_eq!(normalized(&format!(" {canonical} ")), Some(canonical));
        assert_ne!(new_code(), code);
        assert_eq!(
            normalized("oooo-iiii-llll-0000"),
            Some("0000111111110000".into())
        );
        assert_eq!(normalized("UUUU-0000-0000-0000"), None);
        assert_eq!(normalized("0000-0000-0000"), None);
    }
}
