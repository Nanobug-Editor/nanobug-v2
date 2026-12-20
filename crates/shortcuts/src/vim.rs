//! Mode-specific Vim commands and grouped examples for the modal grammar.

pub mod normal {
    pub const DELETE_PREV: &str = "X";
    pub const SUBSTITUTE_LINE: &str = "S";
    pub const YANK_TAIL: &str = "Y";
    pub const UNDO_LINE: &str = "U";
    pub const TOGGLE_CASE: &str = "~";
    pub const FILTER: &str = "!";
    pub const COLUMN: &str = "|";
    pub const MATCH_PAIR: &str = "%";
    pub const INSERT_KEY: &str = "Insert";
    pub const DELETE_KEY: &str = "Delete";
    pub const BACKSPACE: &str = "Backspace";
    pub const FILTER_LINE: &str = sequence!(FILTER, FILTER);
    pub const REINDENT_PARAGRAPH: &str = sequence!(REINDENT, OBJECT_INNER, "p");
    pub const METHOD_BACK: &str = sequence!(PREVIOUS_GROUP, "m");
    pub const METHOD_FORWARD: &str = sequence!(NEXT_GROUP, "m");
    pub const GOTO: &str = "g";
    pub const OBJECT_INNER: &str = "i";
    pub const OBJECT_OUTER: &str = "a";
    pub const EX: &str = ":";
    pub const REGISTER: &str = "\"";
    pub const PREVIOUS_GROUP: &str = "[";
    pub const NEXT_GROUP: &str = "]";
    pub const EXIT_GROUP: &str = "Z";
    commands! {
       "editor_shortcuts.move" => [LEFT="h", DOWN="j", UP="k", RIGHT="l"];
       "editor_shortcuts.word_motion" => [NEXT_WORD="w", PREV_WORD="b", WORD_END="e"];
       "editor_shortcuts.line_position" => [LINE_START="0", NONBLANK="^", LINE_END="$"];
       "editor_shortcuts.line_edges" => [HOME="Home", END="End"];
       "editor_shortcuts.line_jump" => [FIRST_LINE=sequence!(GOTO, GOTO), LAST_LINE="G", NUMBERED_LINE=sequence!("3", LAST_LINE)];
       "editor_shortcuts.page" => [PAGE_UP="PageUp", PAGE_DOWN="PageDown"];
       "editor_shortcuts.z_commands" => [VIEW="z"];
       "editor_shortcuts.normal_enter" => [ENTER="Enter"];
       "editor_shortcuts.insert" => [INSERT="i", APPEND="a", INSERT_START="I", APPEND_END="A", OPEN_BELOW="o", OPEN_ABOVE="O"];
       "editor_shortcuts.normal" => [ESCAPE="Escape", CANCEL="Ctrl+[", INTERRUPT="Ctrl+c"];
       "editor_shortcuts.change" => [DELETE_CHAR="x", SUBSTITUTE="s", DELETE_TAIL="D", CHANGE_TAIL="C"];
       "editor_shortcuts.operator" => [DELETE="d", CHANGE="c", YANK="y"];
       "editor_shortcuts.line_operator" => [DELETE_LINE=sequence!(DELETE, DELETE), CHANGE_LINE=sequence!(CHANGE, CHANGE), YANK_LINE=sequence!(YANK, YANK)];
       "editor_shortcuts.paste" => [PUT_AFTER="p", PUT_BEFORE="P"];
       "editor_shortcuts.visual" => [VISUAL="v", VISUAL_LINE="V", VISUAL_BLOCK="Ctrl+v"];
       "editor_shortcuts.undo_redo" => [UNDO="u", REDO="Ctrl+r"];
       "editor_shortcuts.find_char" => [FIND="f", FIND_BACK="F", TILL="t", TILL_BACK="T"];
       "editor_shortcuts.repeat_search" => [REPEAT_SEARCH="n", REVERSE_SEARCH="N"];
       "editor_shortcuts.align" => [CENTER=sequence!(VIEW, VIEW), TOP=sequence!(VIEW, "t"), BOTTOM=sequence!(VIEW, "b")];
       "editor_shortcuts.join" => [JOIN="J"];
       "editor_shortcuts.search" => [SEARCH="/", SEARCH_BACK="?"];
       "shortcut_guide.operator_line" => [REINDENT_LINE=sequence!(REINDENT, REINDENT), INDENT_LINE=sequence!(INDENT, INDENT), OUTDENT_LINE=sequence!(OUTDENT, OUTDENT)];
       "shortcut_guide.dot" => [REPEAT=".", REPEAT_SUBSTITUTION="&"];
       "shortcut_guide.range_mark" => [CHANGE_START=sequence!(MARK, "["), CHANGE_END=sequence!(MARK, "]"), SELECTION_START=sequence!(MARK, "<"), SELECTION_END=sequence!(MARK, ">")];
       "shortcut_guide.large_mark" => [SET_GLOBAL="mA–mZ", GLOBAL_LINE="'A–'Z", GLOBAL_POSITION="`A–`Z"];
       "shortcut_guide.comment" => [COMMENT=sequence!(GOTO, "c"), COMMENT_LINE=sequence!(COMMENT, "c")];
       "shortcut_guide.expressions" => [PLAY_EXPR=sequence!(PLAY, "="), REGISTER_EXPR=sequence!(REGISTER, "="), COMMAND_EXPR=sequence!(super::escape::PREFIX, " ", "e")];
       "shortcut_guide.history" => [EX_HISTORY=sequence!(RECORD, EX), SEARCH_HISTORY=sequence!(RECORD, SEARCH), REVERSE_HISTORY=sequence!(RECORD, SEARCH_BACK)];
       "shortcut_guide.count" => [COUNT="1–9 · 0–9"];
       "shortcut_guide.arrows" => [ARROW_LEFT="Left", ARROW_DOWN="Down", ARROW_UP="Up", ARROW_RIGHT="Right"];
       "shortcut_guide.big" => [NEXT_BIG="W", PREV_BIG="B", BIG_END="E"];
       "shortcut_guide.screen" => [SCREEN_TOP="H", SCREEN_MIDDLE="M", SCREEN_BOTTOM="L"];
       "shortcut_guide.line" => [PREV_LINE="-", NEXT_LINE="+", COUNT_LINE="_"];
       "shortcut_guide.pair" => [SENTENCE_BACK="(", SENTENCE_FORWARD=")", PARAGRAPH_BACK="{", PARAGRAPH_FORWARD="}"];
       "shortcut_guide.jump" => [OLDER="Ctrl+o", NEWER="Ctrl+i", NEWER_TAB="Tab"];
       "shortcut_guide.half" => [HALF_UP="Ctrl+u", HALF_DOWN="Ctrl+d"];
       "shortcut_guide.page" => [BACK_PAGE="Ctrl+b", FORWARD_PAGE="Ctrl+f"];
       "shortcut_guide.scroll" => [SCROLL_DOWN="Ctrl+e", SCROLL_UP="Ctrl+y"];
       "shortcut_guide.numbers" => [INCREMENT="Ctrl+a", DECREMENT="Ctrl+x"];
       "shortcut_guide.words" => [DELETE_WORD=sequence!(DELETE, NEXT_WORD), CHANGE_WORD=sequence!(CHANGE, NEXT_WORD), YANK_WORD=sequence!(YANK, NEXT_WORD)];
       "shortcut_guide.inside" => [DELETE_INNER=sequence!(DELETE, OBJECT_INNER, NEXT_WORD), CHANGE_INNER=sequence!(CHANGE, OBJECT_INNER, NEXT_WORD), YANK_INNER=sequence!(YANK, OBJECT_INNER, NEXT_WORD)];
       "shortcut_guide.tail" => [DELETE_TO_END=sequence!(DELETE, LINE_END), CHANGE_TO_END=sequence!(CHANGE, LINE_END), YANK_TO_END=sequence!(YANK, LINE_END)];
       "shortcut_guide.macro" => [RECORD="q", PLAY="@", REPLAY="Q"];
       "shortcut_guide.mark" => [MARK="m", MARK_LINE="'", MARK_POSITION="`"];
       "shortcut_guide.replace" => [REPLACE="r", OVERWRITE="R"];
       "shortcut_guide.find_repeat" => [REPEAT_FIND=";", REVERSE_FIND=","];
       "shortcut_guide.search_word" => [SEARCH_WORD="*", SEARCH_WORD_BACK="#"];
       "shortcut_guide.angles" => [OUTDENT="<", INDENT=">", REINDENT="="];
       "shortcut_guide.quit" => [SAVE_QUIT=sequence!(EXIT_GROUP, EXIT_GROUP), DISCARD=sequence!(EXIT_GROUP, "Q")];
       "shortcut_guide.control" => [FILE_START="Ctrl+Home", FILE_END="Ctrl+End"];
       "shortcut_guide.word_keys" => [CTRL_LEFT="Ctrl+Left", CTRL_RIGHT="Ctrl+Right", SHIFT_LEFT="Shift+Left", SHIFT_RIGHT="Shift+Right"];
       "shortcut_guide.page_keys" => [SHIFT_UP="Shift+Up", SHIFT_DOWN="Shift+Down", SHIFT_ENTER="Shift+Enter"];
       "shortcut_guide.syntax" => [INNER_NODE=sequence!(OBJECT_INNER, "n"), OUTER_NODE=sequence!(OBJECT_OUTER, "n")];
    }
}

