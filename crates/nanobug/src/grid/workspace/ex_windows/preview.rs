//! Open a shared buffer in a preview pane. An optional Ex continuation runs
//! only in the preview owned by this operation, with the original authority.

use super::super::{
    editor_splits::SplitAxis, ex_commands::resolve_buffer, layout::Focus, projects::SplitDocument,
};
use super::Workspace;
use gpui::{Context, Window};
use nanobug::{
    commands::{
        CommandResult, Execution, Failure, GuardedValue, Host, Invocation, Origin, TargetKind, Ui,
    },
    i18n,
    vim::{Action, EditorCommand},
};

#[derive(serde::Deserialize)]
pub(in crate::grid::workspace) struct PreviewBuffer {
    selector: String,
}

impl PreviewBuffer {
    fn continuation<'a>(ws: &Workspace, req: &'a Invocation) -> CommandResult<Option<&'a str>> {
        let Some(inputs) = req.guarded_inputs() else {
            return Ok(None);
        };
        if !req.is_command_line()
            || req.call.has_explicit_target()
            || req
                .call
                .chain()
                .any(|source| matches!(source, Origin::Plugin(_) | Origin::Background))
        {
            return Err(Failure::denied("invalid_continuation"));
        }
        inputs.expose(&req.call, ws)?["command"]
            .as_str()
            .filter(|command| !command.trim().is_empty())
            .map(Some)
            .ok_or_else(|| Failure::failed("invalid_parameter").field("command"))
    }

    pub(in crate::grid::workspace) fn check(
        &self,
        ws: &Workspace,
        req: &Invocation,
    ) -> CommandResult<()> {
        if ws.projects.active().focus != Focus::Editor || !ws.current_file(&req.target) {
            return Err(Failure::unavailable("inactive_target"));
        }
        Self::continuation(ws, req).map(drop)
    }

    pub(in crate::grid::workspace) fn execute(
        self,
        ws: &mut Workspace,
        req: &Invocation,
        ui: Ui<'_, '_, Workspace>,
    ) -> Execution<()> {
        let command = match Self::continuation(ws, req) {
            Ok(command) => command,
            Err(error) => return Execution::failure(error),
        };
        let project = ws.projects.active();
        let original = project.active_editor_id();
        let scope = project.plugin_scope;
        let before = project.layout_before();
        let tab = ws.ex_tab_insertion().is_some();
        let (window, cx) = (ui.window, ui.cx);
        if let Err(error) = ws.open_preview_buffer(&self.selector, window, cx) {
            return Execution::failure(error);
        }
        if !tab {
            let pane = ws.projects.active().preview_pane().expect("opened preview");
            let now = ws.scroll_epoch.elapsed().as_secs_f64();
            ws.projects.active_mut().focus_editor_by_id(original, now);
            ws.reset_tab_view(window, cx);
            ws.record_layout(before, None);
            if command.is_some() {
                ws.projects.active_mut().focus_editor_by_id(pane, now);
            }
        } else {
            ws.record_layout(before, None);
        }
        let Some(command) = command else {
            ws.sync(window, cx);
            return Execution::success(());
        };
        let result = ws.run_preview_continuation(req, command, window, cx);
        if !tab
            && let Some(project) = ws
                .projects
                .active_project_mut()
                .filter(|p| p.plugin_scope == scope)
        {
            project.focus_editor_by_id(original, ws.scroll_epoch.elapsed().as_secs_f64());
            ws.reset_tab_view(window, cx);
        }
        ws.sync(window, cx);
        result
    }
}

impl Workspace {
    pub(super) fn preview_ex_buffer(
        &mut self,
        selector: &str,
        command: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = "preview.open_buffer";
        let mut fields = vec![(
            "selector",
            GuardedValue::public(selector.replace("\\ ", " ").into()),
        )];
        if let Some(command) = command {
            match GuardedValue::protected_text(command.into(), "edit.vim") {
                Ok(command) => fields.push(("command", command)),
                Err(error) => {
                    self.set_vim_result(Execution::failure(error));
                    return;
                }
            }
        }
        let result = self.execute_guarded_command(
            id,
            GuardedValue::object(fields),
            self.command_line_call(id),
            window,
            cx,
        );
        self.follow_ex_command(result, window, cx);
    }

