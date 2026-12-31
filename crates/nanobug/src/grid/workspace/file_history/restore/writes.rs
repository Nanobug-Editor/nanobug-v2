//! The reviewed edit is atomic. Its optional file writes are ordered, individually
//! authorized and irreversible. Keep the edit receipt even if a later save fails.
use super::{Disk, HistoryWindow, Project, RestoreGuard, UndoTarget, Workspace, same_path};
use crate::grid::{
    windows::{editor::EditReceipt, file_history::Request},
    workspace::{
        file_commands::{SAVE, SaveArgs},
        layout::Focus,
    },
};
use anyhow::{Context as _, Result};
use gpui::{Context, Window};
use nanobug::{
    commands::{CommandResult, Completion, Execution, Failure, Invocation, Status, Target},
    filesystem::display_path,
    i18n,
};
use serde_json::Value;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Restored {
    receipt: EditReceipt,
    disks: Vec<RestoreGuard>,
    pending: VecDeque<(usize, Target)>,
    errors: Vec<String>,
    failure: Option<Failure>,
}

impl Restored {
    pub(super) fn capture(
        project: &mut Project,
        receipt: EditReceipt,
        disks: Vec<UndoTarget>,
        save: bool,
    ) -> Self {
        project.refresh_shared_documents();
        let mut pending = VecDeque::new();
        for (index, disk) in disks.iter().enumerate().filter(|_| save) {
            let buffer = project
                .editor
                .buffers()
                .iter()
                .find(|b| b.vim.doc.buffer_number() == disk.number)
                .expect("a restored document was retained in the current editor");
            let doc = &buffer.vim.doc;
            if doc.modified() {
                pending.push_back((
                    index,
                    Target {
                        project: Some(project.plugin_scope),
                        pane: Some(project.active_editor_id()),
                        buffer: Some(buffer.id),
                        buffer_number: Some(disk.number),
                        opening: Some(doc.opening),
                        revision: Some(doc.revision),
                        save_generation: Some(disk.saved),
                        ..Default::default()
                    },
                ));
            }
        }
        Self {
            receipt,
            disks: disks.into_iter().map(RestoreGuard::from).collect(),
            pending,
            ..Default::default()
        }
    }

    fn acknowledge(&mut self, ws: &Workspace, index: usize, target: &Target) -> CommandResult<()> {
        let stale = || Failure::unavailable("stale_document");
        let guard = &mut self.disks[index];
        let doc = &ws.file_buffer(target).ok_or_else(stale)?.vim.doc;
        if Some(doc.opening) != target.opening
            || Some(doc.revision) != target.revision
            || doc.save_generation() != guard.saved + 1
            || doc.modified()
            || !doc.path.as_ref().is_some_and(|p| same_path(p, &guard.path))
        {
            return Err(stale());
        }
        let disk = Disk::read(&guard.path).map_err(|_| stale())?;
        if disk.bytes.as_deref() != Some(doc.file_bytes().as_slice()) {
            return Err(stale());
        }
        guard.saved = doc.save_generation();
        guard.identity = disk.identity;
        guard.version = disk.version();
        self.receipt.refresh_saved(doc);
        Ok(())
    }
}

impl Workspace {
    /// No caller-supplied flag can suppress a formatter. Only an active history
    /// approval for this particular request, document and preimage qualifies.
    pub(in crate::grid::workspace) fn approved_history_write(
        &self,
        request: &Invocation,
    ) -> CommandResult<bool> {
        let Some((_, guard)) = self
            .file_history
            .writing
            .as_ref()
            .filter(|(token, _)| token.same_request(request.call.cancellation()))
        else {
            return Ok(false);
        };
        if !self.projects.active_project().is_some_and(|project| {
            Some(project.plugin_scope) == request.target.project
                && Some(guard.number) == request.target.buffer_number
                && guard.valid(project)
        }) {
            return Err(Failure::unavailable("stale_document"));
        }
        Ok(true)
    }

