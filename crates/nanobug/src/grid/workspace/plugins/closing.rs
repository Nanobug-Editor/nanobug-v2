//! Workspace adapter for closing.

use super::*;
use std::{
    future::{Future, poll_fn},
    pin::pin,
    task::Poll,
    time::Duration,
};

/// Keep the UI responsive even if the supervisor cannot advance its own 30-second drain timer.
const CLOSE_REPLY_TIMEOUT: Duration = Duration::from_secs(35);

/// None means the independent UI watchdog expired; closing the receiver also unseals a stale drain.
async fn close_reply(
    receive: &async_channel::Receiver<Result<(), String>>,
    timeout: impl Future,
) -> Option<Result<(), String>> {
    let mut reply = pin!(receive.recv());
    let mut timeout = pin!(timeout);
    poll_fn(|cx| {
        if let Poll::Ready(result) = reply.as_mut().poll(cx) {
            return Poll::Ready(Some(result.unwrap_or_else(|_| {
                Err(i18n::text("plugin_manager.close_service_stopped").into())
            })));
        }
        if timeout.as_mut().poll(cx).is_ready() {
            receive.close();
            return Poll::Ready(None);
        }
        Poll::Pending
    })
    .await
}

impl Drop for DraftClose {
    fn drop(&mut self) {
        if let Some(submission) = self.submission.take() {
            submission
                .done
                .finish(Err(nanobug::commands::Failure::cancelled()));
        }
        // Cancel the wait, never the plugin operation or the retained input itself.
        if let Some(receive) = &self.pending {
            receive.close();
        }
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn cancel_pending_plugin_close(&mut self) {
        self.plugins.file_close = None;
        self.plugins.credential_close = None;
        if self.plugins.close_draft.take().is_some() {
            self.plugins.open = false;
        }
        self.plugins.skip_draft_close = false;
        self.plugins.resume_project_windows_after_close();
    }
    /// Keep passive close warnings attached to this temporary dialog, not a restored package browser.
    pub(in crate::grid::workspace) fn plugin_close_warning_area(&self) -> Option<Rect> {
        (self.plugins.open && self.plugins.close_draft.is_some())
            .then(|| self.plugin_manager_area())
    }

    /// Finish saving confirmed plugin inputs before starting a project/window close.
    pub(in crate::grid::workspace) fn prepare_plugin_close(
        &mut self,
        target: CloseTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.plugins.file_busy {
            self.plugins.file_close = Some(target);
            return true;
        }
        if std::mem::take(&mut self.plugins.skip_draft_close) || !target.closes_project() {
            return false;
        }
        self.plugins.freeze_project_windows_for_close();
        if let Some(input) = self.plugins.manager.prompt.take_if(
            |input| matches!(&input.kind, Prompt::Credential { value, .. } if !value.is_empty()),
        ) && let Prompt::Credential {
            target: credential,
            value,
        } = input.kind
        {
            self.review_plugin_credential(credential, value);
        }
        if self.plugins.credential_draft.is_some() || self.plugins.credential_waiting {
            self.plugins.open = true;
        }
        if self.plugins.credential_draft.is_some() || self.plugins.credential_waiting {
            self.plugins.credential_close = Some(target);
            self.plugin_refresh(window, cx);
            return true;
        }
        if self.plugins.close_draft.is_some() {
            return true;
        }
        let project = self
            .projects
            .active_project()
            .map(|project| project.plugin_scope);
        if self.plugins.session.is_none() || target.closes_selected_tab() && project.is_none() {
            return false;
        }
        self.plugins.open = true;
        self.plugins.surface.focused = false;
        self.plugins.composition.clear();
        self.plugins.manager.prompt = None;
        self.plugins.manager.help = false;
        self.plugins.manager.selection = 0;
        self.plugins.close_draft = Some(DraftClose {
            submission: None,
            target,
            project: project.filter(|_| target.closes_selected_tab()),
            draining: true,
            waiting: false,
            error: None,
            pending: None,
        });
        self.advance_plugin_close(window, cx);
        true
    }

    pub(in crate::grid::workspace) fn advance_plugin_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(close) = self
            .plugins
            .close_draft
            .as_ref()
            .filter(|close| close.draining)
        {
            let (reply, receive) = async_channel::bounded(1);
            self.wait_draft_close(
                Action::DrainForClose {
                    project: close.project,
                    reply,
                },
                receive,
                window,
                cx,
            );
        } else {
            self.write_close_draft(None, window, cx);
        }
    }

