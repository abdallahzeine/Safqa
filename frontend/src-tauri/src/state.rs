use crate::{
    candidate::{DiscardedCandidate, PreparedCandidate},
    db::{self, Database, OpenFailure, Paths},
    dto::{AppStatus, Empty, Id, PosUser, RecoveryReason, Role},
    error::{ApiError, Result},
    failure_log::record_startup_recovery,
    printer::{self, PrinterPort},
    time::UtcMicros,
};
use rusqlite::OptionalExtension;
#[cfg(windows)]
use rusqlite::{Transaction, TransactionBehavior};
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
};
use uuid::Uuid;

#[derive(Debug)]
pub enum Mode {
    FirstRun,
    Ready,
    Maintenance,
    Recovery(OpenFailure),
}

#[derive(Clone, Copy)]
pub struct Session {
    pub user_id: Id,
    pub generation: Uuid,
    /// Shop-clock time of the last gated call, in UTC microseconds.
    pub last_active: i64,
    /// Only this user's password, through `auth_unlock`, clears it.
    pub locked: bool,
}

impl Session {
    pub fn new(user_id: Id, generation: Uuid) -> Self {
        Self {
            user_id,
            generation,
            last_active: UtcMicros::now().value(),
            locked: false,
        }
    }
}

pub(crate) const DEFAULT_IDLE_LOCK_MINUTES: i64 = 10;

/// The owner's idle time in minutes. A missing or invalid setting means the default.
pub(crate) fn idle_lock_minutes(connection: &rusqlite::Connection) -> Result<i64> {
    let value: Option<String> = connection
        .query_row(
            "SELECT value FROM settings WHERE key='idle_lock_minutes'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(value
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|minutes| (1..=60).contains(minutes))
        .unwrap_or(DEFAULT_IDLE_LOCK_MINUTES))
}

pub(crate) fn session_locked() -> ApiError {
    ApiError::new(
        "session_locked",
        "The till is locked. Enter your password to continue.",
    )
}

pub struct Store {
    pub paths: Paths,
    pub database: Option<Database>,
    pub mode: Mode,
    /// A `Cell` so that `authorize` can retire a sign-in whose user is no longer valid.
    pub session: Cell<Option<Session>>,
    pub dataset_epoch: Option<String>,
    pub candidate: Option<PreparedCandidate>,
    pub(crate) candidate_binding: Uuid,
    pub(crate) discarded_candidate: Option<DiscardedCandidate>,
    /// Where paper goes. Tests swap in a fake one; it outlives every restart of the store.
    pub printer: Arc<dyn PrinterPort>,
    pub print_limits: printer::PrintLimits,
    #[cfg(windows)]
    pub backup_events: Option<crate::daily_backup::BackupEvents>,
    #[cfg(windows)]
    pub(crate) daily_backup_failed_at: Cell<Option<UtcMicros>>,
}

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<Mutex<Store>>,
}

#[derive(Clone)]
pub struct Generation {
    pub session_id: Uuid,
    pub dataset_epoch: String,
}
#[derive(Clone, Copy)]
pub enum Gate {
    SelfUser,
    Staff,
    Admin,
}

impl Store {
    pub fn startup(paths: Paths) -> Self {
        let store = Self::open(paths);
        // Best effort: a failure here leaves the mark as it was, and selling still checks it.
        #[cfg(windows)]
        if let Some(database) = &store.database {
            let _ = crate::local_storage::raise_order_mark(&store.paths, &database.connection);
        }
        store
    }

