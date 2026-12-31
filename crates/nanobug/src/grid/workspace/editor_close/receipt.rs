//! A caller awaiting a close must survive the plugin drain and every save confirmation.
use super::{CloseTarget, Workspace};
use gpui::{Context, Task, Window};
use nanobug::commands::{Call, CommandResult, Completion, Execution, Failure, Invocation, Origin};

pub(in crate::grid::workspace) struct Receipt {
    target: CloseTarget,
    revision: u64,
    done: Completion<()>,
    _cancel: Task<()>,
}

impl Workspace {
    /// A failed layout write opens a native warning after the last draft review.
    /// Never let a delayed answer release another close or discard a later edit.
    pub(in crate::grid::workspace) fn session_close_response(
        &self,
        target: CloseTarget,
    ) -> impl FnOnce(&mut Self, bool, &mut Window, &mut Context<Self>) + use<> {
        let request = self
            .close_receipt
            .as_ref()
            .map(|receipt| receipt.done.invocation().call.cancellation().clone());
        let revision = self.projects.revision;
        let original = super::snapshot::Snapshot::capture(&self.projects);
        move |ws, accepted, window, cx| {
            match (&ws.close_receipt, &request) {
                (None, None) if ws.editor_close.is_none() => {}
                (Some(current), Some(owner))
                    if current.target == target
                        && owner.same_request(current.done.invocation().call.cancellation()) => {}
                _ => return,
            }
            let failure = if !accepted || request.is_some_and(|call| call.is_cancelled()) {
                Some(Failure::cancelled())
            } else if revision != ws.projects.revision
                || original != super::snapshot::Snapshot::capture(&ws.projects)
            {
                Some(Failure::unavailable("stale_close"))
            } else {
                None
            };
            if let Some(error) = failure {
                ws.settle_close(Err(error));
                ws.plugins.resume_project_windows_after_close();
            } else {
                ws.finish_close_after_session(target, window, cx);
            }
            ws.sync(window, cx);
        }
    }

    pub(in crate::grid::workspace) fn close_for_command(
        &mut self,
        target: CloseTarget,
        request: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        self.begin_command_close(target, request, false, window, cx)
    }

    /// Only the original Vim command may authorize discarding files without a prompt.
    pub(in crate::grid::workspace) fn force_close_for_command(
        &mut self,
        target: CloseTarget,
        request: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        if !request.is_command_line()
            || !matches!(request.call.origin(), Origin::User(_))
            || request.call.chain().count() != 1
        {
            return Execution::failure(Failure::denied("exit_requires_user"));
        }
        self.begin_command_close(target, request, true, window, cx)
    }

    fn begin_command_close(
        &mut self,
        target: CloseTarget,
        request: &Invocation,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        if self.close_receipt.is_some()
            || self.editor_close.is_some()
            || self.plugin_close_warning_area().is_some()
        {
            return Execution::failure(Failure::unavailable("close_in_progress"));
        }
        let (execution, done) = request.pending();
        let cancellation = request.call.cancellation().clone();
        let cancel = cx.spawn_in(window, async move |view, cx| {
            cancellation.cancelled().await;
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| {
                    if ws.close_receipt.as_ref().is_some_and(|receipt| {
                        receipt
                            .done
                            .invocation()
                            .call
                            .cancellation()
                            .same_request(&cancellation)
                    }) {
                        if ws.editor_close.is_some() {
                            ws.cancel_pending_close();
                        } else {
                            ws.cancel_pending_plugin_close();
                            ws.settle_close(Err(Failure::cancelled()));
                        }
                        ws.sync(window, cx);
                    }
                })
            });
        });
        self.close_receipt = Some(Receipt {
            target,
            revision: self.projects.revision,
            done,
            _cancel: cancel,
        });
        if force {
            self.force_ex_close(target, window, cx);
        } else {
            self.request_close(target, window, cx);
        }
        if !self.main_window_removing {
            self.sync(window, cx);
        }
        execution
    }

    pub(in crate::grid::workspace) fn settle_close(&mut self, result: CommandResult<()>) {
        if let Some(receipt) = self.close_receipt.take() {
            if result.is_err() {
                if receipt.target == CloseTarget::Restart {
                    self.restart_ex_command = None;
                }
                if self.forced_editor_close == Some(receipt.target) {
                    self.forced_editor_close = None;
                }
            }
            receipt.done.finish(result);
        }
    }

    /// Writing a standalone file updates its tab caption. Accept only that synchronous
    /// change, keeping tab switches during formatting or script callbacks observable.
    pub(in crate::grid::workspace) fn record_close_write(&mut self, call: &Call, before: u64) {
        if before != self.projects.revision
            && self.saving_for_close(call)
            && let Some(receipt) = &mut self.close_receipt
            && receipt.revision == before
        {
            receipt.revision = self.projects.revision;
        }
    }

    pub(in crate::grid::workspace) fn close_current(&mut self, target: CloseTarget) -> bool {
        let Some(receipt) = self.close_receipt.as_ref() else {
            return true;
        };
        if receipt.target != target {
            return false;
        }
        let error = if receipt.done.is_cancelled() {
            Failure::cancelled()
        } else if self.projects.revision != receipt.revision {
            Failure::unavailable("stale_close")
        } else {
            return true;
        };
        self.settle_close(Err(error));
        self.plugins.resume_project_windows_after_close();
        false
    }
}