    fn restore_answer(
        &mut self,
        history: &mut HistoryWindow,
        answer: &str,
    ) -> Result<Option<Restored>> {
        let stale = i18n::text("file_history.stale");
        let store = self.file_history.store.clone().context(stale)?;
        let pane = history.panel.focus().to_owned();
        history.panel.prepare_action(&pane, answer);
        match history.handle_action(answer, &Value::Null)? {
            Request::ApplyPlan { skip, save } => {
                let mut plan = self.file_history.restore.take().context(stale)?;
                let result = self.apply_history_plan(&store, history, &mut plan, skip, save)?;
                if result.is_none() {
                    history.review_restore(plan.review());
                    self.file_history.restore = Some(plan);
                }
                Ok(result)
            }
            Request::Restore { save, options } => {
                let detail = history
                    .comparison()
                    .context(i18n::text("file_history.empty"))?;
                let mut plan = self.prepare_history_plan(
                    &store,
                    history,
                    vec![detail.entry.clone()],
                    detail.restore_before,
                )?;
                plan.single(detail.restore_bytes());
                self.update_restore_options(&mut plan, options);
                let result = self.apply_history_plan(&store, history, &mut plan, false, save)?;
                anyhow::ensure!(result.is_some(), plan.failure());
                Ok(result)
            }
            _ => anyhow::bail!(stale),
        }
    }

    pub(in crate::grid::workspace::file_history) fn apply_approved_restore(
        &mut self,
        answer: &str,
        request: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        let mut history = self.file_history.window.take().expect("approved history");
        let result = self.restore_answer(&mut history, answer);
        if result.is_err() {
            history.action_failed();
        }
        self.file_history.window = Some(history);
        match result {
            Ok(Some(restored)) => {
                let (job, done) = request.pending();
                self.write_restored(restored, done, None, window, cx);
                job
            }
            Ok(None) => Execution::failure(Failure::unavailable("stale_document")),
            Err(error) => {
                self.warn_file_history(format!("{error:#}"), window, cx);
                Execution::failure(Failure::failed("history_restore_failed"))
            }
        }
    }

    fn write_restored(
        &mut self,
        mut restored: Restored,
        done: Completion<Value>,
        mut result: Option<CommandResult<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = done.invocation().target.project.expect("restoring project");
        let token = done.invocation().call.cancellation();
        while let Some((index, target)) = restored.pending.front().cloned() {
            if let Some(outcome) = result.take() {
                let outcome = outcome.and_then(|()| restored.acknowledge(self, index, &target));
                if let Err(failure) = outcome {
                    let guard = &restored.disks[index];
                    restored
                        .errors
                        .push(format!("{} · {failure}", display_path(&guard.path)));
                    let stop = failure.status != Status::Failed;
                    restored.failure = Some(failure);
                    if stop {
                        break;
                    }
                }
                restored.pending.pop_front();
                continue;
            }
            if done.is_cancelled() {
                break;
            }
            self.file_history.writing = Some((token.clone(), restored.disks[index].clone()));
            let call = done.invocation().call.clone().with_target(target);
            let save = self.invoke_command(SAVE, SaveArgs::default(), call, window, cx);
            if save.status() == Status::Running {
                cx.spawn_in(window, async move |view, cx| {
                    let result = save.wait().await;
                    let _ = cx.update(|window, cx| {
                        view.update(cx, |ws, cx| {
                            ws.write_restored(restored, done, Some(result), window, cx)
                        })
                    });
                })
                .detach();
                return;
            }
            result = save.into_ready();
        }
        let focus = !restored.disks.is_empty();
        if !restored.receipt.is_empty() && self.projects.ordered().any(|p| p.plugin_scope == owner)
        {
            self.edit_groups
                .entry(owner)
                .or_default()
                .restore(restored.receipt, restored.disks);
        }
        if self
            .file_history
            .writing
            .as_ref()
            .is_some_and(|(active, _)| active.same_request(token))
        {
            self.file_history.writing = None;
        } else if done.is_cancelled() {
            done.finish(Err(Failure::cancelled()));
            return;
        }
        let active = self
            .projects
            .active_project()
            .is_some_and(|p| p.plugin_scope == owner)
            && self
                .file_history
                .window
                .as_ref()
                .is_some_and(|h| h.owner() == owner);
        if !active || done.is_cancelled() {
            if active {
                self.file_history.window.as_mut().unwrap().action_failed();
            }
            done.finish(Err(Failure::cancelled()));
        } else if let Some(error) = restored.failure {
            self.file_history.window.as_mut().unwrap().action_failed();
            let failed = i18n::text("file_history.restore_failed");
            self.warn_file_history(
                format!("{failed} · {}", restored.errors.join(", ")),
                window,
                cx,
            );
            done.finish(Err(error));
        } else {
            if focus {
                self.projects.active_mut().focus_pane(Focus::Editor);
            }
            self.file_history.close();
            done.finish(Ok(Value::Null));
        }
        self.sync(window, cx);
    }
}