    fn open(paths: Paths) -> Self {
        let mut store = Self {
            paths,
            #[cfg(windows)]
            backup_events: None,
            #[cfg(windows)]
            daily_backup_failed_at: Cell::new(None),
            database: None,
            mode: Mode::FirstRun,
            session: Cell::new(None),
            dataset_epoch: None,
            candidate: None,
            candidate_binding: Uuid::new_v4(),
            discarded_candidate: None,
            printer: printer::system_printer(),
            print_limits: printer::PrintLimits::default(),
        };
        let failure = |reason| Mode::Recovery(OpenFailure::new(reason));
        match db::replacement_pending(&store.paths) {
            Ok(true) => {
                // Keep the conservative gate. Reconciliation can distinguish a pending
                // operation from completed history and other storage problems.
                #[cfg(windows)]
                let error = match crate::maintenance::reconcile_storage(&store.paths) {
                    Ok(crate::maintenance::StorageReconciled::Replaced(activated)) => {
                        store.install_fresh(activated.database);
                        return store;
                    }
                    Ok(crate::maintenance::StorageReconciled::Original { database, .. }) => {
                        store.install_fresh(database);
                        return store;
                    }
                    // A new-shop setup that never finished has no shop data to protect.
                    // Its files are moved aside, and the shop is a plain first run again.
                    Ok(crate::maintenance::StorageReconciled::FreshAborted { operation_id }) => {
                        match crate::maintenance::close_aborted_fresh(&store.paths, operation_id) {
                            Ok(()) => return store,
                            Err(error) => {
                                record_startup_recovery(
                                    &store.paths,
                                    RecoveryReason::StorageError,
                                    format_args!(
                                        "Safqa startup: close aborted fresh activation failed: {error}"
                                    ),
                                );
                            }
                        }
                        Some(OpenFailure::new(RecoveryReason::StorageError))
                    }
                    Ok(crate::maintenance::StorageReconciled::RecoveryAborted { .. }) => {
                        record_startup_recovery(
                            &store.paths,
                            RecoveryReason::ReplacementInterrupted,
                            format_args!(
                                "Safqa startup: reconciliation found an interrupted replacement"
                            ),
                        );
                        Some(OpenFailure::new(RecoveryReason::ReplacementInterrupted))
                    }
                    Ok(crate::maintenance::StorageReconciled::NoEvidence)
                        if matches!(db::replacement_pending(&store.paths), Ok(false)) =>
                    {
                        None
                    }
                    Ok(crate::maintenance::StorageReconciled::NoEvidence) => {
                        record_startup_recovery(
                            &store.paths,
                            RecoveryReason::StorageError,
                            format_args!(
                                "Safqa startup: reconciliation found no operation evidence"
                            ),
                        );
                        Some(OpenFailure::new(RecoveryReason::StorageError))
                    }
                    Err(error) => Some(error),
                };
                #[cfg(not(windows))]
                let error = {
                    record_startup_recovery(
                        &store.paths,
                        RecoveryReason::StorageError,
                        format_args!(
                            "Safqa startup: storage reconciliation is unavailable on this platform"
                        ),
                    );
                    Some(OpenFailure::new(RecoveryReason::StorageError))
                };
                if let Some(error) = error {
                    store.mode = Mode::Recovery(error);
                    return store;
                }
            }
            Err(error) => {
                record_startup_recovery(
                    &store.paths,
                    RecoveryReason::StorageError,
                    format_args!("Safqa startup: check for pending replacement failed: {error}"),
                );
                store.mode = failure(RecoveryReason::StorageError);
                return store;
            }
            Ok(false) => {}
        }
        match store.paths.database.try_exists() {
            Ok(false) => return store,
            Err(error) => {
                record_startup_recovery(
                    &store.paths,
                    RecoveryReason::StorageError,
                    format_args!("Safqa startup: check for live database failed: {error}"),
                );
                store.mode = failure(RecoveryReason::StorageError);
                return store;
            }
            Ok(true) => {}
        }
        match db::open_existing(&store.paths) {
            Ok(database) => {
                store.dataset_epoch = Some(database.identity.dataset_epoch.clone());
                store.database = Some(database);
                store.mode = Mode::Ready;
            }
            Err(error) => {
                record_startup_recovery(
                    &store.paths,
                    error.reason,
                    format_args!("Safqa startup: open live database failed: {error:?}"),
                );
                store.mode = Mode::Recovery(error);
            }
        }
        store
    }

    #[cfg(windows)]
    pub(crate) fn install_fresh(&mut self, database: Database) {
        self.dataset_epoch = Some(database.identity.dataset_epoch.clone());
        self.database = Some(database);
        self.session.set(None);
        self.candidate = None;
        self.discarded_candidate = None;
        self.candidate_binding = Uuid::new_v4();
        self.mode = Mode::Ready;
    }

