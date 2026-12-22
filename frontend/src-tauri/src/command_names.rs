// One inventory drives the manifest, handler registration, the command functions in `commands.rs`
// and the availability report.
macro_rules! with_commands {
    ($consumer:ident) => {
        $consumer! {
            implemented [auth_login, auth_me, auth_logout, auth_change_password, auth_reset_password],
            implemented [auth_activity, auth_lock, auth_unlock, auth_recover, recovery_code_get, recovery_code_create],
            implemented [users_list, user_create, user_update],
            implemented [products_list, variants_list, product_save, product_set_active, product_delete],
            implemented [variant_delete],
            implemented [settings_get, settings_save],
            implemented [audit_list],
            implemented [sales_list, sale_create, sale_cancel, sale_return],
            implemented [debts_list, debt_get, debt_create, debt_update, debt_delete, debt_payment_create, customer_payment_create],
            implemented [debts_outstanding, customer_ledger],
            implemented [customers_list, customer_create, customer_update, customer_merge, debt_payment_move, debt_payment_reverse],
            implemented [register_current, register_sessions, register_movements, register_open, register_close, register_count_fix, cash_movement_create],
            implemented [payments_history],
            implemented [sales_report],
            implemented [document_image],
            implemented [printers_list, print_document],
            implemented [operation_lookup, pending_operations_load, pending_operations_save, pending_operations_others],
            implemented [app_status, recovery_retry, setup_create, import_prepare, import_apply],
            implemented [backup_create, backup_location_get, backup_location_set, backup_status, daily_copies_list, failure_log_list],
            implemented [restore_prepare, restore_apply, candidate_discard],
        }
    };
}
pub(crate) use with_commands;

macro_rules! names {
    (@collect [$($all:ident),*] [$($implemented:ident),*];) => {
        pub const COMMAND_NAMES: &[&str] = &[$(stringify!($all)),*];
        pub const IMPLEMENTED_COMMANDS: &[&str] = &[$(stringify!($implemented)),*];
    };
    (@collect [$($all:ident),*] [$($implemented:ident),*];
        implemented [$($name:ident),*], $($rest:tt)*) => {
        names!(@collect [$($all,)* $($name),*] [$($implemented,)* $($name),*]; $($rest)*);
    };
    (@collect [$($all:ident),*] [$($implemented:ident),*];
        unavailable [$($name:ident),*], $($rest:tt)*) => {
        names!(@collect [$($all,)* $($name),*] [$($implemented),*]; $($rest)*);
    };
    ($($groups:tt)*) => {
        names!(@collect [] []; $($groups)*);
    };
}
self::with_commands!(names);
