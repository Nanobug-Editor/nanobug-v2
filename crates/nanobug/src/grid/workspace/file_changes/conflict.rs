//! Version-guarded adapter between document conflicts and the existing native comparison window.

use super::*;
use crate::grid::windows::{file_conflict::ConflictWindow, native_panel::Effect};
use crate::grid::workspace::layout::Focus;
use nanobug::filesystem::display_path;
use nanobug::{
    commands::{
        Call, CommandResult, Completion, Execution, Failure, FocusTarget, Host, Invocation, NoArgs,
        Origin, Source, Status, Target, TargetKind,
    },
    document::Document,
    filesystem::changes::FileObservation,
    i18n,
};
use serde_json::Value;
use std::collections::VecDeque;

pub(super) struct Check {
    queued: VecDeque<DocumentTarget>,
    focus: Focus,
    failure: Option<Failure>,
    done: Completion<Value>,
    _cancel: gpui::Task<()>,
}

/// A single immutable disk decision, bound to its project opening and document/save revisions.
pub(in crate::grid::workspace) struct ConflictSession {
    /// Window-local input and layout; document mutation remains in this adapter.
    pub(in crate::grid::workspace) window: ConflictWindow,
    /// Exact participating buffer state captured before the disk read.
    target: DocumentTarget,
    /// The decision belongs to this panel even if the same file is checked again.
    displayed: Target,
    /// Exact bytes and version actually shown to the user.
    observation: FileObservation,
}

impl DocumentTarget {
    /// Confirm that a decision still belongs to these live contents and their save permission.
    pub(super) fn matches(&self, doc: &Document) -> bool {
        doc.opening == self.opening
            && doc.buffer_number() == self.number
            && doc.revision == self.revision
            && doc.save_generation() == self.save_generation
            && doc.disk_baseline() == self.baseline
            && doc.path.as_deref().map(normalized_path).as_ref() == Some(&self.path)
    }
}

