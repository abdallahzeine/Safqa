pub use crate::command_names::{COMMAND_NAMES as COMMANDS, IMPLEMENTED_COMMANDS};

pub fn inventory() -> serde_json::Value {
    serde_json::json!({
        "commands": COMMANDS,
        "implemented": IMPLEMENTED_COMMANDS,
        "unavailable": COMMANDS.iter().filter(|name| !IMPLEMENTED_COMMANDS.contains(name)).collect::<Vec<_>>(),
        "initial_ddl_sha256": crate::db::sha256(crate::migrations::MIGRATIONS[0].sql.as_bytes()),
    })
}
