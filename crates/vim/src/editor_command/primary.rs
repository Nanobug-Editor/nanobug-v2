//! One-shot commands shared by native Vim syntax (including scripts) and the host.
use super::{Action, Mode, Pending, Register, ScreenMotionResolver, Vim};
use crate::Operator;
use PrimaryAction::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PrimaryAction {
    DeleteChar,
    EnterInsert,
    Append,
    InsertStart,
    AppendEnd,
    OpenBelow,
    OpenAbove,
    Replace,
    ReplaceChar,
    SetMark,
    SelectRegister,
    RecordMacro,
    SelectMacro,
    SwitchEnd,
    SwitchCorner,
    Lowercase,
    Uppercase,
    Select,
    DeletePrevious,
    Substitute,
    ChangeLine,
    DeleteLine,
    YankLine,
    DeleteTail,
    ChangeTail,
    YankTail,
    PutAfter,
    PutBefore,
    UndoLine,
    Join,
    ToggleCase,
    Repeat,
    OpenEx,
    SearchWord,
    SearchWordBack,
    RepeatSubstitution,
    Increment,
    Decrement,
    JumpOlder,
    JumpNewer,
}

impl PrimaryAction {
    /// Parse a native Vim mnemonic. The host supplies the typed operation directly.
    pub(crate) fn parse(key: &str, mode: Mode) -> Option<Self> {
        Some(match key {
            "x" | "Delete" => DeleteChar,
            "o" if mode.is_visual() => SwitchEnd,
            "O" if mode.is_visual() => SwitchCorner,
            "u" if mode.is_visual() => Lowercase,
            "U" if mode.is_visual() => Uppercase,
            "Ctrl+g" if mode.is_visual() => Select,
            "i" | "Insert" if mode == Mode::Normal => EnterInsert,
            "a" if mode == Mode::Normal => Append,
            "I" => InsertStart,
            "A" => AppendEnd,
            "o" if mode == Mode::Normal => OpenBelow,
            "O" if mode == Mode::Normal => OpenAbove,
            "R" => Replace,
            "r" => ReplaceChar,
            "m" => SetMark,
            "\"" => SelectRegister,
            "X" => DeletePrevious,
            "s" => Substitute,
            "S" => ChangeLine,
            "D" => DeleteTail,
            "C" => ChangeTail,
            "Y" => YankTail,
            "p" => PutAfter,
            "P" => PutBefore,
            "U" if mode == Mode::Normal => UndoLine,
            "J" => Join,
            "~" => ToggleCase,
            "." => Repeat,
            ":" => OpenEx,
            "*" => SearchWord,
            "#" => SearchWordBack,
            "&" => RepeatSubstitution,
            "Ctrl+a" => Increment,
            "Ctrl+x" => Decrement,
            "Ctrl+o" => JumpOlder,
            "Ctrl+i" | "Tab" => JumpNewer,
            _ => return None,
        })
    }

    pub(super) fn accepts(self, mode: Mode) -> bool {
        match self {
            EnterInsert | Append | OpenBelow | OpenAbove | UndoLine | DeleteLine | YankLine
            | RecordMacro => mode == Mode::Normal,
            Select | SwitchEnd | SwitchCorner | Lowercase | Uppercase => mode.is_visual(),
            _ => !mode.accepts_text(),
        }
    }

    pub(super) fn edits(self) -> bool {
        !matches!(
            self,
            SetMark
                | SelectRegister
                | RecordMacro
                | SelectMacro
                | SwitchEnd
                | SwitchCorner
                | YankLine
                | YankTail
                | OpenEx
                | SearchWord
                | SearchWordBack
                | JumpOlder
                | JumpNewer
        )
    }

    pub(super) fn background_edit(self) -> bool {
        matches!(
            self,
            DeleteChar
                | DeletePrevious
                | DeleteLine
                | DeleteTail
                | Join
                | ToggleCase
                | Increment
                | Decrement
        )
    }
}

