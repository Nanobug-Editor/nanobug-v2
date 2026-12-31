//! A source, pipeline, register and enclosing macro must settle in inside-out
//! order. Retain the originating invocation only while running that stack.
use super::Workspace;
use gpui::{Context, Window};
use nanobug::{
    commands::{CommandResult, Execution, Failure, Invocation, Status, TargetKind},
    document::EditGroup,
    i18n,
};
use std::{collections::VecDeque, future::Future, pin::Pin};

pub(in crate::grid::workspace) type ExContinuation =
    Box<dyn FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>, Option<String>)>;

pub(in crate::grid::workspace) struct ExPending {
    job: Pin<Box<dyn Future<Output = CommandResult<()>>>>,
    owner: Option<(u64, usize, u64)>,
    pub(super) then: VecDeque<ExContinuation>,
    batch: Option<(u64, EditGroup)>,
}

impl Workspace {
    /// Only completion and failure flow back to Vim. A child result, including
    /// a protected plugin value, is never copied into an Ex message or register.
    pub(in crate::grid::workspace) fn follow_ex_command<R: 'static>(
        &mut self,
        execution: Execution<R>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.follow_ex(execution, None, false, window, cx);
    }

    pub(in crate::grid::workspace) fn follow_ex_write(
        &mut self,
        execution: Execution<()>,
        then: Option<ExContinuation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.follow_ex(execution, then, true, window, cx);
    }

    fn follow_ex<R: 'static>(
        &mut self,
        execution: Execution<R>,
        then: Option<ExContinuation>,
        write: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if execution.status() != Status::Running {
            match execution.into_guarded().expect("settled Ex command") {
                Ok(_) => {
                    if write && self.ex_source_depth != 0 {
                        self.set_status(String::new());
                    }
                    if let Some(then) = then {
                        then(self, window, cx, None);
                    }
                }
                Err(error) => {
                    if write
                        && error.code != super::super::file_commands::UNFORMATTED
                        && !self.vim_request().is_some_and(|request| {
                            self.notifications
                                .reported(request.call.cancellation(), &error)
                        })
                        && self
                            .projects
                            .active_project()
                            .is_some_and(|p| p.status.is_empty())
                    {
                        let message = match error.code.as_str() {
                            "missing_filename" => "document.missing_filename",
                            "read_only_file" => "ex.read_only_file",
                            "read_only_preview" => "editor.read_only_preview",
                            "save_in_progress" => "palette.save_in_progress",
                            _ => "editor_close.save_failed",
                        };
                        self.set_status(i18n::text(message).into());
                    }
                    self.set_vim_result(Execution::failure(error));
                }
            }
            return;
        }
        let silent = self.input_mappings.ex_silence() == Some(true);
        self.pending_ex = Some(ExPending {
            job: Box::pin(async move {
                match execution.wait_guarded().await {
                    Err(error) if silent && error.status == Status::Failed => Ok(()),
                    result => result.map(drop),
                }
            }),
            owner: self.ex_owner(),
            then: then.into_iter().collect(),
            batch: None,
        });
        self.await_ex_command(window, cx);
    }

    fn ex_owner(&self) -> Option<(u64, usize, u64)> {
        self.projects.active_project().map(|project| {
            (
                project.plugin_scope,
                project.active_editor_id(),
                project.editor.vim().doc.opening,
            )
        })
    }

    pub(in crate::grid::workspace) fn defer_ex_batch(
        &mut self,
        group: (u64, EditGroup),
        then: ExContinuation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = self.pending_ex.as_mut().expect("pending batch action");
        pending.batch = Some(group);
        pending.then.push_back(then);
        self.await_ex_command(window, cx);
    }

    pub(super) fn await_ex_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ex_source_depth > 0 || self.ex_batch_active {
            return;
        }
        let Some(ExPending {
            job,
            owner,
            then,
            batch,
        }) = self.pending_ex.take()
        else {
            return;
        };
        let request = self.vim_request().cloned();
        let completion = request.as_ref().map(|request| {
            let (execution, done) = request.pending();
            self.set_vim_result(execution);
            done
        });
        cx.spawn_in(window, async move |view, cx| {
            let mut result = job.await;
            if !then.is_empty() {
                let next = cx.update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        if ws.main_window_removing
                            || !ws.keymap.vim_enabled
                            || ws.modal_open()
                            || owner.is_none()
                            || ws.ex_owner() != owner
                            || request
                                .as_ref()
                                .is_some_and(|r| r.call.cancellation().is_cancelled())
                        {
                            if let Some((session, group)) = batch {
                                ws.record_edit_group(
                                    session,
                                    group,
                                    super::super::edit_history::Kind::Batch,
                                );
                            }
                            return Execution::failure(Failure::cancelled());
                        }
                        if let Err(error) = &result
                            && error.status != Status::Failed
                        {
                            if let Some((session, group)) = batch {
                                ws.record_edit_group(
                                    session,
                                    group,
                                    super::super::edit_history::Kind::Batch,
                                );
                            }
                            return Execution::failure(error.clone());
                        }
                        ws.resume_ex(request.as_ref(), then, result, window, cx)
                    })
                });
                result = match next {
                    Ok(Ok(execution)) => execution.wait().await,
                    _ => Err(Failure::cancelled()),
                };
            }
            if let Some(done) = completion {
                if request.as_ref().is_some_and(|r| !r.call.user_macro()) {
                    let _ = cx.update(|window, cx| {
                        view.update(cx, |ws, cx| {
                            if ws.playback.is_none() {
                                ws.release_sleep_keys(
                                    done.invocation().call.cancellation(),
                                    result.is_ok(),
                                    window,
                                    cx,
                                );
                            }
                        })
                    });
                }
                done.finish(result);
            }
        })
        .detach();
    }

    fn resume_ex(
        &mut self,
        request: Option<&Invocation>,
        mut then: VecDeque<ExContinuation>,
        result: CommandResult<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let run = |ws: &mut Self| {
            let mut failure = result.err().map(|error| {
                let message = &ws.projects.active().status;
                if message.is_empty() {
                    error.code
                } else {
                    message.clone()
                }
            });
            while let Some(next) = then.pop_front() {
                ws.ex_source_depth += 1;
                next(ws, window, cx, failure.take());
                ws.ex_source_depth -= 1;
                if let Some(pending) = ws.pending_ex.as_mut() {
                    pending.then.extend(then);
                    ws.await_ex_command(window, cx);
                    break;
                }
                if ws.main_window_removing || ws.modal_open() || ws.vim_stopped() {
                    break;
                }
                if !then.is_empty() {
                    ws.take_script_failure();
                }
                failure = ws
                    .projects
                    .active_project()
                    .and_then(|p| (!p.status.is_empty()).then(|| p.status.clone()));
            }
        };
        let execution = if let Some(mut request) = request.cloned() {
            if let Err(error) = request
                .call
                .advance_document(self, Some(TargetKind::Document))
            {
                return Execution::failure(error);
            }
            request.target = request.call.target().clone();
            let execution =
                self.dispatch_vim(&request, |ws| ws.with_document_history(&request, run));
            request.record_document_write(self);
            execution
        } else {
            run(self);
            Execution::success(())
        };
        self.sync(window, cx);
        execution
    }
}