    pub fn status(&self) -> Result<AppStatus> {
        match &self.mode {
            Mode::FirstRun => Ok(AppStatus::FirstRun {
                schema_version: None,
                dataset_epoch: None,
                reason: RecoveryReason::MissingDatabase,
            }),
            Mode::Ready => {
                let identity = &self
                    .database
                    .as_ref()
                    .ok_or_else(ApiError::internal)?
                    .identity;
                Ok(AppStatus::Ready {
                    schema_version: identity.schema_version,
                    dataset_epoch: identity.dataset_epoch.clone(),
                    reason: None,
                })
            }
            Mode::Recovery(error) => Ok(AppStatus::Recovery {
                schema_version: error.schema_version,
                dataset_epoch: None,
                reason: error.reason,
            }),
            Mode::Maintenance => Err(ApiError::new(
                "maintenance_in_progress",
                "Storage maintenance is in progress.",
            )),
        }
    }

    pub fn recovery_retry(&mut self) -> Result<AppStatus> {
        if !matches!(self.mode, Mode::Recovery(_)) {
            return Err(ApiError::new(
                "recovery_required",
                "Retry opening is available only during recovery.",
            ));
        }
        // Release the old connection and all generation-bound memory before reopening.
        self.database = None;
        self.session.set(None);
        self.candidate = None;
        self.dataset_epoch = None;
        self.discarded_candidate = None;
        self.candidate_binding = Uuid::new_v4();
        let printer = Arc::clone(&self.printer);
        let print_limits = self.print_limits;
        #[cfg(windows)]
        let backup_events = self.backup_events.clone();
        *self = Self::startup(self.paths.clone());
        self.printer = printer;
        self.print_limits = print_limits;
        #[cfg(windows)]
        {
            self.backup_events = backup_events;
        }
        self.status()
    }

    pub fn generation(&self, session_id: &str) -> Result<Generation> {
        let generation = Generation {
            session_id: Uuid::parse_str(session_id)
                .map_err(|_| ApiError::new("stale_session", "Sign in again."))?,
            dataset_epoch: self.dataset_epoch.clone().ok_or_else(|| {
                ApiError::new("recovery_required", "Storage recovery is required.")
            })?,
        };
        // Every gated caller authorizes again with its own gate, which checks the lock.
        self.authorize_ignoring_lock(&generation, Gate::SelfUser)?;
        Ok(generation)
    }

    /// Whether the current session is locked now. An idle-expired session becomes locked.
    /// Reading this is not activity.
    pub(crate) fn session_is_locked(&self) -> Result<bool> {
        let Some(session) = self.session.get() else {
            return Ok(false);
        };
        if session.locked {
            return Ok(true);
        }
        let connection = &self
            .database
            .as_ref()
            .ok_or_else(ApiError::internal)?
            .connection;
        let limit = idle_lock_minutes(connection)? * 60 * 1_000_000;
        if UtcMicros::now().value().saturating_sub(session.last_active) >= limit {
            self.session.set(Some(Session {
                locked: true,
                ..session
            }));
            return Ok(true);
        }
        Ok(false)
    }

    /// The test helper's way of saying the person at the till is still there.
    #[doc(hidden)]
    pub fn keep_session_active(&self) {
        if let Some(session) = self.session.get()
            && !session.locked
        {
            self.session.set(Some(Session {
                last_active: UtcMicros::now().value(),
                ..session
            }));
        }
    }

    #[cfg(windows)]
    pub(crate) fn authorized_transaction(
        &self,
        session_id: &str,
        behavior: TransactionBehavior,
        gate: Gate,
    ) -> Result<(Transaction<'_>, Id)> {
        let (transaction, actor) =
            self.authorized_transaction_with_actor(session_id, behavior, gate)?;
        Ok((transaction, actor.id))
    }

