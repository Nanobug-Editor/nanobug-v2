//! Playback is a command sequence, never a stream of native keyboard events.
mod controls;
pub(super) use controls::{Interrupt, StopKeys};
mod input;
mod wait;
use super::{Workspace, command_bus::HostRegistry};

use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, FocusTarget, History, Host, Invocation,
        Parameter, Risk, Status, Target, TargetKind, Type, Ui,
    },
    vim::{MacroFrame, MacroInput, Mode},
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Play {
    register: Option<char>,
}

pub(super) struct Limits {
    pub(super) depth: usize,
    pub(super) events: usize,
    pub(super) timeout: std::time::Duration,
}

pub(super) struct Playback {
    root: Invocation,
    completion: nanobug::commands::Completion<()>,
    limits: Limits,
    frames: Vec<MacroFrame>,
    draft: Option<usize>,
    pub(super) dispatching: bool,
    // The preceding replayed stroke started or extended the primary resolver's prefix.
    pending_shortcut_key: bool,
    // The field or Vim still owns part of this gesture, even if the
    // remaining strokes went back to the toolbar.
    claimed_control: bool,
    step: Option<Execution>,
    sleeping: bool,
    confirming: bool,
    syntax: Option<u64>,
    cancellation: Option<gpui::Task<()>>,
    deadline: Option<gpui::Task<()>>,
    resume: Option<gpui::Task<()>>,
}

enum Pause {
    Done,
    Yield,
    Sleep,
    Confirm,
    Syntax(u64),
    Wait(Execution),
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    controls::register(registry)?;
    registry.register_named::<Play, ()>(
        "vim.macro.play",
        Definition::new("vim_command.play_macro", TargetKind::Focused)
            .parameter(Parameter::new("register", Type::String).optional())
            .permission("edit.vim")
            .history(History::Conditional("document".into()))
            .risk(Risk::Medium),
        |ws, inv, args| {
            if !ws.keymap.vim_enabled
                || inv.target.focus != Some(FocusTarget::Editor)
                || !matches!(
                    ws.projects.active().editor.vim().mode,
                    Mode::Normal | Mode::VisualLine
                )
                || args.register.is_some_and(|r| !register_name(r))
            {
                return Err(Failure::unavailable("vim_unavailable"));
            }
            Ok(())
        },
        |ws, ui, invocation, args| ws.play_macro(args, invocation, ui),
    )?;
    Ok(())
}

fn register_name(key: char) -> bool {
    key.is_ascii_alphanumeric() || matches!(key, '@' | '"' | '-' | '_')
}

impl Workspace {
    /// A recorded key can originate from any launcher. Match the active frame
    /// and request instead of treating its caller as a new keyboard user.
    pub(super) fn is_macro_step(&self, invocation: &Invocation) -> bool {
        self.playback.as_ref().is_some_and(|play| {
            play.dispatching
                && play.root.call.chain().eq(invocation.call.chain())
                && play
                    .root
                    .call
                    .cancellation()
                    .same_request(invocation.call.cancellation())
        })
    }

    fn play_macro(
        &mut self,
        args: Play,
        invocation: &Invocation,
        ui: Ui<'_, '_, Self>,
    ) -> Execution<()> {
        if self.playback.is_some() && !self.is_macro_step(invocation) {
            return Execution::failure(Failure::unavailable("macro_busy"));
        }
        let Some(frame) = self
            .projects
            .active_mut()
            .editor
            .take_macro_frame(args.register)
        else {
            return Execution::failure(Failure::unavailable("empty_macro"));
        };
        if let Some(play) = &mut self.playback {
            // A final call has no continuation and reuses its caller's slot.
            if play.frames.last().is_some_and(MacroFrame::finished) {
                play.frames.pop();
            }
            if play.frames.len() >= play.limits.depth {
                return Execution::failure(Failure::failed("macro_depth"));
            }
            play.frames.push(frame);
            return Execution::success(());
        }
        let mut root = invocation.clone();
        root.call = invocation.call.macro_playback();
        // Taking a linewise frame consumes the Visual selection before the first key.
        root.record_document_write(self);
        let (job, completion) = invocation.pending();
        self.playback = Some(Playback {
            root,
            limits: self.macro_limits(),
            completion,
            sleeping: false,
            confirming: false,
            syntax: None,
            cancellation: None,
            deadline: None,
            resume: None,
            frames: vec![frame],
            draft: None,
            dispatching: false,
            pending_shortcut_key: false,
            claimed_control: false,
            step: None,
        });
        let first = self.drive_macro(Ui::new(ui.window, ui.cx));
        self.settle_macro(first, ui);
        job
    }

