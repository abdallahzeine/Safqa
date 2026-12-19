use crate::{
    audit_commands, auth_commands, candidate, catalog_commands, debt_commands, document_commands,
    documents::Doc,
    dto::{
        self, AppStatus, AuditEntry, AuthSession, BackupResult, Candidate, CashMovementCreated,
        CustomerLedger, CustomerPaymentCreated, DailyCopy, Debt, DebtCreated, DebtPaymentCreated,
        DeleteResult,
        DocumentImage, Empty,
        OperationLookup, Outstanding, Page, PasswordReset, PosUser, Printed, PrinterInfo, Product,
        PublicEnvelope, Receipt, RegisterClosed, RegisterCurrent, RegisterMovement, RegisterOpened,
        RegisterSession, SaleCancelled, SaleCreated, SalesPage, SalesReport, Setting,
        UnifiedPayment, Variant,
    },
    error::{ApiError, Result},
    maintenance_commands::{self, RestorePreparation},
    operation_commands, print_commands, register_commands, report_commands, sales_commands,
    settings_commands, staff_commands,
    state::AppState,
};
use tauri::Emitter;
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

fn json_body(request: &tauri::ipc::Request<'_>) -> Result<serde_json::Value> {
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

#[tauri::command]
pub async fn auth_login(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<AuthSession> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| auth_commands::auth_login(store, body))
        .await
}

#[tauri::command]
pub async fn auth_me(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<AuthSession> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| auth_commands::auth_me(store, body))
        .await
}

#[tauri::command]
pub async fn auth_logout(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<()> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| auth_commands::auth_logout(store, body))
        .await
}

#[tauri::command]
pub async fn auth_change_password(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<AuthSession> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| auth_commands::auth_change_password(store, body))
        .await
}

#[tauri::command]
pub async fn auth_reset_password(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<PasswordReset> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| auth_commands::auth_reset_password(store, body))
        .await
}

#[tauri::command]
pub async fn auth_activity(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<()> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| auth_commands::auth_activity(store, body))
        .await
}

#[tauri::command]
pub async fn auth_lock(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<()> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| auth_commands::auth_lock(store, body))
        .await
}

#[tauri::command]
pub async fn auth_unlock(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<AuthSession> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| auth_commands::auth_unlock(store, body))
        .await
}

#[tauri::command]
pub async fn auth_recover(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<dto::Recovered> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| auth_commands::auth_recover(store, body))
        .await
}

#[tauri::command]
pub async fn recovery_code_get(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<dto::RecoveryCodeStatus> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| auth_commands::recovery_code_get(store, body))
        .await
}

#[tauri::command]
pub async fn recovery_code_create(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<dto::RecoveryCodeCreated> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| auth_commands::recovery_code_create(store, body))
        .await
}

#[tauri::command]
pub async fn users_list(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<PosUser>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| staff_commands::users_list(store, body))
        .await
}

#[tauri::command]
pub async fn user_create(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<PosUser> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| staff_commands::user_create(store, body))
        .await
}

#[tauri::command]
pub async fn user_update(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<PosUser> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| staff_commands::user_update(store, body))
        .await
}

#[tauri::command]
pub async fn products_list(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<Product>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| catalog_commands::products_list(store, body))
        .await
}

#[tauri::command]
pub async fn variants_list(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<Variant>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| catalog_commands::variants_list(store, body))
        .await
}

#[tauri::command]
pub async fn product_save(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Product> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| catalog_commands::product_save(store, body))
        .await
}

#[tauri::command]
pub async fn product_set_active(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Product> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| catalog_commands::product_set_active(store, body))
        .await
}

#[tauri::command]
pub async fn product_delete(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<crate::dto::DeleteResult> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| catalog_commands::product_delete(store, body))
        .await
}

#[tauri::command]
pub async fn variant_delete(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<crate::dto::DeleteResult> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| catalog_commands::variant_delete(store, body))
        .await
}

#[tauri::command]
pub async fn settings_get(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<Setting>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| settings_commands::settings_get(store, body))
        .await
}

#[tauri::command]
pub async fn settings_save(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<Setting>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| settings_commands::settings_save(store, body))
        .await
}

#[tauri::command]
pub async fn audit_list(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Page<AuditEntry>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| audit_commands::audit_list(store, body))
        .await
}

#[tauri::command]
pub async fn sales_list(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<SalesPage> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| sales_commands::sales_list(store, body))
        .await
}

