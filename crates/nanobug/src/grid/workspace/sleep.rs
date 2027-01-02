//! Pause modal keys without blocking native rendering and background events.

use super::{Workspace, layout::Focus};
use crate::{
    grid::{
        render::Rect,
        windows::editor::{EditResult, EditorWindow},
    },
    ui::text::TextSpacing,
};
use gpui::{ClipboardItem, Context, KeyDownEvent, Task, Window};
use nanobug::commands::{
    Cancellation, Command, CommandResult, Completion, Definition, Failure, FocusTarget, Invocation,
    OriginKind, Parameter, Risk, TargetKind, Type,
};
use nanobug::{animation::scroll::ScrollInput, vim::Action};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize)]
struct Delay {
    millis: u64,
    hide_caret: bool,
}

const DELAY: Command<Delay, ()> = Command::new("vim.wait");
const PREVIEW: Command<Delay, ()> = Command::new("picker.wait");
const HISTORY: Command<Delay, ()> = Command::new("command_history.wait");

pub(super) fn register_commands(
    registry: &mut super::command_bus::HostRegistry,
) -> CommandResult<()> {
    for (command, title, owner) in [
        (DELAY, "commands.vim_wait", Source::Editor),
        (PREVIEW, "commands.preview_wait", Source::Preview),
        (HISTORY, "commands.history_wait", Source::History),
    ] {
        let mut definition = Definition::new(title, owner.target_kind())
            .permission("edit.vim")
            .parameter(Parameter::new("millis", Type::Unsigned))
            .parameter(Parameter::new("hide_caret", Type::Bool).default_value(false))
            .risk(Risk::Low);
        if command.id != DELAY.id {
            definition = definition.sources([OriginKind::User]);
        }
        registry.register(
            command,
            definition,
            move |ws, request, args| {
                owner.checked_editor(ws, request)?;
                if !ws.keymap.vim_enabled
                    || ws.editor_sleep.is_some()
                    || Instant::now()
                        .checked_add(Duration::from_millis(args.millis))
                        .is_none()
                {
                    Err(Failure::unavailable("vim_unavailable"))
                } else {
                    Ok(())
                }
            },
            |ws, ui, request, args| {
                let (execution, done) = request.pending();
                ws.start_editor_sleep(
                    Duration::from_millis(args.millis),
                    args.hide_caret,
                    Some(done),
                    ui.window,
                    ui.cx,
                );
                execution
            },
        )?;
    }
    Ok(())
}

/// Which editor suspended playback and receives the timer result.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// Active project editor.
    Editor,
    /// Focused file-picker editor.
    Preview,
    /// Temporary command history editor.
    History,
}

impl Source {
    pub(super) fn target_kind(self) -> TargetKind {
        match self {
            Self::Editor => TargetKind::Focused,
            Self::Preview => TargetKind::FileSelection,
            Self::History => TargetKind::Project,
        }
    }

    pub(super) fn checked_editor<'a>(
        self,
        ws: &'a Workspace,
        request: &Invocation,
    ) -> CommandResult<&'a EditorWindow> {
        let inactive = || Failure::unavailable("inactive_focus");
        let (active, editor) = ws.active_vim_input().ok_or_else(inactive)?;
        let current = active == self
            && match self {
                Self::Editor => {
                    request.target.focus == Some(FocusTarget::Editor)
                        && ws.current_file(&request.target)
                }
                Self::Preview => {
                    ws.shortcut_modal() == Some("picker")
                        && ws.file_picker.as_ref().is_some_and(|s| s.owns(request))
                }
                Self::History => {
                    ws.shortcut_modal() == Some("command_history")
                        && ws
                            .projects
                            .active_project()
                            .is_some_and(|p| Some(p.plugin_scope) == request.target.project)
                }
            };
        current.then_some(editor).ok_or_else(inactive)
    }
}

/// One interruptible Vim sleep and its pending native keystrokes.
pub(super) struct Sleep {
    /// Dropping the task cancels the wake-up callback.
    _task: Task<()>,
    /// Source editor and unique opening identity when the timer started.
    source: (Source, u64),
    /// Ordinary keys dispatched after the timeout if it is not interrupted.
    queued: Vec<KeyDownEvent>,
    /// Whether the Ex bang hides the cursor during this pause.
    hide_caret: bool,
    sourced: bool,
    done: Option<Completion<()>>,
}

impl Workspace {
    /// Pause modal input in `window` for `seconds`, using `cx` to queue a wake-up.
    pub(super) fn sleep_editor(
        &mut self,
        seconds: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sleep_editor_for(Duration::from_secs(seconds), false, window, cx);
    }

