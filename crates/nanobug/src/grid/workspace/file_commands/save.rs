//! One validated file write. Saving a copy must not rebind a buffer or clear its draft.
use super::{SAVE, Workspace};
use crate::grid::render::MessageLevel;
use crate::grid::windows::editor::Buffer;
use crate::grid::workspace::projects::WorkspaceTabs;
use gpui::{Context, Window};
use nanobug::{
    commands::{
        Call, CommandResult, Completion, Execution, Failure, Host, Invocation, Origin, Status,
        Target, TargetKind, Ui,
    },
    i18n,
    vim::ScriptEvent,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::grid::workspace) enum SaveMode {
    /// Vim :write adopts the first filename but writes a copy of a named document.
    #[default]
    Write,
    As,
    Copy,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::grid::workspace) enum SaveScope {
    #[default]
    Document,
    Project,
    All,
    Repository,
}

#[derive(Default, Serialize, Deserialize)]
pub(in crate::grid::workspace) struct SaveArgs {
    pub mode: SaveMode,
    pub scope: SaveScope,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    pub force: bool,
    pub close: bool,
}

#[derive(Deserialize)]
pub(super) struct Destination {
    path: PathBuf,
    copy: bool,
}

impl Destination {
    pub(super) fn args(&self) -> SaveArgs {
        SaveArgs {
            mode: if self.copy {
                SaveMode::Copy
            } else {
                SaveMode::As
            },
            path: Some(self.path.clone()),
            ..Default::default()
        }
    }
}

impl WorkspaceTabs {
    fn file_buffer(&self, target: &Target) -> Option<&Buffer> {
        let project = self
            .ordered()
            .find(|p| Some(p.plugin_scope) == target.project)?;
        if target.pane.is_none() {
            return project.session_buffer(target.buffer_number?).filter(|b| {
                Some(b.vim.doc.opening) == target.opening && Some(b.id) == target.buffer
            });
        }
        let editor = project.editor_by_id(target.pane?)?;
        editor.buffers().get(editor.buffer_index(target.buffer?)?)
    }
}
impl Workspace {
    pub(in crate::grid::workspace) fn file_buffer(&self, target: &Target) -> Option<&Buffer> {
        self.projects.file_buffer(target)
    }

    pub(in crate::grid::workspace) fn current_file(&self, target: &Target) -> bool {
        self.projects.active_project().is_some_and(|p| {
            Some(p.plugin_scope) == target.project
                && Some(p.active_editor_id()) == target.pane
                && Some(p.editor.buffer().id) == target.buffer
                && Some(p.editor.vim().doc.opening) == target.opening
        })
    }

    pub(in crate::grid::workspace) fn write_ex_buffer(
        &mut self,
        name: Option<&str>,
        rename: bool,
        force: bool,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let args = match self.ex_save_args(name, rename, force, close) {
            Ok(args) => args,
            Err(error) => return Execution::failure(error),
        };
        self.invoke_command(SAVE, args, self.command_line_call(SAVE.id), window, cx)
    }

    pub(super) fn ex_save_args(
        &mut self,
        name: Option<&str>,
        rename: bool,
        force: bool,
        close: bool,
    ) -> CommandResult<SaveArgs> {
        let path = match name {
            Some(name) => match self.file_operand(name) {
                Some(path) => Some(path),
                None => {
                    self.set_status(i18n::format(
                        "editor.invalid_ex_argument",
                        &[("argument", &name)],
                    ));
                    return Err(Failure::failed("invalid_path"));
                }
            },
            None => None,
        };
        Ok(SaveArgs {
            scope: SaveScope::Document,
            mode: if rename {
                SaveMode::As
            } else {
                SaveMode::Write
            },
            force: force || (path.is_some() && self.input_mappings.options().writeany),
            close,
            path,
        })
    }
}

fn guest(call: &Call) -> bool {
    call.chain()
        .any(|origin| matches!(origin, Origin::Plugin(_)))
}

