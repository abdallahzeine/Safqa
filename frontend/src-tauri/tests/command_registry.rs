//! The desktop handlers in `src/commands.rs` are exactly the commands of the one inventory.

use safqa::command_inventory::COMMANDS;

#[test]
fn every_tauri_command_attribute_is_one_named_command() {
    let source = include_str!("../src/commands.rs");
    let handlers: Vec<&str> = source
        .split("#[tauri::command]")
        .skip(1)
        .map(|after| {
            let signature = after.split('(').next().unwrap();
            signature.split_whitespace().last().unwrap()
        })
        .collect();
    assert_eq!(handlers, COMMANDS);
}