    /// Pause native input for `duration`, with the cursor hidden for an Ex bang.
    pub(super) fn sleep_editor_for(
        &mut self,
        duration: Duration,
        hide_caret: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = match self.active_vim_input().map(|(owner, _)| owner) {
            Some(Source::Preview) => PREVIEW,
            Some(Source::History) => HISTORY,
            _ => DELAY,
        };
        let args = Delay {
            millis: duration.as_millis().try_into().unwrap_or(u64::MAX),
            hide_caret,
        };
        let result = self.invoke_command(command, args, self.vim_call(), window, cx);
        self.follow_ex_command(result, window, cx);
    }

    /// Create the shared interruptible timer for typed input and Ex source continuations.
    fn start_editor_sleep(
        &mut self,
        duration: Duration,
        hide_caret: bool,
        done: Option<Completion<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((source, editor)) = self.active_vim_input() else {
            return;
        };
        let source = (source, editor.vim().doc.opening);
        let deadline = Instant::now() + duration;
        let token = done
            .as_ref()
            .map(|done| done.invocation().call.cancellation().clone())
            .unwrap_or_default();
        let task = cx.spawn_in(window, async move |workspace, cx| {
            use std::{future::poll_fn, pin::pin, task::Poll};
            let mut cancelled = pin!(token.cancelled());
            while Instant::now() < deadline && !token.is_cancelled() {
                let mut timer = pin!(
                    cx.background_executor()
                        .timer(deadline.saturating_duration_since(Instant::now()))
                );
                poll_fn(|cx| {
                    if cancelled.as_mut().poll(cx).is_ready() {
                        return Poll::Ready(());
                    }
                    timer.as_mut().poll(cx)
                })
                .await;
            }
            let interrupted = token.is_cancelled();
            let _ = cx.update(|window, cx| {
                let _ = workspace.update(cx, |workspace, cx| {
                    workspace.finish_editor_sleep(interrupted, window, cx);
                });
            });
        });
        self.editor_sleep = Some(Sleep {
            _task: task,
            source,
            queued: Vec::new(),
            hide_caret,
            sourced: self.ex_source_depth != 0,
            done,
        });
        if hide_caret {
            self.update_cursor(window, cx);
        }
    }

    /// Report whether an active Ex sleep currently suppresses the editor cursor.
    pub(super) fn sleep_hides_caret(&self) -> bool {
        self.editor_sleep
            .as_ref()
            .is_some_and(|sleep| sleep.hide_caret)
    }

    pub(super) fn in_script_sleep(&self) -> bool {
        self.editor_sleep
            .as_ref()
            .is_some_and(|sleep| sleep.sourced)
    }

    /// The interrupt command has already had its chance to consume this input.
    pub(super) fn pause_editor_input(&mut self, event: &KeyDownEvent) -> bool {
        let Some(sleep) = &mut self.editor_sleep else {
            return false;
        };
        if sleep.queued.len() < 10_000 {
            sleep.queued.push(event.clone());
        }
        true
    }

    /// Return the source and editor for the currently active Vim keyboard layer.
    pub(super) fn active_vim_input(&self) -> Option<(Source, &EditorWindow)> {
        if let Some(history) = &self.command_window {
            Some((Source::History, &history.editor))
        } else if self.help.is_open()
            || self.small_modal_open()
            || self.plugins.owns_input()
            || self.builtin_native_open()
        {
            None
        } else if let Some(preview) = &self.file_picker {
            Some((Source::Preview, preview.focused_editor()?))
        } else {
            let project = self.projects.active_project()?;
            (project.focus == Focus::Editor).then_some((Source::Editor, &project.editor))
        }
    }

