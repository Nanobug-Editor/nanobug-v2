//! Browser and read-only file preview commands.
pub const HOME_KEY: &str = "h";
pub const DOWNLOADS_KEY: &str = "d";
pub const PATH_KEY: &str = " ";
commands! {
    "picker.browse" => [PARENT="h", OPEN="l", LEFT="left", RIGHT="right"];
    "picker.move" => [DOWN="j", UP="k", ARROW_DOWN="down", ARROW_UP="up"];
    "picker.ends" => [FIRST=sequence!(GOTO,GOTO), LAST="G", HOME="home", END="end"];
    "picker.goto_help" => [GOTO="g", USER_HOME=sequence!(GOTO,HOME_KEY), DOWNLOADS=sequence!(GOTO,DOWNLOADS_KEY), PATH=sequence!(GOTO,PATH_KEY)];
    "picker.filter_help" => [FILTER="f"];
    "picker.search_help" => [SEARCH="/"];
    "picker.search_navigation_help" => [NEXT="n", PREVIOUS="N"];
    "picker.open_help" => [ACCEPT="enter"];
    "picker.external_help" => [EXTERNAL="O"];
    "picker.preview_scroll" => [SCROLL_DOWN="J", SCROLL_UP="K"];
    "picker.mark_help" => [MARK="s"];
    "picker.transfer_help" => [YANK="y", COPY="c", CUT="x", PASTE="v", PUT="p"];
    "picker.mutation_help" => [CREATE="a", RENAME="r", DELETE="d", FORCE_DELETE="D"];
    "picker.close_help" => [CLOSE="escape"];
    "picker.cancel_help" => [CANCEL=CLOSE];
}

pub mod preview {
    use crate::{editor, vim::normal};
    commands! {
        "picker.preview_back_help" => [BACK=normal::ESCAPE, QUIT=editor::QUIT];
        "picker.preview_select_help" => [CHAR=normal::VISUAL, LINE=normal::VISUAL_LINE, BLOCK=normal::VISUAL_BLOCK];
        "picker.preview_yank_help" => [YANK=normal::YANK, COPY_LINE=normal::YANK_LINE, COPY_WORD=normal::YANK_INNER];
        "picker.preview_search_help" => [SEARCH=normal::SEARCH, REVERSE=normal::SEARCH_BACK, NEXT=normal::REPEAT_SEARCH, PREVIOUS=normal::REVERSE_SEARCH, WORD=normal::SEARCH_WORD, BACKWARD=normal::SEARCH_WORD_BACK];
        "picker.preview_marks_help" => [MARK=normal::MARK, LINE_MARK=normal::MARK_LINE, POSITION=normal::MARK_POSITION, OLDER=normal::OLDER, NEWER=normal::NEWER];
        "picker.preview_macro_help" => [RECORD=normal::RECORD, PLAY=normal::PLAY, LAST=normal::REPLAY];
        "editor_shortcuts.open" => [EDIT=editor::EDIT];
    }
}
