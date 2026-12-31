//! Capture native input as repeatable edits and register macros.

use super::{
    Action, Mode, Register, ScreenMotionResolver, Vim, command_prompt::Opening, insert::Resume,
};
use nanobug_document::EditGroup;

/// Input for the host's current keymap. Dot repeat stays in the editor.
#[derive(Clone)]
pub enum MacroInput {
    Key(String, Option<String>),
    /// A physical key borrowed by the sequence controls. A new parent
    /// binding can still claim this stroke on replay.
    ControlKey(String, Option<String>),
    /// A non-text stroke inside an unfinished text control. It can extend
    /// a current binding, but never start an independent command.
    ControlContinuation(String),
    /// A pointer choice elided the parent. Retain the borrowed physical
    /// prefix and lengths of field shortcuts it shadowed, never their payloads.
    DetachedControlKey {
        key: String,
        /// Printable keys carry their actual character. No text means
        /// the stroke may only continue an existing sequence.
        text: Option<String>,
        /// On Back, remember the surviving path plus the actual control
        /// strokes and the lengths of the parent bindings they would match.
        parent: Option<(String, Vec<usize>)>,
        leader: bool,
        prefix: String,
        shadowed: Vec<usize>,
    },
    /// The borrowed sequence expired before its parent.
    ControlTimeout,
    /// The field reclaimed the unfinished control before handling the next key.
    ControlMismatch,
    /// Only the toolbar matcher was dismissed. The field still owns the text.
    CancelControl,
    /// The parent of a recorded action was shortened or dismissed (zero).
    /// Preserve independent Vim input such as a leading count.
    ShortcutDepth(usize),
    /// Auto-repeat of an already resolved key. Never start another command on its own.
    Held(String),
    /// A held physical key whose character was confirmed by the text input handler.
    HeldText {
        key: String,
        text: String,
    },
    Text(String),
    /// Finish a forced printable release without invoking a timed-out shorter binding.
    FlushText,
    /// An omitted action cleared unfinished editor grammar, including a count or operator.
    CancelPending,
    Timeout,
    Paste,
    /// Bare choices and editor actions prompt for any missing arguments again.
    Command(String),
    /// A selected Vim action must follow the grammar accepted before the click.
    VimSuffix {
        position: &'static str,
        id: &'static str,
    },
    /// A selected operator carried this parsed count. No physical digits are implied.
    MotionCount {
        operator: &'static str,
        count: super::OperatorCount,
    },
    /// A public, validated preset. The register's text exposes only its stable ID.
    Preset(String, serde_json::Value),
    /// A choice the host cannot safely reconstruct. Never run the remaining tail.
    Unavailable,
}

/// An immutable snapshot of one register with a compact repetition cursor.
pub struct MacroFrame {
    keys: std::sync::Arc<[RecordedStroke]>,
    authored: bool,
    next: usize,
    remaining: usize,
    row: Option<usize>,
    // Cancel only prompts opened after the start of this gesture.
    prompts_before_gesture: Opening,
}

impl MacroFrame {
    /// Appending to a yanked register does not turn it into a trusted recording.
    pub fn authored(&self) -> bool {
        self.authored
    }

    pub fn finished(&self) -> bool {
        self.remaining == 0
    }

    pub fn next_input(&mut self, vim: &mut Vim) -> Option<MacroInput> {
        if self.remaining == 0 {
            return None;
        }
        if self.next == 0
            && let Some(row) = self.row
        {
            if row >= vim.line_count() {
                return None;
            }
            vim.set_cursor(vim.doc.starts[row]);
        }
        let recorded = self.keys.get(self.next)?;
        if recorded.starts_gesture {
            self.prompts_before_gesture = Opening::latest();
        }
        let input = match &recorded.stroke {
            Stroke::Key(key) => MacroInput::Key(key.clone(), None),
            Stroke::Host(event) => event.clone(),
            Stroke::Text(text) => MacroInput::Text(text.clone()),
            Stroke::Command(command) => MacroInput::Command(command.id.into()),
            Stroke::ResumeInsert => unreachable!("insert boundaries belong to dot repeat"),
        };
        self.next += 1;
        if self.next == self.keys.len() {
            self.next = 0;
            self.remaining -= 1;
            if let Some(row) = &mut self.row {
                *row += 1;
            }
        }
        Some(input)
    }

    fn opened_expression(&self, vim: &Vim) -> bool {
        vim.expression_prompt
            .as_ref()
            .is_some_and(|prompt| prompt.opening > self.prompts_before_gesture)
    }

