//! Read project and editor ownership without focusing, loading or refreshing any view.
use super::{super::layout::Focus, Workspace};
use crate::grid::windows::editor::{Buffer, MarkdownViewMode};
use gpui::{Context, Window};
use nanobug::{
    commands::{CommandResult, Failure, FocusTarget, Host, Selection, Target, TargetKind},
    vim::Mode,
};

impl Host for Workspace {
    type Surface = Window;
    type Context<'cx> = Context<'cx, Self>;

    fn with_history<R>(
        &mut self,
        invocation: &nanobug::commands::Invocation,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.with_script_source(invocation, |ws| ws.with_document_history(invocation, run))
    }

    fn active_registry(&self) -> Option<&super::HostRegistry> {
        Some(self.command_registry())
    }

    fn check_enabled(&self, id: &str) -> CommandResult<()> {
        if self.keymap.pending_commands.contains(id) {
            return Err(Failure::denied("risk_unverified"));
        }
        Ok(())
    }

    fn sensitive_access(
        &self,
        owner: &nanobug::commands::Owner,
        permission: &str,
        _target: &Target,
    ) -> bool {
        let nanobug::commands::Owner::Plugin(namespace) = owner else {
            return true;
        };
        let Some((recipient, slot)) = permission
            .strip_prefix("credentials/")
            .and_then(|rest| rest.split_once('/'))
        else {
            return false;
        };
        recipient == namespace && self.plugin_credential_access(namespace, slot)
    }

    fn confirmations(&mut self) -> Option<&mut nanobug::commands::Confirmations> {
        Some(&mut self.command_confirmations)
    }

    fn interact(
        &mut self,
        request: nanobug::commands::Interaction,
        ui: nanobug::commands::Ui<'_, '_, Self>,
    ) -> nanobug::commands::Execution {
        match request.review().id.as_str() {
            "files.trash" | "files.delete" => self.ask_delete(request, ui),
            "history.restore" => self.ask_history_restore(request, ui),
            "plugins.uninstall" | "plugins.delete_credential" | "plugins.clean_local_data" => {
                self.ask_plugin_removal(request, ui)
            }
            // The visible plan's confirmation row is the approval. Its command only
            // accepts a direct gesture on that row and asks again for every plan.
            "plugins.apply_files" | "plugins.discard" => {
                request.approve(&self.command_registry.clone(), self, ui)
            }
            _ => self.open_command_prompt(request, ui),
        }
    }

