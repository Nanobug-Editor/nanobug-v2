//! Apply editor actions to retained buffers, files and the native window.

use crate::grid::windows::editor::EditResult;
use crate::ui::theme::{AppearanceChange, GridFont};

use super::{
    Workspace,
    layout::{Focus, ShellWindow},
};
use anyhow::Context as _;
use gpui::{ClipboardItem, Context, Window};
use nanobug::{
    i18n,
    vim::{Action, Register, Vim},
};
use std::path::{Path, PathBuf};

impl Workspace {
    /// Open `path` in the current project or in its own standalone tab.
    pub(super) fn open_file_from_workspace(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_text_input(window, cx);
        let path = path.canonicalize().unwrap_or(path);
        if !self.allow_file_open(&path) {
            return;
        }
        if !self
            .projects
            .active_project()
            .is_some_and(|project| project.split_count() > 1)
            && (!self.projects.manager_available() || self.projects.file_index(&path).is_some())
        {
            if let Err(error) = self.open_standalone_file(path, window, cx) {
                self.set_status(format!("{error:#}"));
            }
            return;
        }
        let project = self.projects.active_mut();
        if let Err(error) =
            project.open_editor_file(path, self.scroll_epoch.elapsed().as_secs_f64())
        {
            project.status = format!("{error:#}");
            return;
        }
        self.last_cursor_space = None;
        project.focus_pane(Focus::Editor);
        if project.hidden_pane == Some(Focus::Editor) {
            project.hidden_pane = None;
        }
        project.status.clear();
        // Explorer opens via Enter and double-click only repaint the affected panes.
        // Drain the newly attached baseline now, even if the user never presses another key.
        self.sync_file_history(window, cx);
    }

    /// Follow a validated file destination inside the Vim window that initiated the jump.
    pub(super) fn jump_to_file(
        &mut self,
        path: &Path,
        require_file: bool,
        resolve: impl FnOnce(&nanobug::document::Document) -> Option<usize>,
    ) -> anyhow::Result<bool> {
        if !self.allow_file_open(path) {
            return Ok(false);
        }
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let visited = self
            .projects
            .active_mut()
            .jump_file(path, require_file, now, resolve)?;
        if visited {
            self.finish_file_jump();
        }
        Ok(visited)
    }

    /// Reveal and focus the pane containing the new cursor position.
    pub(super) fn finish_file_jump(&mut self) {
        self.last_cursor_space = None;
        let project = self.projects.active_mut();
        project.focus_pane(Focus::Editor);
        if project.hidden_pane == Some(Focus::Editor) {
            project.hidden_pane = None;
        }
        project.status.clear();
    }

