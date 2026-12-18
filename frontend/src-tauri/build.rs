#[path = "src/command_names.rs"]
mod command_names;
use command_names::{COMMAND_NAMES, IMPLEMENTED_COMMANDS};

fn main() {
    for file in [
        "permissions/pos.toml",
        "src/command_names.rs",
        "tauri.conf.json",
        "capabilities/main.json",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    let permissions = std::fs::read_to_string("permissions/pos.toml").expect("POS permission file");
    let allow = permissions
        .split_once("commands.allow = [")
        .expect("command permission list")
        .1;
    let permission_names: Vec<_> = allow
        .split(']')
        .next()
        .unwrap()
        .lines()
        .map(|line| line.trim().trim_end_matches(',').trim_matches('"'))
        .filter(|line| !line.is_empty())
        .collect();
    assert_eq!(COMMAND_NAMES.len(), 71, "contract command inventory");
    assert_eq!(
        COMMAND_NAMES
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        71,
        "duplicate command"
    );
    assert_eq!(permission_names, COMMAND_NAMES, "permission/manifest drift");
    assert_eq!(
        IMPLEMENTED_COMMANDS
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        IMPLEMENTED_COMMANDS.len(),
        "duplicate implemented command"
    );
    assert!(
        IMPLEMENTED_COMMANDS
            .iter()
            .all(|name| COMMAND_NAMES.contains(name)),
        "implemented command missing from contract inventory"
    );
    #[cfg(feature = "desktop")]
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMAND_NAMES)),
    )
    .expect("Tauri build configuration");
}
