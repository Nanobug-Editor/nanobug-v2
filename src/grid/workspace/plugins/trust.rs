//! One host-owned trust confirmation shared by all plugins in the current project.
use super::*;
use crate::{
    grid::render::{Frame, Rect},
    ui::{
        components::grid_confirm::{ButtonAlign, GridConfirm},
        mnemonic::Mnemonic,
        theme::{ACCENT, MUTED, TEXT},
    },
};
use gpui::{Modifiers, MouseButton, MouseDownEvent};
use nanobug::plugins::session::{Key, ProjectTrust, TrustChoice};

/// A fixed project identity and scope remain visible while its local decision is being saved.
pub(super) struct Dialog {
    /// Open project scope; switching projects can never apply this answer elsewhere.
    project: u64,
    /// Physical paths captured from the supervisor, rather than project-provided settings.
    status: ProjectTrust,
    /// Restore the plugin browser after managing trust from its central entry.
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

/// A localized confirmation answer or a request to leave the existing decision unchanged.
#[derive(Clone, Copy)]
enum Choice {
    Save(TrustChoice),
    Close,
}

/// Visible choices and rows for `dialog`; keyboard matching and pointer geometry share these captions.
fn choices(dialog: &Dialog) -> Vec<(usize, Choice, Mnemonic)> {
    let mut choices = vec![(
        7,
        Choice::Save(TrustChoice::Project),
        "project_trust.project",
    )];
    if dialog.status.parent.is_some() {
        choices.push((
            8,
            Choice::Save(TrustChoice::ParentDirectory),
            "project_trust.directory",
        ));
    }
    choices.push((
        9,
        Choice::Save(TrustChoice::Restricted),
        "project_trust.restrict",
    ));
    if dialog.status.trusted_directory.is_some() {
        choices.push((
            10,
            Choice::Save(TrustChoice::RemoveTrustedDirectory),
            "project_trust.remove_directory",
        ));
    }
    choices.push((11, Choice::Close, "project_trust.close"));
    choices
        .into_iter()
        .map(|(row, action, key)| (row, action, Mnemonic::parse(i18n::text(key))))
        .collect()
}

impl Workspace {
    /// Display pending first-use requests when the active project has no other modal interaction.
    pub(in crate::grid::workspace) fn maybe_prompt_project_trust(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.plugins
            .trust_presented
            .retain(|id| self.plugins.view.project_trust.contains_key(id));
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
                && !dialog.status.decided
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
        let Some(project) = active else {
            return;
        };
        if !self.modal_open()
            && self.plugins.view.trust_requests.contains(&project)
            && !self.plugins.trust_presented.contains(&project)
        {
            self.open_project_trust(window, cx);
        }
    }