    #[cfg(windows)]
    pub(crate) fn authorized_transaction_with_actor(
        &self,
        session_id: &str,
        behavior: TransactionBehavior,
        gate: Gate,
    ) -> Result<(Transaction<'_>, PosUser)> {
        let database = self
            .database
            .as_ref()
            .ok_or_else(|| ApiError::new("recovery_required", "Storage recovery is required."))?;
        if !database.connection.is_autocommit() {
            return Err(ApiError::new("storage_error", "Storage is unavailable."));
        }
        let transaction = Transaction::new_unchecked(&database.connection, behavior)?;
        let expected = self.generation(session_id)?;
        let actor = self.authorize(&expected, gate)?;
        let epoch: Option<String> = transaction
            .query_row(
                "SELECT value FROM app_meta WHERE key='dataset_epoch'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if self.dataset_epoch.as_deref() != Some(database.identity.dataset_epoch.as_str())
            || epoch.as_deref() != self.dataset_epoch.as_deref()
        {
            return Err(ApiError::new("stale_session", "Sign in again."));
        }
        Ok((transaction, actor))
    }

    #[cfg(windows)]
    pub(crate) fn before_write(&self) -> Result<()> {
        crate::register::daily_backup_warning(self)?;
        Ok(())
    }

    #[cfg(windows)]
    pub(crate) fn authorized_write(
        &self,
        session_id: &str,
        gate: Gate,
    ) -> Result<(Transaction<'_>, Id)> {
        let (transaction, actor) = self.authorized_write_with_actor(session_id, gate)?;
        Ok((transaction, actor.id))
    }

    #[cfg(windows)]
    pub(crate) fn authorized_write_with_actor(
        &self,
        session_id: &str,
        gate: Gate,
    ) -> Result<(Transaction<'_>, PosUser)> {
        self.authorize(&self.generation(session_id)?, gate)?;
        self.before_write()?;
        self.authorized_transaction_with_actor(session_id, TransactionBehavior::Immediate, gate)
    }

    // Called under the same store lock as the eventual operation, including after dialogs.
    // A locked or idle-expired session is refused; a passing call counts as activity.
    pub fn authorize(&self, expected: &Generation, gate: Gate) -> Result<PosUser> {
        self.authorize_with(expected, gate, true)
    }

    /// For logout, `auth_me`, lock and unlock: the lock does not apply and nothing is activity.
    pub(crate) fn authorize_ignoring_lock(
        &self,
        expected: &Generation,
        gate: Gate,
    ) -> Result<PosUser> {
        self.authorize_with(expected, gate, false)
    }

    fn authorize_with(
        &self,
        expected: &Generation,
        gate: Gate,
        enforce_lock: bool,
    ) -> Result<PosUser> {
        match self.mode {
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
        let session = self
            .session
            .get()
            .ok_or_else(|| ApiError::new("unauthenticated", "Sign in to continue."))?;
        if session.generation != expected.session_id
            || self.dataset_epoch.as_deref() != Some(&expected.dataset_epoch)
        {
            return Err(ApiError::new("stale_session", "Sign in again."));
        }
        let connection = &self
            .database
            .as_ref()
            .ok_or_else(ApiError::internal)?
            .connection;
        let row = connection.query_row(
            "SELECT u.username,p.role,u.is_active,p.must_change_password,u.is_superuser FROM users u JOIN user_profiles p ON p.user_id=u.id WHERE u.id=?1",
            [session.user_id.value()], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,bool>(2)?,r.get::<_,bool>(3)?,r.get::<_,bool>(4)?)),
        ).optional()?;
        // This is the current sign-in. If its user is gone, switched off or has no profile,
        // end it here, or nobody could sign in again until a restart.
        let Some(row) = row.filter(|row| row.2) else {
            self.session.set(None);
            return Err(ApiError::new("unauthenticated", "Sign in to continue."));
        };
        if enforce_lock {
            if self.session_is_locked()? {
                return Err(session_locked());
            }
            self.session.set(Some(Session {
                last_active: UtcMicros::now().value(),
                ..session
            }));
        }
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
        let is_admin = row.4 || role == Role::Admin;
        if row.3 && !matches!(gate, Gate::SelfUser) {
            return Err(ApiError::new(
                "must_change_password",
                "Change your password to continue.",
            ));
        }
        if matches!(gate, Gate::Admin) && !is_admin {
            return Err(ApiError::new("forbidden", "Owner permission is required."));
        }
        Ok(PosUser {
            id: session.user_id,
            username: row.0,
            role,
            is_active: row.2,
            must_change_password: row.3,
            is_admin,
        })
    }
}