impl Vim {
    pub(crate) fn apply_primary(
        &mut self,
        action: PrimaryAction,
        count: Option<usize>,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        if self.read_only && action.edits() {
            return self.reject_edit();
        }
        if matches!(
            action,
            EnterInsert
                | Append
                | InsertStart
                | AppendEnd
                | OpenBelow
                | OpenAbove
                | Replace
                | ReplaceChar
                | DeleteChar
                | DeletePrevious
                | Substitute
                | ChangeLine
                | DeleteLine
                | DeleteTail
                | ChangeTail
                | PutAfter
                | PutBefore
                | Join
                | ToggleCase
        ) {
            self.edit_fold_closing_brace();
        }
        let n = count.unwrap_or(1);
        let visual = self.mode.is_visual();
        match action {
            RecordMacro if register.recording.is_some() => register.stop_recording(),
            RecordMacro => self.pending = Some(Pending::Argument('q', None, None)),
            SelectMacro => self.pending = Some(Pending::Argument('@', None, count)),
            Select => self.g.select = true,
            SwitchEnd | SwitchCorner => self.switch_selection_end(action == SwitchCorner),
            Lowercase => self.case_selection('u'),
            Uppercase => self.case_selection('U'),
            ToggleCase if visual => self.case_selection('~'),
            ToggleCase => self.toggle_case(n),
            DeleteChar if visual => self.visual_operator('d', register),
            DeleteChar => self.delete_chars('x', n, register),
            DeletePrevious => self.delete_chars('X', n, register),
            Substitute if visual => self.visual_operator('c', register),
            Substitute => self.delete_chars('s', n, register),
            ChangeLine => self.line_operator('c', n, register),
            DeleteLine => self.line_operator('d', n, register),
            YankLine => self.line_operator('y', n, register),
            DeleteTail | ChangeTail | YankTail => {
                let op = match action {
                    DeleteTail => 'd',
                    ChangeTail => 'c',
                    _ => 'y',
                };
                if let Some(motion) = self.motion("$", count) {
                    self.operate_motion(Operator::new(op, count), motion, register);
                }
            }
            EnterInsert => self.begin_insert(Mode::Insert, false, n, false),
            InsertStart | AppendEnd if self.mode == Mode::VisualBlock => {
                let (rows, columns) = self.block_bounds();
                self.begin_insert(Mode::Insert, false, 1, false);
                self.set_block_insert(
                    *rows.start(),
                    *rows.end(),
                    if action == InsertStart {
                        columns.start
                    } else {
                        columns.end
                    },
                );
            }
            Append | InsertStart | AppendEnd | Replace => {
                let row = self.doc.location(self.doc.cursor).0;
                let line = self.doc.line_range(row);
                self.doc.cursor = match action {
                    Append => self.doc.next(self.doc.cursor).min(line.end),
                    InsertStart => self.first_nonblank(row),
                    AppendEnd => line.end,
                    _ => self.doc.cursor,
                };
                self.begin_insert(
                    if action == Replace {
                        Mode::Replace
                    } else {
                        Mode::Insert
                    },
                    false,
                    n,
                    false,
                );
            }
            OpenBelow | OpenAbove => self.open_line(action == OpenAbove, n),
            ReplaceChar => self.pending = Some(Pending::Argument('r', None, count)),
            SetMark => self.pending = Some(Pending::Argument('m', None, count)),
            SelectRegister => self.pending = Some(Pending::Argument('"', None, count)),
            Repeat => return self.repeat_change(count, register, resolve_screen),
            PutAfter | PutBefore => self.put(register, action == PutBefore, n, false),
            UndoLine => self.undo_line(),
            Join => self.join_lines(n),
            OpenEx => self.open_prompt(':', n),
            SearchWord | SearchWordBack => self.search_word(action == SearchWordBack, n),
            RepeatSubstitution => self.repeat_substitution(),
            Increment | Decrement if visual => {
                self.adjust_visual_numbers(action == Increment, n, false)
            }
            Increment | Decrement => self.adjust_number(action == Increment, n),
            JumpOlder | JumpNewer => return self.jump_history(action == JumpNewer, n),
        }
        Action::None
    }

    fn switch_selection_end(&mut self, corner: bool) {
        if self.mode == Mode::VisualBlock && corner {
            let (anchor_row, anchor_column) = self.doc.location(self.anchor);
            let (row, column) = self.doc.location(self.doc.cursor);
            self.anchor = self.doc.offset(anchor_row, column);
            self.set_cursor(self.doc.offset(row, anchor_column));
            self.desired_column = Some(anchor_column);
        } else {
            std::mem::swap(&mut self.anchor, &mut self.doc.cursor);
            self.desired_column = None;
            self.clamp_normal();
        }
    }
}
