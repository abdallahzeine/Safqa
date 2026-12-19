pub mod audit;
pub mod audit_commands;
pub mod auth;
pub mod auth_commands;
pub mod backup;
pub mod cancellation;
pub mod candidate;
pub mod catalog;
pub mod catalog_commands;
pub mod checkout;
pub mod command_inventory;
pub mod command_names;
#[cfg(feature = "desktop")]
pub mod commands;
pub mod customer_payments;
#[cfg(windows)]
pub mod customers;
pub mod daily_backup;
pub mod db;
pub mod debt_commands;
pub mod debt_payments;
pub mod debt_statement;
pub mod debt_writes;
pub mod debts;
#[cfg(feature = "maintenance-cli")]
pub mod development;
pub mod document_commands;
pub mod document_format;
pub mod document_read;
pub mod document_texts;
pub mod documents;
pub mod dto;
pub mod error;
pub mod failure_log;
pub mod import;
pub mod legacy_snapshot;
#[cfg(windows)]
mod local_storage;
pub mod maintenance;
pub mod maintenance_commands;
#[cfg(feature = "maintenance-cli")]
pub mod maintenance_data;
pub mod migrations;
pub mod money;
pub mod operation_commands;
pub mod operations;
pub mod password;
#[cfg(windows)]
mod payment_corrections;
mod period_rule;
#[cfg(windows)]
pub mod print_commands;
pub mod printer;
mod printing;
pub mod receipt_texts;
pub mod recovery;
pub mod register;
pub mod register_commands;
pub mod render;
pub mod report_commands;
pub mod reports;
pub mod restore;
pub mod sales;
pub mod sales_commands;
mod search;
pub mod settings;
pub mod settings_commands;
pub mod setup;
pub mod staff;
pub mod staff_commands;
pub mod state;
pub mod time;

/// The folder that holds all shop data. Only in a debug build can `override_dir`
/// (the `SAFQA_DATA_DIR` setting) point the app somewhere else, so the dev app can run
/// on a temp folder. A release build always uses the normal app folder, so the shop's
/// exe can never be redirected.
pub fn data_root(
    override_dir: Option<std::ffi::OsString>,
    app_local: std::path::PathBuf,
) -> std::path::PathBuf {
    match override_dir {
        Some(dir) if cfg!(debug_assertions) && !dir.is_empty() => dir.into(),
        _ => app_local,
    }
}

#[cfg(feature = "desktop")]
use tauri::Manager;

#[cfg(feature = "desktop")]
fn local_navigation(url: &tauri::Url) -> bool {
    let packaged = (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
        || (url.scheme() == "http"
            && url.host_str() == Some("tauri.localhost")
            && url.port().is_none());
    let development = cfg!(debug_assertions)
        && url.scheme() == "http"
        && url.host_str() == Some("localhost")
        && url.port() == Some(5173);
    packaged || development
}

#[cfg(feature = "desktop")]
macro_rules! desktop_handler {
    ($($availability:ident [$($name:ident),*]),* $(,)?) => {
        tauri::generate_handler![
            $($(commands::$name,)*)*
        ]
    };
}

#[cfg(feature = "desktop")]
pub fn run() {
    tauri::Builder::default()
        // Plugin ownership is established before setup resolves/opens SQLite.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let app_local = app.path().app_local_data_dir().map_err(|_| {
                error::ApiError::new("storage_error", "Application storage is unavailable.")
            })?;
            let root = data_root(std::env::var_os("SAFQA_DATA_DIR"), app_local);
            let mut store = state::Store::startup(db::Paths::app_local(root));
            let handle = app.handle().clone();
            store.backup_events = Some(std::sync::Arc::new(move |warning| {
                use tauri::Emitter;
                let _ = handle.emit("safqa:daily-backup-warning", warning);
            }));
            app.manage(state::AppState::new(store));
            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|w| w.label == "main")
                .ok_or("main window configuration is missing")?;
            tauri::WebviewWindowBuilder::from_config(app, config)?
                .on_navigation(local_navigation)
                .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
                .build()?;
            Ok(())
        })
        .invoke_handler(command_names::with_commands!(desktop_handler))
        .run(tauri::generate_context!())
        .expect("Safqa desktop runtime could not start");
}
