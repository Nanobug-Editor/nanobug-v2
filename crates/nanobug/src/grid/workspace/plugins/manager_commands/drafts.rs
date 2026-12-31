//! Await the existing drain, save, export or discard operation of this close attempt.
use super::*;
use crate::grid::workspace::plugins::{Action, DraftSubmission, Target};
use std::path::PathBuf;

type DraftCommand = Command<NoArgs, ()>;
const RETRY: DraftCommand = Command::new("plugins.retry_draft");
const EXPORT: DraftCommand = Command::new("plugins.export_draft");
const DISCARD: DraftCommand = Command::new("plugins.discard");

pub(super) fn register(registry: &mut HostRegistry) -> CommandResult<()> {
    for (cmd, title) in [
        (RETRY, "plugin_manager.retry_saving"),
        (EXPORT, "plugin_manager.export_close"),
        (DISCARD, "plugin_manager.discard_close"),
    ] {
        let def = definition(cmd.id, title)
            .sources([OriginKind::User])
            .history(History::Irreversible);
        let def = if cmd.id == DISCARD.id {
            def.risk(Risk::High).confirm_each_time()
        } else {
            def.risk(Risk::Medium)
        };
        registry.register(
            cmd,
            def,
            move |ws, req, _| {
                if !genuine(req) {
                    return Err(Failure::denied("user_confirmation_required"));
                }
                check(
                    ws.manager_ready()
                        && ws.plugins.composition.is_empty()
                        && ws.draft_command().is_some_and(|actual| actual.id == cmd.id),
                )
            },
            move |ws, ui, req, _| ws.submit_draft(cmd, req, ui),
        )?;
    }
    Ok(())
}

impl Workspace {
    pub(super) fn draft_command(&self) -> Option<DraftCommand> {
        let close = self.plugins.close_draft.as_ref()?;
        if close.waiting || close.submission.is_some() {
            return None;
        }
        if let Some(input) = &self.plugins.manager.prompt {
            return matches!(input.kind, Prompt::ExportDraft).then_some(EXPORT);
        }
        match self.selected_manager_action()? {
            Target::RetryDraftClose => Some(RETRY),
            Target::DiscardDraftClose => Some(DISCARD),
            _ => None,
        }
    }

    fn submit_draft(
        &mut self,
        cmd: DraftCommand,
        req: &Invocation,
        ui: Ui<'_, '_, Self>,
    ) -> Execution<()> {
        let Some(close) = &mut self.plugins.close_draft else {
            return Execution::failure(Failure::unavailable("plugin_close_missing"));
        };
        let export = if cmd.id == EXPORT.id {
            let input = self
                .plugins
                .manager
                .prompt
                .as_ref()
                .expect("validated export");
            let path = PathBuf::from(input.value.trim().trim_matches('"'));
            if !path.is_absolute() {
                return self.invalid_manager_input(req, "plugin_manager.invalid_export_path", ui);
            }
            Some(path)
        } else {
            None
        };
        let (window, cx) = (ui.window, ui.cx);
        let (task, done) = req.pending();
        let cancellation = req.call.cancellation().clone();
        let stop = cx.spawn_in(window, async move |workspace, cx| {
            cancellation.cancelled().await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |ws, cx| {
                    if ws
                        .plugins
                        .close_draft
                        .as_ref()
                        .and_then(|q| q.submission.as_ref())
                        .is_some_and(|submission| submission.done.is_cancelled())
                    {
                        ws.plugin_back();
                        ws.plugin_refresh(window, cx);
                    }
                })
            });
        });
        close.submission = Some(DraftSubmission {
            done,
            input: self.plugins.manager.prompt.take().map(Box::new),
            _stop: stop,
        });
        if let Some(path) = export {
            self.write_close_draft(Some(path), window, cx);
        } else if cmd.id == DISCARD.id {
            let scope = close.project;
            let (reply, receive) = async_channel::bounded(1);
            self.wait_draft_close(Action::DiscardDrafts(scope, reply), receive, window, cx);
        } else {
            self.advance_plugin_close(window, cx);
        }
        task
    }
}
