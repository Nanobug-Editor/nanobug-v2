//! Dispatch genuine editor events to user-defined Vim autocommands.

use super::{Workspace, editor_splits::PaneId};
use gpui::{Context, Window};
use nanobug::{
    commands::{Host, Invocation, Status, TargetKind},
    vim::ScriptEvent,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Identity and name of the buffer that owns an editor event.
#[derive(Clone)]
struct Target {
    project: u64,
    buffer: u64,
    opening: u64,
    pane: PaneId,
    path: Option<PathBuf>,
}

impl Target {
    fn owner(&self) -> (u64, u64, u64) {
        (self.project, self.buffer, self.opening)
    }

    fn current(&self, ws: &Workspace) -> bool {
        ws.projects.active_project().is_some_and(|project| {
            let doc = &project.editor.vim().doc;
            project.active_editor_id() == self.pane
                && (project.plugin_scope, doc.buffer_number(), doc.opening) == self.owner()
        })
    }
}

#[cfg(all(test, windows))]
mod tests {
    use crate::grid::workspace::native_test;
    use anyhow::{Result, ensure};
    use nanobug::{plugins::session::Options, vim::Action};
    use std::fs;

    /// Exercise real buffer transitions and pre/post write callbacks through native Ex dispatch.
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_ex_autocmd_observes_reads_and_writes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("project");
        fs::create_dir(&root)?;
        fs::write(root.join("README.md"), "base\n")?;
        fs::write(root.join("target.txt"), "before\n")?;
        let file = root.join("target.txt");
        let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
        native_test::run_async(
            root,
            options,
            |_| {},
            async move |handle, app| {
                let _temp = temp;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        for line in [
                            "augroup TestEvents",
                            "autocmd!",
                            "autocmd BufReadPost target.txt ++once let g:read_event = 1",
                            "autocmd BufEnter target.txt let g:entered = 1",
                            "autocmd BufWritePre target.txt let g:before = 1",
                            "autocmd BufWritePost target.txt let g:after = 1",
                            "augroup END",
                            "edit target.txt",
                            "write",
                        ] {
                            workspace.activate_input_mappings();
                            workspace.run_vim(
                                |vim, register| vim.execute_ex_line(line, register),
                                window,
                                cx,
                            );
                            workspace.sync(window, cx);
                        }
                        workspace.run_vim(
                            |vim, register| {
                                vim.execute_ex_line(
                                    "echo g:read_event + g:entered + g:before + g:after",
                                    register,
                                );
                                Action::None
                            },
                            window,
                            cx,
                        );
                        ensure!(
                            workspace.projects.active().editor.vim().message == "4",
                            "{}",
                            workspace.projects.active().editor.vim().message
                        );
                        ensure!(fs::read_to_string(&file)? == "before\n");
                        workspace.run_vim(
                            |vim, register| vim.execute_ex_line("let g:entered = 0", register),
                            window,
                            cx,
                        );
                        workspace.run_vim(
                            |vim, register| {
                                vim.execute_ex_line("noautocmd doautocmd BufEnter", register)
                            },
                            window,
                            cx,
                        );
                        workspace.run_vim(
                            |vim, register| vim.execute_ex_line("echo g:entered", register),
                            window,
                            cx,
                        );
                        ensure!(workspace.projects.active().editor.vim().message == "0");
                        Ok(())
                    })
                })?
            },
        )
    }
}

/// The currently visible buffer and restrictions inherited from nested autocommands.
#[derive(Default)]
pub(super) struct State {
    active: Option<Target>,
    read: HashSet<(u64, u64, u64)>,
    source: Option<Trigger>,
    pending: Option<((u64, u64, u64), Trigger)>,
    suppressed: usize,
    nesting: Vec<bool>,
}

#[derive(Clone)]
enum Trigger {
    Suppressed,
    Command(Box<Invocation>),
}

impl Workspace {
    /// An open can refresh the viewport inside the command or in the next turn.
    /// Retain only the innermost command that actually changed this opening.
    pub(super) fn with_script_source<R>(
        &mut self,
        invocation: &Invocation,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if !self.keymap.vim_enabled || !self.input_mappings.observes_script_buffers() {
            return run(self);
        }
        let opening = |ws: &Workspace| {
            ws.projects.active_project().map(|project| {
                let doc = &project.editor.vim().doc;
                (project.plugin_scope, doc.buffer_number(), doc.opening)
            })
        };
        let before = opening(self);
        let trigger = if invocation.guarded_inputs().is_some()
            || !invocation.call.permits("edit.vim")
            || self.script_events.suppressed != 0
            || self.script_events.nesting.last() == Some(&false)
        {
            Trigger::Suppressed
        } else {
            Trigger::Command(Box::new(invocation.clone()))
        };
        let previous = self.script_events.source.replace(trigger);
        let result = run(self);
        let trigger = std::mem::replace(&mut self.script_events.source, previous).unwrap();
        let after = opening(self);
        if before != after && self.script_events.pending.as_ref().map(|(owner, _)| *owner) != after
        {
            self.script_events.pending = after
                .filter(|owner| {
                    self.script_events.active.as_ref().map(Target::owner) != Some(*owner)
                })
                .map(|owner| (owner, trigger));
        }
        result
    }

