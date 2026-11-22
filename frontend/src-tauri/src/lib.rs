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
pub mod daily_backup;
pub mod db;
pub mod debt_commands;
pub mod debt_payments;
pub mod debt_statement;
pub mod debt_writes;
pub mod debts;
#[cfg(feature = "maintenance-cli")]
pub mod development;
pub mod dto;
pub mod error;
pub mod import;
pub mod legacy_snapshot;
pub mod maintenance;
pub mod maintenance_commands;
#[cfg(feature = "maintenance-cli")]
pub mod maintenance_data;
pub mod migrations;
pub mod money;
pub mod operation_commands;
pub mod operations;
pub mod password;
mod printing;
pub mod register;
pub mod register_commands;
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
            let root = app.path().app_local_data_dir().map_err(|_| {
                error::ApiError::new("storage_error", "Application storage is unavailable.")
            })?;
            app.manage(state::AppState::new(state::Store::startup(
                db::Paths::app_local(root),
            )));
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
