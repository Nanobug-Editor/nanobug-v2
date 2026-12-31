//! Offer existing editor and native file dialogs for Ex command modifiers.

use super::Workspace;
use crate::grid::{windows::editor::EditResult, workspace::ex_files::edit_arguments};
use gpui::{Context, PromptLevel, Window};
use nanobug::filesystem::display_path;
use nanobug::{
    commands::{Completion, Execution, Failure},
    i18n,
    vim::{Action, FileCommand, FileOperation, WindowModifiers},
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Identity and revision of an editor that is waiting for a dialog answer.
#[derive(PartialEq, Eq)]
struct Origin {
    session: u64,
    projects: u64,
    pane: usize,
    opening: u64,
    revision: u64,
    saved: u64,
    path: Option<PathBuf>,
}

impl Origin {
    /// Capture the active editor view independently of its file path.
    fn current(workspace: &Workspace) -> Option<Self> {
        let project = workspace.projects.active_project()?;
        let doc = &project.editor.vim().doc;
        Some(Self {
            session: project.plugin_scope,
            projects: workspace.projects.revision,
            pane: project.active_editor_id(),
            opening: doc.opening,
            revision: doc.revision,
            saved: doc.save_generation(),
            path: doc.path.clone(),
        })
    }
}

/// The selection is an argument to the original command, not a new caller.
struct Browse {
    origin: Option<Origin>,
    completion: Option<Completion<()>>,
    _cancel: Option<gpui::Task<()>>,
}

impl Browse {
    fn begin(
        ws: &mut Workspace,
        grid: bool,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let origin = Origin::current(ws);
        let completion = ws.vim_request().cloned().map(|request| {
            let (job, done) = request.pending();
            ws.follow_ex_command(job, window, cx);
            done
        });
        // The chooser owns the callback and drops the watcher on dismissal.
        let watch = completion.as_ref().filter(|_| grid).map(|done| {
            let cancel = done.invocation().call.cancellation().clone();
            cx.spawn_in(window, async move |view, cx| {
                cancel.cancelled().await;
                let _ = cx.update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        ws.finish_file_picker(None, window, cx);
                        ws.sync(window, cx);
                    })
                });
            })
        });
        Self {
            origin,
            completion,
            _cancel: watch,
        }
    }

    fn finish<T>(
        self,
        ws: &mut Workspace,
        answer: Option<T>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
        run: impl FnOnce(&mut Workspace, T, &mut Window, &mut Context<Workspace>),
    ) {
        let current = self.origin.is_some()
            && self.origin == Origin::current(ws)
            && !ws.modal_open()
            && !ws.has_active_composition()
            && !ws.main_window_removing;
        let Some(done) = self.completion else {
            if let Some(answer) = answer.filter(|_| current) {
                run(ws, answer, window, cx);
            }
            return;
        };
        let Some(answer) = answer.filter(|_| !done.is_cancelled()) else {
            done.finish(Err(Failure::cancelled()));
            return;
        };
        let request = done.invocation();
        if !current || request.revalidate(ws).is_err() {
            done.finish(Err(Failure::unavailable("stale_target")));
            return;
        }
        let job = ws.dispatch_vim(request, |ws| run(ws, answer, window, cx));
        cx.spawn(async move |_, _| done.finish(job.wait().await))
            .detach();
    }
}

impl Workspace {
    /// Execute the command in the active modifier context, including confirmation when required.
    pub(super) fn run_window_modified_command(
        &mut self,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.projects.active_project_mut() else {
            return;
        };
        let edit = project
            .editor
            .edit(|vim, register| vim.execute_ex_line(command, register));
        self.dispatch_window_modified_edit(edit, window, cx);
    }

