//! Workspace adapter for prompts.

use super::*;
use crate::grid::workspace::input_fields;
use nanobug::commands::{
    Call, CommandResult, Definition, Execution, Failure, History, Invocation, NoArgs, Origin,
    OriginKind, Repeat, Risk, Source, TargetKind, Ui, declare_commands,
};

declare_commands! {
    pub(in crate::grid::workspace) fn register_credentials(registry: &mut super::super::command_bus::HostRegistry) {
        const BACKSPACE: Command<NoArgs, ()> = "credential.backspace" {
            definition: Definition::new("plugin_controls.credential_backspace", TargetKind::Global)
                .permission("credential.backspace")
                .sources([OriginKind::User])
                .repeat(Repeat::Allowed)
                .risk(Risk::Low),
            available: |ws, request, _| ws.credential_input_ready(request),
            handler: |ws, ui, _, _| {
                let input = ws.plugins.manager.prompt.as_mut().unwrap();
                if let Prompt::Credential { value, .. } = &mut input.kind
                    && let Some((start, _)) = value.grapheme_indices(true).next_back()
                {
                    // Replacing the whole allocation wipes the removed suffix too.
                    let mut prefix = Zeroizing::new(String::with_capacity(2048));
                    prefix.push_str(&value[..start]);
                    *value = prefix;
                }
                ws.plugin_refresh(ui.window, ui.cx);
                Execution::success(())
            },
        }
        const PASTE: Command<NoArgs, ()> = "credential.paste" {
            definition: input_fields::paste_definition(
                "credential.paste", "plugin_controls.credential_paste", TargetKind::Global),
            available: |ws, request, _| ws.credential_input_ready(request),
            handler: |ws, ui, _, _| {
                if let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) {
                    ws.plugin_commit(&Zeroizing::new(text), ui.window, ui.cx);
                }
                Execution::success(())
            },
        }
        const APPLY: Command<NoArgs, ()> = "plugins.update_credential" {
            // Apply commits the already reviewed host draft. Never accept the owner, slot, or
            // credential itself from a binding, command line, macro, or plugin.
            definition: Definition::new("plugin_manager.apply_credential", TargetKind::Global)
                .permission("plugins.update_credential")
                .sources([OriginKind::User])
                .history(History::Irreversible)
                .risk(Risk::Medium),
            available: |ws, request, _| ws.credential_ready(request),
            handler: |ws, ui, request, _| ws.apply_plugin_credential(ui, request),
        }
    }
}

impl Workspace {
    fn credential_input_ready(&self, request: &Invocation) -> CommandResult<()> {
        self.check_protected_response(
            request,
            self.credential_ui_active() && self.credential_field(),
        )
    }

    pub(in crate::grid::workspace) fn credential_ui_active(&self) -> bool {
        self.shortcut_modal() == Some("credential")
            && !self.plugins.file_busy
            && !self.plugins.credential_waiting
            && !self
                .plugins
                .close_draft
                .as_ref()
                .is_some_and(|close| close.waiting)
    }

    pub(super) fn credential_field(&self) -> bool {
        self.plugins
            .manager
            .prompt
            .as_ref()
            .is_some_and(|input| matches!(input.kind, Prompt::Credential { .. }))
    }

    /// A plugin must still hold Credentials, and may only receive its own declared secret slot.
    pub(in crate::grid::workspace) fn plugin_credential_access(
        &self,
        namespace: &str,
        slot: &str,
    ) -> bool {
        self.plugins.session.as_ref().is_some_and(|session| {
            session.view().installed.iter().any(|record| {
                record.release.manifest.identity().namespace() == namespace
                    && record.allows_credential(slot)
            })
        })
    }