fn close_request(call: &Call, scope: SaveScope) -> (&'static str, serde_json::Value, Call) {
    if scope == SaveScope::All {
        (
            "app.quit",
            serde_json::json!({}),
            call.sequence_step(TargetKind::Global),
        )
    } else {
        (
            "workspace.close_window",
            serde_json::json!({"target":"ex", "quit":true}),
            call.sequence_step(TargetKind::Project),
        )
    }
}

pub(super) fn available(
    ws: &Workspace,
    invocation: &Invocation,
    args: &SaveArgs,
) -> CommandResult<()> {
    let target = &invocation.target;
    if ws.file_changes.conflict.is_some() && invocation.call.interactive() {
        return Err(Failure::unavailable("file_conflict"));
    }
    if args.scope == SaveScope::Repository
        || invocation
            .call
            .chain()
            .any(|origin| matches!(origin, Origin::Background))
    {
        if !matches!(args.scope, SaveScope::Repository | SaveScope::Document)
            || args.mode != SaveMode::Write
            || args.path.is_some()
            || args.close
            || args.force
        {
            return Err(Failure::denied("repository_save_denied"));
        }
        ws.authorized_repository(&invocation.call)?;
    }
    if guest(&invocation.call)
        && (args.scope != SaveScope::Document
            || args.mode != SaveMode::Write
            || args.path.is_some()
            || args.force
            || args.close
            || !ws.guest_save_authorized(invocation))
    {
        return Err(Failure::denied("permission_denied"));
    }
    if matches!(
        target.focus,
        Some(nanobug::commands::FocusTarget::NativeDocument { .. })
    ) && (args.scope != SaveScope::Document || args.path.is_some() || args.force || args.close)
    {
        return Err(Failure::unavailable("bound_document_only"));
    }
    if args.close {
        let (id, args, call) = close_request(&invocation.call, args.scope);
        ws.command_registry().available(id, &args, &call, ws)?;
    }
    if args.scope != SaveScope::Document {
        if args.path.is_some()
            || args.mode != SaveMode::Write
            || args.force
            || (args.close && args.scope != SaveScope::All)
        {
            return Err(Failure::failed("invalid_save_scope"));
        }
        return Ok(());
    }
    let buffer = ws
        .file_buffer(target)
        .ok_or_else(|| Failure::unavailable("document_unavailable"))?;
    if !buffer.supports_shared_view() || buffer.vim.doc.is_file_surface() {
        return Err(Failure::unavailable("read_only_preview"));
    }
    if args
        .path
        .as_ref()
        .is_some_and(|path| path.as_os_str().is_empty())
        || args.mode != SaveMode::Write && args.path.is_none()
    {
        return Err(Failure::failed("invalid_path"));
    }
    if args.close && (!ws.current_file(target) || args.mode == SaveMode::Copy) {
        return Err(Failure::unavailable("inactive_target"));
    }
    if args.path.is_none() {
        if buffer.vim.doc.path.is_none() {
            return Err(Failure::failed("missing_filename"));
        }
        if buffer.vim.file_read_only() && !args.force {
            return Err(Failure::failed("read_only_file"));
        }
    }
    if ws.saving.contains(&key(target)) {
        return Err(Failure::unavailable("save_in_progress"));
    }
    Ok(())
}

/// Retained across format work. All decisions refer to this version, never to later focus.
pub(in crate::grid::workspace) struct PendingSave {
    pub target: Target,
    pub path: Option<PathBuf>,
    /// A check already explained why the write can continue with a warning.
    pub check_warned: bool,
    original: Option<PathBuf>,
    force: bool,
    close: bool,
    copy: bool,
    different: bool,
    exact: bool,
    overwrite: Option<super::Overwrite>,
    scripts: bool,
    completion: Completion<()>,
}

impl PendingSave {
    /// Retain the original grants and cancellation token when handing work to a provider.
    pub(in crate::grid::workspace) fn invocation(&self) -> &Invocation {
        self.completion.invocation()
    }