    fn opened_search(&self, vim: &Vim) -> bool {
        vim.search_operator.is_some()
            && vim
                .command_prompt
                .search_opening
                .is_some_and(|opening| opening > self.prompts_before_gesture)
    }

    /// A replay gesture may leave Vim waiting for an action or its argument.
    /// A standalone count, a chosen register and a human answer are separate.
    pub fn has_unfinished_command(&self, vim: &Vim) -> bool {
        !vim.substitute_confirmation_active()
            && (vim.pending.is_some()
                // Ctrl+O itself can be the last stroke of the gesture.
                || vim.insert_resume.is_some() && vim.mode == Mode::Normal && !vim.awaiting_key()
                || self.opened_expression(vim)
                || self.opened_search(vim))
    }

    /// Return from a nested expression to its original field. Only a search
    /// used as a motion also needs to close the field and restore the caret.
    pub fn cancel_command(&self, vim: &mut Vim, register: &mut Register) -> Action {
        if !self.has_unfinished_command(vim) {
            return Action::None;
        }
        if self.opened_expression(vim) {
            vim.cancel_expression();
        }
        let action = if self.opened_search(vim) {
            vim.leave_mode(register)
        } else if vim.mode.accepts_text() {
            vim.pending = None;
            let keep = *vim.argument_start();
            vim.replay.sequence.truncate(keep);
            Action::None
        } else {
            vim.cancel_pending();
            Action::None
        };
        if let Some(resume) = vim.insert_resume.take() {
            vim.resume_insert(resume);
        }
        action
    }
}

impl Vim {
    /// q accepts a literal register name or a host action for a prompt history.
    pub fn awaits_recording_register(&self) -> bool {
        matches!(self.pending, Some(super::Pending::Argument('q', ..)))
    }

    pub fn expects_macro_register(&self) -> bool {
        matches!(self.pending, Some(super::Pending::Argument('@', ..)))
    }

    /// Take the name and count from Vim grammar, without executing keys on the Rust stack.
    pub fn take_macro_frame(
        &mut self,
        name: Option<char>,
        register: &mut Register,
    ) -> Option<MacroFrame> {
        let count = if let Some(super::Pending::Argument('@', _, count)) = self.pending {
            self.pending = None;
            count
        } else {
            self.count.take()
        };
        self.replay.sequence.clear();
        let name = match name {
            Some('@') => register.last_played?,
            None => register.last_recorded?,
            Some(name) => name,
        };
        let (keys, authored) = register.macro_snapshot(name);
        if keys.is_empty() {
            return None;
        }
        register.last_played = Some(name);
        let (row, remaining) = self.macro_range(count.unwrap_or(1));
        Some(MacroFrame {
            prompts_before_gesture: Opening::latest(),
            keys,
            authored,
            next: 0,
            remaining,
            row,
        })
    }
}

/// One semantic keystroke or one committed IME/clipboard string.
#[derive(Clone)]
pub(super) enum Stroke {
    /// Physical input that requires the host's keymap or clipboard.
    Host(MacroInput),
    /// A resolved command for dot repeat or an editor-local scratch register.
    Command(super::EditorCommand),
    /// A grapheme command or a symbolic key.
    Key(String),
    /// Literal text already committed by the platform.
    Text(String),
    /// Return from Ctrl+O without replaying a cancelled or host-owned command.
    ResumeInsert,
}

/// Keep gesture ownership on the existing stroke. It costs no additional
/// playback event and never contributes characters to a register.
#[derive(Clone)]
pub(super) struct RecordedStroke {
    pub(super) stroke: Stroke,
    starts_gesture: bool,
}

impl From<Stroke> for RecordedStroke {
    fn from(stroke: Stroke) -> Self {
        Self {
            stroke,
            starts_gesture: true,
        }
    }
}

/// Even an ordinary-looking prefix can become a protected operand after a
/// cursor move. Never publish intermediate edits to the register.
pub(super) enum ExRecording {
    Draft(Vec<RecordedStroke>),
    Protected,
}

impl Register {
    pub(super) fn finish_ex_recording(&mut self, protected: bool) {
        if let Some(draft) = self.ex_recording.take()
            && let Some((_, keys)) = &mut self.recording
        {
            match draft {
                ExRecording::Draft(events) if !protected => keys.extend(events),
                _ => keys.push(Stroke::Host(MacroInput::Unavailable).into()),
            }
        }
    }
}