    /// Execute modal `action` in `window` through `cx`, preserving buffers on I/O errors.
    pub(super) fn action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if action != Action::None {
            self.flush_pending_text(window, cx);
        }
        let scope = self.begin_noswapfile_dispatch();
        self.apply_noswapfile_to_loaded();
        let removes_drafts = matches!(action, Action::Files(_) | Action::BufferLifecycle(_));
        self.dispatch_action(action, window, cx);
        self.apply_noswapfile_to_loaded();
        if scope {
            self.noswapfile_buffers = None;
        }
        if removes_drafts {
            self.prune_resolved_drafts();
        }
    }

    /// Route an editor action inside the active Ex modifier context.
    fn dispatch_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        use serde_json::json;
        match action {
            Action::None => {}
            Action::Sign(command) => self.sign_action(command, window, cx),
            Action::Recovery(command) => self.ex_recovery(command, window, cx),
            Action::Filetype(command) => {
                self.vim_destination("language.filetype", json!({"operation": command}), window, cx)
            }
            Action::LanguageServer { command, target } => {
                let mut args=json!({"operation":command});
                if let Some(name)=target { args["name"]=json!(name); }
                self.vim_destination("language.server", args, window, cx)
            }
            Action::LineEdit(edit) => self.run_line_command(edit, window, cx),
            Action::CommandWindow(prompt) => self.vim_destination(
                "command_history.open", json!({"prompt": prompt}), window, cx,
            ),
            Action::VimMenu { path } => self.popup_vim_menu(path, window, cx),
            Action::Help(topic) => self.vim_destination("vim.help",json!({"topic":topic}), window,cx),
            Action::HelpTags {
                directory,
                list_self,
            } => {
                let args = if directory == "ALL" {
                    json!({"all":true,"list_self":list_self})
                } else {
                    json!({"directory":directory,"list_self":list_self})
                };
                self.vim_destination("vim.help.index",args,window,cx);
            }
            Action::CheckHealth(components) => self.vim_destination("vim.health",json!({"components":components}),window,cx),
            Action::QuitWithCode(code) => {
                self.exit_from_ex("app.quit", serde_json::json!({"force":true,"code":code}),window,cx)
            }
            Action::Runtime {
                patterns,
                all_matches,
            } => self.vim_destination("vim.runtime", json!({"patterns": patterns,"all":all_matches}), window, cx),
            Action::Restart { close, command } => self.restart_from_ex(&close, command, window, cx),
            Action::VimInfo { write, force, path } => {
                let mut args = json!({"force":force});
                if let Some(path) = path {
                    args["path"] = path.into();
                }
                self.vim_destination(if write { "vim.info.write" } else { "vim.info.read" }, args, window, cx);
            }
            Action::TerminalOpen(command) => self.ex_terminal(command, window, cx),
            Action::Sleep(seconds) => self.sleep_editor(seconds, window, cx),
            Action::AlternateBuffer(id) => self.vim_window_action("buffer.switch_alternate",id.map_or(json!({}),|id|json!({"buffer":id})),window,cx),
            Action::Open(name) => self.vim_destination(
                "file.open", json!({"path":name,"mode":"name"}), window, cx,
            ),
            Action::OpenFile(name, position) => self.jump_file_operand(name,position,window,cx),
            Action::OpenFileMark { name, linewise, .. } => self.vim_destination(
                "vim.jump.file_mark", json!({"name":name, "linewise":linewise}), window, cx,
            ),
            Action::JumpHistory { forward, count } => self.vim_destination(
                "vim.jump.history", json!({"forward":forward, "count":count}), window, cx,
            ),
            Action::ShowListing(list) => self.ex_output_listing(&list, window, cx),
            Action::ShowStyledListing(output) => self.ex_styled_output_listing(output, window, cx),
            Action::RedirectFile { path, mode } => {
                let mode = match mode {
                    nanobug::vim::RedirectMode::Create => "create",
                    nanobug::vim::RedirectMode::Replace => "replace",
                    nanobug::vim::RedirectMode::Append => "append",
                };
                self.vim_destination("vim.redirect.file", json!({"path":path,"mode":mode}), window, cx);
            }
            Action::RedirectClipboard { append } => self.vim_destination(
                "vim.redirect.clipboard", json!({"append":append}), window, cx,
            ),
            Action::EditableListing(list) => self.open_vim_listing(list, window, cx),
            Action::IncludeSplit {
                path,
                row,
                column,
                preview,
            } => {
                let mut args = json!({"row":row,"column":column});
                if let Some(path) = path {
                    let Some(path) = path.to_str() else {
                        self.set_vim_result(nanobug::commands::Execution::failure(
                            nanobug::commands::Failure::failed("invalid_path"),
                        ));
                        return;
                    };
                    args["path"] = json!(path);
                }
                let id = if preview { "preview.open_location" } else { "workspace.open_location" };
                self.vim_destination(id, args, window, cx);
            }
            Action::Files(command) => self.file_ex_command(command, window, cx),
            Action::BufferLifecycle(command) => self.buffer_lifecycle(command, window, cx),
            Action::SessionExport(command) => self.session_export_ex(command, window, cx),
            Action::WindowModified { modifiers, command } => {
                self.execute_window_modified(modifiers, &command, window, cx)
            }
            Action::ExState { modifiers, action } => {
                let merged = self.active_ex_window_modifiers.overlay(modifiers);
                self.with_ex_window_modifiers(merged, |workspace| {
                    workspace.action(*action, window, cx)
                });
            }
            Action::MessageModified { modifier, command } => {
                self.execute_message_modified(modifier, &command, window, cx)
            }
            Action::UndoFile { path, write, force } => {
                if write {
                    self.vim_destination("vim.undo_file.write", json!({"path":path,"force":force}), window, cx);
                } else {
                    self.vim_destination("vim.undo_file.read", json!({"path":path}), window, cx);
                }
            }
            Action::WindowExtras(command) => self.window_extras(command, window, cx),
            Action::Shell(command) => self.ex_shell(command, window, cx),
            Action::RegisterEx(text) => self.execute_ex_input(&text, "@", 1, false, window, cx),
            Action::ExPipeline(text) => self.execute_ex_input(&text, ":", 1, false, window, cx),
            Action::UserEx {
                text,
                source,
                source_line,
            } => self.execute_user_ex(&text, source.as_deref(), source_line, window, cx),
            Action::Autocmd {
                event,
                pattern,
                all,
                group,
            } => self.execute_explicit_autocmd(
                &event,
                pattern.as_deref(),
                group.as_deref(),
                all,
                window,
                cx,
            ),
            Action::NoAutocmd(command) => self.execute_no_autocmd(&command, window, cx),
            Action::ClipboardEx => self.vim_destination("vim.execute_clipboard", json!({}), window, cx),
            Action::DeleteNumberedMarks(slots) => self.vim_destination("vim.marks.clear",json!({"slots":slots}),window,cx),
            Action::FinishSource => self.set_status(i18n::text("ex.finish_outside_source").into()),
            Action::ListScripts => self.vim_destination("vim.scripts.list",json!({}),window,cx),
            Action::EditSourcedScript { address, path } => {
                let mut args=json!({});
                if let Some(address)=address { args["address"]=address.into(); }
                if let Some(path)=path {args["path"]=path.into();}
                self.vim_destination("vim.scripts.open",args,window,cx);
            }
            Action::OpenExternal(target) => self.vim_destination(
                "system.open_external", json!({"target":target}), window, cx,
            ),
            Action::TabNavigate(direction, count) => {
                let mut args=json!({"direction":match direction{1=>"next",-1=>"previous",_=>"last_used"}});
                if let Some(n)=count {args["count"]=n.into();}
                self.vim_window_action("tabpage.navigate",args,window,cx);
            }
            Action::TabEndpoint(last) => self.vim_window_action("tabpage.navigate",json!({"direction":if last{"last"}else{"first"}}),window,cx),
            Action::ListTabs => self.vim_window_action("tabpage.list",json!({}),window,cx),
            Action::TabMove(address) => self.move_ex_tabpage(&address, window, cx),
            Action::TabNew(file) => self.vim_window_action("tabpage.new",file.map_or(json!({}),|path|json!({"path":path})),window,cx),
            Action::TabClose => self.vim_window_action("tabpage.close",json!({}),window,cx),
            Action::TabOnly => self.vim_window_action("tabpage.only",json!({}),window,cx),
            Action::Only => self.vim_window_action("workspace.only",json!({"target":"splits"}),window,cx),
            Action::EmptyBuffer => self.vim_destination("buffer.new", json!({}), window, cx),
            Action::EmptySplit(stacked) => self.vim_window_action(super::window_keys::split_id(stacked),json!({"source":"empty","first":false}),window,cx),
            Action::Split { stacked, file } => self.open_editor_split(stacked, file, window, cx),
            Action::Arguments {
                command,
                count,
                arguments,
            } => {
                self.argument_list_command(command, count, arguments, window, cx);
            }
            Action::PreviewOpen(path) => self.open_vim_preview(path, window, cx),
            Action::PreviewClose => self.vim_window_action("preview.close",json!({}),window,cx),
            Action::BracketBuffer {
                forward,
                edge,
                count,
            } => {
                let direction = match (forward, edge) {
                    (true, true) => "last",
                    (false, true) => "first",
                    (true, false) => "next",
                    (false, false) => "previous",
                };
                let mut args = json!({"list":"pane","direction":direction});
                if let Some(count) = count {
                    args["count"] = count.into();
                }
                let result = self.execute_command("buffer.navigate", args, self.vim_call(), window, cx);
                self.follow_ex_command(result, window, cx);
            }
            Action::BracketDiagnostic {
                forward,
                edge,
                count,
                severity,
            } => {
                let direction=match (forward,edge) {
                    (true,true)=>"last",
                    (false,true)=>"first",
                    (true,false)=>"next",
                    (false,false)=>"previous",
                };
                let mut args=serde_json::json!({"direction":direction,"count":count});
                if let Some(severity)=severity {args["severity"]=serde_json::json!(severity);}
                self.vim_destination("diagnostics.navigate",args,window,cx);
            }
            Action::Save(name) => {
                let save=self.write_ex_buffer(name.as_deref(), name.is_some(), false, false, window, cx);
                self.follow_ex_write(save,None,window,cx);
            }
            Action::WriteFile { name, force, close } => {
                let save=self.write_ex_buffer(name.as_deref(), false, force, close, window, cx);
                self.follow_ex_write(save,None,window,cx);
            }
            Action::SaveAs { path, force } => {
                let save=self.write_ex_buffer(Some(&path), true, force, false, window, cx);
                self.follow_ex_write(save,None,window,cx);
            }
            Action::ReadFile { after, path } => {
                self.vim_destination("file.read",serde_json::json!({"after":after,"path":path}),window,cx);
            }
            Action::WriteAll => {
                let save=self.write_ex_buffers(false, false, window, cx);
                self.follow_ex_write(save,None,window,cx);
            }
            Action::WriteQuitAll => {
                let save=self.write_ex_buffers(true, true, window, cx);
                self.follow_ex_write(save,None,window,cx);
            }
            Action::SaveClose => {
                let save=self.write_ex_buffer(None, false, false, true, window, cx);
                self.follow_ex_write(save,None,window,cx);
            }
            Action::SaveVimConfig => self.vim_destination("vim.config.save", json!({}), window, cx),
            Action::ListBuffers => self.vim_destination("buffer.list", json!({}), window, cx),
            Action::SelectBuffer(selector) => self.vim_destination("buffer.navigate",serde_json::json!({"selector":selector}),window,cx),
            Action::NavigateBuffer {
                direction,
                count,
                edge,
            } => self.vim_destination("buffer.navigate",serde_json::json!({"direction":match (direction<0,edge) {
                (true,true)=>"first",(true,false)=>"previous",(false,true)=>"last",(false,false)=>"next"
            },"count":count}),window,cx),
            Action::DeleteBuffer { selector, force } => {
                self.delete_ex_buffer(&selector, force, window, cx)
            }
            Action::WindowCommand { keys, count } => {
                self.ex_window_command(&keys, count, window, cx)
            }
            Action::Source { file, lines } => self.source_vim_script(file, lines, window, cx),
            Action::RunBatch {
                scope,
                range,
                commands,
            } => self.run_ex_batch(scope, &range, &commands, window, cx),
            Action::UndoBatch => self.undo_ex_batch(window, cx),
            Action::Format(selection) => self.vim_destination("language.format",
                selection.map_or_else(||json!({}), |range| json!({"start":range.start,"end":range.end})),
                window, cx),
            Action::LanguageProfile { command, buffer_only, name } => {
                self.vim_destination("language.profile",json!({"command":command,"name":name,"buffer_only":buffer_only}),window,cx);
            }
            Action::CancelFormat => self.vim_destination("language.cancel_format",json!({}),window,cx),
            Action::UndoPlugin => self.undo_plugin_edits(window, cx),
            Action::PluginComplete => {
                self.vim_destination("completion.request", json!({}), window, cx)
            }
            Action::SyntaxSelection => self.request_syntax_selection(false, window, cx),
            Action::InsertCandidates {
                start,
                values,
                reverse,
            } => {
                self.show_insert_candidates(start, values, reverse, cx);
            }
            Action::PluginDiagnose => {
                self.vim_destination("diagnostics.request", json!({}), window, cx)
            }
            Action::Quickfix { location, command } => {
                self.quickfix_action(location, command, window, cx)
            }
            Action::FilterList { location, filter } => {
                let (pattern,inverted)=filter.arguments();
                self.vim_destination("results.filter",serde_json::json!({"location":location,"pattern":pattern,"inverted":inverted}),window,cx)
            }
            Action::ExportDiagnostics(export) => {
                let mut args=serde_json::json!({"location":export.location,"open":export.open});
                if let Some(severity)=export.severity {args["severity"]=serde_json::json!(severity);}
                if let Some(title)=export.title {args["title"]=title.into();}
                self.vim_destination("diagnostics.export",args,window,cx)
            }
            Action::PluginDefinition => {
                self.vim_destination("language.definition", json!({}), window, cx)
            }
            Action::PluginHover => self.vim_destination("language.hover", json!({}), window, cx),
            Action::PluginOutline => self.vim_destination("language.outline",serde_json::json!({}),window,cx),
            Action::PluginFold => self.vim_destination("language.fold",serde_json::json!({}),window,cx),
            Action::PluginCommand(id) => {
                let call = self.vim_call();
                let execution = self.plugin_command_by_id(&id, call, window, cx);
                if self.vim_dispatch.is_some() {
                    self.follow_ex_command(execution, window, cx);
                } else {
                    self.track_plugin_action(execution, window, cx);
                }
            }
            Action::ManageProjectTrust => self.vim_destination("trust.manage", json!({}), window, cx),
            Action::Appearance(option, value) => self.vim_destination(
                "ui.set_appearance", json!({"option":option, "value":value}), window, cx,
            ),
            Action::Close(force) => self.close_ex_window(force, true, window, cx),
            Action::CloseWindow(force) => self.close_ex_window(force, false, window, cx),
            Action::QuitAll(force) => self.quit_ex(force, window, cx),
            Action::Filter { range, command } => {
                self.ex_filter(range, command, window, cx)
            }
        }
    }

    /// Resolve a name from under the caret relative to the buffer and then the Ex directory.
    pub(super) fn vim_file_path(&self, name: &str) -> PathBuf {
        let project = self.projects.active();
        if let Some(parent) = project
            .editor
            .vim()
            .doc
            .path
            .as_deref()
            .and_then(std::path::Path::parent)
        {
            let path = parent.join(name);
            if path.exists() {
                return path;
            }
        }
        self.ex_current_dir().join(name)
    }

    /// Switch editor tabpages, or top-level tabs from a standalone editor with only one page.
    /// `direction` and the optional one-based `count` follow the Vim tab commands.
    pub(super) fn navigate_vim_tab(
        &mut self,
        direction: i32,
        count: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(project) = self.projects.active_project()
            && (project.manager.is_some() || project.page_count() > 1)
        {
            if let Some(index) = tab_destination(
                project.active_page(),
                project.page_count(),
                project.previous_page(),
                direction,
                count,
            ) {
                self.select_editor_page(index, window, cx);
            }
            return;
        }
        let total = self.projects.len();
        let selected = self.projects.selected;
        let index = tab_destination(
            selected,
            total,
            self.projects.previous_tab_index(),
            direction,
            count,
        );
        if let Some(index) = index {
            self.activate_project_tab(index, window, cx);
        }
    }

    /// Restore editor page `index` and repaint its saved layout in `window`.
    pub(super) fn select_editor_page(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal_open()
            || self.projects.active_project().is_none_or(|project| {
                index == project.active_page() || index >= project.page_count()
            })
        {
            return;
        }
        self.finish_editor_input(window, cx);
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        if let Some(project) = self.projects.active_project_mut()
            && project.select_page(index, now)
        {
            project.status.clear();
            self.reset_tab_view(window, cx);
            self.sync(window, cx);
        }
    }

    /// Finish transient editor input before changing its page or displayed buffer.
    pub(super) fn finish_editor_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let edit = self.projects.active_mut().editor.finish_buffer_input();
        self.apply_edit(edit, window, cx);
    }

    /// Persist one validated setting before publishing it to the current window.
    pub(super) fn change_appearance(
        &mut self,
        option: &str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> nanobug::commands::CommandResult<()> {
        use nanobug::commands::Failure;
        let Some(change) = AppearanceChange::from_command(option, value) else {
            self.set_status(i18n::text("editor.appearance_usage").into());
            return Err(Failure::failed("invalid_parameter").field("value"));
        };
        if matches!(change, AppearanceChange::Font(GridFont::MapleMono))
            && let Err(error) = GridFont::ensure_maple(self.glyphs.as_ref())
        {
            self.set_status(i18n::format(
                "editor.appearance_font_error",
                &[("error", &error)],
            ));
            return Err(Failure::failed("font_unavailable"));
        }
        let save = self
            .appearance_settings_path
            .as_deref()
            .context("Editor settings path is unavailable")
            .and_then(|path| change.save(path));
        if let Err(error) = save {
            self.set_status(i18n::format(
                "editor.appearance_save_failed",
                &[("error", &format_args!("{error:#}"))],
            ));
            return Err(Failure::failed("appearance_write_failed"));
        }
        let mut next = self.appearance;
        change.apply(&mut next);
        self.apply_appearance(next, window, cx);
        Ok(())
    }

    /// Apply editor `input`, then coordinate its effects through `window` and `cx`.
    pub(super) fn run_vim(
        &mut self,
        input: impl FnOnce(&mut Vim, &mut Register) -> Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit = self.projects.active_mut().editor.edit(input);
        self.apply_edit(edit, window, cx);
    }

    /// Reconcile `edit` with transfer history, then dispatch through `window` and `cx`.
    pub(super) fn apply_edit(
        &mut self,
        edit: EditResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(text) = self.input_mappings.take_redirected_clipboard() {
            if self.vim_call().permits("clipboard.write") {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            } else {
                self.set_vim_result(nanobug::commands::Execution::failure(
                    nanobug::commands::Failure::denied("permission_denied"),
                ));
            }
        }
        if let Some(path) = edit.changed_path {
            self.invalidate_transfer_history(&path);
        }
        for change in edit.spelling {
            if !self.commit_spelling(change, window, cx) {
                return;
            }
        }
        self.action(edit.action, window, cx);
    }

    pub(super) fn invalidate_transfer_history(&mut self, path: &Path) {
        for manager in self
            .projects
            .iter_mut()
            .filter_map(|project| project.manager.as_mut())
        {
            manager.invalidate_history(path);
        }
    }

    /// Close `target` in `window` through `cx`, resolving dirty buffers in its closing scope.
    pub(super) fn close_grid_window(
        &mut self,
        target: ShellWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_registered_prefix(cx);
        if let Some(manager) = self
            .projects
            .active_project_mut()
            .and_then(|project| project.manager.as_mut())
        {
            manager.clear_count();
            manager.clear_click();
        }
        // Require a fresh hover before exposing the close button on an expanded pane.
        self.hovered_controls = None;
        match target {
            ShellWindow::ShortcutHelp => self.help.close(),
            ShellWindow::FilePicker => {
                if !self.picker_operation_pending() {
                    self.finish_file_picker(None, window, cx);
                }
            }
            ShellWindow::Pane(pane) => self.run_user_command(
                "workspace.close_window",
                serde_json::json!({"target":if pane==Focus::Editor{"editor"}else{"explorer"}}),
                nanobug::commands::Call::user(nanobug::commands::Source::Pointer),
                window,
                cx,
            ),
        }
    }

    /// Hide `pane` after any close confirmation and focus the other pane.
    pub(super) fn hide_pane(&mut self, pane: Focus, window: &Window, cx: &mut Context<Self>) {
        let project = self.projects.active_mut();
        if pane == Focus::Editor {
            let editor = &mut project.editor;
            editor.cancel_pending();
            editor.composition_mut().clear();
        }
        project.hidden_pane = Some(pane);
        project.focus_pane(pane.other());
        let split = (project.stacked, project.editor_first);
        let hints = self.command_hints();
        let (label, key) = match pane {
            Focus::Manager => (
                "workspace.manager_closed",
                hints
                    .primary("explorer.toggle")
                    .or_else(|| hints.primary("explorer.focus"))
                    .or_else(|| {
                        hints.primary_for(
                            "workspace.focus",
                            &serde_json::json!({"direction":"explorer"}),
                        )
                    }),
            ),
            Focus::Editor => {
                let direction = match split {
                    (true, true) => "up",
                    (true, false) => "down",
                    (false, true) => "left",
                    (false, false) => "right",
                };
                let key = ["editor", direction].into_iter().find_map(|direction| {
                    hints.primary_for(
                        "workspace.focus",
                        &serde_json::json!({"direction":direction}),
                    )
                });
                ("workspace.editor_closed", key)
            }
        };
        let mut message = i18n::text(label).to_owned();
        if let Some(key) = key {
            message.push_str(&i18n::format("workspace.reopen_hint", &[("key", &key)]));
        }
        self.show_notice(crate::grid::render::MessageLevel::Info, message, window, cx);
    }
}

/// Resolve a one-based absolute tab count or a wrapping relative movement.
fn tab_destination(
    selected: usize,
    total: usize,
    previous: Option<usize>,
    direction: i32,
    count: Option<usize>,
) -> Option<usize> {
    match (direction, count) {
        (0, _) => previous,
        (1, Some(count)) if count > total => None,
        (1, Some(count)) => Some(count.saturating_sub(1)),
        (1, None) => Some((selected + 1) % total),
        _ => Some(
            (selected + total - count.unwrap_or(direction.unsigned_abs() as usize) % total) % total,
        ),
    }
}