    pub(in crate::grid::workspace) fn validate(&self, ws: &Workspace) -> CommandResult<()> {
        let invocation = self.invocation();
        invocation.revalidate(ws)?;
        if guest(&invocation.call) && !ws.guest_save_authorized(invocation) {
            return Err(Failure::denied("permission_denied"));
        }
        let buffer = ws
            .file_buffer(&self.target)
            .ok_or_else(|| Failure::unavailable("document_unavailable"))?;
        let doc = &buffer.vim.doc;
        ws.check_repository_document(invocation, doc.path.as_deref())?;
        if doc.path != self.original
            || !self.different && !self.force && buffer.vim.file_read_only()
        {
            return Err(Failure::unavailable("stale_document"));
        }
        if self.different
            && let Some(path) = &self.path
        {
            // Check before applying edits, then still use exclusive publication at write time.
            if !self.force && std::fs::symlink_metadata(path).is_ok() {
                return Err(Failure::failed("file_exists"));
            }
            let resolved = path.canonicalize().unwrap_or_else(|_| path.clone());
            if ws
                .projects
                .ordered()
                .any(|project| project.number_for_path(&resolved).is_some())
            {
                return Err(Failure::failed("path_open"));
            }
        }
        Ok(())
    }
}

fn key(target: &Target) -> (u64, u64) {
    (
        target.project.expect("file project"),
        target.buffer_number.expect("file number"),
    )
}

pub(super) fn save(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    args: SaveArgs,
) -> Execution<()> {
    if args.scope != SaveScope::Document {
        return super::batch::save(ws, ui, invocation, args);
    }
    let identity = key(&invocation.target);
    if !ws.saving.insert(identity) {
        return Execution::failure(Failure::unavailable("save_in_progress"));
    }
    match ws.prepare_save(invocation, args, ui.window, ui.cx) {
        Ok((execution, save)) => {
            ws.check_before_save(save, ui.window, ui.cx);
            execution
        }
        Err(failure) => {
            ws.saving.remove(&identity);
            let message = match failure.code.as_str() {
                "read_only_file" => Some("ex.read_only_file"),
                "file_exists" => Some("ex.file_exists"),
                _ => None,
            };
            if let Some(message) = message {
                let text = i18n::text(message).into();
                if invocation.is_command_line() && ws.current_file(&invocation.target) {
                    ws.set_status(text);
                } else {
                    ws.editor_failure(invocation, &failure, text, ui.window, ui.cx);
                }
            }
            Execution::failure(failure)
        }
    }
}

impl Workspace {
    fn check_repository_document(
        &self,
        invocation: &Invocation,
        path: Option<&std::path::Path>,
    ) -> CommandResult<()> {
        if matches!(invocation.call.origin(), Origin::Background) {
            let root = self.authorized_repository(&invocation.call)?;
            if !super::batch::in_repository(path, &root)? {
                return Err(Failure::denied("outside_repository"));
            }
        }
        Ok(())
    }

    fn write_event(
        &mut self,
        invocation: &Invocation,
        event: ScriptEvent,
        path: Option<&std::path::Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        // Delayed saves no longer have their initiating Vim frame on the stack.
        // Start callbacks on the exact version just produced by this write.
        let mut request = invocation.clone();
        if event == ScriptEvent::BufWritePost {
            invocation.record_document_write(self);
            request.target = self.resolve(
                TargetKind::File,
                &Target {
                    revision: None,
                    save_generation: None,
                    selection: None,
                    ..invocation.target.clone()
                },
            )?;
            request.call = request.call.with_initial_target(request.target.clone());
        }
        // The dialog owns input throughout. Lend the active editor to one synchronous
        // callback only; never let a replacement dialog inherit these decisions.
        let close = if self.saving_for_close(&request.call) {
            self.editor_close.take()
        } else {
            None
        };
        let mut ok = false;
        let result = self.dispatch_vim(&request, |ws| {
            ok = !ws.modal_open()
                && ws.script_write_event(event, path, window, cx)
                && !ws.modal_open()
                && ws.current_file(&request.target);
        });
        if close.is_some() && self.editor_close.is_none() {
            self.editor_close = close;
        }
        if result.status() == Status::Running {
            result.cancel();
            return Err(Failure::cancelled());
        }
        result.into_ready().expect("settled write event")?;
        ok.then_some(()).ok_or_else(|| {
            Failure::failed(if event == ScriptEvent::BufWritePre {
                "write_pre_failed"
            } else {
                "write_post_failed"
            })
        })
    }