impl Stroke {
    /// Convert the common special keys to their textual register representation.
    pub(super) fn register_text(&self) -> &str {
        match self {
            Self::ResumeInsert => "",
            Self::Host(
                MacroInput::Key(key, _)
                | MacroInput::ControlKey(key, _)
                | MacroInput::ControlContinuation(key)
                | MacroInput::DetachedControlKey { key, .. }
                | MacroInput::Held(key)
                | MacroInput::HeldText { key, .. }
                | MacroInput::Text(key),
            ) => key,
            Self::Host(
                MacroInput::Timeout
                | MacroInput::ControlTimeout
                | MacroInput::ControlMismatch
                | MacroInput::CancelControl
                | MacroInput::ShortcutDepth(_)
                | MacroInput::FlushText
                | MacroInput::CancelPending
                | MacroInput::MotionCount { .. },
            ) => "",
            Self::Host(MacroInput::Paste) => "<Paste>",
            Self::Host(MacroInput::VimSuffix { id, .. }) => id,
            Self::Host(MacroInput::Command(id) | MacroInput::Preset(id, _)) => id,
            Self::Host(MacroInput::Unavailable) => "<Unavailable>",
            Self::Key(key) => match key.as_str() {
                "Escape" | "Ctrl+[" => "\u{1b}",
                "Enter" => "\n",
                "Tab" => "\t",
                _ => key,
            },
            Self::Text(text) => text,
            Self::Command(command) => command.id,
        }
    }

    /// Check whether this stroke is the named semantic `key`.
    fn is_key(&self, key: &str) -> bool {
        matches!(self, Self::Key(value) if value == key)
    }

    fn starts_register(&self) -> bool {
        self.is_key("\"") || matches!(self, Self::Command(command) if command.starts_register())
    }

    fn moves_in_history(&self) -> bool {
        matches!(self, Self::Command(command) if command.moves_in_history())
    }

    /// Whether the key can be part of a numeric prefix.
    fn is_digit(&self) -> bool {
        matches!(self, Self::Key(key) if matches!(key.as_bytes(), [b'0'..=b'9']))
    }
}

/// Position of a dot repeat or counted macro waiting for a host action.
struct Frame {
    /// Strokes replayed once for dot, or repeatedly for a macro.
    keys: Vec<Stroke>,
    /// Next stroke in the current iteration.
    next: usize,
    /// Iterations remaining, including the current one.
    remaining: usize,
    /// Next physical line for a linewise Visual macro; ordinary playback keeps its current caret.
    row: Option<usize>,
    /// Dot repeat disables recapture of the change being replayed.
    dot: bool,
    /// Ordinary registers are typed through current mappings; @: and @= are literal.
    remap: bool,
    /// Ctrl+O inside this frame resumes before its next stroke. A Ctrl+O
    /// that invoked this frame instead belongs to the caller.
    insert_resume: Option<Resume>,
}

/// Insert strokes and their original revision while Ctrl+O parses a separate command.
pub(super) struct SuspendedChange {
    sequence: Vec<Stroke>,
    revision: u64,
}

/// Capture for a pending change and limits shared by nested playback.
#[derive(Default)]
pub(super) struct Replay {
    /// Input since the start of the command or Insert session.
    pub sequence: Vec<Stroke>,
    /// Completed strokes before the pending argument, including any text
    /// released by the same host key that started it.
    before_argument: usize,
    /// A pending argument inside an existing expression may be cancelled
    /// without cancelling the register command that opened the expression.
    expression_argument: usize,
    /// Document revision at the start of the captured sequence.
    revision: u64,
    /// Last sequence that changed text.
    change: Vec<Stroke>,
    /// A filter request may still be refused, cancelled, or fail in the host.
    pending_filter: Vec<Stroke>,
    /// Whether a dot repeat is being expanded.
    repeating: bool,
    /// Nesting depth and remaining input budget of register playback.
    macro_depth: usize,
    budget: usize,
    /// Held across suspended playback, active only while this macro writes.
    macro_group: Option<EditGroup>,
    /// Suspended frames, innermost first, waiting for the current host action.
    frames: Vec<Frame>,
    /// Whether a sleep timer still owns this buffer's replay.
    sleeping: bool,
}

/// Whether `action` will later resume replay on the current buffer.
fn defers_replay(action: &Action) -> bool {
    matches!(action, Action::SyntaxSelection) || is_sleep(action)
}