    /// Observe buffer transitions through every native route that refreshes the workspace.
    pub(super) fn observe_script_buffer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.script_event_target();
        let pending = self.script_events.pending.take();
        let changed = match (&self.script_events.active, &current) {
            (Some(previous), Some(current)) => previous.owner() != current.owner(),
            (None, None) => false,
            _ => true,
        };
        if !changed {
            return;
        }
        self.script_events.active = current.clone();
        let Some(target) = current else { return };
        let trigger = pending
            .filter(|(owner, _)| *owner == target.owner())
            .map(|(_, command)| command)
            .or_else(|| self.script_events.source.clone());
        let read = target
            .path
            .as_ref()
            .filter(|_| self.script_events.read.insert(target.owner()));
        let mut run = |ws: &mut Self| {
            if let Some(path) = read {
                let event = if path.is_file() {
                    ScriptEvent::BufReadPost
                } else {
                    ScriptEvent::BufNewFile
                };
                ws.dispatch_script_event(event, &target, None, None, window, cx);
            }
            if target.current(ws) {
                ws.dispatch_script_event(ScriptEvent::BufEnter, &target, None, None, window, cx);
            }
        };
        match trigger {
            None => run(self),
            Some(Trigger::Command(request)) if !request.call.cancellation().is_cancelled() => {
                let result = self.dispatch_vim(&request, run);
                if result.status() != Status::Success
                    && self.vim_request().is_some_and(|parent| {
                        parent
                            .call
                            .cancellation()
                            .same_request(request.call.cancellation())
                    })
                {
                    self.set_vim_result(result);
                }
            }
            _ => {}
        }
    }

    /// Execute one command while suppressing both automatic and explicit event dispatch.
    pub(super) fn execute_no_autocmd(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.script_events.suppressed += 1;
        self.execute_user_ex(text, None, 1, window, cx);
        self.observe_script_buffer(window, cx);
        self.script_events.suppressed -= 1;
    }

    /// Trigger an event for the current buffer or each loaded buffer in the active Session.
    pub(super) fn execute_explicit_autocmd(
        &mut self,
        event: &str,
        pattern: Option<&str>,
        group: Option<&str>,
        all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(event) = ScriptEvent::parse(event) else {
            return;
        };
        let Some(initial) = self.script_event_target() else {
            return;
        };
        if !all {
            self.dispatch_script_event(event, &initial, pattern, group, window, cx);
            return;
        }
        let project = self.projects.active();
        let targets = project
            .session_buffer_entries()
            .into_iter()
            .filter(|(number, _)| project.session_buffer_loaded(*number))
            .map(|(number, buffer)| (number, buffer.vim.doc.opening))
            .collect::<Vec<_>>();
        let keep = nanobug::vim::WindowModifiers {
            keep_alt: true,
            ..Default::default()
        };
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let mut original_error = None;
        for (number, opening) in targets {
            let Some(project) = self
                .projects
                .active_project_mut()
                .filter(|project| project.plugin_scope == initial.project)
            else {
                break;
            };
            if !project.session_buffer_loaded(number)
                || project
                    .session_buffer(number)
                    .is_none_or(|view| view.vim.doc.opening != opening)
            {
                continue;
            }
            let owner = project.editors().find_map(|(pane, editor)| {
                editor
                    .buffers()
                    .iter()
                    .find(|buffer| buffer.vim.doc.buffer_number() == number)
                    .map(|_| pane)
            });
            if let Some(pane) = owner {
                project.focus_editor_by_id(pane, now);
            } else if project.terminal(number).is_some() {
                continue;
            }
            let previous = project.editor.buffer().id;
            if !keep.with_ex_state(&self.input_mappings, || {
                project.select_session_buffer(number, now)
            }) {
                continue;
            }
            let temporary = owner.is_none().then(|| project.editor.buffer().id);
            let Some(target) = self.script_event_target() else {
                break;
            };
            // This temporary selection belongs to :doautoall, not a separate user-visible BufEnter.
            self.script_events.active = Some(target.clone());
            let ok = self.dispatch_script_event(event, &target, pattern, group, window, cx);
            if let Some(project) = self.projects.project_by_scope_mut(initial.project) {
                project.refresh_shared_documents();
                if let Some(editor) = project.editor_by_id_mut(target.pane) {
                    keep.with_ex_state(&self.input_mappings, || {
                        editor.select_buffer(previous, now)
                    });
                    if let Some(id) = temporary {
                        editor.remove_buffer_tab(id, now);
                    }
                }
            }
            if !ok {
                original_error = self
                    .projects
                    .active_project()
                    .map(|project| project.status.clone());
                break;
            }
        }
        if let Some(project) = self
            .projects
            .active_project_mut()
            .filter(|project| project.plugin_scope == initial.project)
        {
            project.focus_editor_by_id(initial.pane, now);
            self.script_events.active = self.script_event_target();
        }
        if let Some(error) = original_error {
            self.set_status(error);
        }
        self.sync(window, cx);
    }

    /// Capture suppression before an asynchronous save leaves its Ex scope.
    pub(super) fn script_write_enabled(&self) -> bool {
        self.keymap.vim_enabled
            && self.script_events.suppressed == 0
            && self.script_events.nesting.last() != Some(&false)
    }

    /// Execute the corresponding save event, returning false if a handler failed or changed target.
    pub(super) fn script_write_event(
        &mut self,
        event: ScriptEvent,
        path: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut target) = self.script_event_target() else {
            return false;
        };
        if let Some(path) = path {
            target.path = Some(path.to_owned());
        }
        self.dispatch_script_event(event, &target, None, None, window, cx) && target.current(self)
    }

    /// Snapshot the active buffer so callbacks cannot accidentally use a replacement's identity.
    fn script_event_target(&self) -> Option<Target> {
        let project = self.projects.active_project()?;
        let buffer = &project.editor.vim().doc;
        Some(Target {
            project: project.plugin_scope,
            pane: project.active_editor_id(),
            buffer: buffer.buffer_number(),
            opening: buffer.opening,
            path: buffer.path.clone(),
        })
    }

    /// Run matching callbacks in registration order with Vim's default recursion suppression.
    fn dispatch_script_event(
        &mut self,
        event: ScriptEvent,
        target: &Target,
        pattern: Option<&str>,
        group: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.keymap.vim_enabled
            || self.script_events.suppressed != 0
            || self.script_events.nesting.last() == Some(&false)
            || self.script_events.nesting.len() >= 10
        {
            return true;
        }
        let mut callbacks = self.input_mappings.script_autocmds(
            event,
            group,
            target.buffer,
            target.path.as_deref(),
            pattern,
        );
        let mut first = true;
        loop {
            if !target.current(self) || self.modal_open() || self.vim_stopped() {
                return false;
            }
            let Some(callback) = callbacks.next() else {
                return true;
            };
            if first && self.input_mappings.ex_verbose() >= 8 {
                self.input_mappings
                    .trace_ex(8, &format!("Executing {} autocommands", event.name()));
            }
            first = false;
            self.set_status(String::new());
            self.script_events.nesting.push(callback.nested);
            let editor = &self.projects.active().editor;
            if self.input_mappings.ex_verbose() >= 9
                && !editor
                    .vim()
                    .protected_ex_input(&callback.text, editor.register())
            {
                self.input_mappings
                    .trace_ex(9, &format!("autocommand {}", callback.text));
            }
            let mut run = |ws: &mut Self| {
                ws.execute_user_ex(
                    &callback.text,
                    callback.source.as_deref(),
                    callback.source_line,
                    window,
                    cx,
                );
            };
            if let Some(mut request) = self
                .vim_request()
                .cloned()
                .filter(|r| !self.current_file(&r.target))
            {
                // An event on another opening has its own edit sequence. Keep all
                // grants and cancellation, without moving the enclosing script.
                let Ok(live) = self.resolve(TargetKind::Document, &Default::default()) else {
                    self.script_events.nesting.pop();
                    return false;
                };
                request.call = request
                    .call
                    .sequence_step(TargetKind::Global)
                    .with_initial_target(live.clone());
                request.target = live;
                let result = self.dispatch_vim(&request, run);
                if result.status() != Status::Success {
                    self.set_vim_result(result);
                    self.script_events.nesting.pop();
                    return false;
                }
            } else {
                run(self);
            }
            self.script_events.nesting.pop();
            if self
                .projects
                .active_project()
                .is_none_or(|project| !project.status.is_empty())
            {
                return false;
            }
        }
    }
}