impl AppState {
    pub fn new(store: Store) -> Self {
        Self {
            store: Arc::new(Mutex::new(store)),
        }
    }

    pub fn status(&self, _input: Empty) -> Result<AppStatus> {
        match self.store.lock() {
            Ok(store) => store.status(),
            Err(_) => Ok(AppStatus::Recovery {
                schema_version: None,
                dataset_epoch: None,
                reason: RecoveryReason::StorageError,
            }),
        }
    }

    /// What the desktop `app_status` command runs.
    #[cfg(feature = "desktop")]
    pub async fn app_status(&self, input: Empty) -> Result<AppStatus> {
        // Not through `blocking`: a broken lock must still answer with a Recovery status.
        let state = self.clone();
        tauri::async_runtime::spawn_blocking(move || state.status(input))
            .await
            .map_err(|_| ApiError::internal())?
    }

    #[cfg(feature = "desktop")]
    pub async fn blocking<T, F>(&self, operation: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Store) -> Result<T> + Send + 'static,
    {
        let shared = Arc::clone(&self.store);
        tauri::async_runtime::spawn_blocking(move || {
            let mut store = shared
                .lock()
                .map_err(|_| ApiError::new("recovery_required", "Storage recovery is required."))?;
            operation(&mut store)
        })
        .await
        .map_err(|_| ApiError::internal())?
    }

    #[cfg(feature = "desktop")]
    pub async fn authenticated<T, F>(
        &self,
        expected: Generation,
        gate: Gate,
        operation: F,
    ) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Store, PosUser) -> Result<T> + Send + 'static,
    {
        self.blocking(move |store| {
            let actor = store.authorize(&expected, gate)?;
            operation(store, actor)
        })
        .await
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::{
        daily_backup::BackupEvents,
        dto::{Language, SetupCreate},
        setup::setup_create,
    };
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn recovery_retry_keeps_the_daily_backup_warning_handler() {
        let dir = tempfile::tempdir().expect("temp folder");
        let paths = Paths::app_local(dir.path().to_path_buf());
        let mut store = Store::startup(paths.clone());
        setup_create(
            &mut store,
            &SetupCreate {
                username: "owner".into(),
                password: "password1".into(),
                shop_name: "Test".into(),
                language: Language::En,
                currency: "SYP".into(),
            },
        )
        .expect("setup_create");
        drop(store);

        let parked = dir.path().join("parked.sqlite3");
        fs::rename(&paths.database, &parked).expect("park database");
        fs::write(&paths.database, vec![0x42; 4096]).expect("write corrupt database");

        let mut store = Store::startup(paths.clone());
        assert!(matches!(store.mode, Mode::Recovery(_)));

        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let handler: BackupEvents = Arc::new(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
        });
        store.backup_events = Some(Arc::clone(&handler));

        fs::remove_file(&paths.database).expect("remove corrupt database");
        fs::rename(&parked, &paths.database).expect("restore database");

        let status = store.recovery_retry().expect("recovery_retry");
        assert!(matches!(status, AppStatus::Ready { .. }));
        assert!(
            store
                .backup_events
                .as_ref()
                .is_some_and(|kept| Arc::ptr_eq(kept, &handler)),
            "recovery_retry must keep the backup_events handler"
        );

        let daily_dir = paths.backups.join("daily");
        if daily_dir.is_dir() {
            fs::remove_dir_all(&daily_dir).expect("clear daily dir");
        }
        fs::create_dir_all(&paths.backups).expect("backups dir");
        fs::write(&daily_dir, b"block daily backup folder").expect("block daily dir");
        assert!(store.before_write().is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(store.before_write().is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