/// Match both Normal-mode `gs` and Ex's timed input pause.
fn is_sleep(action: &Action) -> bool {
    matches!(
        action,
        Action::Sleep(_) | Action::WindowExtras(super::WindowCommand::Sleep { .. })
    )
}

impl Replay {
    pub(super) fn suspend_change(&mut self) -> SuspendedChange {
        SuspendedChange {
            sequence: std::mem::take(&mut self.sequence),
            revision: self.revision,
        }
    }

    pub(super) fn resume_change(&mut self, mut change: SuspendedChange) {
        if self.sequence.is_empty() {
            // Retain the local return to Insert. In Replace, Backspace must
            // not restore text overwritten before the temporary command.
            if !change.sequence.is_empty() {
                change.sequence.push(Stroke::ResumeInsert);
            }
        } else if Self::recordable(&self.sequence) {
            change.sequence.append(&mut self.sequence);
        } else {
            // Keep Ex and history operations at the head of their own
            // sequence so the enclosing Insert cannot make them repeatable.
            return;
        }
        self.sequence = change.sequence;
        self.revision = change.revision;
    }

    fn recordable(sequence: &[Stroke]) -> bool {
        let mut command = sequence.iter().skip_while(|stroke| stroke.is_digit());
        let first = command.next();
        let first = if first.is_some_and(Stroke::starts_register) {
            command.next();
            command.find(|stroke| !stroke.is_digit())
        } else {
            first
        };
        first.is_some_and(|stroke| {
            !matches!(stroke, Stroke::Command(cmd) if !cmd.records_change())
                && !["Ctrl+r", "u", ".", ":"]
                    .iter()
                    .any(|key| stroke.is_key(key))
                && !((stroke.is_key("g")
                    || matches!(stroke, Stroke::Command(cmd) if cmd.prefix_position() == Some("g")))
                    && command.next().is_some_and(|key| {
                        key.is_key("+") || key.is_key("-") || key.moves_in_history()
                    }))
        })
    }

    /// Whether Normal input is coming from a register rather than the active keyboard.
    pub(super) fn playing_register(&self) -> bool {
        self.macro_depth > 0
    }
}

impl Vim {
    /// Discard a superseded syntax request along with any suspended dot or macro playback.
    pub(super) fn cancel_syntax_request(&mut self) {
        if self.syntax_selection.cancel_request() {
            self.interrupt_deferred_replay();
        }
    }

    /// End playback and undo grouping after abandoning a deferred host action.
    pub(super) fn stop_deferred_replay(&mut self) {
        self.replay.sequence.clear();
        self.replay.frames.clear();
        self.replay.repeating = false;
        self.replay.macro_depth = 0;
        self.replay.macro_group = None;
        self.replay.sleeping = false;
    }

    /// Cancel an interrupted sleep and discard its remaining playback.
    pub fn interrupt_sleep(&mut self) {
        if self.replay.sleeping {
            self.interrupt_deferred_replay();
        }
    }

    /// Abandon each frame's input, but release a live Ctrl+O that invoked it.
    pub(super) fn interrupt_deferred_replay(&mut self) {
        self.stop_deferred_replay();
        if let Some(resume) = self.insert_resume.take() {
            self.resume_insert(resume);
        }
    }

    /// Resume sleep playback with `register` and the pane's measured `resolve_screen`.
    pub fn resume_sleep(
        &mut self,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        if !std::mem::take(&mut self.replay.sleeping) {
            return Action::None;
        }
        let insert_resume = self.insert_resume.take();
        self.resume_after_request(insert_resume, register, resolve_screen)
    }

    /// A sleep or syntax reply completes the innermost command first.
    pub(super) fn resume_after_request(
        &mut self,
        insert_resume: Option<Resume>,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        if insert_resume.is_none()
            && self
                .replay
                .frames
                .first()
                .is_none_or(|frame| frame.insert_resume.is_none())
        {
            self.finish_replay_change(&Action::None);
        }
        let action = self.resume_deferred_replay(register, resolve_screen);
        if defers_replay(&action) {
            self.insert_resume = insert_resume.or(self.insert_resume.take());
        } else if let Some(resume) = insert_resume {
            self.resume_insert(resume);
            self.finish_replay_change(&action);
        }
        action
    }

    fn argument_start(&mut self) -> &mut usize {
        if self.expression_prompt.is_some() {
            &mut self.replay.expression_argument
        } else {
            &mut self.replay.before_argument
        }
    }

