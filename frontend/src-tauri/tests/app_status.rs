//! The status the desktop window asks for, through the function its command calls.
#![cfg(feature = "desktop")]

use safqa::{
    db::Paths,
    dto::{AppStatus, Empty, RecoveryReason},
    state::{AppState, Store},
};

#[test]
fn a_broken_storage_lock_is_reported_as_recovery_not_as_an_error() {
    let folder = tempfile::tempdir().expect("temp folder");
    let state = AppState::new(Store::startup(Paths::app_local(
        folder.path().to_path_buf(),
    )));
    let shared = state.store.clone();
    std::thread::spawn(move || {
        let _held = shared.lock().expect("lock");
        panic!("poison the storage lock on purpose");
    })
    .join()
    .expect_err("the thread must panic");

    let status = tauri::async_runtime::block_on(state.app_status(Empty {}));

    assert!(
        matches!(
            status,
            Ok(AppStatus::Recovery {
                schema_version: None,
                dataset_epoch: None,
                reason: RecoveryReason::StorageError,
            })
        ),
        "{status:?}"
    );
}