    fn resolve(&self, kind: TargetKind, request: &Target) -> CommandResult<Target> {
        if kind == TargetKind::Global {
            return ().resolve(kind, request);
        }
        if kind == TargetKind::FileSelection {
            let active = self.projects.active_project();
            let focus = if let Some(session) = self
                .file_picker
                .as_ref()
                .filter(|_| self.shortcut_context().modal == Some("picker"))
            {
                FocusTarget::FilePicker {
                    session: session.panel.entity_id().as_u64(),
                }
            } else if active.is_some_and(|p| p.focus == Focus::Manager && p.manager.is_some())
                && self
                    .vim_menu
                    .as_ref()
                    .is_some_and(|m| m.manager.is_some() && m.menu.root_active())
                && self.shortcut_context().modal == Some("menu")
            {
                FocusTarget::Manager
            } else {
                return self.resolve(TargetKind::Focused, request);
            };
            let target = Target {
                project: active.map(|p| p.plugin_scope),
                focus: Some(focus),
                ..Default::default()
            };
            if *request
                != (Target {
                    project: request.project,
                    focus: request.focus,
                    ..Target::default()
                })
                || request.project.is_some() && request.project != target.project
                || request.focus.is_some_and(|f| f != focus)
            {
                return Err(Failure::unavailable("inactive_focus"));
            }
            return Ok(target);
        }
        if kind == TargetKind::Focused
            && let Some((focus, editor)) = self.focused_plain_auxiliary()
        {
            let target = resolved_file(
                Target {
                    project: self
                        .projects
                        .active_project()
                        .map(|project| project.plugin_scope),
                    focus: Some(focus),
                    ..Target::default()
                },
                editor.buffer(),
            )?;
            if *request != Target::default() && *request != target {
                return Err(Failure::unavailable("inactive_focus"));
            }
            return Ok(target);
        }
        if kind == TargetKind::File
            && (matches!(request.focus, Some(FocusTarget::FileConflict { .. }))
                || *request == Target::default() && self.file_changes.conflict.is_some())
        {
            // Dismissal still works if the document has changed. Applying bytes
            // separately validates the live file against the displayed snapshot.
            return self
                .disk_conflict_target()
                .filter(|target| *request == Target::default() || request == target)
                .ok_or_else(|| Failure::unavailable("stale_conflict"));
        }
        if kind == TargetKind::File
            && (matches!(request.focus, Some(FocusTarget::NativeDocument { .. }))
                || (*request == Target::default()
                    && self.native_overlay_focused()
                    && self.native_overlay().is_some()))
        {
            let mut document = self.native_file_target().ok_or_else(missing_document)?;
            let focus = document.focus.take();
            let mut resolved = self.resolve(kind, &document)?;
            resolved.focus = focus;
            if *request != Target::default() && *request != resolved {
                return Err(Failure::unavailable("stale_document"));
            }
            return Ok(resolved);
        }
        let project = match request.project {
            Some(scope) => self
                .projects
                .ordered()
                .find(|project| project.plugin_scope == scope),
            None => self.projects.active_project(),
        }
        .ok_or_else(|| Failure::unavailable("project_unavailable"))?;
        let mut target = request.clone();
        target.project = Some(project.plugin_scope);
        let has_document = request.buffer.is_some()
            || request.opening.is_some()
            || request.buffer_number.is_some()
            || request.revision.is_some()
            || request.save_generation.is_some()
            || request.selection.is_some();
        if kind == TargetKind::Focused || request.focus.is_some() {
            let focus = match project.focus {
                Focus::Editor => FocusTarget::Editor,
                Focus::Manager => FocusTarget::Manager,
            };
            if self.modal_open()
                || self.native_overlay_focused()
                || self.hover_mode() == Some("input")
                || self.terminal_keys_active()
                || (focus == FocusTarget::Editor
                    && project.editor.markdown_view_mode() == Some(MarkdownViewMode::Preview))
                || self
                    .projects
                    .active_project()
                    .is_none_or(|p| p.plugin_scope != project.plugin_scope)
                || request.focus.is_some_and(|expected| expected != focus)
            {
                return Err(Failure::unavailable("inactive_focus"));
            }
            target.focus = Some(focus);
            if focus == FocusTarget::Manager {
                if project.manager.is_none() || has_document || target.pane.is_some() {
                    return Err(Failure::unavailable("inactive_focus"));
                }
                if kind == TargetKind::Focused {
                    return Ok(target);
                }
            }
        }
        if kind == TargetKind::Project && target.pane.is_none() && !has_document {
            return Ok(target);
        }

        if kind == TargetKind::File
            && request.pane.is_none()
            && let Some(number) = request.buffer_number
            && let Some(doc) = project
                .detached_documents()
                .find(|d| d.buffer_number() == number)
            && let Some(buffer) = project.session_buffer(number)
            && doc.opening == buffer.vim.doc.opening
            && identifies(request, buffer)
        {
            return resolved_file(target, buffer);
        }
        let pane = if let Some(pane) = request.pane {
            pane
        } else if let Some(opening) = request.opening {
            project
                .document_owner(opening)
                .ok_or_else(missing_document)?
                .0
        } else if request.buffer.is_some() || request.buffer_number.is_some() {
            let owners = || {
                project.editors().filter_map(|(id, editor)| {
                    editor
                        .buffers()
                        .iter()
                        .any(|b| identifies(request, b))
                        .then_some(id)
                })
            };
            let mut candidates = owners();
            let first = candidates.next().ok_or_else(missing_document)?;
            if candidates.next().is_some() {
                return Err(Failure::unavailable("ambiguous_document"));
            }
            first
        } else {
            project.active_editor_id()
        };
        let editor = project
            .editor_by_id(pane)
            .ok_or_else(|| Failure::unavailable("pane_unavailable"))?;
        target.pane = Some(pane);
        if !matches!(
            kind,
            TargetKind::Document | TargetKind::Focused | TargetKind::File
        ) && !has_document
        {
            return Ok(target);
        }

        let buffer = if request.buffer.is_some()
            || request.opening.is_some()
            || request.buffer_number.is_some()
        {
            editor
                .buffers()
                .iter()
                .find(|b| identifies(request, b))
                .ok_or_else(missing_document)?
        } else {
            editor.buffer()
        };
        if kind == TargetKind::Focused
            && (pane != project.active_editor_id() || buffer.id != editor.buffer().id)
        {
            return Err(Failure::unavailable("inactive_focus"));
        }
        resolved_file(target, buffer)
    }
}

fn resolved_file(mut target: Target, buffer: &Buffer) -> CommandResult<Target> {
    let doc = &buffer.vim.doc;
    if !doc.is_current_snapshot()
        || target.revision.is_some_and(|r| r != doc.revision)
        || target
            .save_generation
            .is_some_and(|g| g != doc.save_generation())
    {
        return Err(Failure::unavailable("stale_document"));
    }
    target.buffer = Some(buffer.id);
    target.buffer_number = Some(doc.buffer_number());
    target.opening = Some(doc.opening);
    target.revision = Some(doc.revision);
    target.save_generation = Some(doc.save_generation());
    let selection = target.selection.get_or_insert_with(|| selection(buffer));
    if !valid_selection(selection, &doc.text) {
        return Err(Failure::unavailable("invalid_selection"));
    }
    Ok(target)
}

fn missing_document() -> Failure {
    Failure::unavailable("document_unavailable")
}

fn identifies(target: &Target, buffer: &Buffer) -> bool {
    target.buffer.is_none_or(|id| id == buffer.id)
        && target
            .opening
            .is_none_or(|opening| opening == buffer.vim.doc.opening)
        && target
            .buffer_number
            .is_none_or(|number| number == buffer.vim.doc.buffer_number())
}

fn selection(buffer: &Buffer) -> Selection {
    let vim = &buffer.vim;
    let cursor = vim.doc.cursor;
    if vim.selection_mode() == Some(Mode::VisualBlock) {
        Selection::Block {
            cursor,
            anchor: vim.anchor,
        }
    } else if let Some(range) = vim.selection() {
        if vim.selection_mode() == Some(Mode::VisualLine) {
            Selection::Lines { cursor, range }
        } else {
            Selection::Text { cursor, range }
        }
    } else {
        Selection::Caret(cursor)
    }
}

fn valid_selection(selection: &Selection, text: &str) -> bool {
    match selection {
        Selection::Caret(cursor) => text.is_char_boundary(*cursor),
        Selection::Text { cursor, range } | Selection::Lines { cursor, range } => {
            text.is_char_boundary(*cursor) && text.get(range.clone()).is_some()
        }
        Selection::Block { cursor, anchor } => {
            text.is_char_boundary(*cursor) && text.is_char_boundary(*anchor)
        }
    }
}