    fn credential_ready(&self, request: &Invocation) -> CommandResult<()> {
        if !matches!(request.call.origin(), Origin::User(Source::Menu))
            || request.call.chain().count() != 1
        {
            return Err(Failure::denied("credential_review_required"));
        }
        let Some(draft) = self
            .plugins
            .credential_draft
            .as_ref()
            .filter(|_| self.plugins.open && !self.plugins.credential_waiting)
        else {
            return Err(Failure::unavailable("credential_draft_unavailable"));
        };
        if !self.plugins.session.as_ref().is_some_and(|session| {
            session
                .view()
                .installed
                .iter()
                .any(|record| draft.target.allows(record))
        }) {
            return Err(Failure::denied("credential_access_denied"));
        }
        Ok(())
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn finish_plugin_prompt(
        &mut self,
        cancel: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> bool {
        let Some(input) = self.plugins.manager.prompt.take() else {
            return false;
        };
        match input.kind {
            Prompt::Search if !cancel => self.plugins.manager.apply_search(input.value),
            Prompt::Credential { target, value } => {
                self.keymap.protected.cancel();
                self.plugins.composition.text.zeroize();
                if !value.is_empty() {
                    self.review_plugin_credential(target, value);
                }
            }
            _ => {}
        }
        self.plugins.composition.clear();
        true
    }

    pub(in crate::grid::workspace) fn review_plugin_credential(
        &mut self,
        target: CredentialTarget,
        value: Zeroizing<String>,
    ) {
        self.keymap.protected.cancel();
        self.plugins.credential_draft = Some(CredentialDraft { target, value });
        self.plugins.composition.text.zeroize();
        self.plugins.composition.clear();
        self.plugins.manager.selection = 0;
        self.plugins.manager.offset = 0;
    }

    pub(in crate::grid::workspace) fn edit_plugin_credential(&mut self) {
        if let Some(draft) = self.plugins.credential_draft.take() {
            self.keymap.protected.cancel();
            if self.plugins.credential_close.take().is_some() {
                self.settle_close(Err(nanobug::commands::Failure::cancelled()));
                self.forced_editor_close = None;
                self.plugins.resume_project_windows_after_close();
                self.plugins.open = true;
            }
            self.plugins.manager.prompt = Some(Input::new(
                Prompt::Credential {
                    target: draft.target,
                    value: draft.value,
                },
                String::new(),
            ));
        }
    }

    pub(in crate::grid::workspace) fn finish_credential_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = self.plugins.credential_close.take() {
            self.plugins.open = false;
            self.request_close(target, window, cx);
        }
    }

    pub(super) fn save_plugin_credential(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let job = self.invoke_command(APPLY, NoArgs {}, Call::user(Source::Menu), window, cx);
        if !matches!(
            job.status(),
            nanobug::commands::Status::Running | nanobug::commands::Status::Success
        ) {
            self.plugin_manager_notice(
                crate::grid::render::MessageLevel::Warning,
                i18n::text("command_prompt.credential_denied").into(),
                window,
                cx,
            );
        }
        job
    }

    fn apply_plugin_credential(
        &mut self,
        ui: Ui<'_, '_, Self>,
        request: &Invocation,
    ) -> Execution<()> {
        let Some(draft) = self.plugins.credential_draft.take() else {
            return Execution::failure(Failure::unavailable("credential_draft_unavailable"));
        };
        let (reply, response) = async_channel::bounded(1);
        if !self.plugins.send(Action::SetCredential {
            target: draft.target.clone(),
            value: draft.value.clone(),
            reply,
        }) {
            self.plugins.credential_draft = Some(draft);
            return Execution::failure(Failure::failed("credential_service_unavailable"));
        }
        let (job, completion) = request.pending();
        let recipient = self.plugin_manager_recipient();
        self.plugins.credential_waiting = true;
        ui.cx
            .spawn_in(ui.window, async move |workspace, cx| {
                let result = response
                    .recv()
                    .await
                    .unwrap_or_else(|_| Err("Credential store stopped".into()));
                let outcome = result
                    .as_ref()
                    .map(|_| ())
                    .map_err(|_| Failure::failed("credential_save_failed"));
                let _ = cx.update(|window, cx| {
                    workspace.update(cx, |workspace, cx| {
                        workspace.plugins.credential_waiting = false;
                        use crate::grid::render::MessageLevel;
                        let (level, message) = match result {
                            Ok(()) => {
                                workspace.finish_credential_close(window, cx);
                                (
                                    MessageLevel::Info,
                                    i18n::text("command_prompt.credential_saved").into(),
                                )
                            }
                            Err(error) => {
                                workspace.plugins.credential_draft = Some(draft);
                                (MessageLevel::Warning, error)
                            }
                        };
                        if let Err(failure) = &outcome {
                            workspace
                                .notifications
                                .mark_reported(completion.invocation(), failure);
                        }
                        if workspace.plugin_manager_recipient() == recipient {
                            workspace.plugin_manager_notice(level, message, window, cx);
                        }
                        workspace.plugin_refresh(window, cx);
                    })
                });
                completion.finish(outcome);
            })
            .detach();
        job
    }
}
