//! Save checks execute one at a time. The saved target, grants and cancellation stay with the
//! original request until the last check hands it to the normal formatter and writer.
use super::super::file_commands::PendingSave;
use super::{Workspace, snapshot_from};
use crate::grid::render::MessageLevel;
use gpui::{Context, Window};
use nanobug::{
    commands::Failure,
    i18n,
    plugins::session::{CallResult, SaveHook},
};
use nanobug_plugin_sdk::{DocumentSnapshot, commands::SaveDecision};
use std::{
    future::poll_fn,
    pin::pin,
    sync::Arc,
    task::Poll,
    time::{Duration, Instant},
};

const MAX_CHECK_TIME: Duration = Duration::from_secs(3);

struct Checks {
    save: PendingSave,
    document: Option<Arc<DocumentSnapshot>>,
    hooks: std::vec::IntoIter<SaveHook>,
    deadline: Instant,
}

impl Workspace {
    pub(in crate::grid::workspace) fn check_before_save(
        &mut self,
        save: PendingSave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hooks = self
            .plugins
            .view
            .save_hooks(save.target.project.expect("save project"));
        if hooks.is_empty() {
            self.resume_prepared_save(save, window, cx);
            return;
        }
        let document = self
            .file_buffer(&save.target)
            .filter(|buffer| {
                hooks.iter().any(SaveHook::reads_document)
                    && buffer.vim.doc.text.len() <= nanobug_plugin_sdk::MAX_DOCUMENT_BYTES
            })
            .map(|buffer| Arc::new(snapshot_from(&buffer.vim.doc)));
        self.next_save_check(
            Checks {
                save,
                document,
                hooks: hooks.into_iter(),
                deadline: Instant::now() + MAX_CHECK_TIME,
            },
            window,
            cx,
        );
    }

    fn next_save_check(&mut self, mut checks: Checks, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(hook) = checks.hooks.next() {
            if let Err(error) = checks.save.validate(self) {
                return self.reject_prepared_save(checks.save, error, window, cx);
            }
            let Some(session) = self.plugins.session.as_ref() else {
                break;
            };
            if !hook.current(&session.view()) {
                continue;
            }
            let now = Instant::now();
            if now >= checks.deadline {
                self.save_check_notice(
                    &mut checks.save,
                    &hook,
                    "plugin_feedback.save_check_timeout",
                    window,
                    cx,
                );
                break;
            }
            let deadline = checks.deadline.min(now + hook.timeout());
            let cancel = checks.save.invocation().call.cancellation().clone();
            let (reply, receive) = async_channel::bounded(1);
            let request = hook.request(checks.document.clone(), deadline, cancel.clone(), reply);
            if session.send(request).is_err() {
                self.save_check_notice(
                    &mut checks.save,
                    &hook,
                    "plugin_feedback.save_check_failed",
                    window,
                    cx,
                );
                continue;
            }
            let timer = super::deadline::timeout(cx.background_executor(), deadline);
            cx.spawn_in(window, async move |view, cx| {
                let mut result = pin!(receive.recv());
                let mut cancelled = pin!(cancel.cancelled());
                let mut timer = pin!(timer);
                let result = poll_fn(|cx| {
                    if cancelled.as_mut().poll(cx).is_ready() {
                        return Poll::Ready(None);
                    }
                    // A busy UI may first wake after both are ready. The supervisor only
                    // forwards decisions it received before the absolute save deadline.
                    if let Poll::Ready(reply) = result.as_mut().poll(cx) {
                        return Poll::Ready(reply.ok().and_then(Result::ok));
                    }
                    timer.as_mut().poll(cx).map(|_| None)
                })
                .await;
                receive.close();
                let _ = cx.update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        ws.finish_save_check(checks, hook, deadline, result, window, cx)
                    })
                });
            })
            .detach();
            return;
        }
        self.resume_prepared_save(checks.save, window, cx);
    }

    fn finish_save_check(
        &mut self,
        mut checks: Checks,
        hook: SaveHook,
        deadline: Instant,
        result: Option<CallResult>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = checks.save.validate(self) {
            return self.reject_prepared_save(checks.save, error, window, cx);
        }
        if self
            .plugins
            .session
            .as_ref()
            .is_some_and(|session| hook.current(&session.view()))
        {
            let expected = if hook.reads_document() {
                checks
                    .document
                    .as_ref()
                    .map(|doc| (doc.opening, doc.revision))
            } else {
                None
            };
            let outcome = result
                .filter(|r| r.version == expected)
                .and_then(|r| r.output.save_decision);
            let notice = match outcome {
                Some(SaveDecision::Allow) => None,
                Some(SaveDecision::Warn) => Some("plugin_feedback.save_check_warning"),
                Some(SaveDecision::Veto) => {
                    let failure = Failure::denied("save_vetoed");
                    self.editor_failure(
                        checks.save.invocation(),
                        &failure,
                        i18n::format(
                            "plugin_feedback.save_check_veto",
                            &[("check", &hook.label())],
                        ),
                        window,
                        cx,
                    );
                    return self.reject_prepared_save(checks.save, failure, window, cx);
                }
                None if Instant::now() >= deadline => Some("plugin_feedback.save_check_timeout"),
                None => Some("plugin_feedback.save_check_failed"),
            };
            if let Some(key) = notice {
                self.save_check_notice(&mut checks.save, &hook, key, window, cx);
            }
        }
        self.next_save_check(checks, window, cx);
    }

    fn save_check_notice(
        &mut self,
        save: &mut PendingSave,
        hook: &SaveHook,
        key: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        save.check_warned = true;
        self.editor_notice(
            (
                save.target.project.unwrap(),
                save.target.buffer_number.unwrap(),
            ),
            MessageLevel::Warning,
            i18n::format(key, &[("check", &hook.label())]),
            window,
            cx,
        );
    }
}
