//! Consumers of the registry must see the same sequences as the dispatchers.
use nanobug_shortcuts::{editor, global, vim};

#[test]
fn command_groups_retain_composed_and_physical_bindings() {
    let save = editor::GROUPS
        .iter()
        .find(|group| group.description == "editor_shortcuts.save")
        .expect("save commands");
    assert_eq!(save.keys, &[":w", "Ctrl+s"]);
    assert_eq!(
        editor::WRITE,
        format!("{}{}", vim::normal::EX, editor::ex::WRITE)
    );
    assert_eq!(
        global::function_key("f6", true),
        Some(global::CURSOR_PREVIOUS)
    );
    assert_eq!(global::function_key("F6", false), Some(global::CURSOR_NEXT));
    assert_eq!(global::function_key("F12", false), None);
}

#[test]
fn shortcut_tables_have_no_empty_bindings_or_description_keys() {
    for group in vim::TABLES
        .iter()
        .flat_map(|groups| groups.iter())
        .chain(editor::GROUPS)
        .chain(global::GROUPS)
    {
        assert!(!group.description.is_empty());
        assert!(!group.keys.is_empty(), "{}", group.description);
        assert!(
            group.keys.iter().all(|key| !key.is_empty()),
            "{}",
            group.description
        );
    }
}
