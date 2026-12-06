//! Global shortcuts displayed in their own help scope.

use super::super::{Shortcut, ShortcutKeys::Fixed};

/// Bindings shared by both panes, including normal-mode window navigation.
pub(super) const GLOBAL: &[Shortcut] = &[
    (
        Fixed("Ctrl+h / Ctrl+l"),
        "global_shortcuts.focus_horizontal",
    ),
    (Fixed("Ctrl+j / Ctrl+k"), "global_shortcuts.focus_vertical"),
    (Fixed("Ctrl+/"), "global_shortcuts.toggle_terminal"),
    (Fixed("Alt+f"), "global_shortcuts.fullscreen_content"),
    (Fixed("Alt+Shift+f"), "global_shortcuts.fullscreen_screen"),
    (Fixed("<leader>e"), "global_shortcuts.toggle_manager"),
    (Fixed("<leader>E"), "leader.open_file_picker"),
    (Fixed("<leader>L"), "global_shortcuts.change_language"),
    (Fixed("<leader>pa"), "global_shortcuts.open_start"),
    (Fixed("<leader>qq"), "leader.quit_app"),
    (Fixed("Alt+h/l  Alt+k/j"), "global_shortcuts.switch_project"),
    (
        Fixed("Ctrl+Alt+h/l/k/j"),
        "global_shortcuts.reorder_project",
    ),
    (
        Fixed("Ctrl+Alt+Home/End"),
        "global_shortcuts.move_project_to_end",
    ),
    (Fixed("<leader>?"), "global_shortcuts.open_help"),
    (Fixed("F5"), "global_shortcuts.refresh"),
    (Fixed("F6 / Shift+F6"), "global_shortcuts.cycle_cursor"),
    (Fixed("F7"), "global_shortcuts.reload_cursor"),
];