    /// A host key may release text and then start a new argument. Checkpoint
    /// the resolved stroke, keeping the start through all argument input.
    pub(super) fn record_change_stroke(&mut self, stroke: impl FnOnce() -> Stroke) {
        if self.replay.repeating {
            return;
        }
        if self.replay.sequence.is_empty() {
            self.replay.revision = self.doc.revision;
        }
        if self.pending.is_none() {
            *self.argument_start() = self.replay.sequence.len();
        }
        self.replay.sequence.push(stroke());
    }

    /// Apply `stroke` and record it in `register` or the last change.
    /// Resolve vertical screen motions through `resolve_screen`.
    pub(super) fn dispatch(
        &mut self,
        stroke: Stroke,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        self.cancel_syntax_request();
        self.interrupt_sleep();
        self.replay.pending_filter.clear();
        if self.screen_column.is_some() {
            let continuing_screen_motion = matches!(&stroke, Stroke::Command(cmd) if cmd.keeps_screen_column())
                || match self.pending {
                    Some(super::Pending::Prefix('g', ..)) => ["j", "k", "Up", "Down"]
                        .iter()
                        .any(|key| stroke.is_key(key)),
                    None if !self.mode.accepts_text() => {
                        stroke.is_key("g")
                            || stroke.is_digit() && (!stroke.is_key("0") || self.count.is_some())
                    }
                    _ => false,
                };
            if !continuing_screen_motion {
                self.screen_column = None;
            }
        }
        if !register.host_recording
            && !self.substitute_confirmation_active()
            && !matches!(stroke, Stroke::Command(_))
            && !(self.mode == Mode::Normal && !self.awaiting_key() && stroke.is_key("q"))
        {
            self.capture_macro_input(std::iter::once_with(|| stroke.clone().into()), register);
        }
        self.record_change_stroke(|| stroke.clone());
        let prior = (self.mode, self.anchor, self.doc.cursor, self.doc.revision);
        let history_key = match &stroke {
            Stroke::Key(key) if !self.mode.accepts_text() => match self.pending {
                None => matches!(key.as_str(), "u" | "Ctrl+r"),
                Some(super::Pending::Prefix('g', None, _)) => matches!(key.as_str(), "+" | "-"),
                _ => false,
            },
            _ => stroke.moves_in_history(),
        };
        // A macro invoked by Ctrl+o must finish its own strokes before Insert resumes.
        let insert_resume = self.insert_resume.take();
        let mut action = match stroke {
            Stroke::Host(_) | Stroke::ResumeInsert => Action::None,
            Stroke::Key(key) => self.handle_key(&key, register, resolve_screen),
            Stroke::Text(text) => self.handle_text(&text, register),
            Stroke::Command(command) => self.apply_command(command, register, resolve_screen),
        };
        if register.ex_recording.is_some() {
            if self.mode != Mode::Command {
                register.finish_ex_recording(false);
            } else if matches!(register.ex_recording, Some(ExRecording::Draft(_)))
                && self.protected_ex_draft(register)
            {
                register.ex_recording = Some(ExRecording::Protected);
            }
        }
        self.settle_fold_cursor(prior.2, prior.3);
        if is_sleep(&action) {
            self.replay.sleeping = true;
        }
        if defers_replay(&action) {
            self.insert_resume = insert_resume.or(self.insert_resume.take());
        } else if let Some(resume) = insert_resume {
            // Only this invocation may hand control to the host. A repeated
            // insert must stay in this buffer and reach its own final Escape.
            if self.replay.repeating {
                // A local motion can resolve to another file at the new caret.
                action = Action::None;
            } else if action != Action::None && Replay::recordable(&self.replay.sequence) {
                self.replay.sequence.clear();
            }
            self.resume_insert(resume);
        }
        self.track_g_input(prior.0, prior.1, prior.2, prior.3, !history_key);
        if !defers_replay(&action) {
            self.finish_replay_change(&action);
        }
        action
    }

    /// Once the host claims a recording, only its physical keys and commits are
    /// captured. A binding's internal actions and post-layout text never leak in.
    pub fn record_macro_input(&self, input: MacroInput, register: &mut Register) {
        self.record_macro_sequence([input], register);
    }