    pub(in crate::grid::workspace) fn write_close_draft(
        &mut self,
        export: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (reply, receive) = async_channel::bounded(1);
        let action = if let Some(path) = export {
            Action::ExportDrafts {
                path,
                project: self
                    .plugins
                    .close_draft
                    .as_ref()
                    .and_then(|close| close.project),
                reply,
            }
        } else if let Some(project) = self
            .plugins
            .close_draft
            .as_ref()
            .and_then(|close| close.project)
        {
            Action::FlushDrafts { project, reply }
        } else {
            Action::FlushForExit(reply)
        };
        self.wait_draft_close(action, receive, window, cx);
    }

    pub(in crate::grid::workspace) fn wait_draft_close(
        &mut self,
        action: Action,
        receive: async_channel::Receiver<Result<(), String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.plugins.send(action) {
            self.settle_draft_submission(Err(nanobug::commands::Failure::unavailable(
                "plugin_manager_busy",
            )));
            self.warn_plugin_close(
                i18n::text("plugin_feedback.manager_busy").into(),
                window,
                cx,
            );
            self.plugin_refresh(window, cx);
            return;
        }
        if let Some(close) = &mut self.plugins.close_draft {
            close.waiting = true;
            close.error = None;
            close.pending = Some(receive.clone());
        }
        self.plugin_refresh(window, cx);
        cx.spawn_in(window, async move |workspace, cx| {
            let result = close_reply(
                &receive,
                cx.background_executor().timer(CLOSE_REPLY_TIMEOUT),
            )
            .await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.finish_plugin_close_reply(&receive, result, window, cx);
                })
            });
        })
        .detach();
    }

    fn settle_draft_submission(&mut self, result: nanobug::commands::CommandResult<()>) {
        if let Some(submission) = self
            .plugins
            .close_draft
            .as_mut()
            .and_then(|close| close.submission.take())
        {
            if let Err(failure) = &result {
                self.notifications
                    .mark_reported(submission.done.invocation(), failure);
                if self.plugins.manager.prompt.is_none() {
                    self.plugins.manager.prompt = submission.input.map(|input| *input);
                }
            }
            submission.done.finish(result);
        }
    }

    /// Apply only the current acknowledgement; canceled or timed-out callbacks cannot close a new request.
    fn finish_plugin_close_reply(
        &mut self,
        receive: &async_channel::Receiver<Result<(), String>>,
        result: Option<Result<(), String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(close) = &mut self.plugins.close_draft else {
            return;
        };
        if !close
            .pending
            .as_ref()
            .is_some_and(|pending| pending.same_channel(receive))
        {
            return;
        }
        close.pending = None;
        close.waiting = false;
        if close
            .submission
            .as_ref()
            .is_some_and(|submission| submission.done.is_cancelled())
        {
            self.plugin_back();
            self.plugin_refresh(window, cx);
            return;
        }
        match result
            .unwrap_or_else(|| Err(i18n::text("plugin_manager.close_service_timeout").into()))
        {
            Ok(()) if close.draining => {
                close.draining = false;
                self.write_close_draft(None, window, cx);
            }
            Ok(()) => {
                self.settle_draft_submission(Ok(()));
                self.finish_draft_close(window, cx);
            }
            Err(error) => {
                // Keep input and the close target; show retry/cancel choices without placing errors in content.
                close.error = None;
                self.settle_draft_submission(Err(nanobug::commands::Failure::failed(
                    "plugin_draft_write_failed",
                )));
                self.warn_plugin_close(error, window, cx);
                self.plugin_refresh(window, cx);
            }
        }
    }

    pub(in crate::grid::workspace) fn finish_draft_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(close) = self.plugins.close_draft.take() else {
            return;
        };
        self.plugins.open = false;
        self.plugins.skip_draft_close = true;
        self.request_close(close.target, window, cx);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::grid::workspace::native_test;
    use anyhow::{Result, ensure};
    use gpui::{KeyDownEvent, Keystroke};

    #[test]
    fn close_reply_timeout_releases_the_acknowledgement() {
        let (send, receive) = async_channel::bounded(1);
        let mut wait = pin!(close_reply(&receive, std::future::ready(())));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(matches!(
            wait.as_mut().poll(&mut context),
            Poll::Ready(None)
        ));
        assert!(send.is_closed());
    }

    #[test]
    fn close_reply_ready_result_precedes_elapsed_watchdog() {
        let (send, receive) = async_channel::bounded(1);
        send.try_send(Ok(())).unwrap();
        let mut wait = pin!(close_reply(&receive, std::future::ready(())));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(matches!(
            wait.as_mut().poll(&mut context),
            Poll::Ready(Some(Ok(())))
        ));
    }

    /// A pending supervisor acknowledgement must not trap the editor behind the close dialog.
    #[test]
    #[ignore = "requires offscreen Windows GPUI"]
    fn escape_cancels_waiting_plugin_close_without_discarding_inputs() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let project = fixture.path().join("project");
        std::fs::create_dir(&project)?;
        let options = Options::take(
            &mut vec![
                "--no-plugins".into(),
                "--plugin-profile".into(),
                fixture.path().join("profile").into_os_string(),
            ],
            fixture.path(),
        )?;
        native_test::run_async(
            project,
            options,
            |workspace| {
                workspace.plugins.freeze_project_windows_for_close();
                workspace.plugins.open = true;
                workspace.plugins.surface.draft = "keep confirmed input".into();
                workspace.plugins.close_draft = Some(DraftClose {
                    submission: None,
                    target: CloseTarget::Quit,
                    project: None,
                    draining: true,
                    waiting: true,
                    error: None,
                    pending: None,
                });
            },
            async move |handle, app| {
                let _fixture = fixture;
                handle.update(app, |_, window, _| {
                    window.resize(gpui::size(gpui::px(920.), gpui::px(580.)))
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.sync(window, cx);
                    let (old_send, old_receive) = async_channel::bounded(1);
                    workspace.plugins.close_draft.as_mut().unwrap().pending = Some(old_receive.clone());
                    ensure!(workspace.plugins.rows().len() == 1);
                    workspace.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse("escape")?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    ensure!(
                        workspace.plugins.close_draft.is_none(),
                        "Esc was consumed while waiting for plugin operations; close dialog still blocks the editor"
                    );
                    ensure!(!workspace.plugins.open);
                    ensure!(workspace.plugins.closing_project_windows.is_none());
                    ensure!(workspace.plugins.surface.draft == "keep confirmed input");
                    ensure!(old_send.is_closed(), "Esc did not release the supervisor's drain acknowledgement");

                    let (_new_send, new_receive) = async_channel::bounded(1);
                    workspace.plugins.open = true;
                    workspace.plugins.close_draft = Some(DraftClose {
                        submission: None,
                        target: CloseTarget::Quit,
                        project: None,
                        draining: true,
                        waiting: true,
                        error: None,
                        pending: Some(new_receive.clone()),
                    });
                    // A result that was already queued when Esc ran cannot acknowledge the new request.
                    workspace.finish_plugin_close_reply(&old_receive, Some(Ok(())), window, cx);
                    ensure!(workspace.plugins.close_draft.as_ref().unwrap().waiting);
                    ensure!(workspace.plugins.close_draft.as_ref().unwrap().draining);
                    workspace.finish_plugin_close_reply(&new_receive, None, window, cx);
                    let close = workspace.plugins.close_draft.as_ref().unwrap();
                    ensure!(!close.waiting && close.draining && close.pending.is_none());
                    ensure!(workspace.plugins.rows().len() == 2, "watchdog did not restore retry/cancel choices");
                    ensure!(workspace.plugins.surface.draft == "keep confirmed input");
                    ensure!(workspace.notification_layer(cx).is_some(), "watchdog warning did not use the toast layer");
                    workspace.finish_plugin_close_reply(&new_receive, Some(Ok(())), window, cx);
                    ensure!(workspace.plugins.close_draft.as_ref().unwrap().draining, "late success resumed a timed-out close");
                    workspace.plugin_back();
                    ensure!(workspace.plugins.close_draft.is_none());
                    // A package browser restored after cancel is not the old warning's owner.
                    workspace.plugins.open = true;
                    ensure!(workspace.notification_layer(cx).is_none());
                    Ok(())
                })?
            },
        )
    }
}
