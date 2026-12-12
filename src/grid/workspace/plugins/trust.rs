//! One host-owned trust confirmation shared by all plugins in the current project.
use super::*;
use crate::grid::{
    render::Rect,
    windows::project_trust::{Choice, Layout, Page},
};
use gpui::{MouseButton, MouseDownEvent};
use nanobug::plugins::session::{Key, ProjectTrust, TrustChoice};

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
    /// Original module and project address.
    key: Key,
    /// Manifest command identifier selected by the user.
    id: String,
    /// File/selection context captured before opening the confirmation.
    argument: serde_json::Value,
    /// Installed package identity; an update invalidates the pending command.
    digest: String,
    /// Running worker identity; recovery cannot silently reuse the old command.
    generation: Option<u64>,
}

impl Workspace {
    /// A missing decision never enables native execution.
    pub(in crate::grid::workspace) fn project_restricted(&self, scope: u64) -> bool {
        self.plugins
            .view
            .project_trust
            .get(&scope)
            .is_some_and(|state| !state.trusted)
    }

    /// Ask on first activation of a directory, deferring to any modal that already owns input.
    pub(in crate::grid::workspace) fn maybe_prompt_project_trust(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self
            .projects
            .active_project()
            .map(|project| project.plugin_scope);
        if self
            .plugins
            .trust_dialog
            .as_ref()
            .is_some_and(|dialog| Some(dialog.project) != active)
        {
            self.plugins.trust_dialog = None;
        }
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
            if Some(command.key.instance.project) != active {
                self.plugins.trust_command = None;
            } else if active
                .is_some_and(|id| self.plugins.view.project_execution.get(&id) == Some(&true))
            {
                let command = self.plugins.trust_command.take().unwrap();
                let current = self.plugins.view.installed.iter().any(|record| {
                    record.enabled
                        && record.release.manifest.identity().namespace() == command.key.namespace
                        && record.release.digest == command.digest
                }) && self
                    .plugins
                    .view
                    .runtime_status
                    .get(&command.key.namespace)
                    .map(|status| status.generation)
                    == command.generation;
                if current {
                    self.plugin_command_with_argument(
                        command.key,
                        command.id,
                        command.argument,
                        window,
                        cx,
                    );
                } else {
                    self.warn_file_change(
                        i18n::text("project_trust.command_changed").into(),
                        window,
                        cx,
                    );
                }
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

    pub(in crate::grid::workspace) fn manage_project_trust(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_project_trust(Page::Manage, window, cx);
        if self.plugins.trust_dialog.is_none() {
            self.warn_file_change(i18n::text("project_trust.missing").into(), window, cx);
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
        self.prefix = None;
        self.dismiss_sequence_hint(cx);
        self.pane_resize = None;
        self.hovered_controls = None;
        self.dialog_backdrop.invalidate();
        if let Some(project) = self.projects.active_project_mut() {
            project.editor.stop_drag();
        }
        window.focus(&self.focus_handle, cx);
        self.sync_text_input(window, cx);
        self.refresh_project_trust(cx);
        self.update_cursor(window, cx);
        cx.notify();
    }

    /// Hold a native-capable `key`/`id` command before dispatch, preserving `argument` until granted.
    /// A remembered refusal gives a passive notice; purely host/WASM plugins remain usable.
    pub(super) fn defer_plugin_command_for_trust(
        &mut self,
        key: &Key,
        id: &str,
        argument: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(record) = self.plugins.view.installed.iter().find(|record| {
            record.release.manifest.identity().namespace() == key.namespace
                && record
                    .grants
                    .contains(&nanobug_plugin_sdk::Permission::RunTool)
        }) else {
            return false;
        };
        if self
            .plugins
            .view
            .project_execution
            .get(&key.instance.project)
            == Some(&true)
        {
            return false;
        }
        let Some(status) = self.plugins.view.project_trust.get(&key.instance.project) else {
            return true;
        };
        if status.decided {
            self.warn_restricted(key.instance.project, window, cx);
            return true;
        }
        let command = DeferredCommand {
            key: key.clone(),
            id: id.into(),
            argument: argument.clone(),
            digest: record.release.digest.clone(),
            generation: self
                .plugins
                .view
                .runtime_status
                .get(&key.namespace)
                .map(|status| status.generation),
        };
        self.open_project_trust(Page::First, window, cx);
        if let Some(dialog) = &mut self.plugins.trust_dialog {
            dialog.command = Some(command);
        }
        true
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
        Some(Layout::new(
            self.project_trust_area()?,
            dialog.page,
            &dialog.status,
            &self.spacing,
        ))
    }

    pub(in crate::grid::workspace) fn refresh_project_trust(&self, cx: &mut Context<Self>) {
        let Some(dialog) = &self.plugins.trust_dialog else {
            return;
        };
        let frame = self.trust_layout().unwrap().draw(
            &dialog.status,
            self.plugins.view.project_trust.values(),
            dialog.waiting,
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

    pub(in crate::grid::workspace) fn project_trust_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &self.plugins.trust_dialog else {
            return false;
        };
        let key = &event.keystroke;
        if !dialog.waiting
            && !event.is_held
            && !key.modifiers.control
            && !key.modifiers.alt
            && !key.modifiers.platform
            && !key.modifiers.function
            && let Some(choice) = self.trust_layout().unwrap().key(&key.key)
        {
            self.held_close_key = Some(key.key.clone());
            self.choose_project_trust(choice, window, cx);
        }
        true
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
                self.choose_project_trust(choice, window, cx);
            }
        }
        true
    }

    /// Leave a manual management window unchanged; a first-use dismissal persists Restricted Mode.
    pub(in crate::grid::workspace) fn cancel_project_trust(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_project_trust(Choice::Close, window, cx);
    }

    /// Commit `choice` on the supervisor and close only after the local state reaches disk.
    fn choose_project_trust(
        &mut self,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.plugins.trust_dialog else {
            return;
        };
        if dialog.waiting {
            return;
        }
        let choice = match choice {
            Choice::Review(choice) => {
                dialog.page = Page::Confirm(choice);
                self.refresh_project_trust(cx);
                cx.notify();
                return;
            }
            Choice::Close => match dialog.page {
                Page::First => TrustChoice::Restricted,
                Page::Manage => {
                    self.finish_project_trust(false, window, cx);
                    return;
                }
                Page::Confirm(_) => {
                    dialog.page = Page::Manage;
                    self.refresh_project_trust(cx);
                    cx.notify();
                    return;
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
            return;
        }
        self.plugins.trust_dialog.as_mut().unwrap().waiting = true;
        self.refresh_project_trust(cx);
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
                        }
                        Err(error) => {
                            let dialog = workspace.plugins.trust_dialog.as_mut().unwrap();
                            dialog.waiting = false;
                            if dialog.page != Page::First {
                                dialog.page = Page::Manage;
                            }
                            workspace.project_trust_changed(cx);
                            workspace.warn_file_change(error, window, cx);
                        }
                    }
                })
            });
        })
        .detach();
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
            self.plugins.trust_command = dialog.command.filter(|_| resume);
        }
        self.dialog_backdrop.invalidate();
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