#[tauri::command]
pub async fn sale_create(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<SaleCreated> {
    let body = json_body(&request)?;
    let (result, warning) = state
        .blocking(move |store| {
            let mut warning = None;
            let result = sales_commands::sale_create(store, body, &mut warning);
            Ok((result, warning))
        })
        .await?;
    if let Some(warning) = warning {
        let _ = app.emit("safqa:daily-backup-warning", &warning);
    }
    result
}

#[tauri::command]
pub async fn sale_cancel(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<SaleCancelled> {
    let body = json_body(&request)?;
    let (result, warning) = state
        .blocking(move |store| {
            let mut warning = None;
            let result = sales_commands::sale_cancel(store, body, &mut warning);
            Ok((result, warning))
        })
        .await?;
    if let Some(warning) = warning {
        let _ = app.emit("safqa:daily-backup-warning", &warning);
    }
    result
}

#[tauri::command]
pub async fn sale_return(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<SaleCancelled> {
    let body = json_body(&request)?;
    let (result, warning) = state
        .blocking(move |store| {
            let mut warning = None;
            let result = sales_commands::sale_return(store, body, &mut warning);
            Ok((result, warning))
        })
        .await?;
    if let Some(warning) = warning {
        let _ = app.emit("safqa:daily-backup-warning", &warning);
    }
    result
}

#[tauri::command]
pub async fn debts_list(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Page<Debt>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| debt_commands::debts_list(store, body))
        .await
}

#[tauri::command]
pub async fn debt_get(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Debt> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| debt_commands::debt_get(store, body))
        .await
}

#[tauri::command]
pub async fn debt_create(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<DebtCreated> {
    let body = json_body(&request)?;
    let (result, warning) = state
        .blocking(move |store| {
            let mut warning = None;
            let result = debt_commands::debt_create(store, body, &mut warning);
            Ok((result, warning))
        })
        .await?;
    if let Some(warning) = warning {
        let _ = app.emit("safqa:daily-backup-warning", &warning);
    }
    result
}

#[tauri::command]
pub async fn debt_update(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Debt> {
    let body = json_body(&request)?;
    let (result, warning) = state
        .blocking(move |store| {
            let mut warning = None;
            let result = debt_commands::debt_update(store, body, &mut warning);
            Ok((result, warning))
        })
        .await?;
    if let Some(warning) = warning {
        let _ = app.emit("safqa:daily-backup-warning", &warning);
    }
    result
}

#[tauri::command]
pub async fn debt_delete(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<DeleteResult> {
    let body = json_body(&request)?;
    let (result, warning) = state
        .blocking(move |store| {
            let mut warning = None;
            let result = debt_commands::debt_delete(store, body, &mut warning);
            Ok((result, warning))
        })
        .await?;
    if let Some(warning) = warning {
        let _ = app.emit("safqa:daily-backup-warning", &warning);
    }
    result
}

#[tauri::command]
pub async fn debt_payment_create(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<DebtPaymentCreated> {
    let body = json_body(&request)?;
    let (result, warning) = state
        .blocking(move |store| {
            let mut warning = None;
            let result = debt_commands::debt_payment_create(store, body, &mut warning);
            Ok((result, warning))
        })
        .await?;
    if let Some(warning) = warning {
        let _ = app.emit("safqa:daily-backup-warning", &warning);
    }
    result
}

#[tauri::command]
pub async fn customer_payment_create(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<CustomerPaymentCreated> {
    let body = json_body(&request)?;
    let (result, warning) = state
        .blocking(move |store| {
            let mut warning = None;
            let result = debt_commands::customer_payment_create(store, body, &mut warning);
            Ok((result, warning))
        })
        .await?;
    if let Some(warning) = warning {
        let _ = app.emit("safqa:daily-backup-warning", &warning);
    }
    result
}

#[tauri::command]
pub async fn debts_outstanding(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<Outstanding>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| debt_commands::debts_outstanding(store, body))
        .await
}

#[tauri::command]
pub async fn customer_ledger(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<CustomerLedger> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| debt_commands::customer_ledger(store, body))
        .await
}

#[tauri::command]
pub async fn debt_statement(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Receipt> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| debt_commands::debt_statement(store, body))
        .await
}

#[tauri::command]
pub async fn customers_list(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<crate::customers::Account>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| crate::customers::customers_list(store, body))
        .await
}

#[tauri::command]
pub async fn customer_create(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<crate::customers::Account> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| crate::customers::customer_create(store, body))
        .await
}

#[tauri::command]
pub async fn customer_update(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<crate::customers::Account> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| crate::customers::customer_update(store, body))
        .await
}

#[tauri::command]
pub async fn customer_merge(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<crate::customers::CorrectionResult> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| crate::customers::customer_merge(store, body))
        .await
}