    /// Record a resolved shortcut or a release of the field's buffered text.
    /// The first surviving key owns the gesture even if a click removed the
    /// physical parent. A control ending belongs to the preceding gesture.
    pub fn record_macro_sequence(
        &self,
        inputs: impl IntoIterator<Item = MacroInput>,
        register: &mut Register,
    ) {
        if register.recording.is_none() || self.substitute_confirmation_active() {
            return;
        }
        let mut inputs = inputs.into_iter().peekable();
        if inputs.peek().is_none() {
            return;
        }
        register.host_recording = true;
        let mut first = true;
        let strokes = inputs.map(|input| {
            let boundary = matches!(
                input,
                MacroInput::Timeout
                    | MacroInput::ControlTimeout
                    | MacroInput::ControlMismatch
                    | MacroInput::CancelControl
                    | MacroInput::ShortcutDepth(_)
                    | MacroInput::FlushText
                    | MacroInput::CancelPending
            );
            let starts_gesture = first && !boundary;
            first = boundary || matches!(input, MacroInput::Text(_));
            let stroke = match input {
                MacroInput::Key(name, None) => Stroke::Key(name),
                MacroInput::Text(text) => Stroke::Text(text),
                other => Stroke::Host(other),
            };
            RecordedStroke {
                stroke,
                starts_gesture,
            }
        });
        self.capture_macro_input(strokes, register);
    }

    /// Scratch editors play their own registers, without the workspace host's
    /// physical event queue. Keep resolved operations and literal arguments in
    /// order, and never capture the command that stops a recording.
    pub fn record_local_command(&self, command: super::EditorCommand, register: &mut Register) {
        if !register.host_recording && command.id != "vim.macro.record" {
            self.capture_macro_input(std::iter::once(Stroke::Command(command).into()), register);
        }
    }

    /// The host applies its configurable limit during playback. Truncating a
    /// recording here would make a partial command appear to have succeeded.
    fn capture_macro_input(
        &self,
        strokes: impl Iterator<Item = RecordedStroke>,
        register: &mut Register,
    ) {
        if self.replay.macro_depth == 0
            && !self.replay.repeating
            && let Some((_, keys)) = &mut register.recording
        {
            let prior = keys.len();
            let (keys, used) = if register.ex_recording.is_some()
                || self.mode == Mode::Command && self.prompt == ':' && !self.collecting_ex_lines()
                || self.expression_macro_draft()
            {
                match register
                    .ex_recording
                    .get_or_insert_with(|| ExRecording::Draft(Vec::new()))
                {
                    ExRecording::Draft(events) => (events, prior),
                    ExRecording::Protected => return,
                }
            } else {
                (keys, 0)
            };
            if register.host_recording {
                keys.extend(strokes);
            } else {
                keys.extend(strokes.take(10_000usize.saturating_sub(used + keys.len())));
            }
        }
    }

    /// Finalize a completed command and record it as the dot-repeat target if it changed text.
    fn finish_replay_change(&mut self, action: &Action) {
        if !self.replay.repeating
            && !self.awaiting_key()
            && !self.mode.accepts_text()
            && !self.mode.is_visual()
        {
            let sequence = std::mem::take(&mut self.replay.sequence);
            if Replay::recordable(&sequence) {
                if matches!(action, Action::Filter { .. }) {
                    self.replay.pending_filter = sequence;
                } else if self.replay.revision != self.doc.revision {
                    self.replay.change = sequence;
                }
            }
        }
    }

    pub(super) fn finish_filter_change(&mut self) {
        let sequence = std::mem::take(&mut self.replay.pending_filter);
        if !sequence.is_empty() && self.replay.revision != self.doc.revision {
            self.replay.change = sequence;
        }
    }

    /// Re-execute the last change through `register` and `resolve_screen`, overriding its `count`.
    pub(super) fn repeat_change(
        &mut self,
        count: Option<usize>,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        if self.replay.repeating || self.replay.change.is_empty() {
            return Action::None;
        }
        let mut keys = self.replay.change.clone();
        if let Some(count) = count {
            let digits = keys.iter().take_while(|stroke| stroke.is_digit()).count();
            let mut command = digits;
            if keys.get(command).is_some_and(Stroke::starts_register) {
                command += 2;
                let after = command
                    + keys[command..]
                        .iter()
                        .take_while(|stroke| stroke.is_digit())
                        .count();
                keys.drain(command..after);
            }
            if matches!(keys.get(command), Some(Stroke::Command(cmd)) if cmd.prefix_position().is_some())
            {
                command += 1;
            }
            if keys.get(command).is_some_and(|stroke| {
                matches!(stroke, Stroke::Command(command) if command.is_operator())
                    || ["d", "c", "y", "<", ">", "=", "!"]
                        .iter()
                        .any(|key| stroke.is_key(key))
            }) {
                let motion = command + 1;
                let after = motion
                    + keys[motion..]
                        .iter()
                        .take_while(|stroke| stroke.is_digit())
                        .count();
                // A standalone zero is the line-start motion rather than a count.
                if !keys.get(motion).is_some_and(|stroke| stroke.is_key("0")) {
                    keys.drain(motion..after);
                }
            }
            keys.splice(
                ..digits,
                count
                    .to_string()
                    .chars()
                    .map(|ch| Stroke::Key(ch.to_string())),
            );
        }
        self.replay.sequence.clear();
        self.replay.repeating = true;
        self.run_frame(
            Frame {
                keys,
                next: 0,
                remaining: 1,
                row: None,
                dot: true,
                remap: false,
                insert_resume: None,
            },
            register,
            resolve_screen,
        )
    }

