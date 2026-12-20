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

commands! {
    "editor_shortcuts.close" => [CLOSE="Alt+Escape"];
    "editor_shortcuts.save" => [WRITE=sequence!(EX,ex::WRITE), SAVE="Ctrl+s"];
    "editor_shortcuts.open" => [EDIT=sequence!(EX,ex::EDIT)];
    "editor_shortcuts.quit" => [QUIT=sequence!(EX,ex::QUIT), QUIT_ALL=sequence!(EX,ex::QUIT_ALL), DISCARD=sequence!(QUIT,"!"), WRITE_QUIT=sequence!(EX,ex::WRITE_QUIT), EXIT=sequence!(EX,ex::EXIT)];
    "editor_shortcuts.definition" => [DEFINITION=sequence!(super::vim::normal::GOTO,"d"), GO_DEFINITION="Ctrl+]", EX_DEFINITION=sequence!(EX,ex::DEFINITION)];
    "shortcut_guide.hover" => [HOVER="K"];
    "shortcut_guide.symbols" => [OUTLINE=sequence!(super::vim::normal::GOTO,"O")];
    "shortcut_guide.diagnostic" => [PREV_DIAGNOSTIC=sequence!(super::vim::normal::PREVIOUS_GROUP,"d"), NEXT_DIAGNOSTIC=sequence!(super::vim::normal::NEXT_GROUP,"d"), FIRST_DIAGNOSTIC=sequence!(super::vim::normal::PREVIOUS_GROUP,"D"), LAST_DIAGNOSTIC=sequence!(super::vim::normal::NEXT_GROUP,"D")];
    "shortcut_guide.alternate" => [ALTERNATE="Ctrl+6", ALTERNATE_ALT="Ctrl+^"];
    "shortcut_guide.recent" => [RECENT="Ctrl+Tab"];
    "editor_shortcuts.clipboard_paste" => [PROMPT_PASTE="Ctrl+v", PASTE="Ctrl+Shift+v"];
    "shortcut_guide.tabs" => [TAB_SCROLL=SHIFT_WHEEL];
    "editor_shortcuts.scroll_horizontal" => [HORIZONTAL=TAB_SCROLL];
}
pub mod completion {
    commands! {
        "shortcut_guide.complete_move" => [NEXT="Ctrl+n", PREV="Ctrl+p", DOWN="Down", UP="Up"];
        "shortcut_guide.complete_accept" => [ACCEPT="Enter", TAB="Tab", CONFIRM="Ctrl+y"];
        "shortcut_guide.complete_cancel" => [CANCEL="Ctrl+e", DISMISS="Ctrl+z"];
    }
}
pub mod results {
    commands! { "shortcut_guide.result" => [OPEN="enter", CLOSE="q"]; }
}
pub mod scroll {
    pub const GOTO: &str = "g";
    pub const LINK_SUFFIX: &str = "x";
    commands! {
        "shortcut_guide.hover_focus" => [FOCUS=super::HOVER, QUIT="q"];
        "shortcut_guide.hover_move" => [LEFT="h", RIGHT="l", ARROW_LEFT="Left", ARROW_RIGHT="Right"];
        "shortcut_guide.hover_search" => [SEARCH="/", SUBMIT="Enter", NEXT="n", PREVIOUS="N"];
        "shortcut_guide.hover_link" => [OPEN_LINK=sequence!(GOTO,LINK_SUFFIX)];
        "shortcut_guide.hover_scroll" => [DOWN="j", UP="k", ARROW_DOWN="Down", ARROW_UP="Up", CLOSE="Escape"];
        "shortcut_guide.hover_page" => [PAGE_UP="PageUp", PAGE_DOWN="PageDown", BACK="Ctrl+b", FORWARD="Ctrl+f", HALF_UP="Ctrl+u", HALF_DOWN="Ctrl+d"];
        "shortcut_guide.hover_edge" => [FIRST=sequence!(GOTO,GOTO), LAST="G", HOME="Home", END="End"];
    }
}

pub mod preview {
    use super::scroll;
    commands! {
        "shortcut_guide.preview" => [DOWN=scroll::DOWN, UP=scroll::UP, FIRST=scroll::FIRST, LAST=scroll::LAST, ARROW_DOWN=scroll::ARROW_DOWN, ARROW_UP=scroll::ARROW_UP, HOME=scroll::HOME, END=scroll::END];
        "shortcut_guide.preview_page" => [BACK=scroll::BACK, FORWARD=scroll::FORWARD, HALF_UP=scroll::HALF_UP, HALF_DOWN=scroll::HALF_DOWN, PAGE_UP=scroll::PAGE_UP, PAGE_DOWN=scroll::PAGE_DOWN];
    }
}

pub const TABLES: &[&[super::Group]] = &[
    GROUPS,
    results::GROUPS,
    completion::GROUPS,
    scroll::GROUPS,
    preview::GROUPS,
];