    fn checked_macro_target(&self) -> CommandResult<Invocation> {
        let mut root = self.playback.as_ref().unwrap().root.clone();
        if root.call.cancellation().is_cancelled() {
            return Err(Failure::cancelled());
        }
        root.call
            .advance_document(self, Some(TargetKind::Document))?;
        root.target = root.call.target().clone();
        let mut live = self.resolve(TargetKind::Focused, &Target::default())?;
        if !self.keymap.vim_enabled || live.focus != Some(FocusTarget::Editor) {
            return Err(Failure::unavailable("inactive_focus"));
        }
        live.focus = root.target.focus;
        if live != root.target {
            return Err(Failure::unavailable("stale_target"));
        }
        Ok(root)
    }

    fn drive_macro(&mut self, ui: Ui<'_, '_, Self>) -> CommandResult<Pause> {
        let started = std::time::Instant::now();
        let mut processed = 0;
        loop {
            let root = self.checked_macro_target()?;
            let play = self.playback.as_mut().expect("active macro");
            play.root = root.clone();
            let input = if let Some(frame) = play.frames.last_mut() {
                if !frame.finished() && play.limits.events == 0 {
                    return Err(Failure::failed("macro_events"));
                }
                let Some(input) = self.projects.active_mut().editor.next_macro_input(frame) else {
                    play.frames.pop();
                    continue;
                };
                play.limits.events -= 1;
                input
            } else if self.keymap.resolver.prefix().is_some() {
                // Rebinding can turn the last key into a prefix. Its completion
                // belongs to this invocation, never to the user's next key.
                MacroInput::Timeout
            } else {
                return Ok(Pause::Done);
            };
            let control_key = matches!(
                input,
                MacroInput::ControlKey(..)
                    | MacroInput::ControlContinuation(_)
                    | MacroInput::DetachedControlKey { .. }
            );
            play.dispatching = true;
            self.with_document_history(&root, |ws| {
                ws.dispatch_macro_input(input, Ui::new(ui.window, ui.cx))
            })?;
            // A complete alias can hand the gesture to Vim. An untouched
            // parent still has its own resolver prefix.
            let pending = self.keymap.resolver.prefix().is_some();
            let handed_to_vim = control_key
                && !pending
                && self
                    .playback
                    .as_ref()
                    .is_some_and(|play| play.unfinished_command(self).is_some());
            let play = self.playback.as_mut().expect("active macro");
            play.dispatching = false;
            play.claimed_control = handed_to_vim
                || control_key && pending && (play.claimed_control || play.pending_shortcut_key);
            if let Some(job) = play.step.take() {
                if job.status() == Status::Running {
                    return Ok(Pause::Wait(job));
                }
                job.into_guarded().expect("settled macro step")?;
            }
            // A verified text release may have advanced the receipt to a
            // search preview. Publish the restored caret from that same owner.
            self.playback
                .as_ref()
                .expect("active macro")
                .root
                .record_document_write(self);
            if self.editor_sleep.is_some() {
                return Ok(Pause::Sleep);
            }
            if let Some(request) = self
                .projects
                .active_project()
                .and_then(|p| p.editor.vim().syntax_selection_request())
            {
                return Ok(Pause::Syntax(request));
            }
            if self
                .projects
                .active_project()
                .is_some_and(|p| p.editor.vim().substitute_confirmation_active())
            {
                return Ok(Pause::Confirm);
            }
            processed += 1;
            if processed >= 48
                || processed >= 12 && started.elapsed() >= std::time::Duration::from_millis(6)
            {
                return Ok(Pause::Yield);
            }
        }
    }
}
