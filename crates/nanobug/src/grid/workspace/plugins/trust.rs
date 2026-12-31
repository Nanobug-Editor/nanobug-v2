//! One host-owned trust confirmation shared by all plugins in the current project.
use super::commands::PendingCommand;
use super::*;
use crate::grid::workspace::{command_bus::HostRegistry, keyboard};
use crate::grid::{
    render::Rect,
    windows::project_trust::{Choice, Layout, Page},
};
use gpui::{MouseButton, MouseDownEvent};
use nanobug::{
    commands::{
        Call, Cancellation, CommandResult, Definition, Execution, Failure, History, Invocation,
        NoArgs, Origin, OriginKind, Parameter, Risk, Source, TargetKind, Type,
    },
    shortcuts::bindings::{Binding, Layer, Variables},
};
use serde_json::json;

#[derive(serde::Deserialize)]
struct Answer {
    choice: String,
}

const RESPOND: &str = "trust.respond";
const CHOICES: [(&str, &str); 7] = [
    ("project", "project_trust.project"),
    ("restricted", "project_trust.restrict"),
    ("review_parent", "project_trust.directory"),
    ("review_remove", "project_trust.remove_directory"),
    ("review_inherit", "project_trust.inherit"),
    ("confirm", "project_trust.yes_parent"),
    ("close", "project_trust.close"),
];

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<NoArgs, ()>(
        "trust.manage",
        Definition::new("project_trust.manage", TargetKind::Global)
            .permission("trust.manage")
            .risk(Risk::Low)
            .sources([OriginKind::User]),
        |ws, request, _| {
            let project = ws
                .projects
                .active_project()
                .filter(|_| ws.shortcut_modal().is_none())
                .ok_or_else(|| Failure::unavailable("trust_unavailable"))?;
            ws.check_trust_management(project.plugin_scope, &request.call)
        },
        |ws, ui, _, _| {
            ws.open_project_trust(Page::Manage, ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<Answer, ()>(
        RESPOND,
        Definition::new("project_trust.confirm", TargetKind::Global)
            .permission(RESPOND)
            .sources([OriginKind::User])
            .risk(Risk::Medium)
            .history(History::Irreversible)
            .parameter(Parameter::new(
                "choice",
                Type::choices(CHOICES.map(|(id, _)| id)),
            )),
        |ws, req, args| {
            if req.call.chain().count() != 1
                || !matches!(
                    req.call.origin(),
                    Origin::User(Source::Pointer | Source::Keyboard)
                )
            {
                return Err(Failure::denied("trust_requires_confirmation"));
            }
            let Some(dialog) = &ws.plugins.trust_dialog else {
                return Err(Failure::unavailable("trust_unavailable"));
            };
            if ws.shortcut_modal() != Some("trust")
                || dialog.waiting
                || dialog
                    .command
                    .as_ref()
                    .is_some_and(|cmd| cmd.token().is_cancelled())
                || !ws
                    .projects
                    .active_project()
                    .is_some_and(|p| p.plugin_scope == dialog.project)
                || ws
                    .trust_layout()
                    .and_then(|layout| layout.visible_choice(&args.choice))
                    .is_none()
            {
                return Err(Failure::unavailable("trust_choice_unavailable"));
            }
            Ok(())
        },
        |ws, ui, req, args| {
            let Some(choice) = ws
                .trust_layout()
                .and_then(|layout| layout.visible_choice(&args.choice))
            else {
                return Execution::failure(Failure::unavailable("trust_choice_unavailable"));
            };
            ws.choose_project_trust(choice, req, ui.window, ui.cx)
        },
    )
}

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    for (choice, label) in CHOICES {
        let args = json!({"choice":choice});
        for binding in keyboard::mnemonic_bindings("trust", i18n::text(label), RESPOND, args) {
            if binding
                .keys
                .to_string()
                .to_ascii_lowercase()
                .contains("alt+")
            {
                continue;
            }
            keys.push(binding.when(&format!("host.trust_{choice}")).unwrap());
        }
    }
    for key in ["Enter", "Escape"] {
        let binding = Binding::new(Layer::Profile, key, RESPOND)
            .unwrap()
            .modal("trust")
            .args(json!({"choice":"close"}));
        keys.push(if key == "Enter" {
            binding.when("host.trust_safe").unwrap()
        } else {
            binding
        });
    }
}

impl Workspace {
    /// Preflight the project menu before selecting a different tab or dismissing the menu.
    pub(in crate::grid::workspace) fn check_trust_management(
        &self,
        scope: u64,
        call: &Call,
    ) -> CommandResult<()> {
        if !call.permits("trust.manage") {
            return Err(Failure::denied("permission_denied"));
        }
        if !self.plugins.view.project_trust.contains_key(&scope) {
            return Err(Failure::unavailable("trust_unavailable"));
        }
        Ok(())
    }

    pub(in crate::grid::workspace) fn trust_variables(&self, vars: &mut Variables) {
        let Some(dialog) = &self.plugins.trust_dialog else {
            return;
        };
        let status = &dialog.status;
        for (id, active) in [
            (
                "project",
                !status.trusted && !matches!(dialog.page, Page::Confirm(_)),
            ),
            (
                "restricted",
                (!status.decided || status.trusted) && !matches!(dialog.page, Page::Confirm(_)),
            ),
            (
                "review_parent",
                dialog.page == Page::Manage
                    && status.trusted_directory.is_none()
                    && status.parent.is_some(),
            ),
            (
                "review_remove",
                dialog.page == Page::Manage && status.trusted_directory.is_some(),
            ),
            (
                "review_inherit",
                dialog.page == Page::Manage
                    && status.explicit
                    && status.trusted_directory.is_some(),
            ),
            ("confirm", matches!(dialog.page, Page::Confirm(_))),
            ("close", dialog.page != Page::First),
            ("safe", dialog.page != Page::Manage),
        ] {
            vars.set_host(&format!("trust_{id}"), active && !dialog.waiting)
                .unwrap();
        }
    }
}

use nanobug::plugins::session::{ProjectTrust, TrustChoice};

/// Prompt timing belongs to one tab opening. Only the supervisor decides whether tools can run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::grid::workspace) enum TrustPrompt {
    /// Check a newly opened directory once its saved and inherited choices are known.
    OnOpen,
    /// A standalone file or a previously resolved project can still request native tools.
    OnRequest,
    /// Ignore duplicate requests while a saved decision is reaching the workspace.
    Presented,
}