    /// Execute macro `name` from `register` `count` times, resolving motions through `resolve_screen`.
    pub(super) fn play_macro(
        &mut self,
        name: char,
        count: usize,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        let keys = if name == '=' {
            return self.repeat_expression_macro(count, register, resolve_screen);
        } else if name == ':' {
            let Some(command) = register.command_history.latest(':') else {
                self.message = nanobug_i18n::text("vim_hint.no_ex_history").into();
                return Action::None;
            };
            vec![
                Stroke::Key(":".into()),
                Stroke::Text(command.into()),
                Stroke::Key("Enter".into()),
            ]
        } else {
            register.macro_keys(name)
        };
        self.play_keys(name, keys, count, register, resolve_screen)
    }

    /// Run semantic keys under name, retaining the same count and recursion limits as macros.
    pub(super) fn play_keys(
        &mut self,
        name: char,
        keys: Vec<Stroke>,
        count: usize,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        if keys.is_empty() || count == 0 || self.replay.macro_depth == 16 {
            return Action::None;
        }
        let (row, remaining) = self.macro_range(count);
        if self.replay.macro_depth == 0 {
            self.replay.budget = 10_000;
            self.replay.macro_group = Some(EditGroup::current().unwrap_or_default());
        }
        register.last_played = Some(name);
        self.replay.sequence.clear();
        self.replay.macro_depth += 1;
        self.run_frame(
            Frame {
                keys,
                next: 0,
                remaining,
                row,
                dot: false,
                remap: !matches!(name, ':' | '='),
                insert_resume: None,
            },
            register,
            resolve_screen,
        )
    }

    fn macro_range(&mut self, count: usize) -> (Option<usize>, usize) {
        if self.mode == Mode::VisualLine {
            let start = self.doc.location(self.anchor.min(self.doc.cursor)).0;
            let last = self.doc.location(self.anchor.max(self.doc.cursor)).0;
            self.mode = Mode::Normal;
            self.track_g_input(
                Mode::VisualLine,
                self.anchor,
                self.doc.cursor,
                self.doc.revision,
                false,
            );
            (Some(start), last - start + 1)
        } else {
            (None, count)
        }
    }

    /// Continue any dot or macro frames with `register` and `resolve_screen` after a host reply.
    fn resume_deferred_replay(
        &mut self,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        let mut frames = std::mem::take(&mut self.replay.frames).into_iter();
        while let Some(mut frame) = frames.next() {
            if let Some(resume) = frame.insert_resume.take() {
                self.resume_insert(resume);
            }
            let action = self.run_frame(frame, register, resolve_screen);
            if action != Action::None {
                if defers_replay(&action) {
                    self.replay.frames.extend(frames);
                } else {
                    self.stop_deferred_replay();
                }
                return action;
            }
        }
        Action::None
    }

