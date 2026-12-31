//! The restore preview is the high-risk confirmation. No decision travels in reusable arguments.
use super::{Args, Context, Execution, Failure, Ui, Value, Window, Workspace, action};
use crate::grid::workspace::file_history::State;
use gpui::Task;
use nanobug::commands::{Completion, Interaction, Invocation, Status};

pub(in crate::grid::workspace::file_history) struct Review {
    approval: Interaction,
    completion: Completion<Value>,
    _cancel: Task<()>,
}

impl State {
    pub(in crate::grid::workspace::file_history) fn cancel_review(&mut self) {
        self.answer = None;
        if let Some(review) = self.review.take() {
            review.completion.finish(Err(Failure::cancelled()));
        }
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn ask_history_restore(
        &mut self,
        approval: Interaction,
        ui: Ui<'_, '_, Self>,
    ) -> Execution {
        let (window, cx) = (ui.window, ui.cx);
        let (job, completion) = approval.pending();
        let Ok(args) = serde_json::from_value::<Args>(approval.public_arguments().clone()) else {
            return Execution::failure(Failure::failed("invalid_parameter"));
        };
        let op = action(completion.invocation(), &args);
        let argument = self
            .file_history
            .window
            .as_ref()
            .unwrap()
            .panel
            .selection_context();
        if let Err(error) = self.file_history_action(op, argument, window, cx) {
            self.warn_file_history(format!("{error:#}"), window, cx);
            self.history_feedback(window, cx);
            return Execution::failure(Failure::failed("history_preparation_failed"));
        }
        if !self
            .file_history
            .window
            .as_ref()
            .is_some_and(|history| history.confirming())
        {
            return Execution::failure(Failure::unavailable("no_selection"));
        }
        let cancellation = approval.cancellation().clone();
        let cancel = cx.spawn_in(window, async move |workspace, cx| {
            cancellation.cancelled().await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |ws, cx| {
                    if ws
                        .file_history
                        .review
                        .as_ref()
                        .is_some_and(|review| review.completion.is_cancelled())
                    {
                        ws.file_history.cancel_review();
                        let _ = ws.file_history_action("cancel", Value::Null, window, cx);
                        ws.history_feedback(window, cx);
                    }
                })
            });
        });
        self.file_history.review = Some(Review {
            approval,
            completion,
            _cancel: cancel,
        });
        self.history_feedback(window, cx);
        job
    }

    pub(super) fn answer_history_restore(
        &mut self,
        request: &Invocation,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        let Some(review) = self.file_history.review.take() else {
            return Execution::failure(Failure::unavailable("inactive_focus"));
        };
        if review.completion.is_cancelled() {
            review.completion.finish(Err(Failure::cancelled()));
            let _ = self.file_history_action("cancel", Value::Null, window, cx);
            self.history_feedback(window, cx);
            return Execution::failure(Failure::cancelled());
        }
        if let Some(mut plan) = self.file_history.restore.take() {
            let changed = self.recheck_history_plan(&mut plan, action.starts_with("skip"));
            self.file_history.restore = Some(plan);
            if changed {
                let plan = self.file_history.restore.as_ref().unwrap();
                self.file_history
                    .window
                    .as_mut()
                    .unwrap()
                    .review_restore(plan.review());
                self.file_history.review = Some(review);

                self.history_feedback(window, cx);
                return Execution::failure(Failure::unavailable("stale_document"));
            }
        }
        self.file_history.answer = Some(action.to_owned());
        let registry = self.command_registry.clone();
        let execution = review
            .approval
            .approve(&registry, self, Ui::new(window, cx));
        self.file_history.answer = None;
        if execution.status() == Status::Running {
            // Both the original restore and the user's answer await the same disk writes.
            let (answer, done) = request.pending();
            let cancel = request.call.cancellation().clone();
            let parent = review.completion.invocation().call.cancellation().clone();
            let watcher = cx.spawn(async move |_, _| {
                cancel.cancelled().await;
                parent.cancel();
            });
            cx.spawn(async move |_, _| {
                let result = execution.wait().await;
                drop(watcher);
                review.completion.finish(result.clone());
                done.finish(result);
            })
            .detach();
            self.history_feedback(window, cx);
            return answer;
        }
        let result = execution.into_ready().expect("completed restore");
        if result.is_err()
            && self
                .file_history
                .window
                .as_ref()
                .is_some_and(|history| history.confirming())
        {
            let _ = self.file_history_action("cancel", Value::Null, window, cx);
        }
        review.completion.finish(result.clone());
        self.history_feedback(window, cx);
        Execution::ready(result)
    }

    pub(super) fn commit_history_restore(
        &mut self,
        request: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        let Some(answer) = self.file_history.answer.take() else {
            return Execution::failure(Failure::denied("user_response_required"));
        };
        if !self
            .file_history
            .window
            .as_ref()
            .is_some_and(|history| history.confirming() && history.permits(&answer, None))
        {
            return Execution::failure(Failure::unavailable("stale_document"));
        }
        if answer.ends_with("_save") && !request.call.permits("file.save") {
            return Execution::failure(Failure::denied("permission_denied"));
        }
        self.apply_approved_restore(&answer, request, window, cx)
    }
}