impl TrustPrompt {
    /// A saved decision consumes the opening check. Revoking it later isn't a new opening.
    fn should_prompt(&mut self, decided: bool, requested: bool) -> bool {
        match self {
            Self::OnOpen if decided => {
                *self = Self::OnRequest;
                false
            }
            Self::OnOpen => true,
            Self::OnRequest => requested && !decided,
            Self::Presented => false,
        }
    }
}

/// A fixed project identity and scope remain visible while its local decision is being saved.
pub(super) struct Dialog {
    /// Open project scope; switching projects can never apply this answer elsewhere.
    project: u64,
    /// Physical paths captured from the supervisor, rather than project-provided settings.
    status: ProjectTrust,
    page: Page,
    /// A deferred plugin command may originate in the plugin browser.
    manager_was_open: bool,
    /// Acknowledgement pending; repeated clicks and held keys cannot enqueue another write.
    waiting: bool,
    /// An explicit native-tool command held before dispatch, never replayed after it has run.
    command: Option<DeferredCommand>,
}

/// Preserve the original user command and installed generation while trust is being decided.
pub(super) struct DeferredCommand {
    pending: PendingCommand,
    // Dropped when the command is dispatched, rejected or superseded.
    _stop: gpui::Task<()>,
}

impl DeferredCommand {
    fn token(&self) -> &Cancellation {
        self.pending.invocation.call.cancellation()
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn awaiting_project_trust(&self, token: &Cancellation) -> bool {
        self.plugins
            .trust_dialog
            .as_ref()
            .and_then(|dialog| dialog.command.as_ref())
            .is_some_and(|command| command.token().same_request(token))
    }

    /// The decision, once submitted by the user, has a separate acknowledgement.
    /// Stop the pending command without changing that decision or any other dialog.
    pub(in crate::grid::workspace) fn cancel_trust_command(
        &mut self,
        token: &Cancellation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.awaiting_project_trust(token) {
            let dialog = self.plugins.trust_dialog.as_mut().unwrap();
            let command = dialog.command.take().unwrap();
            command.pending.finish.finish(Err(Failure::cancelled()));
            if !dialog.waiting {
                let dialog = self.plugins.trust_dialog.take().unwrap();
                if self
                    .projects
                    .active_project()
                    .is_some_and(|p| p.plugin_scope == dialog.project)
                {
                    self.plugins.open = dialog.manager_was_open;
                }
                self.sync(window, cx);
                self.plugin_refresh(window, cx);
            }
        } else if self
            .plugins
            .trust_command
            .as_ref()
            .is_some_and(|cmd| cmd.token().same_request(token))
        {
            let command = self.plugins.trust_command.take().unwrap();
            command.pending.finish.finish(Err(Failure::cancelled()));
        }
    }

    /// A missing decision never enables native execution.
    pub(in crate::grid::workspace) fn project_restricted(&self, scope: u64) -> bool {
        self.plugins
            .view
            .project_trust
            .get(&scope)
            .is_some_and(|state| !state.trusted)
    }

    /// Retire the previous tab's input owner before another key can arrive.
    /// An already-submitted decision is acknowledged independently by the session.
    pub(in crate::grid::workspace) fn retire_inactive_trust(&mut self) {
        let active = self
            .projects
            .active_project()
            .map(|project| project.plugin_scope);
        let dialog = self
            .plugins
            .trust_dialog
            .take_if(|dialog| Some(dialog.project) != active)
            .and_then(|dialog| dialog.command);
        let pending = self
            .plugins
            .trust_command
            .take_if(|command| Some(command.pending.command.key().instance.project) != active);
        for command in dialog.into_iter().chain(pending) {
            command
                .pending
                .finish
                .finish(Err(Failure::unavailable("stale_plugin_command")));
        }
    }

    /// Ask on first activation of a directory, deferring to any modal that already owns input.
    pub(in crate::grid::workspace) fn maybe_prompt_project_trust(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.retire_inactive_trust();
        let active = self
            .projects
            .active_project()
            .map(|project| project.plugin_scope);
        if self.plugins.trust_dialog.as_ref().is_some_and(|dialog| {
            !dialog.waiting
                && dialog.page == Page::First
                && self
                    .plugins
                    .view
                    .project_trust
                    .get(&dialog.project)
                    .is_some_and(|status| status.decided)
        }) {
            let resume = active
                .is_some_and(|id| self.plugins.view.project_execution.get(&id) == Some(&true));
            self.finish_project_trust(resume, window, cx);
        }
        if let Some(command) = &self.plugins.trust_command {
            if !command.pending.command.is_current(&self.plugins.view) {
                let command = self.plugins.trust_command.take().expect("deferred");
                command
                    .pending
                    .finish
                    .finish(Err(Failure::unavailable("stale_plugin_command")));
                self.warn_file_change(
                    i18n::text("project_trust.command_changed").into(),
                    window,
                    cx,
                );
            } else if active
                .is_some_and(|id| self.plugins.view.project_execution.get(&id) == Some(&true))
            {
                let command = self.plugins.trust_command.take().expect("deferred");
                self.dispatch_plugin_command(command.pending, window, cx);
            }
        }
        let Some(project) = self.projects.active_project_mut() else {
            return;
        };
        let scope = project.plugin_scope;
        let Some(status) = self.plugins.view.project_trust.get(&scope) else {
            return;
        };
        if project.trust_prompt.should_prompt(
            status.decided,
            self.plugins.view.trust_requests.contains(&scope),
        ) && !self.modal_open()
        {
            self.open_project_trust(Page::First, window, cx);
        }
    }

    fn open_project_trust(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self
            .projects
            .active_project()
            .map(|project| project.plugin_scope)
        else {
            return;
        };
        let Some(status) = self.plugins.view.project_trust.get(&project).cloned() else {
            return;
        };
        if self.plugins.trust_dialog.is_some() {
            return;
        }
        self.finish_text_input(window, cx);
        self.clear_restricted_notice();
        self.plugins.trust_dialog = Some(Dialog {
            project,
            status,
            page,
            manager_was_open: self.plugins.open,
            waiting: false,
            command: None,
        });
        self.plugins.open = false;
        self.dismiss_sequence_hint(cx);
        self.pane_resize = None;
        self.hovered_controls = None;
        if let Some(project) = self.projects.active_project_mut() {
            project.editor.stop_drag();
        }
        window.focus(&self.focus_handle, cx);
        self.sync_text_input(window, cx);
        self.refresh_project_trust(cx);
        self.update_cursor(window, cx);
        cx.notify();
    }

    /// Keep the original command handle, host context, target and cancellation across trust review.
    pub(super) fn defer_plugin_command_for_trust(
        &mut self,
        pending: PendingCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PendingCommand> {
        let project = pending.command.key().instance.project;
        if !pending.command.requires_trust()
            || self.plugins.view.project_execution.get(&project) == Some(&true)
        {
            return Some(pending);
        }
        let interactive = pending.invocation.call.interactive();
        if self
            .plugins
            .view
            .project_trust
            .get(&project)
            .is_none_or(|status| status.decided)
            || !interactive
        {
            if interactive {
                self.warn_restricted(project, window, cx);
            }
            pending
                .finish
                .finish(Err(Failure::denied("project_restricted")));
            return None;
        }
        if self.plugins.trust_dialog.is_none() && self.plugins.trust_command.is_none() {
            self.open_project_trust(Page::First, window, cx);
            if let Some(dialog) = &mut self.plugins.trust_dialog
                && dialog.project == project
            {
                let token = pending.invocation.call.cancellation().clone();
                let stop = cx.spawn_in(window, async move |workspace, cx| {
                    token.cancelled().await;
                    let _ = cx.update(|window, cx| {
                        workspace.update(cx, |ws, cx| ws.cancel_trust_command(&token, window, cx))
                    });
                });
                dialog.command = Some(DeferredCommand {
                    pending,
                    _stop: stop,
                });
                return None;
            }
        }
        pending
            .finish
            .finish(Err(Failure::unavailable("trust_busy")));
        None
    }

    /// The same centered rectangle owns drawing, native hit testing and the backdrop.
    pub(in crate::grid::workspace) fn project_trust_area(&self) -> Option<Rect> {
        let dialog = self.plugins.trust_dialog.as_ref()?;
        Some(dialog.page.area(Rect {
            w: self.layout.visible_cols,
            h: self.layout.visible_rows,
            ..Rect::default()
        }))
    }

    fn trust_layout(&self) -> Option<Layout> {
        let dialog = self.plugins.trust_dialog.as_ref()?;
        let hints = self.command_hints();
        Some(Layout::new(
            self.project_trust_area()?,
            dialog.page,
            &dialog.status,
            &self.spacing,
            |choice, _| hints.primary_for(RESPOND, &json!({"choice":choice.id()})),
        ))
    }

    pub(in crate::grid::workspace) fn refresh_project_trust(&self, cx: &mut Context<Self>) {
        let Some(dialog) = &self.plugins.trust_dialog else {
            return;
        };
        let hints = self.command_hints();
        let key = |choice: &str| {
            hints
                .primary_for(RESPOND, &json!({"choice":choice}))
                .unwrap_or_else(|| "—".into())
        };
        let frame = self.trust_layout().unwrap().draw(
            &dialog.status,
            self.plugins.view.project_trust.values(),
            dialog.waiting,
            &key("close"),
            &key("confirm"),
            &self.spacing,
        );
        self.popup_panel
            .update(cx, |panel, cx| panel.set(frame, cx));
    }

    /// Revoke a pending scope review when another window changes the rule it refers to.
    pub(super) fn project_trust_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.plugins.trust_dialog {
            if !dialog.waiting
                && dialog.page != Page::First
                && let Some(status) = self.plugins.view.project_trust.get(&dialog.project)
                && status != &dialog.status
            {
                dialog.status = status.clone();
                dialog.page = Page::Manage;
            }
            self.refresh_project_trust(cx);
        }
        self.refresh_footer(cx);
        cx.notify();
    }

    pub(in crate::grid::workspace) fn press_project_trust(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &self.plugins.trust_dialog else {
            return false;
        };
        if !dialog.waiting && event.button == MouseButton::Left && event.click_count == 1 {
            let (x, y) = self.metrics.cell(event.position);
            if let Some(choice) = self.trust_layout().unwrap().hit(x, y) {
                self.run_user_command(
                    RESPOND,
                    json!({"choice":choice.id()}),
                    Call::user(Source::Pointer),
                    window,
                    cx,
                );
            }
        }
        true
    }

    /// Leave a manual management window unchanged; a first-use dismissal persists Restricted Mode.
    pub(in crate::grid::workspace) fn cancel_project_trust(
        &mut self,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_user_command(
            RESPOND,
            json!({"choice":"close"}),
            Call::user(source),
            window,
            cx,
        );
    }

    /// Commit `choice` on the supervisor and close only after the local state reaches disk.
    fn choose_project_trust(
        &mut self,
        choice: Choice,
        req: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let Some(dialog) = &mut self.plugins.trust_dialog else {
            return Execution::success(());
        };
        if dialog.waiting {
            return Execution::success(());
        }
        let choice = match choice {
            Choice::Review(choice) => {
                dialog.page = Page::Confirm(choice);
                self.refresh_project_trust(cx);
                cx.notify();
                return Execution::success(());
            }
            Choice::Close => match dialog.page {
                Page::First => TrustChoice::Restricted,
                Page::Manage => {
                    self.finish_project_trust(false, window, cx);
                    return Execution::success(());
                }
                Page::Confirm(_) => {
                    dialog.page = Page::Manage;
                    self.refresh_project_trust(cx);
                    cx.notify();
                    return Execution::success(());
                }
            },
            Choice::Save(choice) => choice,
        };
        let project = dialog.project;
        let (reply, result) = async_channel::bounded(1);
        let sent = self
            .plugins
            .session
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Plugin session is unavailable"))
            .and_then(|session| {
                session.send(Action::ConfirmProjectTrust {
                    project,
                    expected: Box::new(dialog.status.clone()),
                    choice,
                    reply,
                })
            });
        if let Err(error) = sent {
            self.warn_file_change(error.to_string(), window, cx);
            return Execution::failure(Failure::failed("trust_save_failed"));
        }
        self.plugins.trust_dialog.as_mut().unwrap().waiting = true;
        self.refresh_project_trust(cx);
        let (execution, done) = req.pending();
        cx.spawn_in(window, async move |workspace, cx| {
            let result = result
                .recv()
                .await
                .unwrap_or_else(|_| Err("Project trust service stopped".into()));
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    if !workspace
                        .plugins
                        .trust_dialog
                        .as_ref()
                        .is_some_and(|dialog| dialog.project == project)
                    {
                        done.finish(Err(Failure::unavailable("stale_trust")));
                        return;
                    }
                    match result {
                        Ok(status) => {
                            workspace.plugins.update_view(&workspace.input_mappings);
                            let dialog = workspace.plugins.trust_dialog.as_mut().unwrap();
                            if dialog.page == Page::First {
                                workspace.finish_project_trust(status.trusted, window, cx);
                            } else {
                                dialog.status = status;
                                dialog.page = Page::Manage;
                                dialog.waiting = false;
                                workspace.refresh_project_trust(cx);
                                workspace.refresh_footer(cx);
                                cx.notify();
                            }
                            done.finish(Ok(()));
                        }
                        Err(error) => {
                            let dialog = workspace.plugins.trust_dialog.as_mut().unwrap();
                            dialog.waiting = false;
                            if dialog.page != Page::First {
                                dialog.page = Page::Manage;
                            }
                            workspace.project_trust_changed(cx);
                            workspace.warn_file_change(error, window, cx);
                            done.finish(Err(Failure::failed("trust_save_failed")));
                        }
                    }
                })
            });
        })
        .detach();
        execution
    }

    /// Restore the prior manager and native input ownership after a completed decision.
    fn finish_project_trust(&mut self, resume: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.plugins.trust_dialog.take() {
            if (dialog.page == Page::First || dialog.status.decided)
                && let Some(project) = self.projects.project_by_scope_mut(dialog.project)
            {
                project.trust_prompt = TrustPrompt::Presented;
            }
            self.plugins.open = dialog.manager_was_open;
            if resume {
                self.plugins.trust_command = dialog.command;
            } else if let Some(command) = dialog.command {
                command
                    .pending
                    .finish
                    .finish(Err(Failure::denied("project_restricted")));
            }
        }
        self.sync(window, cx);
        self.plugin_refresh(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::TrustPrompt;

    #[test]
    fn project_trust_on_open_does_not_need_a_tool_request() {
        let mut prompt = TrustPrompt::OnOpen;
        assert!(prompt.should_prompt(false, false));
        // A modal can postpone opening without consuming the initial check.
        assert!(prompt.should_prompt(false, true));
        assert!(!TrustPrompt::Presented.should_prompt(false, true));
    }

    #[test]
    fn project_trust_prior_decision_skips_open_and_stale_requests() {
        let mut prompt = TrustPrompt::OnOpen;
        assert!(!prompt.should_prompt(true, true));
        assert!(!prompt.should_prompt(false, false));
        assert!(prompt.should_prompt(false, true));
        assert!(!TrustPrompt::OnRequest.should_prompt(true, true));
    }
}
