//! A close response covers exactly the displayed request. Slow writes and path pickers
//! retain the same cancellation handle and never resume a replacement dialog.
use super::*;
use crate::grid::workspace::{
    command_bus::HostRegistry,
    file_commands::{SAVE, SaveArgs},
};
use nanobug::commands::{
    Call, CommandResult, Completion, Definition, Execution, Failure, History, Invocation, Origin,
    OriginKind, Parameter, Risk, Status, Target, TargetKind, Type, Ui, declare_commands,
};

#[derive(serde::Serialize, serde::Deserialize)]
struct Answer {
    choice: Choice,
}

declare_commands! {
    pub(in crate::grid::workspace) fn register_commands(registry: &mut HostRegistry) {
        const RESPOND: Command<Answer, ()> = "close.respond" {
            definition: Definition::new("commands.close_respond", TargetKind::Global)
                .sources([OriginKind::User])
                .permission("close.respond")
                .history(History::Irreversible)
                .parameter(Parameter::new("choice", Type::choices(["save","save_all","discard","discard_all","cancel"])))
                .risk(Risk::Medium),
            available: available,
            handler: respond,
        }
    }
}

fn available(ws: &Workspace, invocation: &Invocation, answer: &Answer) -> CommandResult<()> {
    if invocation.call.chain().count() != 1
        || ws.shortcut_modal() != Some("editor_close")
        || !matches!(
            invocation.call.origin(),
            Origin::User(Source::Keyboard | Source::Pointer | Source::Menu)
        )
    {
        return Err(Failure::denied("close_confirmation_required"));
    }
    let close = ws
        .editor_close
        .as_ref()
        .ok_or_else(|| Failure::unavailable("no_close_request"))?;
    if close.picking_path
        || close.waiting.is_some() && answer.choice != Choice::Cancel
        || close.pending.len() < 2 && matches!(answer.choice, Choice::SaveAll | Choice::DiscardAll)
    {
        return Err(Failure::unavailable("close_choice_unavailable"));
    }
    Ok(())
}

struct Flow {
    choice: Choice,
    call: Call,
    done: Completion<()>,
}

fn respond(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    invocation: &Invocation,
    answer: Answer,
) -> Execution<()> {
    let (execution, done) = invocation.pending();
    let flow = Flow {
        choice: answer.choice,
        call: invocation.call.clone(),
        done,
    };
    let close = ws.editor_close.as_mut().unwrap();
    if let Some(previous) = close.waiting.replace(flow.call.cancellation().clone()) {
        previous.cancel();
    }
    ws.advance_close(flow, None, None, ui.window, ui.cx);
    execution
}

impl Workspace {
    pub(super) fn choose_editor_close(
        &mut self,
        choice: Choice,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.invoke_command(RESPOND, Answer { choice }, Call::user(source), window, cx);
    }

    pub(in crate::grid::workspace) fn saving_for_close(&self, call: &Call) -> bool {
        self.editor_close
            .as_ref()
            .and_then(|close| close.waiting.as_ref())
            .is_some_and(|waiting| waiting.same_request(call.cancellation()))
    }

    /// Cancellation of the original close is not an answer to its current prompt.
    /// Invalidate any outstanding save or path response before releasing the draft.
    pub(super) fn cancel_pending_close(&mut self) {
        if let Some(waiting) = self
            .editor_close
            .as_mut()
            .and_then(|close| close.waiting.take())
        {
            waiting.cancel();
        }
        self.abandon_close();
    }

    fn abandon_close(&mut self) {
        self.settle_close(Err(Failure::cancelled()));
        if self
            .editor_close
            .take()
            .is_some_and(|close| close.target.closes_project())
        {
            self.plugins.resume_project_windows_after_close();
        }
    }

