//! Explorer browsing commands, including prefix continuations.
pub const GOTO: &str = "g";
pub const POSITION: &str = "z";
pub const TOP_KEY: &str = "t";
pub const BOTTOM_KEY: &str = "b";
commands! {
    "manager_shortcuts.move" => [DOWN="j", UP="k", ARROW_DOWN="down", ARROW_UP="up"];
    "manager_shortcuts.collapse" => [COLLAPSE="h", LEFT="left"];
    "manager_shortcuts.open" => [OPEN="l", ACCEPT="enter"];
    "manager_shortcuts.expand" => [EXPAND="right"];
    "manager_shortcuts.menu" => [MENU="m"];
    "manager_shortcuts.jump" => [FIRST=sequence!(GOTO,GOTO), LAST="G", HOME="home", END="end"];
    "manager_shortcuts.position" => [CENTER=sequence!(POSITION,POSITION), TOP=sequence!(POSITION,TOP_KEY), BOTTOM=sequence!(POSITION,BOTTOM_KEY)];
    "manager_shortcuts.mark" => [MARK="s", CLEAR="escape"];
    "manager_shortcuts.capture" => [COPY="c", CUT="x"];
    "manager_shortcuts.paste" => [PASTE="v"];
    "manager_shortcuts.undo_redo" => [UNDO="u", REDO="Ctrl+r"];
}
