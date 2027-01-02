//! Parsed editing actions for Insert/Replace, command and search fields.
//! The symbolic name is retained for Vim's own abbreviation delimiters and
//! insertion history, which are independent of the active physical bindings.
use super::{Action, Mode, Pending, Register, ScreenMotionResolver, Vim};

macro_rules! actions {
    ($kind:ident $( $variant:ident => $name:literal $( | $alias:literal )* $( if $mode:ident )? ; )*) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq)]
        pub(crate) enum $kind { $( $variant, )* }
        impl $kind {
            pub(crate) fn parse(name:&str, mode:Mode) -> Option<Self> {
                match (name, mode) {
                    $( ($name $(| $alias)*, _) $(if mode == Mode::$mode)? => Some(Self::$variant), )*
                    _ => None,
                }
            }
            pub(crate) fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }
        }
    };
}

actions! { ControlAction
    UndoBreak => "u";
    UndoKeep => "U";
    Next => "j" | "Ctrl+j" | "Down";
    Previous => "k" | "Ctrl+k" | "Up";
}

actions! { CompletionAction
    Plugin => "Ctrl+o" | "Ctrl+u";
    Files => "Ctrl+f";
    Lines => "Ctrl+l";
    Next => "Ctrl+n";
    Previous => "Ctrl+p";
    Identifier => "Ctrl+i" | "Tab";
    Definition => "Ctrl+d";
    Dictionary => "Ctrl+k";
    Thesaurus => "Ctrl+t";
    Register => "Ctrl+r";
    Ex => "Ctrl+v" | "Ctrl+q";
    Spelling => "Ctrl+s" | "s";
    Cancel => "Ctrl+z";
    ScrollDown => "Ctrl+e";
    ScrollUp => "Ctrl+y";
}

actions! { SelectAction
    Once => "Ctrl+o";
    Visual => "Ctrl+g";
    Delete => "Delete" | "Backspace";
    Left => "Left";
    Right => "Right";
    Up => "Up";
    Down => "Down";
    Start => "Home";
    End => "End";
}

actions! { InsertAction
    Newline => "Enter" | "Ctrl+j" | "Ctrl+m";
    Tab => "Tab" | "Ctrl+i";
    Backspace => "Backspace" | "Ctrl+h";
    Delete => "Delete";
    DeleteWord => "Ctrl+w";
    DeleteStart => "Ctrl+u";
    Indent => "Ctrl+t";
    Outdent => "Ctrl+d";
    CopyBelow => "Ctrl+e";
    CopyAbove => "Ctrl+y";
    Left => "Left";
    Right => "Right";
    Up => "Up";
    Down => "Down";
    Start => "Home";
    End => "End";
    ToggleReplace => "Insert";
    Control => "Ctrl+g";
    Register => "Ctrl+r";
    Completion => "Ctrl+x";
    Once => "Ctrl+o";
    Repeat => "Ctrl+a";
    RepeatExit => "Ctrl+@" | "Ctrl+space" | "Ctrl+Shift+2";
    Next => "Ctrl+n";
    Previous => "Ctrl+p";
    Digraph => "Ctrl+k";
    Language => "Ctrl+6" | "Ctrl+^";
    Expand => "Ctrl+]";
}

actions! { PromptAction
    ReplaceExpression => "Ctrl+\\ e";
    Submit => "Enter" | "Ctrl+j" | "Ctrl+m";
    History => "Ctrl+f";
    Complete => "Tab" | "Ctrl+i";
    CompleteBack => "Shift+Tab";
    Finish => "Ctrl+e";
    All => "Ctrl+a";
    List => "Ctrl+d";
    Common => "Ctrl+l" if Command;
    SearchNext => "Ctrl+g";
    SearchPrevious => "Ctrl+t";
    SearchExtend => "Ctrl+l";
    Older => "Ctrl+p";
    Newer => "Ctrl+n";
    Previous => "Up";
    Next => "Down";
    PageUp => "PageUp";
    PageDown => "PageDown";
    Left => "Left";
    Right => "Right";
    WordLeft => "Ctrl+Left" | "Shift+Left";
    WordRight => "Ctrl+Right" | "Shift+Right";
    ToggleReplace => "Insert";
    Start => "Home" | "Ctrl+b";
    End => "End";
    Backspace => "Backspace" | "Ctrl+h";
    Delete => "Delete";
    DeleteStart => "Ctrl+u";
    DeleteWord => "Ctrl+w";
    Register => "Ctrl+r";
    Digraph => "Ctrl+k";
    Literal => "Ctrl+q" | "Ctrl+Shift+q";
    Language => "Ctrl+6" | "Ctrl+^";
    Expand => "Ctrl+]";
}

impl PromptAction {
    pub(super) fn accepts(self, mode: Mode) -> bool {
        use PromptAction::*;
        match self {
            SearchNext | SearchPrevious | SearchExtend => mode == Mode::Search,
            All | List | Common => mode == Mode::Command,
            _ => matches!(mode, Mode::Command | Mode::Search),
        }
    }
}

impl Vim {
    pub(crate) fn apply_select_action(&mut self, action: SelectAction, register: &mut Register) {
        match action {
            SelectAction::Once => {
                self.g.select = false;
                self.select_resume = true;
            }
            SelectAction::Visual => self.g.select = false,
            SelectAction::Delete => {
                self.g.select = false;
                self.visual_operator('d', register);
            }
            _ => {
                if let Some(motion) = self.cursor_motion(action.name(), None) {
                    self.apply_motion(motion);
                }
            }
        }
    }

    pub(crate) fn apply_completion_action(
        &mut self,
        action: CompletionAction,
        register: &mut Register,
    ) -> Action {
        match action {
            CompletionAction::Plugin => Action::PluginComplete,
            CompletionAction::ScrollUp | CompletionAction::ScrollDown => {
                self.scroll(action.name(), None);
                Action::None
            }
            CompletionAction::Cancel => Action::None,
            _ => self.insert_candidates(action.name(), register),
        }
    }

    pub(crate) fn apply_insert_action(
        &mut self,
        action: InsertAction,
        register: &mut Register,
    ) -> Action {
        use InsertAction::*;
        match action {
            Control => self.pending = Some(Pending::InsertControlG),
            Register => self.pending = Some(Pending::RegisterInput { modifier: None }),
            Completion => self.pending = Some(Pending::InsertCompletion),
            Once => self.insert_resume = Some(self.suspend_insert()),
            Repeat | RepeatExit => {
                self.replay_insert(&register.last_insert);
                if action == RepeatExit && !register.last_insert.is_empty() {
                    self.finish_insert();
                }
            }
            Next | Previous => return self.insert_candidates(action.name(), register),
            Digraph => self.begin_literal_input(action.name()),
            Language => self.toggle_language(),
            Expand => (),
            _ => self.insert_edit(action),
        }
        Action::None
    }

    pub(super) fn dispatch_prompt(
        &mut self,
        action: PromptAction,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        use PromptAction::*;
        if self.collecting_ex_lines() {
            match action {
                Submit => {
                    let line = std::mem::take(&mut self.command);
                    self.accept_ex_line(&line);
                    return Action::None;
                }
                History | Previous | Next | Newer | Older => return Action::None,
                _ => {}
            }
        }
        match action {
            Submit if self.expression_prompt.is_some() => {
                self.submit_expression(register, resolve_screen)
            }
            Language => {
                self.toggle_language();
                Action::None
            }
            Expand => Action::None,
            _ => self.apply_prompt_action(action, register, resolve_screen),
        }
    }
}