    fn advance_close(
        &mut self,
        flow: Flow,
        mut path: Option<PathBuf>,
        mut result: Option<(Target, CommandResult<()>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settled = loop {
            if !self.saving_for_close(&flow.call) {
                break Err(Failure::cancelled());
            }
            if flow.choice == Choice::Cancel
                || flow.done.is_cancelled()
                || !self.close_current(self.editor_close.as_ref().unwrap().target)
            {
                self.abandon_close();
                break Ok(());
            }
            let close = self.editor_close.as_mut().unwrap();
            let snapshot = Snapshot::capture(&self.projects);
            let saved = if let Some((target, result)) = result.take() {
                if !close.snapshot.accepts_write(&snapshot, &target) {
                    self.abandon_close();
                    break Err(Failure::unavailable("stale_close"));
                }
                close.snapshot = snapshot;
                if let Err(error) = result {
                    close.waiting = None;
                    break Err(error);
                }
                let doc = close.pending[0].document(&self.projects);
                if doc.modified()
                    || target.save_generation.and_then(|n| n.checked_add(1))
                        != Some(doc.save_generation())
                {
                    self.abandon_close();
                    break Err(Failure::unavailable("close_not_safe"));
                }
                true
            } else {
                if close.snapshot != snapshot {
                    self.abandon_close();
                    break Err(Failure::unavailable("stale_close"));
                }
                false
            };
            match close.step(flow.choice, path.take(), saved, &mut self.projects) {
                Step::Done => {
                    let target = close.target;
                    self.editor_close = None;
                    self.finish_close(target, window, cx);
                    break Ok(());
                }
                Step::Pending if close.picking_path => {
                    let root = self.projects.project(close.pending[0].tab).root.clone();
                    self.pick_editor_save_path(flow, root, window, cx);
                    return;
                }
                Step::Pending => {
                    close.waiting = None;
                    if close.error.is_some() {
                        break Err(Failure::failed("duplicate_draft"));
                    }
                    break Ok(());
                }
                Step::Save(buffer, path) => {
                    let target = buffer.target(&self.projects);
                    let call = flow.call.clone().with_target(target.clone());
                    let save = self.invoke_command(
                        SAVE,
                        SaveArgs {
                            path,
                            ..Default::default()
                        },
                        call,
                        window,
                        cx,
                    );
                    if save.status() == Status::Running {
                        cx.spawn_in(window, async move |view, cx| {
                            let result = save.wait().await;
                            let _ = cx.update(|window, cx| {
                                view.update(cx, |ws, cx| {
                                    ws.advance_close(
                                        flow,
                                        None,
                                        Some((target, result)),
                                        window,
                                        cx,
                                    );
                                })
                            });
                        })
                        .detach();
                        return;
                    }
                    result = Some((target, save.into_ready().expect("completed write")));
                }
            }
        };
        if settled.as_ref().is_err_and(|e| {
            e.status != Status::Cancelled
                && e.code != super::super::file_commands::UNFORMATTED
                && !self.notifications.reported(flow.call.cancellation(), e)
        }) {
            let message = self
                .editor_close
                .as_mut()
                .and_then(|c| c.error.take())
                .unwrap_or_else(|| i18n::text("editor_close.save_failed").into());
            self.show_notice(MessageLevel::Error, message, window, cx);
        }
        flow.done.finish(settled);
        self.sync(window, cx);
    }

    fn pick_editor_save_path(
        &self,
        flow: Flow,
        root: PathBuf,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let picker = cx.prompt_for_new_path(&root, None);
        cx.spawn_in(window, async move |view, cx| {
            let result = picker.await.unwrap_or_else(|error| Err(error.into()));
            let _ = cx.update(|window, cx| {
                view.update(cx, |ws, cx| {
                    if !ws.saving_for_close(&flow.call) {
                        flow.done.finish(Err(Failure::cancelled()));
                        return;
                    }
                    let close = ws.editor_close.as_mut().unwrap();
                    close.picking_path = false;
                    match result {
                        Ok(Some(path)) => ws.advance_close(flow, Some(path), None, window, cx),
                        result => {
                            close.waiting = None;
                            let failure = if let Err(error) = result {
                                ws.show_notice(
                                    MessageLevel::Error,
                                    error.root_cause().to_string(),
                                    window,
                                    cx,
                                );
                                Failure::failed("path_picker_failed")
                            } else {
                                Failure::cancelled()
                            };
                            flow.done.finish(Err(failure));
                            ws.sync(window, cx);
                        }
                    }
                })
            });
        })
        .detach();
    }
}