    fn prepare_save(
        &mut self,
        invocation: &Invocation,
        args: SaveArgs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<(Execution<()>, PendingSave)> {
        let target = &invocation.target;
        let project = self
            .projects
            .ordered()
            .find(|p| Some(p.plugin_scope) == target.project)
            .unwrap();
        let buffer = self.file_buffer(target).unwrap();
        let original = buffer.vim.doc.path.clone();
        self.check_repository_document(invocation, original.as_deref())?;
        let path = args.path.as_ref().map(|path| project.root.join(path));
        let verified = path
            .as_ref()
            .map(|path| path.canonicalize().unwrap_or_else(|_| path.clone()));
        let different = verified.is_some() && verified != original;
        let copy = args.mode == SaveMode::Copy
            || (args.mode == SaveMode::Write && different && original.is_some());
        if copy && (!different || args.close) {
            return Err(Failure::failed("invalid_copy"));
        }
        if !different && !args.force && buffer.vim.file_read_only() {
            return Err(Failure::failed("read_only_file"));
        }
        if different
            && !args.force
            && path
                .as_ref()
                .is_some_and(|p| std::fs::symlink_metadata(p).is_ok())
        {
            return Err(Failure::failed("file_exists"));
        }
        let overwrite = path
            .as_ref()
            .or(original.as_ref())
            .filter(|_| args.force)
            .map(|p| super::Overwrite::capture(p.clone()))
            .transpose()?;
        // History must publish exactly the reviewed bytes, while retaining read-only
        // checks, plugin vetoes, the normal writer and all completion notifications.
        let exact = self.approved_history_write(invocation)?;
        let scripts = !exact
            && matches!(
                target.focus,
                None | Some(nanobug::commands::FocusTarget::Editor)
            )
            && self.current_file(target)
            && self.keymap.vim_enabled
            && (!self.modal_open() || self.saving_for_close(&invocation.call))
            && self.script_write_enabled()
            && invocation.call.interactive();
        if scripts {
            self.write_event(
                invocation,
                ScriptEvent::BufWritePre,
                verified.as_deref(),
                window,
                cx,
            )?;
        }
        // Guest callbacks arrive after dispatch. Only the validated save handler may
        // commit the user's physical prefix, before hooks or formatting see this file.
        let prefix = guest(&invocation.call) && self.pending_text_opening() == target.opening;
        if prefix {
            invocation.revalidate(self)?;
            if !self.pending_editor_text_is_current() {
                return Err(Failure::unavailable("inactive_focus"));
            }
            self.flush_pending_text(window, cx);
        }
        // Both synchronous edits may advance this opening, but cannot replace it
        // or perform an intervening write. Freeze the revision for the entire chain.
        let mut prepared = invocation.clone();
        if scripts || prefix {
            prepared.target = self.resolve(
                TargetKind::File,
                &Target {
                    revision: None,
                    selection: None,
                    ..target.clone()
                },
            )?;
            invocation.record_document_write(self);
            prepared.call = prepared.call.with_initial_target(prepared.target.clone());
        }
        let (execution, completion) = prepared.pending();
        Ok((
            execution,
            PendingSave {
                target: prepared.target,
                path,
                check_warned: false,
                original,
                force: args.force,
                close: args.close,
                copy,
                different,
                exact,
                overwrite,
                scripts,
                completion,
            },
        ))
    }

    /// Resume after preprocessing. Rejection of this phase cannot trigger a fallback write.
    pub(in crate::grid::workspace) fn resume_prepared_save(
        &mut self,
        save: PendingSave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match save.validate(self) {
            Ok(()) if save.exact => self.finish_save(save, Ok(None), window, cx),
            Ok(()) => self.format_before_save(save, window, cx),
            Err(error) => self.reject_prepared_save(save, error, window, cx),
        }
    }

    pub(in crate::grid::workspace) fn reject_prepared_save(
        &mut self,
        save: PendingSave,
        error: Failure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let identity = key(&save.target);
        self.saving.remove(&identity);
        let message = match error.code.as_str() {
            "file_exists" => Some("ex.file_exists"),
            "path_open" => Some("editor_close.path_open"),
            "stale_document" | "stale_target" => Some("ex.write_buffer_changed"),
            _ => None,
        };
        if let Some(message) = message {
            self.editor_failure(
                save.invocation(),
                &error,
                i18n::text(message).into(),
                window,
                cx,
            );
        }
        save.completion.finish(Err(error));
        self.sync(window, cx);
    }

    /// The formatter reports a candidate only. This is the single point where both an
    /// immediate save and a delayed save may edit the captured document and write it.
    pub(in crate::grid::workspace) fn finish_save(
        &mut self,
        save: PendingSave,
        formatting: Result<Option<String>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = save.validate(self) {
            self.reject_prepared_save(save, error, window, cx);
            return;
        }
        if save
            .overwrite
            .as_ref()
            .is_some_and(|guard| !guard.unchanged())
        {
            self.reject_prepared_save(save, Failure::unavailable("stale_path"), window, cx);
            return;
        }
        if save.exact && !matches!(self.approved_history_write(save.invocation()), Ok(true)) {
            self.reject_prepared_save(save, Failure::unavailable("stale_document"), window, cx);
            return;
        }
        let identity = key(&save.target);
        let PendingSave {
            target,
            path,
            check_warned,
            original: _,
            force,
            close,
            copy,
            different,
            exact: _,
            overwrite: _,
            scripts,
            completion,
        } = save;
        let write = |ws: &mut Self, invocation: &Invocation| {
            let doc = &ws
                .file_buffer(&target)
                .ok_or_else(|| Failure::unavailable("document_unavailable"))?
                .vim
                .doc;
            if let Ok(Some(updated)) = &formatting
                && doc.text != *updated
            {
                let project = ws.projects.project_by_scope_mut(identity.0).unwrap();
                if let Some(pane) = target.pane {
                    let editor = project.editor_by_id_mut(pane).unwrap();
                    let index = editor.buffer_index(target.buffer.unwrap()).unwrap();
                    editor.edit_buffer(index, |vim, _| {
                        nanobug::plugins::edits::apply(&mut vim.doc, updated);
                        nanobug::vim::Action::None
                    });
                } else {
                    let document = project.detached_document_mut(identity.1).unwrap();
                    nanobug::plugins::edits::apply(document, updated);
                }
            }
            let tabs_before_write = ws.projects.revision;
            let result = ws
                .projects
                .write_document(&target, path.clone(), copy, different, force);
            if let Err(error) = result {
                let failure = Failure::failed("write_failed");
                ws.editor_failure(invocation, &failure, format!("{error:#}"), window, cx);
                return Err(failure);
            }
            ws.record_close_write(&invocation.call, tabs_before_write);
            if guest(&invocation.call) {
                invocation.record_document_write(ws);
            }
            ws.prune_resolved_drafts();
            if scripts && ws.current_file(&target) {
                ws.write_event(
                    invocation,
                    ScriptEvent::BufWritePost,
                    path.as_deref(),
                    window,
                    cx,
                )?;
            }
            if let Err(error) = &formatting {
                // The existing fallback deliberately preserves the unformatted bytes on disk.
                // A containing :wqa, restart, macro or close must not mistake it for full success.
                ws.editor_notice(
                    identity,
                    MessageLevel::Warning,
                    i18n::format("plugin_feedback.format_saved", &[("error", &error)]),
                    window,
                    cx,
                );
                return Err(Failure::failed(super::UNFORMATTED));
            }
            if !invocation.is_command_line() && !check_warned {
                ws.editor_notice(
                    identity,
                    MessageLevel::Info,
                    i18n::text("workspace.saved").into(),
                    window,
                    cx,
                );
            }
            if close
                && (!ws.current_file(&target)
                    || ws.modal_open()
                    || ws.file_buffer(&target).is_none_or(|b| b.vim.doc.modified()))
            {
                return Err(Failure::unavailable("close_not_safe"));
            }
            Ok(())
        };
        if close {
            // Commit the write while it still owns the original snapshot. Only that
            // commit can advance the target for the close, without changing the caller.
            let mut parent = completion;
            parent.delegate_document();
            let (written, disk) = parent.invocation().pending();
            disk.commit(self, write);
            match written.into_ready().expect("synchronous disk commit") {
                Ok(()) => self.close_after_write(
                    parent.after_document_writes(),
                    SaveScope::Document,
                    window,
                    cx,
                ),
                Err(failure) => parent.finish(Err(failure)),
            }
        } else {
            completion.commit(self, write);
        }
        self.saving.remove(&identity);
        if !self.main_window_removing {
            self.sync(window, cx);
        }
    }

    pub(super) fn close_after_write(
        &mut self,
        done: Completion<()>,
        scope: SaveScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, args, call) = close_request(&done.invocation().call, scope);
        let close = self.execute_command(id, args, call, window, cx);
        if close.status() == Status::Running {
            cx.spawn(async move |_, _| done.finish(close.wait().await.map(drop)))
                .detach();
        } else {
            done.finish(close.into_ready().expect("settled close").map(drop));
        }
    }
}