    /// Open the current project's shared trust window, preserving the underlying browser and pane.
    pub(in crate::grid::workspace) fn open_project_trust(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        self.plugins.trust_presented.insert(project);
        self.plugins.trust_dialog = Some(Dialog {
            project,
            status,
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
            self.warn_file_change(i18n::text("project_trust.blocked").into(), window, cx);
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
        self.open_project_trust(window, cx);
        if let Some(dialog) = &mut self.plugins.trust_dialog {
            dialog.command = Some(command);
        }
        true
    }

    /// Use the existing independent dialog surface and Gaussian backdrop for project trust.
    pub(in crate::grid::workspace) fn project_trust_area(&self) -> Option<Rect> {
        self.plugins
            .trust_dialog
            .as_ref()
            .map(|_| self.corner_dialog(78, 14))
    }

    /// Render the exact project and optional parent directory, plus the shared mnemonic buttons.
    pub(in crate::grid::workspace) fn refresh_project_trust(&self, cx: &mut Context<Self>) {
        let Some(dialog) = &self.plugins.trust_dialog else {
            return;
        };
        let area = self.project_trust_area().unwrap();
        let spacing = &self.spacing;
        let slot = 2..area.w.saturating_sub(2);
        let mut frame = Frame::new(area.w, area.h);
        frame.border(i18n::text("project_trust.title"), true, false, spacing);
        frame.label(
            1,
            slot.clone(),
            i18n::text(if dialog.status.trusted {
                "project_trust.trusted"
            } else {
                "project_trust.restricted"
            }),
            ACCENT,
            spacing,
        );
        frame.label(
            2,
            slot.clone(),
            i18n::text("project_trust.description"),
            TEXT,
            spacing,
        );
        frame.label(
            3,
            slot.clone(),
            &spacing.ellipsize(
                &crate::ui::components::grid_file_row::display_path(&dialog.status.root),
                slot.len(),
            ),
            TEXT,
            spacing,
        );
        frame.label(
            4,
            slot.clone(),
            i18n::text("project_trust.parent"),
            MUTED,
            spacing,
        );
        if let Some(parent) = &dialog.status.parent {
            frame.label(
                5,
                slot.clone(),
                &spacing.ellipsize(
                    &crate::ui::components::grid_file_row::display_path(parent),
                    slot.len(),
                ),
                TEXT,
                spacing,
            );
        }
        if let Some(directory) = &dialog.status.trusted_directory {
            let label = i18n::format(
                "project_trust.directory_source",
                &[(
                    "path",
                    &crate::ui::components::grid_file_row::display_path(directory),
                )],
            );
            frame.label(
                6,
                slot.clone(),
                &spacing.ellipsize(&label, slot.len()),
                MUTED,
                spacing,
            );
        }
        for (row, choice, caption) in choices(dialog) {
            for button in GridConfirm::new([(choice, caption)]).slots(
                slot.clone(),
                ButtonAlign::Start,
                0,
                spacing,
            ) {
                frame.button(
                    row,
                    &button,
                    if dialog.waiting { MUTED } else { ACCENT },
                    spacing,
                );
            }
        }
        self.popup_panel
            .update(cx, |panel, cx| panel.set(frame, cx));
    }

    /// Consume command-mode `event` before plugin/editor mappings while the trust dialog is open.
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
        if dialog.waiting
            || event.is_held
            || key.modifiers.control
            || key.modifiers.alt
            || key.modifiers.platform
            || key.modifiers.function
        {
            return true;
        }
        let choice = if key.key == "escape" && key.modifiers == Modifiers::default() {
            Some(Choice::Close)
        } else {
            GridConfirm::new(
                choices(dialog)
                    .into_iter()
                    .map(|(_, choice, caption)| (choice, caption)),
            )
            .key(&key.key)
        };
        if let Some(choice) = choice {
            self.held_close_key = Some(key.key.clone());
            self.choose_project_trust(choice, window, cx);
        }
        true
    }

    /// Consume pointer input, activating only a visible button on a fresh left press.
    pub(in crate::grid::workspace) fn press_project_trust(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = &self.plugins.trust_dialog else {
            return false;
        };
        if dialog.waiting || event.button != MouseButton::Left || event.click_count != 1 {
            return true;
        }
        let area = self.project_trust_area().unwrap();
        let (x, y) = self.metrics.cell(event.position);
        if !area.contains(x, y) {
            return true;
        }
        let choice = choices(dialog)
            .into_iter()
            .find_map(|(row, choice, caption)| {
                if y != area.y + row {
                    return None;
                }
                GridConfirm::hit(
                    &GridConfirm::new([(choice, caption)]).slots(
                        2..area.w.saturating_sub(2),
                        ButtonAlign::Start,
                        0,
                        &self.spacing,
                    ),
                    x - area.x,
                )
            });
        if let Some(choice) = choice {
            self.choose_project_trust(choice, window, cx);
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
            Choice::Close if dialog.status.decided => {
                self.finish_project_trust(false, window, cx);
                return;
            }
            Choice::Close => TrustChoice::Restricted,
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
                session.send(Action::SetProjectTrust {
                    project,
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
                        Ok(()) => {
                            workspace.plugins.update_view();
                            workspace.finish_project_trust(
                                matches!(
                                    choice,
                                    TrustChoice::Project | TrustChoice::ParentDirectory
                                ),
                                window,
                                cx,
                            );
                        }
                        Err(error) => {
                            workspace.plugins.trust_dialog.as_mut().unwrap().waiting = false;
                            workspace.refresh_project_trust(cx);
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
            self.plugins.open = dialog.manager_was_open;
            self.plugins.trust_command = dialog.command.filter(|_| resume);
        }
        self.dialog_backdrop.invalidate();
        self.sync(window, cx);
        self.plugin_refresh(window, cx);
    }
}