    /// Resume the source buffer and release its pending keys, or cancel both when interrupted.
    pub(super) fn finish_editor_sleep(
        &mut self,
        interrupted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sleep) = self.editor_sleep.take() else {
            return;
        };
        self.keymap.interrupt = None;
        if !self
            .active_vim_input()
            .is_some_and(|(source, editor)| (source, editor.vim().doc.opening) == sleep.source)
            || !interrupted
                && sleep
                    .done
                    .as_ref()
                    .is_some_and(|done| done.invocation().revalidate(self).is_err())
        {
            if sleep.hide_caret {
                self.update_cursor(window, cx);
            }
            self.resume_macro_sleep(true, window, cx);
            if let Some(done) = sleep.done {
                done.finish(Err(Failure::cancelled()));
            }
            return;
        }
        self.finish_deferred_vim_input(sleep.source.0, window, cx, |editor, area, spacing| {
            if interrupted {
                editor.edit(|vim, _| {
                    vim.interrupt_sleep();
                    Action::None
                })
            } else {
                editor.resume_sleep(area, spacing)
            }
        });
        if let Some(done) = sleep.done {
            if interrupted {
                done.finish(Err(Failure::cancelled()));
                return;
            }
            if !sleep.queued.is_empty() && (sleep.sourced || self.playback.is_some()) {
                self.sleep_keys
                    .push((done.invocation().call.cancellation().clone(), sleep.queued));
                done.finish(Ok(()));
                return;
            }
            done.finish(Ok(()));
        }
        self.resume_macro_sleep(interrupted, window, cx);
        if !interrupted {
            self.deliver_after_sleep(sleep.queued, window, cx);
        }
    }

    pub(super) fn release_sleep_keys(
        &mut self,
        token: &Cancellation,
        success: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut queued = Vec::new();
        self.sleep_keys.retain_mut(|(owner, keys)| {
            if owner.same_request(token) {
                queued.append(keys);
                return false;
            }
            true
        });
        if success && !token.is_cancelled() {
            self.deliver_after_sleep(queued, window, cx);
        }
    }

    fn deliver_after_sleep(
        &mut self,
        queued: Vec<KeyDownEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for key in queued {
            if self.command_prompt.is_some() {
                break;
            }
            self.key_down(&key, window, cx);
        }
    }

    /// Apply a deferred edit to the validated editor `source` and dispatch its effects.
    pub(super) fn finish_deferred_vim_input(
        &mut self,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut EditorWindow, Rect, &TextSpacing) -> EditResult,
    ) {
        let (editor, area) = match source {
            Source::Editor => {
                let area = self.active_editor_area();
                (&mut self.projects.active_mut().editor, area)
            }
            Source::Preview => {
                let area = self.file_picker_layout().preview_editor_area();
                let editor = self
                    .file_picker
                    .as_mut()
                    .and_then(|picker| picker.focused_editor_mut())
                    .expect("validated preview");
                (editor, area)
            }
            Source::History => {
                let area = self.command_window_area().expect("validated history");
                (
                    &mut self
                        .command_window
                        .as_mut()
                        .expect("validated history")
                        .editor,
                    area,
                )
            }
        };
        let before = editor.register().yank_revision();
        let edit = apply(editor, area, &self.spacing);
        if editor.register().yank_revision() != before {
            cx.write_to_clipboard(ClipboardItem::new_string(editor.register().text.clone()));
        }
        match source {
            Source::Editor => {
                self.apply_edit(edit, window, cx);
                self.sync(window, cx);
            }
            Source::Preview => {
                self.finish_focused_file_action(
                    edit.action,
                    "@",
                    [ScrollInput::Reveal; 2],
                    window,
                    cx,
                );
            }
            Source::History => {
                self.finish_command_window_action(
                    edit.action,
                    [ScrollInput::Reveal; 2],
                    window,
                    cx,
                );
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::grid::workspace::{layout::Focus, native_test};
    use anyhow::{Result, ensure};
    use gpui::Keystroke;
    use nanobug::plugins::session::Options;
    use std::{fs, time::Instant};

    /// Resume macro strokes before typed keys after a native timer, and cancel both on interrupt.
    #[test]
    #[ignore = "opens a native Windows workspace"]
    fn native_gs_defers_and_interrupts_keystrokes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        fs::create_dir(&project)?;
        let source = "abcd\n";
        fs::write(project.join("README.md"), source)?;
        let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
        native_test::run_async(
            project,
            options,
            |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
            async move |handle, app| {
                let _keep_temp = temp;
                let send = |workspace: &mut Workspace,
                            window: &mut Window,
                            cx: &mut Context<Workspace>,
                            keys: &[&'static str]|
                 -> Result<()> {
                    for key in keys {
                        workspace.key_down(
                            &KeyDownEvent {
                                keystroke: Keystroke::parse(key)?,
                                is_held: false,
                                prefer_character_input: false,
                            },
                            window,
                            cx,
                        );
                    }
                    Ok(())
                };
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.sync(window, cx);
                    Ok(())
                })??;
                for (keys, before, after) in [
                    (&["q", "a", "g", "s", "l", "q"][..], 0, 1),
                    (&["shift-2", "a", "l"][..], 1, 3),
                ] {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        send(workspace, window, cx, keys)?;
                        ensure!(workspace.editor_sleep.is_some());
                        ensure!(workspace.projects.active().editor.vim().doc.cursor == before);
                        Ok(())
                    })??;
                    let deadline = Instant::now() + Duration::from_secs(3);
                    loop {
                        let done = handle.update(app, |workspace, _, _| {
                            workspace.editor_sleep.is_none()
                                && workspace.projects.active().editor.vim().doc.cursor == after
                        })?;
                        if done {
                            break;
                        }
                        ensure!(
                            Instant::now() < deadline,
                            "Vim gs did not resume playback before buffered input"
                        );
                        app.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                    }
                }
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    send(
                        workspace,
                        window,
                        cx,
                        &["2", "shift-2", "a", "x", "ctrl-c", "h"],
                    )?;
                    ensure!(workspace.editor_sleep.is_none());
                    ensure!(workspace.projects.active().editor.vim().doc.text == source);
                    ensure!(workspace.projects.active().editor.vim().doc.cursor == 2);
                    Ok(())
                })?
            },
        )
    }
}
