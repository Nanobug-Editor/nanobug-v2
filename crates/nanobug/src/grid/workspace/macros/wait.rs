//! Pause between inputs. No document transaction or mutable window borrow survives a wait.
use super::{Pause, Workspace};
use gpui::{Context, KeyDownEvent, Window};
use nanobug::commands::{CommandResult, Failure, Ui};
use std::time::Instant;

impl Workspace {
    pub(in crate::grid::workspace) fn resume_macro_sleep(
        &mut self,
        interrupted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(play) = self.playback.as_mut().filter(|p| p.sleeping) else {
            return;
        };
        play.sleeping = false;
        let result = if interrupted {
            Err(Failure::cancelled())
        } else {
            Ok(())
        };
        self.continue_macro(result, Ui::new(window, cx));
    }

    fn continue_macro(&mut self, result: CommandResult<()>, ui: Ui<'_, '_, Self>) {
        let play = self.playback.as_mut().expect("paused macro");
        play.deadline = None;
        play.resume = None;
        let next = result.and_then(|_| self.drive_macro(Ui::new(ui.window, ui.cx)));
        self.settle_macro(next, ui);
    }

    pub(super) fn settle_macro(&mut self, next: CommandResult<Pause>, ui: Ui<'_, '_, Self>) {
        if matches!(next, Ok(Pause::Confirm | Pause::Syntax(_))) {
            let play = self.playback.as_mut().expect("paused macro");
            let deadline = Instant::now() + play.limits.timeout;
            let timer = super::super::deadline::timeout(ui.cx.background_executor(), deadline);
            let token = play.root.call.cancellation().clone();
            play.deadline = Some(ui.cx.spawn_in(ui.window, async move |view, cx| {
                timer.await;
                let _ =
                    cx.update(|window, cx| {
                        view.update(cx, |ws, cx| {
                            if ws.playback.as_ref().is_some_and(|play| {
                                play.root.call.cancellation().same_request(&token)
                            }) {
                                ws.stop_macro(Failure::failed("macro_timeout"), window, cx);
                            }
                        })
                    });
            }));
        }
        if !matches!(next, Ok(Pause::Done) | Err(_))
            && let Some(play) = self.playback.as_mut().filter(|p| p.cancellation.is_none())
        {
            let token = play.root.call.cancellation().clone();
            play.cancellation = Some(ui.cx.spawn_in(ui.window, async move |view, cx| {
                token.cancelled().await;
                let _ = cx.update(|window, cx| {
                    view.update(cx, |ws, cx| {
                        if ws
                            .playback
                            .as_ref()
                            .is_some_and(|p| p.root.call.cancellation().same_request(&token))
                        {
                            ws.stop_macro(Failure::cancelled(), window, cx);
                        }
                    })
                });
            }));
            self.refresh_footer(ui.cx);
            ui.cx.notify();
        }
        match next {
            Ok(Pause::Yield) => {
                let play = self.playback.as_mut().unwrap();
                let timer = ui
                    .cx
                    .background_executor()
                    .timer(std::time::Duration::from_millis(1));
                play.resume = Some(ui.cx.spawn_in(ui.window, async move |view, cx| {
                    timer.await;
                    let _ = cx.update(|window, cx| {
                        view.update(cx, |ws, cx| {
                            ws.continue_macro(Ok(()), Ui::new(window, cx));
                        })
                    });
                }));
            }
            Ok(Pause::Confirm) => self.playback.as_mut().unwrap().confirming = true,
            Ok(Pause::Syntax(request)) => self.playback.as_mut().unwrap().syntax = Some(request),
            Ok(Pause::Sleep) => self.playback.as_mut().unwrap().sleeping = true,
            Ok(Pause::Wait(job)) => {
                let play = self.playback.as_mut().unwrap();
                let deadline = Instant::now() + play.limits.timeout;
                let timer = super::super::deadline::timeout(ui.cx.background_executor(), deadline);
                let token = play.root.call.cancellation().clone();
                play.resume = Some(ui.cx.spawn_in(ui.window, async move |view, cx| {
                    let result = job.wait_guarded_before(deadline, timer).await;
                    let _ = cx.update(|window, cx| {
                        view.update(cx, |ws, cx| {
                            if !ws.playback.as_ref().is_some_and(|play| {
                                play.root.call.cancellation().same_request(&token)
                            }) {
                                return;
                            }
                            if let Some(result) = result {
                                ws.continue_macro(result.map(drop), Ui::new(window, cx));
                            } else {
                                ws.stop_macro(Failure::failed("macro_timeout"), window, cx);
                            }
                        })
                    });
                }));
            }
            result => self.finish_macro(result.map(|_| ()), false, ui),
        }
    }

    pub(super) fn finish_macro(
        &mut self,
        result: CommandResult<()>,
        user_input: bool,
        ui: Ui<'_, '_, Self>,
    ) {
        let play = self.playback.take().unwrap();
        self.retire_interrupt(ui.window, ui.cx);
        if result.is_err() && self.current_file(&play.root.target) {
            self.discard_macro_prefix(ui.cx);
            self.with_document_history(&play.root, |ws| {
                ws.run_vim(
                    |vim, reg| {
                        if user_input {
                            vim.take_over_macro_input(reg)
                        } else {
                            vim.interrupt_macro(reg)
                        }
                    },
                    ui.window,
                    ui.cx,
                );
            });
        }
        self.refresh_footer(ui.cx);
        ui.cx.notify();
        self.release_sleep_keys(
            play.root.call.cancellation(),
            result.is_ok(),
            ui.window,
            ui.cx,
        );
        play.completion.finish(result);
    }

    pub(in crate::grid::workspace) fn apply_syntax_result(
        &mut self,
        request: u64,
        available: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>),
    ) {
        if !self
            .playback
            .as_ref()
            .is_some_and(|p| p.syntax == Some(request))
        {
            apply(self, window, cx);
            if !available {
                self.fail_macro_input(Failure::unavailable("syntax_unavailable"));
            }
            return;
        }
        self.playback.as_mut().unwrap().syntax = None;
        let result = self.checked_macro_target().and_then(|root| {
            self.with_document_history(&root, |ws| apply(ws, window, cx));
            root.record_document_write(self);
            if available {
                Ok(())
            } else {
                Err(Failure::unavailable("syntax_unavailable"))
            }
        });
        self.continue_macro(result, Ui::new(window, cx));
    }

    /// Only the real keyboard can enter this branch. Replayed keys remain in
    /// their frames, including when the substitution asks about another match.
    pub(super) fn macro_confirmation_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.playback.as_ref().is_some_and(|p| p.confirming) {
            return false;
        }
        if event.is_held {
            return true;
        }
        let root = match self.checked_macro_target() {
            Ok(root) => root,
            Err(error) => {
                self.settle_macro(Err(error), Ui::new(window, cx));
                return false;
            }
        };
        self.with_document_history(&root, |ws| ws.editor_key_down(event, window, cx));
        root.record_document_write(self);
        if !self
            .projects
            .active()
            .editor
            .vim()
            .substitute_confirmation_active()
        {
            let key = crate::ui::keys::chord(&event.keystroke);
            let result = if matches!(key.as_ref(), "y" | "a" | "l") {
                Ok(())
            } else {
                Err(Failure::cancelled())
            };
            self.playback.as_mut().unwrap().confirming = false;
            self.continue_macro(result, Ui::new(window, cx));
        }
        true
    }
}