impl Workspace {
    /// Superseding a read, even with a clean check, invalidates its entire queue.
    pub(super) fn review_disk_conflicts(
        &mut self,
        invocation: &Invocation,
        queued: VecDeque<DocumentTarget>,
        failure: Option<Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        self.finish_file_check(Some(Failure::cancelled()));
        if queued.is_empty() {
            return Execution::ready(failure.map_or(Ok(Value::Null), Err));
        }
        let request = self.file_changes.request;
        let (job, done) = invocation.pending();
        let cancel = invocation.call.cancellation().clone();
        let watcher = cx.spawn_in(window, async move |view, cx| {
            cancel.cancelled().await;
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| {
                    if ws.file_changes.request == request {
                        ws.file_changes.conflict = None;
                        ws.finish_file_check(Some(Failure::cancelled()));
                        ws.sync(window, cx);
                    }
                })
            });
        });
        self.file_changes.check = Some(Check {
            queued,
            focus: self.projects.active().focus,
            failure,
            done,
            _cancel: watcher,
        });
        self.open_next_disk_conflict(window, cx);
        job
    }

    fn finish_file_check(&mut self, failure: Option<Failure>) {
        self.file_changes.request += 1;
        if let Some(check) = self.file_changes.check.take() {
            check
                .done
                .finish(failure.or(check.failure).map_or(Ok(Value::Null), Err));
        }
    }

    fn file_check_current(&self) -> bool {
        self.file_changes.check.as_ref().is_some_and(|check| {
            !check.done.is_cancelled()
                && self.current_file(&check.done.invocation().target)
                && self.projects.active().focus == check.focus
                && !self.modal_open()
                && !self.native_overlay_focused()
                && !self.plugins.owns_input()
                && !self.has_active_composition()
                && self.pending_text_opening().is_none()
        })
    }

    fn open_next_disk_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self
            .file_changes
            .check
            .as_mut()
            .and_then(|c| c.queued.pop_front())
        else {
            self.finish_file_check(None);
            return;
        };
        let scope = target.project;
        let number = target.number;
        let request = self.file_changes.request;
        let path = target.path.clone();
        let task = cx
            .background_executor()
            .spawn(async move { FileObservation::read(path, MAX_FILE_BYTES) });
        cx.spawn_in(window, async move |weak, cx| {
            let observation = task.await;
            let _ = cx.update(|window, cx| {
                weak.update(cx, |workspace, cx| {
                    if workspace.file_changes.request != request {
                        return;
                    }
                    if !workspace.file_check_current() {
                        workspace.finish_file_check(Some(Failure::unavailable("inactive_target")));
                        return;
                    }
                    let result = (|| -> anyhow::Result<_> {
                        let mut displayed =
                            workspace.resolve(TargetKind::File, &target.request())?;
                        displayed.focus = Some(FocusTarget::FileConflict { session: request });
                        let project = workspace
                            .projects
                            .project_by_scope_mut(scope)
                            .ok_or_else(|| anyhow::anyhow!(i18n::text("document.disk_changed")))?;
                        let buffer = project
                            .session_buffer(number)
                            .filter(|_| project.session_buffer_loaded(number))
                            .filter(|buffer| target.matches(&buffer.vim.doc))
                            .ok_or_else(|| anyhow::anyhow!(i18n::text("document.disk_changed")))?;
                        let disk = Document::observed_text(&observation)?;
                        let panel = ConflictWindow::new(
                            buffer.vim.doc.text.clone(),
                            disk,
                            buffer.vim.doc.common_disk_base(),
                            format!(
                                "{} · {}",
                                i18n::text("file_sync.title"),
                                display_path(&target.path)
                            ),
                        );
                        Ok((panel, displayed))
                    })();
                    match result {
                        Ok((panel, displayed)) => {
                            workspace.cancel_registered_prefix(cx);
                            workspace.file_changes.conflict = Some(ConflictSession {
                                window: panel,
                                target,
                                displayed,
                                observation,
                            });
                            workspace.sync(window, cx);
                        }
                        Err(error) => {
                            workspace.file_changes.check.as_mut().unwrap().failure =
                                Some(Failure::unavailable("stale_conflict"));
                            workspace.warn_file_change(format!("{error:#}"), window, cx);
                            workspace.open_next_disk_conflict(window, cx);
                        }
                    }
                })
            });
        })
        .detach();
    }

    pub(in crate::grid::workspace) fn disk_conflict_target(&self) -> Option<Target> {
        self.file_changes
            .conflict
            .as_ref()
            .map(|session| session.displayed.clone())
    }

    pub(super) fn disk_response_allowed(&self, invocation: &Invocation) -> CommandResult<()> {
        if !matches!(
            invocation.call.origin(),
            Origin::User(Source::Pointer | Source::Menu | Source::Keyboard | Source::Palette)
        ) || invocation.call.chain().count() != 1
            || invocation.call.is_held()
        {
            return Err(Failure::denied("interactive_response_required"));
        }
        if self.disk_conflict_target().as_ref() != Some(&invocation.target)
            || self
                .file_changes
                .check
                .as_ref()
                .is_none_or(|c| c.done.is_cancelled())
        {
            return Err(Failure::unavailable("stale_conflict"));
        }
        Ok(())
    }

    pub(super) fn disk_choice_available(
        &self,
        invocation: &Invocation,
        merge: bool,
    ) -> CommandResult<()> {
        self.disk_response_allowed(invocation)?;
        let stale = || Failure::unavailable("stale_conflict");
        let session = self.file_changes.conflict.as_ref().ok_or_else(stale)?;
        let check = self.file_changes.check.as_ref().ok_or_else(stale)?;
        if !self.current_file(&check.done.invocation().target)
            || self.projects.active().focus != check.focus
        {
            return Err(stale());
        }
        let live = self.resolve(
            TargetKind::File,
            &Target {
                focus: None,
                ..invocation.target.clone()
            },
        )?;
        let doc = &self.file_buffer(&live).ok_or_else(stale)?.vim.doc;
        if Some(session.target.project) != invocation.target.project
            || !session.target.matches(doc)
            || merge && session.window.result.is_none()
        {
            return Err(stale());
        }
        Ok(())
    }

    pub(super) fn finish_disk_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.file_changes.conflict = None;
        self.sync(window, cx);
        self.open_next_disk_conflict(window, cx);
    }

    pub(super) fn accept_disk_change(
        &mut self,
        target: &Target,
        merge: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let session = self
            .file_changes
            .conflict
            .take()
            .ok_or_else(|| Failure::unavailable("no_conflict"))?;
        let replacement = if merge {
            session.window.result.as_deref()
        } else {
            None
        };
        let result = self.change_document(target, |doc, _| {
            doc.accept_disk_choice(&session.observation, replacement)
        });
        if result.is_err() {
            self.file_changes.conflict = Some(session);
            return Err(Failure::unavailable("stale_conflict"));
        }
        self.file_changes.force = true;
        self.finish_disk_conflict(window, cx);
        Ok(())
    }

    /// The panel supplies a decision only. The command validates the displayed observation.
    pub(in crate::grid::workspace) fn flush_file_conflict_actions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.file_changes.conflict.as_mut() else {
            return;
        };
        let effects = std::mem::take(&mut session.window.pending);
        for effect in effects {
            let call = Call::user(Source::Menu);
            let status = match effect {
                Effect::Draft(text) => {
                    if let Some(session) = &mut self.file_changes.conflict {
                        session.window.result = Some(text);
                    }
                    continue;
                }
                Effect::Clipboard(text) => {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    continue;
                }
                Effect::Action { action, .. } if action == "reload" => self
                    .invoke_command(
                        commands::RELOAD,
                        commands::Reload::default(),
                        call,
                        window,
                        cx,
                    )
                    .status(),
                Effect::Action { action, .. } if action == "apply-merge" => self
                    .invoke_command(commands::MERGE, NoArgs {}, call, window, cx)
                    .status(),
                Effect::Action { action, .. } if action == "keep" => self
                    .invoke_command(commands::KEEP, NoArgs {}, call, window, cx)
                    .status(),
                Effect::Close => self
                    .invoke_command(commands::KEEP, NoArgs {}, call, window, cx)
                    .status(),
                _ => continue,
            };
            if status != Status::Success {
                self.warn_file_change(i18n::text("document.disk_changed").into(), window, cx);
            }
            // A second queued action cannot choose for a newly opened conflict.
            break;
        }
    }
}