pub mod insert {
    pub const CONTROL_G: &str = "Ctrl+g";
    pub const COMPLETION: &str = "Ctrl+x";
    commands! {
       "editor_shortcuts.insert_delete" => [BACKSPACE="Backspace", DELETE="Delete"];
       "editor_shortcuts.insert_line_tab" => [NEWLINE="Enter", TAB="Tab"];
       "editor_shortcuts.insert_delete_word" => [DELETE_WORD="Ctrl+w", DELETE_START="Ctrl+u"];
       "shortcut_guide.lang" => [LANGUAGE="Ctrl+6", LANGUAGE_ALT="Ctrl+^"];
       "shortcut_guide.insert_once" => [ONCE="Ctrl+o"];
       "shortcut_guide.insert_last" => [REPEAT_INSERT="Ctrl+a", REPEAT_EXIT="Ctrl+@", REPEAT_SPACE="Ctrl+space"];
       "shortcut_guide.insert_move" => [ERASE="Ctrl+h", BREAK_LINE="Ctrl+j", RETURN_LINE="Ctrl+m", INDENT_TAB="Ctrl+i"];
       "shortcut_guide.insert_indent" => [OUTDENT="Ctrl+d", INDENT="Ctrl+t"];
       "shortcut_guide.insert_copy" => [COPY_BELOW="Ctrl+e", COPY_ABOVE="Ctrl+y"];
       "shortcut_guide.completion" => [NEXT="Ctrl+n", PREVIOUS="Ctrl+p"];
       "shortcut_guide.register" => [REGISTER="Ctrl+r", EXPRESSION=sequence!(REGISTER, " ", "=")];
       "shortcut_guide.literal_register" => [RAW=sequence!(REGISTER, " ", REGISTER), RAW_ALT=sequence!(REGISTER, " ", ONCE), ADJUST=sequence!(REGISTER, " ", PREVIOUS)];
       "shortcut_guide.literal" => [DIGRAPH="Ctrl+k", LITERAL="Ctrl+v", QUOTE="Ctrl+q", SHIFT_QUOTE="Ctrl+Shift+q"];
       "shortcut_guide.abbr" => [ABBREVIATE="Ctrl+]"];
    }
}

