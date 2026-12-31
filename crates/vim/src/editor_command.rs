//! Resolved editing operations. Commands carry a grammar role; their physical bindings
//! belong to the host. Replaying an operation never resolves its shortcut again.
use super::{Action, Mode, Pending, Register, ScreenMotionResolver, Vim, replay::Stroke};

/// The public names are stable identifiers. Internal motion names are the same
/// mnemonics used by the Vim range algebra, independent of any keyboard layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditorCommand {
    pub id: &'static str,
    pub title: &'static str,
    operation: Operation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Primary(PrimaryAction),
    LeaveMode,
    Insert(InsertAction),
    InsertControl(ControlAction),
    Complete(CompletionAction),
    Select(SelectAction),
    Prompt(PromptAction),
    Operator(char),
    Motion(&'static str),
    GroupMotion(&'static str),
    Group(&'static str),
    Scroll(&'static str),
    Prefix(char),
    ObjectPrefix(bool),
    Object { around: bool, object: &'static str },
    Selection(Mode),
    Argument(char),
    Search(char),
    RepeatSearch(bool),
}

macro_rules! commands {
    ($($id:literal => $title:literal, $operation:expr;)*) => {
        impl EditorCommand {
            pub const ALL: &'static [Self] = &[
                $(Self { id: concat!("vim.", $id), title: $title, operation: $operation },)*
            ];

            pub fn named(id: &str) -> Option<Self> {
                match id {
                    $(concat!("vim.", $id) => Some(Self {
                        id: concat!("vim.", $id), title: $title, operation: $operation
                    }),)*
                    _ => None,
                }
            }
        }
    };
}

use super::{
    comments::COMMENT_OPERATOR, folds::FOLD_OPERATOR, g_commands as g, input::TRIM_YANK_OPERATOR,
    script::USER_OPERATOR,
};
use Operation::*;
mod catalog;
mod primary;
mod text;
pub(super) use primary::PrimaryAction;
pub(super) use text::{CompletionAction, ControlAction, InsertAction, PromptAction, SelectAction};

impl EditorCommand {
    /// Only single-step, document-local edits may run with a private cursor
    /// and registers. Prompting, script and multi-key commands are excluded.
    pub fn background_edit(self) -> bool {
        matches!(self.operation, Primary(action) if action.background_edit())
    }

    pub fn is_operator(self) -> bool {
        matches!(self.operation, Operator(_))
    }

    pub(super) fn starts_register(self) -> bool {
        matches!(self.operation, Primary(PrimaryAction::SelectRegister))
    }

    pub(super) fn moves_in_history(self) -> bool {
        matches!(self.operation, Group("g+" | "g-"))
    }

    pub(super) fn keeps_screen_column(self) -> bool {
        matches!(self.operation, Prefix('g') | GroupMotion("gj" | "gk"))
    }

    pub(super) fn records_change(self) -> bool {
        !self.moves_in_history()
            && !matches!(
                self.operation,
                Primary(PrimaryAction::Repeat | PrimaryAction::OpenEx)
            )
    }

    /// Page placement in wrapped rows requires the window's measured layout.
    pub fn page_motion(self) -> Option<&'static str> {
        match self.operation {
            Scroll(page @ ("PageUp" | "PageDown")) => Some(page),
            _ => None,
        }
    }

    /// Grammar transitions are independent of physical bindings. A motion may
    /// be bound directly or by completing its native prefix.
    pub fn prefix_position(self) -> Option<&'static str> {
        match self.operation {
            Prefix('g') => Some("g"),
            Prefix('z') => Some("z"),
            Prefix('Z') => Some("Z"),
            Prefix('[') => Some("["),
            Prefix(']') => Some("]"),
            ObjectPrefix(true) => Some("around"),
            ObjectPrefix(false) => Some("inner"),
            Insert(InsertAction::Control) => Some("insert_control"),
            Insert(InsertAction::Completion) => Some("completion"),
            _ => None,
        }
    }

    pub fn can_follow(self, operator: EditorCommand) -> bool {
        operator.is_operator() && self.accepts_operator(operator)
    }

    fn accepts_operator(self, operator: EditorCommand) -> bool {
        match self.operation {
            Operator(_) => self == operator,
            Primary(_) | LeaveMode | Insert(_) | Prompt(_) | Group(_) | Scroll(_)
            | InsertControl(_) | Complete(_) | Select(_) => false,
            Prefix('Z') => false,
            Motion(_)
            | Object { .. }
            | ObjectPrefix(_)
            | Prefix(_)
            | Selection(_)
            | GroupMotion(_)
            | Argument(_)
            | Search(_)
            | RepeatSearch(_) => true,
        }
    }

    pub fn completes_prefix(self, position: &str) -> bool {
        match self.operation {
            Operator(op) if g::g_operator_name(op).is_some() => position == "g",
            Operator(FOLD_OPERATOR | TRIM_YANK_OPERATOR) => position == "z",
            GroupMotion(name) | Group(name) => name.starts_with(position) && position.len() == 1,
            Object { around, .. } => position == if around { "around" } else { "inner" },
            InsertControl(_) => position == "insert_control",
            Complete(_) => position == "completion",
            _ => false,
        }
    }
}

impl Vim {
    /// Share only the document and its undo log. In particular, the temporary
    /// view has no access to user registers, dot capture or an armed operator.
    pub fn execute_background_edit(&mut self, command: EditorCommand) -> bool {
        if self.is_plain() || self.read_only || !command.background_edit() {
            return false;
        }
        let mut view = Self::new(self.doc.shared_view());
        view.execute_command(command, &mut Register::default(), &mut |_, _, _, _| None);
        if self.doc.refresh_shared() {
            self.anchor = self
                .doc
                .text
                .floor_char_boundary(self.anchor.min(self.doc.text.len()));
            self.line_undo = None;
        }
        true
    }

    /// The next grammar slot is queried without consuming a count or selected register.
    pub fn command_position(&self) -> &'static str {
        if self.substitute_confirmation_active() {
            return "confirm";
        }
        match self.pending {
            Some(Pending::Operator(_)) => "operator",
            Some(Pending::Object { around: true, .. }) => "around",
            Some(Pending::Object { around: false, .. }) => "inner",
            Some(Pending::Prefix('g', ..)) => "g",
            Some(Pending::Prefix('z', ..)) => "z",
            Some(Pending::Prefix('[', ..)) => "[",
            Some(Pending::Prefix(']', ..)) => "]",
            Some(Pending::Prefix('Z', ..)) => "Z",
            Some(Pending::InsertControlG) => "insert_control",
            Some(Pending::InsertCompletion) => "completion",
            Some(_) => "argument",
            None if self.g.select => "select",
            None if self.mode.accepts_text() => "input",
            None => "command",
        }
    }

    pub fn pending_operator(&self) -> Option<EditorCommand> {
        let operator = match self.pending {
            Some(
                Pending::Operator(op)
                | Pending::Object {
                    operator: Some(op), ..
                }
                | Pending::Prefix(_, Some(op), ..),
            ) => op,
            _ => return None,
        };
        EditorCommand::ALL
            .iter()
            .find(|cmd| cmd.operation == Operator(operator.key))
            .copied()
    }

    /// True when the current grammar slot can accept this complete operation.
    pub fn accepts_command(&self, command: EditorCommand) -> bool {
        if self.is_plain() {
            return false;
        }
        if matches!(command.operation, LeaveMode) {
            return !self.substitute_confirmation_active();
        }
        if let Select(action) = command.operation {
            return self.pending.is_none()
                && self.g.select
                && !(self.read_only && action == SelectAction::Delete);
        }
        if matches!(command.operation, InsertControl(_) | Complete(_)) {
            return self.mode.is_insert()
                && !self.read_only
                && (self.pending.is_none() || command.completes_prefix(self.command_position()));
        }
        if let Insert(_) = command.operation {
            return self.pending.is_none() && self.mode.is_insert() && !self.read_only;
        }
        if command.page_motion().is_some() && self.mode.is_insert() {
            return self.pending.is_none();
        }
        if let Group("gCtrl+a" | "gCtrl+x" | "[n" | "]n") = command.operation
            && !self.mode.is_visual()
        {
            return false;
        }
        if let Prompt(action) = command.operation {
            return self.pending.is_none() && action.accepts(self.mode);
        }
        if let Primary(action) = command.operation
            && (!action.accepts(self.mode) || self.read_only && action.edits())
        {
            return false;
        }
        if self.accepts_text() || self.substitute_confirmation_active() || self.g.select {
            return false;
        }
        if let Some(operator) = self.pending_operator() {
            if !command.can_follow(operator) {
                return false;
            }
        } else if matches!(command.operation, GroupMotion("gc"))
            || self.mode == Mode::Normal
                && matches!(command.operation, Object { .. } | ObjectPrefix(_))
        {
            return false;
        }
        match self.pending {
            Some(Pending::Operator(_)) | None => true,
            Some(Pending::Object { .. } | Pending::Prefix(..)) => {
                command.completes_prefix(self.command_position())
            }
            _ => false,
        }
    }

    /// Apply a resolved command without interpreting it as typed text or recording a
    /// synthetic macro key. The caller records physical input before resolution.
    pub fn execute_command(
        &mut self,
        command: EditorCommand,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        self.execute_counted_command(command, None, register, resolve_screen)
    }

    /// A host surface may own a standalone count while Vim owns the motion.
    /// Keep an existing Vim operator, literal argument or register intact.
    pub fn execute_counted_command(
        &mut self,
        command: EditorCommand,
        count: Option<usize>,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        if !self.accepts_command(command) {
            return Action::None;
        }
        if let Some(count) = count {
            if !self.can_take_command_count() || !(1..=9999).contains(&count) {
                return Action::None;
            }
            self.count = Some(count);
        }
        self.set_input_options(&register.input_maps);
        self.dispatch(Stroke::Command(command), register, resolve_screen)
    }

    pub(super) fn apply_command(
        &mut self,
        command: EditorCommand,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        let delimiter = match command.operation {
            LeaveMode => Some("Escape"),
            Insert(action) => Some(action.name()),
            Prompt(action) => Some(action.name()),
            _ => None,
        };
        if let Some(delimiter) = delimiter
            && let Some(action) =
                self.maybe_expand_abbreviation(delimiter, register, resolve_screen)
        {
            return action;
        }
        if matches!(command.operation, LeaveMode) {
            return self.leave_mode(register);
        }
        if let Select(action) = command.operation {
            self.apply_select_action(action, register);
            return Action::None;
        }
        self.clear_ex_message();
        let count = self.count.take();
        // Prefixes and object selectors already hold the combined count.
        let (operator, combined) = match self.pending.take() {
            Some(Pending::Operator(op)) => (
                Some(op),
                op.count
                    .or(count)
                    .map(|_| super::input::combine_count(op.count, count)),
            ),
            Some(Pending::Prefix(_, op, n)) => (op, n),
            Some(Pending::Object {
                operator, count, ..
            }) => (operator, Some(count)),
            _ => (None, count),
        };
        let n = combined.unwrap_or(1);
        let action = match command.operation {
            LeaveMode => unreachable!("handled before consuming input state"),
            Insert(action) => self.apply_insert_action(action, register),
            InsertControl(action) => {
                self.insert_control_g(action.name());
                Action::None
            }
            Complete(action) => self.apply_completion_action(action, register),
            Select(_) => unreachable!("handled before clearing Select mode"),
            Prompt(action) => self.dispatch_prompt(action, register, resolve_screen),
            Primary(action) => self.apply_primary(action, count, register, resolve_screen),
            Operator(key) => {
                if self.read_only
                    && !matches!(
                        key,
                        'y' | TRIM_YANK_OPERATOR | FOLD_OPERATOR | USER_OPERATOR
                    )
                {
                    return self.reject_edit();
                }
                if let Some(operator) = operator {
                    self.repeat_operator(operator, n, register);
                } else if key == FOLD_OPERATOR {
                    self.fold_key("zf", combined);
                } else if self.mode.is_visual() {
                    if key == USER_OPERATOR || !self.g_visual_operator(key) {
                        self.visual_operator(key, register);
                    }
                } else {
                    if matches!(key, 'd' | 'c' | '<' | '>' | '=') {
                        self.edit_fold_closing_brace();
                    }
                    self.pending = Some(Pending::Operator(super::Operator::new(key, combined)));
                }
                Action::None
            }
            Motion(name) => {
                if let Some(operator) = operator {
                    if let Some(motion) = self.operator_motion(operator, name, count) {
                        self.operate_motion(operator, motion, register);
                    }
                } else if name == "Enter"
                    && self.mode == Mode::Normal
                    && let Some(action) = self.activate_current_line()
                {
                    return action;
                } else if !self.move_on_fold_preview(name, n)
                    && !(name == "%" && count.is_none() && self.move_between_fold_braces())
                    && let Some(motion) = self.cursor_motion(name, count)
                {
                    self.apply_motion(motion);
                }
                Action::None
            }
            GroupMotion(name) | Group(name) => {
                self.grouped_action(name, operator, combined, register, resolve_screen)
            }
            Scroll(motion) => {
                self.scroll(motion, count);
                Action::None
            }
            Prefix(group) => {
                self.pending = Some(Pending::Prefix(group, operator, combined));
                Action::None
            }
            ObjectPrefix(around) => {
                self.pending = Some(Pending::Object {
                    around,
                    operator,
                    count: n,
                });
                Action::None
            }
            Object { around, object } => {
                self.apply_text_object(object, around, operator, n, register)
            }
            Selection(mode) => {
                if let Some(operator) = operator {
                    self.pending = Some(Pending::Operator(super::Operator {
                        count: combined,
                        force: (operator.force != Some(mode)).then_some(mode),
                        ..operator
                    }));
                } else {
                    self.toggle_selection(mode);
                }
                Action::None
            }
            Argument(argument) => {
                self.pending = Some(Pending::Argument(argument, operator, combined));
                Action::None
            }
            Search(prompt) => {
                self.open_prompt(prompt, n);
                self.search_operator = operator;
                Action::None
            }
            RepeatSearch(reverse) => {
                if let Some(operator) = operator {
                    if let Some(motion) = self.search_motion(reverse, n) {
                        self.operate_motion(operator, motion, register);
                    }
                } else {
                    self.search(reverse, n);
                }
                Action::None
            }
        };
        if self.pending.is_none() && !self.mode.accepts_text() {
            self.selected_register = None;
        }
        if self.select_resume && !self.awaiting_key() {
            self.select_resume = false;
            self.g.select = self.mode.is_visual();
        }
        action
    }
}
