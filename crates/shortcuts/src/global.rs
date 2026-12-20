//! Workspace bindings shared by all panes.
commands! {
    "global_shortcuts.activity" => [ACTIVITY_FILES="Alt+e", ACTIVITY_HISTORY="Alt+t", ACTIVITY_PLUGINS="Alt+p", ACTIVITY_SETTINGS="Alt+s"];
    "global_shortcuts.focus_horizontal" => [FOCUS_LEFT="Ctrl+h", FOCUS_DOWN="Ctrl+j", FOCUS_UP="Ctrl+k", FOCUS_RIGHT="Ctrl+l"];
    "shortcut_guide.resize" => [GROW_HEIGHT="Ctrl+Up", SHRINK_HEIGHT="Ctrl+Down", SHRINK_WIDTH="Ctrl+Left", GROW_WIDTH="Ctrl+Right"];
    "global_shortcuts.toggle_terminal" => [TERMINAL="Ctrl+/"];
    "global_shortcuts.fullscreen_content" => [MAXIMIZE="Alt+f", FULLSCREEN="Alt+Shift+f"];
    "global_shortcuts.switch_project" => [PREVIOUS="Alt+h", PREVIOUS_ALT="Alt+k", NEXT="Alt+l", NEXT_ALT="Alt+j"];
    "global_shortcuts.reorder_project" => [MOVE_LEFT="Ctrl+Alt+h", MOVE_LEFT_ALT="Ctrl+Alt+k", MOVE_RIGHT="Ctrl+Alt+l", MOVE_RIGHT_ALT="Ctrl+Alt+j"];
    "global_shortcuts.move_project_to_end" => [FIRST="Ctrl+Alt+Home", LAST="Ctrl+Alt+End"];
    "global_shortcuts.refresh" => [REFRESH="F5"];
    "global_shortcuts.cycle_cursor" => [CURSOR_NEXT="F6", CURSOR_PREVIOUS="Shift+F6"];
    "global_shortcuts.reload_cursor" => [RELOAD="F7"];
}

pub mod terminal {
    pub const PREFIX: &str = "Ctrl+\\";
    pub const REVIEW_KEY: &str = "Ctrl+n";
    pub const ONCE_KEY: &str = "Ctrl+o";
    commands! {
        "shortcut_guide.terminal_mode" => [REVIEW="Escape", NORMAL=sequence!(PREFIX," ",REVIEW_KEY), INSERT="i", APPEND="a", INSERT_UPPER="I", APPEND_UPPER="A"];
        "shortcut_guide.terminal_once" => [SEND_ESCAPE="Ctrl+[", ONCE=sequence!(PREFIX," ",ONCE_KEY)];
        "shortcut_guide.terminal_paste" => [PASTE="Ctrl+Shift+v"];
    }
}

/// Function keys are reserved even when an extra modifier is held.
/// Shift reverses cursor cycling.
pub fn function_key(raw: &str, shift: bool) -> Option<&'static str> {
    let key = [REFRESH, CURSOR_NEXT, RELOAD]
        .into_iter()
        .find(|name| name.eq_ignore_ascii_case(raw))?;
    Some(if shift && key == CURSOR_NEXT {
        CURSOR_PREVIOUS
    } else {
        key
    })
}