pub mod window {
    pub const TAB_PREFIX: &str = sequence!(PREFIX, " ", super::normal::GOTO);
    pub const PREFIX: &str = "Ctrl+w";
    commands! {
       "shortcut_guide.window_cancel" => [ESCAPE=sequence!(PREFIX," ","Esc"), CANCEL=sequence!(PREFIX," ",super::normal::INTERRUPT), INTERRUPT=sequence!(PREFIX," ",super::normal::CANCEL)];
       "shortcut_guide.window_count" => [COUNT=sequence!(PREFIX," ",super::normal::COUNT)];
    }
}

pub mod spell {
    commands! {
       "shortcut_guide.spell" => [SUGGEST="z=", DIGITS="1–9", ZERO="0", LETTERS="a–j"];
    }
}

pub mod confirm {
    commands! {
       "shortcut_guide.confirm" => [YES="y", NO="n", ALL="a", QUIT="q", LAST="l"];
    }
}

pub mod history_edit {
    pub const CLOSE_KEY: &str = "c";
    pub const QUIT_KEY: &str = "q";
    commands! {
       "shortcut_guide.history_edit" => [RUN="Enter", RETURN="Ctrl+c", CLOSE=sequence!(super::window::PREFIX, " ", CLOSE_KEY), QUIT=sequence!(super::window::PREFIX," ",QUIT_KEY)];
    }
}