    /// Confirm writes and application exits through the same native controls as other actions.
    fn dispatch_window_modified_edit(
        &mut self,
        mut edit: EditResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_ex_window_modifiers.confirm {
            if matches!(edit.action, Action::QuitAll(false)) {
                edit.action = Action::None;
                self.apply_edit(edit, window, cx);
                self.exit_from_ex("app.quit", serde_json::json!({}), window, cx);
                self.sync(window, cx);
                return;
            }
            if self.confirmation_destination(&edit.action).is_some() {
                // The high-risk file.save review owns confirmation, including the
                // original caller's grants, cancellation and frozen destination.
                match &mut edit.action {
                    Action::WriteFile { force, .. } | Action::SaveAs { force, .. } => *force = true,
                    Action::SaveClose => {
                        edit.action = Action::WriteFile {
                            name: None,
                            force: true,
                            close: true,
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }
        self.apply_edit(edit, window, cx);
    }

    /// Return the destination when normal Ex writing would fail for a confirmable reason.
    fn confirmation_destination(&self, action: &Action) -> Option<PathBuf> {
        let (name, rename) = match action {
            Action::WriteFile {
                name, force: false, ..
            } => (name.as_deref(), false),
            Action::SaveAs { path, force: false } => (Some(path.as_str()), true),
            Action::SaveClose => (None, false),
            _ => return None,
        };
        let vim = self.projects.active().editor.vim();
        let path = match name {
            Some(name) => self.file_operand(name)?,
            None => vim.doc.path.clone()?,
        };
        let same = vim.doc.path.as_ref() == Some(&path);
        let existing_copy =
            !same && path.is_file() && (rename || !self.input_mappings.options().writeany);
        (existing_copy || same && vim.file_read_only()).then_some(path)
    }

    /// Select a pathname using the existing grid chooser or the native Save As prompt.
    pub(super) fn browse_ex_command(
        &mut self,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (head, arguments) = command
            .split_once(char::is_whitespace)
            .unwrap_or((command, ""));
        if arguments.trim().is_empty() && matches!(head, "se" | "set") {
            self.run_window_modified_command("options", window, cx);
            return true;
        }
        if arguments.trim().is_empty() && !head.is_empty() && "oldfiles".starts_with(head) {
            self.browse_old_files(window, cx);
            return true;
        }
        let body =
            head.trim_start_matches(|ch: char| ch.is_ascii_digit() || ",.$%+-;".contains(ch));
        let word = body.trim_end_matches('!');
        let Some((canonical, save)) = browse_command(word) else {
            return false;
        };
        let Some((after, path)) = edit_arguments(arguments) else {
            self.set_status(i18n::format(
                "editor.invalid_ex_argument",
                &[("argument", &arguments)],
            ));
            return true;
        };
        let initial = if path.is_empty() {
            None
        } else {
            self.file_operand(path)
        };
        if !path.is_empty() && initial.is_none() {
            self.set_status(i18n::format(
                "editor.invalid_ex_argument",
                &[("argument", &path)],
            ));
            return true;
        }
        let browse = Browse::begin(self, !save, window, cx);
        let mut modifiers = self.active_ex_window_modifiers.clone();
        modifiers.browse = false;
        let head = format!(
            "{}{}{}",
            &head[..head.len() - body.len()],
            canonical,
            &body[word.len()..]
        );
        let after = after.map(str::to_owned);
        let finish = move |workspace: &mut Workspace,
                           selection: Option<PathBuf>,
                           window: &mut Window,
                           cx: &mut Context<Workspace>| {
            browse.finish(
                workspace,
                selection,
                window,
                cx,
                |workspace, path, window, cx| {
                    workspace.apply_browsed_path(
                        &head,
                        &path,
                        after.as_deref(),
                        modifiers,
                        window,
                        cx,
                    );
                },
            );
        };
        if save {
            let vim = self.projects.active().editor.vim();
            let directory = initial
                .as_deref()
                .and_then(|path| {
                    if path.is_dir() {
                        Some(path)
                    } else {
                        path.parent()
                    }
                })
                .or_else(|| vim.doc.path.as_deref().and_then(Path::parent))
                .unwrap_or_else(|| self.ex_current_dir());
            let name = initial
                .as_deref()
                .filter(|path| !path.is_dir())
                .or(vim.doc.path.as_deref())
                .and_then(Path::file_name)
                .and_then(|name| name.to_str());
            let picker = cx.prompt_for_new_path(directory, name);
            cx.spawn_in(window, async move |view, cx| {
                let result = picker.await;
                let _ = cx.update(|window, cx| {
                    let _ = view.update(cx, |workspace, cx| match result {
                        Ok(Ok(path)) => finish(workspace, path, window, cx),
                        Ok(Err(error)) => {
                            workspace.set_status(format!("{error:#}"));
                            finish(workspace, None, window, cx);
                        }
                        Err(_) => finish(workspace, None, window, cx),
                    });
                });
            })
            .detach();
        } else {
            let initial = initial.or_else(|| Some(self.ex_current_dir().to_owned()));
            self.choose_file(initial, None, &[], finish, window, cx);
        }
        true
    }

    /// Choose an existing file from portable numbered-mark history without listing directories.
    fn browse_old_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut seen = HashSet::new();
        let marks = self
            .numbered_marks
            .iter()
            .cloned()
            .enumerate()
            .filter(|(_, mark)| mark.path.is_file() && seen.insert(mark.path.clone()))
            .collect::<Vec<_>>();
        if marks.is_empty() {
            self.set_status(i18n::text("ex.browse_no_oldfiles").into());
            return;
        }
        let choices = marks
            .iter()
            .map(|(_, mark)| display_path(&mark.path).replace('&', "&&"))
            .collect::<Vec<_>>();
        let labels = std::iter::once(i18n::text("ex.confirm_cancel"))
            .chain(choices.iter().map(String::as_str))
            .collect::<Vec<_>>();
        let browse = Browse::begin(self, false, window, cx);
        let answer = window.prompt(
            PromptLevel::Info,
            i18n::text("ex.browse_oldfiles"),
            None,
            &labels,
            cx,
        );
        cx.spawn_in(window, async move |view, cx| {
            let selected = answer
                .await
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| marks.get(n));
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |workspace, cx| {
                    browse.finish(
                        workspace,
                        selected,
                        window,
                        cx,
                        |ws, (slot, mark), window, cx| {
                            if ws.numbered_marks.get(*slot) != Some(mark) {
                                ws.set_vim_result(Execution::failure(Failure::unavailable(
                                    "stale_mark",
                                )));
                                return;
                            }
                            ws.vim_destination(
                                "vim.jump.file_mark",
                                serde_json::json!({"name":slot.to_string()}),
                                window,
                                cx,
                            );
                        },
                    );
                    workspace.sync(window, cx);
                });
            });
        })
        .detach();
    }

    /// Bind a selected filename to a validated command's typed path parameter.
    fn apply_browsed_path(
        &mut self,
        head: &str,
        path: &Path,
        after: Option<&str>,
        modifiers: WindowModifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let argument = escaped_path(path);
        let probe = format!("{head} nanobug-file-operand");
        self.with_ex_window_modifiers(modifiers, |workspace| {
            let edit = workspace
                .projects
                .active_mut()
                .editor
                .edit(|vim, register| {
                    let mut action = vim.execute_ex_line(&probe, register);
                    match &mut action {
                        Action::Files(command) => command.arguments = argument,
                        Action::Open(_) => {
                            action = Action::Files(FileCommand {
                                operation: FileOperation::Edit,
                                count: None,
                                force: head.ends_with('!'),
                                arguments: argument,
                            })
                        }
                        Action::ReadFile { path, .. }
                        | Action::PreviewOpen(path)
                        | Action::SaveAs { path, .. } => *path = argument,
                        Action::WriteFile { name, .. }
                        | Action::Split { file: name, .. }
                        | Action::TabNew(name)
                        | Action::Source { file: name, .. } => *name = Some(argument),
                        Action::Close(_) => {} // :xit may close an unchanged buffer without writing.
                        _ => return Action::None,
                    }
                    action
                });
            workspace.dispatch_window_modified_edit(edit, window, cx);
        });
        if !self.vim_stopped()
            && !self.modal_open()
            && self
                .projects
                .active_project()
                .is_some_and(|project| project.status.is_empty())
        {
            self.after_file_load(after, window, cx);
        }
        self.sync(window, cx);
    }
}

/// Select the Save As or existing-file chooser for supported single-path Ex commands.
fn browse_command(word: &str) -> Option<(&'static str, bool)> {
    const SAVE: &[(&str, usize)] = &[
        ("write", 1),
        ("wq", 2),
        ("xit", 1),
        ("exit", 3),
        ("update", 2),
        ("saveas", 3),
    ];
    const OPEN: &[(&str, usize)] = &[
        ("edit", 1),
        ("ex", 2),
        ("view", 3),
        ("sview", 2),
        ("split", 2),
        ("vsplit", 2),
        ("read", 1),
        ("pedit", 3),
        ("source", 2),
        ("tabedit", 4),
        ("tabnew", 6),
    ];
    SAVE.iter()
        .map(|&(name, length)| (name, length, true))
        .chain(OPEN.iter().map(|&(name, length)| (name, length, false)))
        .find_map(|(name, length, save)| {
            (word.len() >= length && name.starts_with(word)).then_some((name, save))
        })
}

/// Preserve embedded spaces in the selected pathname without reparsing an Ex script.
fn escaped_path(path: &Path) -> String {
    path.to_string_lossy().replace(' ', "\\ ")
}
