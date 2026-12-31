//! Editor host commands, separated by focus owner to preserve overlapping keys.
pub mod ex {
    pub const WRITE: &str = "w";
    pub const EDIT: &str = "e";
    pub const QUIT: &str = "q";
    pub const QUIT_ALL: &str = "qa";
    pub const WRITE_QUIT: &str = "wq";
    pub const EXIT: &str = "x";
    pub const DEFINITION: &str = "definition";
}
use super::vim::normal::EX;
pub const SHIFT_WHEEL: &str = "Shift+Wheel";

/// Wheel gestures retain Shift even if the OS also reports horizontal deltas.
pub fn wheel_matches(binding: &str, shift: bool) -> bool {
    binding == if shift { SHIFT_WHEEL } else { "Wheel" }
}

// Literal grammar for Vim's parser, including :normal. Interactive help reads
// the active binding instead, so remaps and masks supersede these defaults.
pub const DEFINITION: &str = sequence!(super::vim::normal::GOTO, "d");
pub const GO_DEFINITION: &str = "Ctrl+]";
pub const HOVER: &str = "K";
pub const OUTLINE: &str = sequence!(super::vim::normal::GOTO, "O");
pub const PREV_DIAGNOSTIC: &str = sequence!(super::vim::normal::PREVIOUS_GROUP, "d");
pub const NEXT_DIAGNOSTIC: &str = sequence!(super::vim::normal::NEXT_GROUP, "d");
pub const FIRST_DIAGNOSTIC: &str = sequence!(super::vim::normal::PREVIOUS_GROUP, "D");
pub const LAST_DIAGNOSTIC: &str = sequence!(super::vim::normal::NEXT_GROUP, "D");

commands! {
    "editor_shortcuts.close" => [CLOSE="Alt+Escape"];
    "editor_shortcuts.save" => [WRITE=sequence!(EX,ex::WRITE), SAVE="Ctrl+s"];
    "editor_shortcuts.open" => [EDIT=sequence!(EX,ex::EDIT)];
    "editor_shortcuts.quit" => [QUIT=sequence!(EX,ex::QUIT), QUIT_ALL=sequence!(EX,ex::QUIT_ALL), DISCARD=sequence!(QUIT,"!"), WRITE_QUIT=sequence!(EX,ex::WRITE_QUIT), EXIT=sequence!(EX,ex::EXIT)];
    "editor_shortcuts.definition" => [EX_DEFINITION=sequence!(EX,ex::DEFINITION)];
    "shortcut_guide.alternate" => [ALTERNATE="Ctrl+6", ALTERNATE_ALT="Ctrl+^"];
    "shortcut_guide.recent" => [RECENT="Ctrl+Tab"];
    "editor_shortcuts.clipboard_paste" => [PROMPT_PASTE="Ctrl+v", PASTE="Ctrl+Shift+v"];
    "shortcut_guide.tabs" => [TAB_SCROLL=SHIFT_WHEEL];
    "editor_shortcuts.scroll_horizontal" => [HORIZONTAL=TAB_SCROLL];
}
pub const TABLES: &[&[super::Group]] = &[GROUPS];