    /// Replay `frame` until it finishes or a host action suspends or completes it.
    /// A deferred syntax operator can write before the remaining strokes resume.
    pub(super) fn with_macro_history<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        if let Some(group) = self.replay.macro_group {
            group.run(|| run(self))
        } else {
            run(self)
        }
    }

    fn run_frame(
        &mut self,
        frame: Frame,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        self.with_macro_history(|vim| vim.play_frame(frame, register, resolve_screen))
    }

    /// Scratch editors have no host to reject an unavailable step. Stop
    /// every enclosing frame too, and leave no half-open prompt.
    pub(super) fn reject_macro_step(&mut self, register: &mut Register) -> Action {
        self.replay.budget = 0;
        self.interrupt_macro(register);
        self.message = nanobug_i18n::text("shortcut_feedback.macro_unavailable").into();
        Action::None
    }

    fn play_frame(
        &mut self,
        mut frame: Frame,
        register: &mut Register,
        resolve_screen: &mut ScreenMotionResolver<'_>,
    ) -> Action {
        let mut action = Action::None;
        while frame.remaining > 0 && (self.replay.macro_depth == 0 || self.replay.budget > 0) {
            if frame.next == 0
                && let Some(row) = frame.row
            {
                if row >= self.line_count() {
                    break;
                }
                self.set_cursor(self.doc.starts[row]);
            }
            let Some(stroke) = frame.keys.get(frame.next) else {
                frame.remaining -= 1;
                frame.next = 0;
                if let Some(row) = &mut frame.row {
                    *row += 1;
                }
                continue;
            };
            frame.next += 1;
            if matches!(stroke, Stroke::Host(MacroInput::Unavailable)) {
                self.reject_macro_step(register);
                break;
            }
            if self.replay.macro_depth > 0 {
                self.replay.budget -= 1;
            }
            action = self.dispatch(stroke.clone(), register, resolve_screen);
            if action != Action::None {
                break;
            }
        }
        if frame.remap && action == Action::None && self.input_maps.has_prefix() {
            action = self.flush_input_prefix(register, resolve_screen);
        }
        if defers_replay(&action) {
            frame.insert_resume = self.insert_resume.take();
            self.replay.frames.push(frame);
            return action;
        }
        if frame.dot {
            self.replay.repeating = false;
        } else {
            self.replay.macro_depth -= 1;
            if self.replay.macro_depth == 0 {
                self.replay.macro_group = None;
            }
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug_document::Document;

    #[test]
    fn counted_nested_macro_has_one_checkpoint_for_the_whole_invocation() {
        let mut vim = Vim::new(Document::new("z"));
        let mut register = Register::default();
        vim.text("qai!", &mut register);
        vim.key("Escape", &mut register);
        vim.text("qqb@a@aq", &mut register);
        assert_eq!(vim.doc.text, "!!!z");
        vim.text("100@b", &mut register);
        assert_eq!(vim.doc.text, format!("{}z", "!".repeat(203)));
        vim.key("u", &mut register);
        assert_eq!(vim.doc.text, "!!!z");
        vim.key("Ctrl+r", &mut register);
        assert_eq!(vim.doc.text, format!("{}z", "!".repeat(203)));
    }

    #[test]
    fn macro_resume_keeps_an_intervening_edit_out_of_both_segments() {
        let mut vim = Vim::new(Document::new("abcd"));
        let mut register = Register::default();
        register.text = "xgsx".into();
        let pause = vim.text("@\"", &mut register);
        assert!(is_sleep(&pause));
        assert_eq!(vim.doc.text, "bcd");
        vim.doc.replace(3..3, "!", true);
        vim.set_cursor(0);
        vim.resume_sleep(&mut register, &mut |_, _, _, _| None);
        assert_eq!(vim.doc.text, "cd!");
        vim.key("u", &mut register);
        assert_eq!(vim.doc.text, "bcd!");
        vim.key("u", &mut register);
        assert_eq!(vim.doc.text, "bcd");
        vim.key("u", &mut register);
        assert_eq!(vim.doc.text, "abcd");
    }

    /// Counted Ex replay re-evaluates the substitution on the updated line each time.
    #[test]
    fn repeat_last_ex_with_count_and_previous_register() {
        let mut vim = Vim::new(Document::new("foo foo foo foo foo\n"));
        let mut register = Register::default();
        vim.text(":s/foo/bar/", &mut register);
        vim.key("Enter", &mut register);
        vim.text("2@:", &mut register);
        assert_eq!(vim.doc.text, "bar bar bar foo foo\n");
        vim.text("@@", &mut register);
        assert_eq!(vim.doc.text, "bar bar bar bar foo\n");
    }

    /// Record to numbered and unnamed registers and replay at column one on selected lines.
    #[test]
    fn visual_line_replays_named_and_unnamed_macros() {
        let mut vim = Vim::new(Document::new("abc\ndef\nghi\n"));
        let mut register = Register::default();
        vim.text("q1xq", &mut register);
        vim.text("Vj@1", &mut register);
        assert_eq!(vim.doc.text, "c\nef\nghi\n");
        assert_eq!(vim.mode, Mode::Normal);
        vim.text("q\"xqj@\"", &mut register);
        assert_eq!(vim.doc.text, "c\nf\nhi\n");
        assert_eq!(register.text, "g");
    }
}
