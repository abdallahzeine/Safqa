use crate::{
    candidate::{DiscardedCandidate, PreparedCandidate},
    db::{self, Database, OpenFailure, Paths},
    dto::{AppStatus, Empty, Id, PosUser, RecoveryReason, Role},
    error::{ApiError, Result},
};
use rusqlite::OptionalExtension;
#[cfg(windows)]
use rusqlite::{Transaction, TransactionBehavior};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Debug)]
pub enum Mode {
    FirstRun,
    Ready,
    Maintenance,
    Recovery(OpenFailure),
}

pub struct Session {
    pub user_id: Id,
    pub generation: Uuid,
}

pub struct Store {
    pub paths: Paths,
    pub database: Option<Database>,
    pub mode: Mode,
    pub session: Option<Session>,
    pub dataset_epoch: Option<String>,
    pub candidate: Option<PreparedCandidate>,
    pub(crate) candidate_binding: Uuid,
    pub(crate) discarded_candidate: Option<DiscardedCandidate>,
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
        let mut store = Self {
            paths,
            database: None,
            mode: Mode::FirstRun,
            session: None,
            dataset_epoch: None,
            candidate: None,
            candidate_binding: Uuid::new_v4(),
            discarded_candidate: None,
        };
        let failure = |reason| {
            Mode::Recovery(OpenFailure {
                reason,
                schema_version: None,
            })
        };
        match db::replacement_pending(&store.paths) {
            Ok(true) => {
                // The conservative gate is only a trigger, never proof of an outcome.
                // NoEvidence still leaves this structural refusal intact (e.g. sidecars).
                #[cfg(windows)]
                match crate::maintenance::reconcile_storage(&store.paths) {
                    Ok(crate::maintenance::StorageReconciled::Replaced(activated)) => {
                        store.install_fresh(activated.database);
                        return store;
                    }
                    Ok(crate::maintenance::StorageReconciled::Original { database, .. }) => {
                        store.install_fresh(database);
                        return store;
                    }
                    _ => {}
                }
                store.mode = failure(RecoveryReason::ReplacementInterrupted);
                return store;
            }
            Err(_) => {
                store.mode = failure(RecoveryReason::StorageError);
                return store;
            }
            Ok(false) => {}
        }
        match store.paths.database.try_exists() {
            Ok(false) => return store,
            Err(_) => {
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
            Err(error) => store.mode = Mode::Recovery(error),
        }
        store
    }

    #[cfg(windows)]
    pub(crate) fn install_fresh(&mut self, database: Database) {
        self.dataset_epoch = Some(database.identity.dataset_epoch.clone());
        self.database = Some(database);
        self.session = None;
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
        self.session = None;
        self.candidate = None;
        self.dataset_epoch = None;
        self.discarded_candidate = None;
        self.candidate_binding = Uuid::new_v4();
        *self = Self::startup(self.paths.clone());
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
        self.authorize(&generation, Gate::SelfUser)?;
        Ok(generation)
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

    // Called under the same store lock as the eventual operation, including after dialogs.
    pub fn authorize(&self, expected: &Generation, gate: Gate) -> Result<PosUser> {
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
            .as_ref()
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
        ).optional()?.ok_or_else(||ApiError::new("unauthenticated","Sign in to continue."))?;
        if !row.2 {
            return Err(ApiError::new("unauthenticated", "Sign in to continue."));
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
