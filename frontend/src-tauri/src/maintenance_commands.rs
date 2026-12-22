//! The commands that open a native file dialog. Each runs in three steps: a `*_begin` under the
//! Store, the dialog with the Store released, and a `complete_*` under the Store again. That is
//! why `dispatch::execute` does not route them.
#![cfg(windows)]

use crate::{
    backup, candidate,
    db::{Identity, Paths},
    dto::{self, PublicEnvelope},
    error::{ApiError, Result},
    settings,
    state::{Gate, Generation, Store},
    time::UtcMicros,
};
use serde_json::Value;
use std::path::PathBuf;
use uuid::Uuid;

/// One Rust-owned save attempt, consumed under Store after the dialog.
/// Candidate preparation/discard does not change this read-only authority.
pub struct BackupSelection {
    generation: Generation,
    actor: dto::Id,
    paths: Paths,
    identity: Identity,
    database_path: PathBuf,
    suggested_basename: String,
    pub(crate) language: dto::Language,
}

impl BackupSelection {
    pub fn suggested_basename(&self) -> &str {
        &self.suggested_basename
    }
}

/// Decode and authorize without creating files or changing Store authority.
pub fn backup_create_begin(store: &mut Store, body: Value) -> Result<BackupSelection> {
    let request = dto::decode::<dto::AuthEnvelope<dto::Empty>>(body)?.request;
    backup_selection(store, &request.session_id)
}

fn backup_selection(store: &Store, session_id: &str) -> Result<BackupSelection> {
    let generation = store.generation(session_id)?;
    let actor = store.authorize(&generation, Gate::Admin)?;
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
    if database.identity.dataset_epoch != generation.dataset_epoch {
        return Err(ApiError::new("stale_session", "Sign in again."));
    }
    let shop_time = UtcMicros::now().datetime()?.with_timezone(
        &settings::load(&database.connection)
            .unwrap_or_default()
            .clock
            .zone,
    );
    Ok(BackupSelection {
        generation,
        actor: actor.id,
        paths: store.paths.clone(),
        identity: database.identity.clone(),
        database_path: database
            .connection
            .path()
            .map(PathBuf::from)
            .ok_or_else(ApiError::internal)?,
        suggested_basename: format!(
            "Safqa-{}-{}.sqlite3",
            shop_time.format("%Y%m%d-%H%M%S"),
            Uuid::new_v4()
        ),
        language: settings::dialog_language(store, None),
    })
}

/// Revalidate even cancellation or failed native path conversion. The caller
/// holds Store throughout the borrowed core snapshot and verified publication.
pub fn complete_backup_selection(
    store: &mut Store,
    selection: BackupSelection,
    selected: Result<Option<PathBuf>>,
) -> Result<Option<dto::BackupResult>> {
    let database = revalidate_selection(store, &selection)?;
    let Some(destination) = selected? else {
        return Ok(None);
    };
    backup::create_manual_snapshot(database, &store.paths, &destination).map(Some)
}

fn revalidate_selection<'a>(
    store: &'a Store,
    selection: &BackupSelection,
) -> Result<&'a crate::db::Database> {
    let actor = store.authorize(&selection.generation, Gate::Admin)?;
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
    if actor.id != selection.actor
        || database.identity != selection.identity
        || database.connection.path().map(PathBuf::from) != Some(selection.database_path.clone())
        || [
            (&store.paths.root, &selection.paths.root),
            (&store.paths.database, &selection.paths.database),
            (&store.paths.backups, &selection.paths.backups),
            (&store.paths.staging, &selection.paths.staging),
            (&store.paths.recovery, &selection.paths.recovery),
            (&store.paths.logs, &selection.paths.logs),
        ]
        .iter()
        .any(|(current, original)| current != original)
    {
        return Err(ApiError::new("stale_session", "Sign in again."));
    }
    Ok(database)
}

pub fn backup_location_get(store: &Store, session_id: &str) -> Result<Option<String>> {
    store.authorize(&store.generation(session_id)?, Gate::Admin)?;
    Ok(crate::daily_backup::second_location(&store.paths)?
        .and_then(|path| path.into_os_string().into_string().ok()))
}

pub fn backup_status(store: &Store, session_id: &str) -> Result<dto::BackupStatus> {
    store.authorize(&store.generation(session_id)?, Gate::Admin)?;
    let database = store.database.as_ref().ok_or_else(ApiError::internal)?;
    crate::daily_backup::status(database, &store.paths)
}

pub fn backup_location_begin(store: &Store, body: Value) -> Result<Option<BackupSelection>> {
    let request = dto::decode::<dto::AuthEnvelope<dto::BackupLocationSet>>(body)?.request;
    let selection = backup_selection(store, &request.session_id)?;
    if request.input.clear {
        store.before_write()?;
        crate::daily_backup::set_second_location(&store.paths, None)?;
        Ok(None)
    } else {
        Ok(Some(selection))
    }
}

pub fn complete_backup_location(
    store: &Store,
    selection: BackupSelection,
    selected: Result<Option<PathBuf>>,
) -> Result<Option<String>> {
    revalidate_selection(store, &selection)?;
    let Some(folder) = selected? else {
        return Ok(None);
    };
    crate::backup::validate_second_location(&folder, &store.paths)?;
    store.before_write()?;
    let chosen = crate::daily_backup::set_second_location(&store.paths, Some(&folder))?;
    // A copy right away, so the new folder is not empty until tomorrow. Its failure is logged and
    // told like any automatic copy's, and the folder stays chosen.
    let _ = crate::register::backup_warning(store, true);
    Ok(chosen)
}

/// Decode before any service/state effects. Release Store after receiving this
/// token, then call candidate::complete_legacy_import_selection under Store again.
pub fn import_prepare_begin(
    store: &mut Store,
    body: Value,
) -> Result<candidate::LegacyImportSelection> {
    let input = dto::decode::<PublicEnvelope<dto::ImportPrepare>>(body)?.input;
    candidate::begin_legacy_import_selection(store, input.language)
}

pub enum RestorePreparation {
    PickFile(candidate::RestoreSelection),
    DailyCopy(dto::Candidate),
}

/// Named copies are prepared under Store without opening a native picker.
pub fn restore_prepare_begin(store: &mut Store, body: Value) -> Result<RestorePreparation> {
    let input = dto::decode::<PublicEnvelope<dto::RestorePrepare>>(body)?.input;
    let session_id = input.session_id.as_deref();
    match input.daily_copy {
        Some(name) => candidate::prepare_daily_restore(store, session_id, &name)
            .map(RestorePreparation::DailyCopy),
        None => candidate::begin_restore_selection(store, session_id, input.language)
            .map(RestorePreparation::PickFile),
    }
}