pub mod prompt {
    pub const WORD_KEY: &str = "Ctrl+w";
    pub const BIG_WORD_KEY: &str = "Ctrl+a";
    pub const LINE_KEY: &str = "Ctrl+l";
    pub const FILE_KEY: &str = "Ctrl+f";
    pub const PATH_KEY: &str = "Ctrl+p";

    commands! {
       "shortcut_guide.command_return" => [ENTER="Enter", NEWLINE="Ctrl+j", RETURN="Ctrl+m"];
       "shortcut_guide.prompt_move" => [HOME="Home", END="End", START="Ctrl+b", FINISH="Ctrl+e"];
       "shortcut_guide.prompt_delete" => [BACKSPACE="Backspace", DELETE="Delete", DELETE_WORD="Ctrl+w", DELETE_START="Ctrl+u"];
       "shortcut_guide.prompt_history" => [UP="Up", DOWN="Down", OLDER="Ctrl+p", NEWER="Ctrl+n", PAGE_UP="PageUp", PAGE_DOWN="PageDown"];
       "shortcut_guide.prompt_window" => [HISTORY="Ctrl+f"];
       "shortcut_guide.prompt_complete" => [COMPLETE="Tab", COMPLETE_BACK="Shift+Tab", COMPLETE_TAB="Ctrl+i"];
       "shortcut_guide.prompt_matches" => [LIST="Ctrl+d", ALL="Ctrl+a", COMMON="Ctrl+l"];
       "shortcut_guide.prompt_search" => [NEXT="Ctrl+g", PREVIOUS="Ctrl+t", EXTEND="Ctrl+l"];
       "shortcut_guide.prompt_register" => [WORD=sequence!(super::insert::REGISTER," ",WORD_KEY), BIG_WORD=sequence!(super::insert::REGISTER," ",BIG_WORD_KEY), LINE=sequence!(super::insert::REGISTER," ",LINE_KEY), FILE=sequence!(super::insert::REGISTER," ",FILE_KEY), PATH=sequence!(super::insert::REGISTER," ",PATH_KEY)];
    }
}

pub mod force {
    commands! {
       "shortcut_guide.force" => [FORCE_CHAR="v", FORCE_LINE="V", FORCE_BLOCK="Ctrl+v"];
    }
}

pub mod visual {
    commands! {
       "shortcut_guide.select_num" => [INCREMENT_SEQUENCE=sequence!(super::normal::GOTO, " ", super::normal::INCREMENT), DECREMENT_SEQUENCE=sequence!(super::normal::GOTO, " ", super::normal::DECREMENT)];
       "shortcut_guide.extend" => [SWITCH_END="o", SWITCH_CORNER="O"];
       "shortcut_guide.block" => [INSERT_BLOCK="I", APPEND_BLOCK="A"];
       "shortcut_guide.case" => [LOWER="u", UPPER="U"];
       "shortcut_guide.select" => [SELECT="Ctrl+g", ONE_VISUAL="Ctrl+o"];
    }
}

pub mod escape {
    pub const PREFIX: &str = "Ctrl+\\";
    pub const STOP: &str = "Ctrl+n";
    pub const RETURN: &str = "Ctrl+g";
    commands! {
       "shortcut_guide.escape" => [NORMAL=sequence!(PREFIX, " ", STOP), NORMAL_ALT=sequence!(PREFIX, " ", RETURN)];
    }
}

pub const TABLES: &[&[super::Group]] = &[
    normal::GROUPS,
    insert::GROUPS,
    window::GROUPS,
    spell::GROUPS,
    confirm::GROUPS,
    history_edit::GROUPS,
    prompt::GROUPS,
    force::GROUPS,
    visual::GROUPS,
    escape::GROUPS,
];
