//! Default physical chords for text documents when the project has Vim turned off.
use nanobug::shortcuts::bindings::{Binding, Layer};
use serde_json::json;

fn plain(key: &str, id: &str) -> Binding {
    Binding::new(Layer::Profile, key, id)
        .expect("plain editing chord")
        .focus("editor")
        .mode("plain")
        .when("!vim.enabled")
        .expect("plain editor context")
}

pub(super) const MOVEMENTS: [(&str, &str); 12] = [
    ("Left", "left"),
    ("Right", "right"),
    ("Home", "home"),
    ("End", "end"),
    ("Up", "up"),
    ("Down", "down"),
    ("PageUp", "page_up"),
    ("PageDown", "page_down"),
    ("Ctrl+Left", "word_left"),
    ("Ctrl+Right", "word_right"),
    ("Ctrl+Home", "document_start"),
    ("Ctrl+End", "document_end"),
];

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    let first = bindings.len();
    for (key, to) in MOVEMENTS {
        bindings.push(plain(key, "edit.move").args(json!({"to":to})));
        bindings.push(plain(&format!("Shift+{key}"), "edit.select").args(json!({"to":to})));
    }
    for (key, id) in [
        ("Ctrl+c", "edit.copy"),
        ("Ctrl+x", "edit.cut"),
        ("Ctrl+v", "edit.paste"),
        ("Ctrl+Shift+v", "edit.paste"),
        ("Shift+Insert", "edit.paste"),
        ("Ctrl+Insert", "edit.copy"),
        ("Shift+Delete", "edit.cut"),
        ("Ctrl+a", "edit.select_all"),
        ("Ctrl+f", "search.open"),
        ("F3", "search.next"),
        ("Shift+F3", "search.previous"),
        ("Ctrl+z", "edit.undo"),
        ("Ctrl+y", "edit.redo"),
        ("Ctrl+Shift+z", "edit.redo"),
        ("Escape", "edit.clear_selection"),
        ("Backspace", "edit.backspace"),
        ("Delete", "edit.delete"),
        ("Ctrl+Backspace", "edit.delete_previous_word"),
        ("Ctrl+Delete", "edit.delete_next_word"),
        ("Enter", "edit.newline"),
        ("Tab", "edit.indent"),
    ] {
        bindings.push(plain(key, id));
    }
    bindings.push(
        plain("/", "search.open")
            .when("results.active && !vim.enabled")
            .expect("plain results"),
    );
    for (key, id) in [
        ("Enter", "search.next"),
        ("Shift+Enter", "search.previous"),
        ("F3", "search.next"),
        ("Shift+F3", "search.previous"),
        ("Escape", "search.close"),
        ("Backspace", "edit.backspace"),
        ("Delete", "edit.delete"),
        ("Ctrl+v", "edit.paste"),
        ("Shift+Insert", "edit.paste"),
        #[cfg(target_os = "macos")]
        ("Meta+v", "edit.paste"),
    ] {
        bindings.push(plain(key, id).mode("search"));
    }
    for (key, to) in &MOVEMENTS[..4] {
        bindings.push(
            plain(key, "edit.move")
                .mode("search")
                .args(json!({"to":to})),
        );
    }
    #[cfg(target_os = "macos")]
    {
        for (key, id) in [
            ("Meta+c", "edit.copy"),
            ("Meta+x", "edit.cut"),
            ("Meta+v", "edit.paste"),
            ("Meta+a", "edit.select_all"),
            ("Meta+s", "file.save"),
            ("Meta+z", "edit.undo"),
            ("Meta+f", "search.open"),
            ("Meta+g", "search.next"),
            ("Meta+Shift+g", "search.previous"),
            ("Meta+Shift+z", "edit.redo"),
            ("Alt+Backspace", "edit.delete_previous_word"),
            ("Alt+Delete", "edit.delete_next_word"),
        ] {
            bindings.push(plain(key, id));
        }
        for (key, to) in [
            ("Alt+Left", "word_left"),
            ("Alt+Right", "word_right"),
            ("Meta+Left", "home"),
            ("Meta+Right", "end"),
            ("Meta+Up", "document_start"),
            ("Meta+Down", "document_end"),
        ] {
            bindings.push(plain(key, "edit.move").args(json!({"to":to})));
            bindings.push(plain(&format!("Shift+{key}"), "edit.select").args(json!({"to":to})));
        }
    }
    // Text in the picker and a panel has an independent input owner. Preserve
    // their own Escape (return to the list) and Tab on read-only panes.
    for index in first..bindings.len() {
        let mut binding = bindings[index].clone();
        match binding.command.as_deref() {
            Some("edit.clear_selection") => continue,
            Some("edit.indent" | "edit.newline") => binding.text = Some(true),
            _ => {}
        }
        bindings.push(binding.clone().focus("native"));
        if binding.command.as_deref() != Some("file.save") {
            bindings.push(binding.focus("picker").modal("picker"));
        }
    }
}
