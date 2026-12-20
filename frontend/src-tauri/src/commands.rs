use crate::{
    candidate, dispatch,
    dto::{self, AppStatus, BackupResult, Candidate, Empty, Printed, PublicEnvelope},
    error::{ApiError, Result},
    maintenance_commands::{self, RestorePreparation},
    print_commands,
    state::AppState,
};
use serde_json::Value;
use tauri_plugin_dialog::DialogExt;

fn local_dialog_path(file: tauri_plugin_dialog::FilePath) -> Option<std::path::PathBuf> {
    let path = file.into_path().ok()?;
    if !path.is_absolute()
        || !matches!(path.components().next(), Some(std::path::Component::Prefix(p))
            if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return None;
    }
    Some(path)
}

fn json_body(request: &tauri::ipc::Request<'_>) -> Result<Value> {
    let tauri::ipc::InvokeBody::Json(body) = request.body() else {
        return Err(ApiError::validation(
            "input",
            "Expected a JSON command envelope.",
        ));
    };
    Ok(body.clone())
}

fn empty_input(request: &tauri::ipc::Request<'_>) -> Result<Empty> {
    Ok(dto::decode::<PublicEnvelope<Empty>>(json_body(request)?)?.input)
}

// `generate_handler!` needs one named function per command. Every command that
// `dispatch::execute` routes has the same body, so this writes it once for each name in the
// inventory. The first arms skip the commands in `dispatch::NOT_ROUTED`, which are written by
// hand below. A name missing from `dispatch::execute` answers `internal`;
// `tests/app_checks.rs` fails on it.
macro_rules! routed_command {
    (app_status) => {};
    (import_prepare) => {};
    (backup_create) => {};
    (backup_location_set) => {};
    (restore_prepare) => {};
    (print_document) => {};
    ($name:ident) => {
        #[tauri::command]
        pub async fn $name(
            state: tauri::State<'_, AppState>,
            request: tauri::ipc::Request<'_>,
        ) -> Result<Value> {
            let body = json_body(&request)?;
            state
                .blocking(move |store| dispatch::execute(store, stringify!($name), body))
                .await
        }
    };
}

macro_rules! routed_commands {
    ($($availability:ident [$($name:ident),*]),* $(,)?) => {
        $($(routed_command!($name);)*)*
    };
}

crate::command_names::with_commands!(routed_commands);

// The shop data is read under the Store lock; drawing and sending the paper happen after it
// is released, so a slow printer never holds up the till.
#[tauri::command]
pub async fn print_document(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Printed> {
    let body = json_body(&request)?;
    let job = state
        .blocking(move |store| print_commands::print_prepare(store, body))
        .await?;
    tauri::async_runtime::spawn_blocking(move || job.send())
        .await
        .map_err(|_| ApiError::internal())?
}

// Not through `dispatch`: it must still answer with a Recovery status when the Store lock is
// broken.
#[tauri::command]
pub async fn app_status(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<AppStatus> {
    let input = empty_input(&request)?;
    state.app_status(input).await
}

#[tauri::command]
pub async fn import_prepare(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Option<Candidate>> {
    let body = json_body(&request)?;
    let selection = state
        .blocking(move |store| maintenance_commands::import_prepare_begin(store, body))
        .await?;
    let title = match selection.language {
        dto::Language::Ar => "اختر ملف بيانات المحل القديم",
        dto::Language::En => "Choose the old shop database",
    };
    // The plugin's blocking callback bridge must run off the main thread.
    // This worker owns no Store lock; the plugin schedules its native UI itself.
    let selected = tauri::async_runtime::spawn_blocking(move || {
        app.dialog().file().set_title(title).blocking_pick_file()
    })
    .await
    .map_err(|_| ApiError::internal())?;
    let selected = selected
        .map(|file| {
            local_dialog_path(file).ok_or_else(|| {
                ApiError::new("import_invalid", "The selected legacy database is invalid.")
            })
        })
        .transpose()?;
    state
        .blocking(move |store| {
            candidate::complete_legacy_import_selection(store, selection, selected)
        })
        .await
}

#[tauri::command]
pub async fn backup_create(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Option<BackupResult>> {
    let body = json_body(&request)?;
    let selection = state
        .blocking(move |store| maintenance_commands::backup_create_begin(store, body))
        .await?;
    let basename = selection.suggested_basename().to_owned();
    let title = match selection.language {
        dto::Language::Ar => "احفظ نسخة احتياطية",
        dto::Language::En => "Save a backup",
    };
    // The native blocking bridge owns no Store lock and runs off the main thread.
    let selected = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title(title)
            .set_file_name(basename)
            .add_filter("Safqa backup", &["sqlite3"])
            .blocking_save_file()
    })
    .await
    .map_err(|_| ApiError::internal())?;
    let selected = selected
        .map(|file| {
            local_dialog_path(file).ok_or_else(|| {
                ApiError::new("invalid_backup", "The backup destination is invalid.")
            })
        })
        .transpose();
    state
        .blocking(move |store| {
            maintenance_commands::complete_backup_selection(store, selection, selected)
        })
        .await
}

#[tauri::command]
pub async fn backup_location_set(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Option<String>> {
    let body = json_body(&request)?;
    let action = state
        .blocking(move |store| maintenance_commands::backup_location_begin(store, body))
        .await?;
    let Some(selection) = action else {
        return Ok(None);
    };
    let title = match selection.language {
        dto::Language::Ar => "اختر مجلد النسخ الاحتياطي الثاني",
        dto::Language::En => "Choose the second backup folder",
    };
    let selected = tauri::async_runtime::spawn_blocking(move || {
        app.dialog().file().set_title(title).blocking_pick_folder()
    })
    .await
    .map_err(|_| ApiError::internal())?;
    let selected = selected
        .map(|file| {
            local_dialog_path(file)
                .ok_or_else(|| ApiError::new("invalid_backup", "The backup location is invalid."))
        })
        .transpose();
    state
        .blocking(move |store| {
            maintenance_commands::complete_backup_location(store, selection, selected)
        })
        .await
}

#[tauri::command]
pub async fn restore_prepare(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Option<Candidate>> {
    let body = json_body(&request)?;
    let preparation = state
        .blocking(move |store| maintenance_commands::restore_prepare_begin(store, body))
        .await?;
    let selection = match preparation {
        RestorePreparation::DailyCopy(candidate) => return Ok(Some(candidate)),
        RestorePreparation::PickFile(selection) => selection,
    };
    let title = match selection.language {
        dto::Language::Ar => "اختر نسخة احتياطية للاستعادة",
        dto::Language::En => "Choose a backup to restore",
    };
    // Same off-main-thread native bridge as import, with no Store lock held.
    let selected = tauri::async_runtime::spawn_blocking(move || {
        app.dialog().file().set_title(title).blocking_pick_file()
    })
    .await
    .map_err(|_| ApiError::internal())?;
    let selected = selected
        .map(|file| {
            local_dialog_path(file)
                .ok_or_else(|| ApiError::new("invalid_backup", "The selected backup is invalid."))
        })
        .transpose();
    state
        .blocking(move |store| match selected {
            Ok(selected) => candidate::complete_restore_selection(store, selection, selected),
            Err(error) => {
                // Even an unusable dialog path must recheck the original authority.
                candidate::complete_restore_selection(store, selection, None)?;
                Err(error)
            }
        })
        .await
}