impl WorkspaceTabs {
    /// Publish a captured file only if its exact opening and version still exist.
    pub(in crate::grid::workspace) fn write_document(
        &mut self,
        target: &Target,
        path: Option<PathBuf>,
        copy: bool,
        different: bool,
        force: bool,
    ) -> anyhow::Result<()> {
        let tab = self
            .indexed()
            .find_map(|(tab, p)| (Some(p.plugin_scope) == target.project).then_some(tab))
            .ok_or_else(|| anyhow::anyhow!(i18n::text("ex.write_buffer_changed")))?;
        let doc = &self
            .file_buffer(target)
            .ok_or_else(|| anyhow::anyhow!(i18n::text("ex.write_buffer_changed")))?
            .vim
            .doc;
        anyhow::ensure!(
            Some(doc.opening) == target.opening
                && Some(doc.buffer_number()) == target.buffer_number
                && Some(doc.save_generation()) == target.save_generation
                && doc.is_current_snapshot(),
            i18n::text("ex.write_buffer_changed")
        );
        if copy {
            let path = path.expect("copy destination checked");
            let resolved = path.canonicalize().unwrap_or_else(|_| path.clone());
            anyhow::ensure!(
                !self
                    .ordered()
                    .any(|p| p.number_for_path(&resolved).is_some()),
                i18n::text("editor_close.path_open")
            );
            self.file_buffer(target)
                .unwrap()
                .vim
                .doc
                .write_copy(&path, force)?;
            let path = path.canonicalize().unwrap_or(path);
            for manager in self.iter_mut().filter_map(|p| p.manager.as_mut()) {
                manager.invalidate_history(&path);
            }
        } else if let Some(pane) = target.pane {
            let index = self
                .project(tab)
                .editor_by_id(pane)
                .and_then(|editor| editor.buffer_index(target.buffer?))
                .ok_or_else(|| anyhow::anyhow!(i18n::text("ex.write_buffer_changed")))?;
            if force {
                self.save_editor_buffer_forced(tab, pane, index, path)?;
            } else if different {
                self.save_new_editor_buffer(tab, pane, index, path.expect("new path checked"))?;
            } else {
                self.save_editor_buffer(tab, pane, index, path)?;
            }
        } else {
            self.save_detached_buffer(
                tab,
                target.buffer_number.unwrap(),
                path,
                different && !force,
                force,
            )?;
        }
        let project = self.project_mut(tab);
        project.refresh_shared_documents();
        if different && let Some(manager) = &mut project.manager {
            let _ = manager.refresh();
        }
        Ok(())
    }
}