    /// The selector has just resolved and focused this pane synchronously. A later
    /// command inherits its document version, never the previous editor's snapshot.
    fn run_preview_continuation(
        &mut self,
        req: &Invocation,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let mut request = req.clone();
        let target = match self.resolve(TargetKind::Document, &Default::default()) {
            Ok(target) if target.project == req.target.project => target,
            _ => return Execution::failure(Failure::unavailable("inactive_target")),
        };
        request.target = target.clone();
        request.call = request.call.with_initial_target(target);
        self.dispatch_vim(&request, |ws| {
            ws.run_vim(
                |vim, register| {
                    if let Ok(row) = command.parse::<usize>() {
                        let row = row.saturating_sub(1).min(vim.doc.starts.len() - 1);
                        vim.doc.cursor = vim.doc.starts[row];
                        Action::None
                    } else if command == "$" {
                        vim.doc.cursor = *vim.doc.starts.last().expect("document line");
                        Action::None
                    } else if command.starts_with(['/', '?']) {
                        let search = if command.starts_with('/') {
                            "vim.motion.search"
                        } else {
                            "vim.motion.search_back"
                        };
                        vim.execute_command(
                            EditorCommand::named(search).unwrap(),
                            register,
                            &mut |_, _, _, _| None,
                        );
                        vim.text(&command[1..], register);
                        vim.execute_command(
                            EditorCommand::named("vim.prompt.submit").unwrap(),
                            register,
                            &mut |_, _, _, _| None,
                        )
                    } else {
                        vim.execute_ex_line(command, register)
                    }
                },
                window,
                cx,
            );
        })
    }

    fn open_preview_buffer(
        &mut self,
        selector: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let project = self.projects.active();
        let previous_preview = project.preview_pane();
        let number = if selector.is_empty() {
            Some(
                previous_preview
                    .and_then(|id| project.editor_by_id(id))
                    .unwrap_or(&project.editor)
                    .vim()
                    .doc
                    .buffer_number(),
            )
        } else {
            resolve_buffer(project, selector)
        };
        let Some(number) = number else {
            self.set_status(i18n::text("vim_bracket.no_buffer").into());
            return Err(Failure::failed("buffer_not_found"));
        };
        if !self.allow_split_file_open(&SplitDocument::SessionBuffer(number)) {
            return Err(Failure::unavailable("open_unavailable"));
        }
        let project = self.projects.active();
        if self.ex_tab_insertion().is_some() {
            let pages = project.page_count();
            let project = self.projects.active_mut();
            if let Err(error) = project.load_detached_buffer(number) {
                self.set_status(format!("{error:#}"));
                return Err(Failure::failed("open_failed"));
            }
            let Some(view) = project
                .session_buffer(number)
                .map(|buffer| buffer.preview_view())
            else {
                return Err(Failure::failed("buffer_not_found"));
            };
            self.open_editor_split_at(
                true,
                false,
                SplitDocument::SharedView(Box::new(view)),
                None,
                window,
                cx,
            );
            return (self.projects.active().page_count() > pages)
                .then_some(())
                .ok_or_else(|| Failure::failed("open_failed"));
        }
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let already_open = previous_preview
            .and_then(|pane| project.editor_by_id(pane))
            .and_then(|editor| {
                editor
                    .buffers()
                    .iter()
                    .find(|buffer| buffer.vim.doc.buffer_number() == number)
            })
            .map(|buffer| buffer.id);
        if let Some(id) = already_open {
            let pane = previous_preview.expect("existing preview");
            self.projects
                .active_mut()
                .editor_by_id_mut(pane)
                .expect("preview pane")
                .select_buffer(id, now);
        } else {
            let project = self.projects.active_mut();
            if let Err(error) = project.load_detached_buffer(number) {
                self.set_status(format!("{error:#}"));
                return Err(Failure::failed("open_failed"));
            }
            let Some(view) = project
                .session_buffer(number)
                .map(|buffer| buffer.preview_view())
            else {
                self.set_status(i18n::text("vim_bracket.no_buffer").into());
                return Err(Failure::failed("buffer_not_found"));
            };
            if let Some(pane) = previous_preview {
                let id = view.id;
                let preview = self
                    .projects
                    .active_mut()
                    .editor_by_id_mut(pane)
                    .expect("preview pane");
                preview.retain_buffer_view(view);
                preview.select_buffer(id, now);
            } else {
                let area = self.visible_editor_region();
                let position = self.ex_split_position(SplitAxis::Rows, false);
                self.finish_editor_input(window, cx);
                let project = self.projects.active_mut();
                match project.open_split_positioned(
                    position,
                    SplitDocument::SharedView(Box::new(view)),
                    area,
                ) {
                    Ok(true) => {
                        let preview = project.active_editor_id();
                        project.mark_preview_pane(preview);
                    }
                    Ok(false) => {
                        self.set_status(i18n::text("editor.split_no_space").into());
                        return Err(Failure::unavailable("split_no_space"));
                    }
                    Err(error) => {
                        self.set_status(format!("{error:#}"));
                        return Err(Failure::failed("open_failed"));
                    }
                }
            }
        }
        Ok(())
    }
}