#[tauri::command]
pub async fn debt_payment_move(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<crate::customers::CorrectionResult> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| crate::customers::debt_payment_move(store, body))
        .await
}

#[tauri::command]
pub async fn debt_payment_reverse(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<crate::customers::CorrectionResult> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| crate::customers::debt_payment_reverse(store, body))
        .await
}

#[tauri::command]
pub async fn register_current(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<RegisterCurrent> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| register_commands::register_current(store, body))
        .await
}

#[tauri::command]
pub async fn register_sessions(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<RegisterSession>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| register_commands::register_sessions(store, body))
        .await
}

#[tauri::command]
pub async fn register_movements(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<RegisterMovement>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| register_commands::register_movements(store, body))
        .await
}

#[tauri::command]
pub async fn register_open(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<RegisterOpened> {
    let body = json_body(&request)?;
    let (result, warning) = state
        .blocking(move |store| {
            let mut warning = None;
            let result = register_commands::register_open(store, body, &mut warning);
            Ok((result, warning))
        })
        .await?;
    if let Some(warning) = warning {
        let _ = app.emit("safqa:daily-backup-warning", &warning);
    }
    result
}

#[tauri::command]
pub async fn register_close(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<RegisterClosed> {
    let body = json_body(&request)?;
    let (result, warning) = state
        .blocking(move |store| {
            let mut warning = None;
            let result = register_commands::register_close(store, body, &mut warning);
            Ok((result, warning))
        })
        .await?;
    if let Some(warning) = warning {
        let _ = app.emit("safqa:daily-backup-warning", &warning);
    }
    result
}

#[tauri::command]
pub async fn register_count_fix(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<crate::dto::RegisterCountFixed> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| register_commands::register_count_fix(store, body))
        .await
}

#[tauri::command]
pub async fn cash_movement_create(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<CashMovementCreated> {
    let body = json_body(&request)?;
    let (result, warning) = state
        .blocking(move |store| {
            let mut warning = None;
            let result = register_commands::cash_movement_create(store, body, &mut warning);
            Ok((result, warning))
        })
        .await?;
    if let Some(warning) = warning {
        let _ = app.emit("safqa:daily-backup-warning", &warning);
    }
    result
}

#[tauri::command]
pub async fn register_receipt(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Receipt> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| register_commands::register_receipt(store, body))
        .await
}

#[tauri::command]
pub async fn payments_history(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Page<UnifiedPayment>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| report_commands::payments_history(store, body))
        .await
}

#[tauri::command]
pub async fn sales_report(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<SalesReport> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| report_commands::sales_report(store, body))
        .await
}

#[tauri::command]
pub async fn document_get(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Doc> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| document_commands::document_get(store, body))
        .await
}

#[tauri::command]
pub async fn document_image(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<DocumentImage> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| document_commands::document_image(store, body))
        .await
}

#[tauri::command]
pub async fn printers_list(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<PrinterInfo>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| print_commands::printers_list(store, body))
        .await
}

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

#[tauri::command]
pub async fn operation_lookup(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<OperationLookup> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| operation_commands::operation_lookup(store, body))
        .await
}

#[tauri::command]
pub async fn pending_operations_load(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Option<String>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| operation_commands::pending_operations_load(store, body))
        .await
}

#[tauri::command]
pub async fn pending_operations_save(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<()> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| operation_commands::pending_operations_save(store, body))
        .await
}

#[tauri::command]
pub async fn app_status(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<AppStatus> {
    let input = empty_input(&request)?;
    state.app_status(input).await
}

#[tauri::command]
pub async fn recovery_retry(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<AppStatus> {
    let _input = empty_input(&request)?;
    state.blocking(|store| store.recovery_retry()).await
}

#[tauri::command]
pub async fn setup_create(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<dto::SetupCreated> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| maintenance_commands::setup_create(store, body))
        .await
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
pub async fn import_apply(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<AppStatus> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| maintenance_commands::import_apply(store, body))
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
pub async fn backup_location_get(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Option<String>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| maintenance_commands::backup_location_get(store, body))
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
pub async fn daily_copies_list(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<DailyCopy>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| maintenance_commands::daily_copies_list(store, body))
        .await
}

#[tauri::command]
pub async fn failure_log_list(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<crate::failure_log::FailureLogEntry>> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| crate::failure_log::failure_log_list(store, body))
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

#[tauri::command]
pub async fn restore_apply(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<AppStatus> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| maintenance_commands::restore_apply(store, body))
        .await
}

#[tauri::command]
pub async fn candidate_discard(
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<()> {
    let body = json_body(&request)?;
    state
        .blocking(move |store| maintenance_commands::candidate_discard(store, body))
        .await
}
