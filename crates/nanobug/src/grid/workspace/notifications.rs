//! Passive workspace feedback, including file-open failures raised outside native callbacks.

use super::Workspace;
use crate::{
    grid::render::{Frame, GridLayer, MessageLevel, Panel, Rect},
    ui::components::grid_toast::GridToast,
};
use gpui::{AppContext, Context, Entity, Window};
use nanobug::commands::{Cancellation, Failure, Invocation, Status};
use nanobug::i18n;
use nanobug::plugins::session::{Key, State};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;

#[derive(serde::Deserialize)]
struct Message {
    message: String,
    level: Level,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Level {
    Info,
    Warning,
    Error,
}

pub(super) fn register_commands(
    registry: &mut super::command_bus::HostRegistry,
) -> nanobug::commands::CommandResult<()> {
    use nanobug::commands::{
        Definition, Execution, Failure, NoArgs, OriginKind, Parameter, Risk, TargetKind, Type,
    };
    registry.register_named::<Message, ()>(
        "notification.show",
        Definition::new("shell_commands.notify", TargetKind::Global)
            .visibility(nanobug::commands::Visibility::Workspace)
            .permission("notification.show")
            .risk(Risk::Low)
            .sources([
                OriginKind::User,
                OriginKind::Background,
                OriginKind::Composite,
                OriginKind::Macro,
            ])
            .parameter(Parameter::new("message", Type::String))
            .parameter(
                Parameter::new("level", Type::choices(["info", "warning", "error"]))
                    .default_value("info"),
            ),
        |_, _, request| {
            (!request.message.trim().is_empty())
                .then_some(())
                .ok_or_else(|| Failure::unavailable("empty_notification"))
        },
        |ws, ui, _, request| {
            let level = match request.level {
                Level::Info => MessageLevel::Info,
                Level::Warning => MessageLevel::Warning,
                Level::Error => MessageLevel::Error,
            };
            ws.show_notice(level, request.message, ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        "notification.dismiss",
        Definition::new("shell_commands.dismiss", TargetKind::Global)
            .permission("notification.dismiss")
            .risk(Risk::Low),
        |ws, _, _| {
            ws.latest_notification()
                .map(|_| ())
                .ok_or_else(|| Failure::unavailable("no_notification"))
        },
        |ws, ui, _, _| {
            if let Some(index) = ws.latest_notification() {
                ws.notifications.visible.remove(index);
                ui.cx.notify();
            }
            Execution::success(())
        },
    )
}

impl Workspace {
    fn latest_notification(&self) -> Option<usize> {
        self.notifications
            .visible
            .iter()
            .position(|item| self.notice_current(&item.owner))
    }
}

/// Passive file warnings retain their actual consumer through project and panel switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum FileWarningOwner {
    Editor(u64, u64),
    Manager(u64),
    Picker(gpui::EntityId),
}

pub(super) const MAX_NOTICES: usize = 5;

/// Scope both lifetime and duplicate detection to the original recipient.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Owner {
    Workspace(Option<u64>),
    CommandPrompt,
    TreeFilter,
    Cursor(Option<u64>),
    File(FileWarningOwner),
    FileProgress(FileWarningOwner),
    Picker(gpui::EntityId),
    Native(Key),
    Detached(Key),
    Trust(u64),
    PluginManager(super::plugins::ManagerRecipient, &'static str),
    PluginClose(Option<u64>, &'static str),
}

struct Notice {
    owner: Owner,
    toast: GridToast,
    panel: Entity<Panel>,
}

#[derive(Default)]
pub(super) struct Notifications {
    /// Oldest first until a native callback can start the dismissal timers.
    pending: VecDeque<(Owner, String)>,
    /// Newest first. Each panel identity is also its dismissal token.
    visible: VecDeque<Notice>,
    /// Nested or deferred callers may also have a generic failure handler.
    reported: VecDeque<(Cancellation, Failure)>,
    native_failures: BTreeMap<Key, (u64, String)>,
    detached_notices: BTreeMap<Key, (u64, u64)>,
}

impl Notifications {
    pub(super) fn is_prompt_notice(&self, panel: &Entity<Panel>) -> bool {
        self.visible
            .iter()
            .any(|item| item.panel == *panel && matches!(item.owner, Owner::CommandPrompt))
    }

    pub(super) fn clear_prompt_notices(&mut self) {
        self.clear(|owner| matches!(owner, Owner::CommandPrompt));
    }

    pub(super) fn clear_tree_filter_notices(&mut self) {
        self.clear(|owner| matches!(owner, Owner::TreeFilter));
    }

    pub(super) fn mark_reported(&mut self, request: &Invocation, failure: &Failure) {
        self.reported
            .push_front((request.call.cancellation().clone(), failure.clone()));
        self.reported.truncate(MAX_NOTICES);
    }

    pub(super) fn reported(&self, request: &Cancellation, failure: &Failure) -> bool {
        self.reported
            .iter()
            .any(|(owner, error)| owner.same_request(request) && error == failure)
    }

    fn duplicate(&self, owner: &Owner, level: MessageLevel, text: &str) -> bool {
        self.visible
            .iter()
            .any(|item| &item.owner == owner && item.toast.matches_message(level, text))
    }

    fn queue(&mut self, owner: Owner, message: String) {
        let text = message.replace(['\r', '\n', '\t'], " ");
        if self.duplicate(&owner, MessageLevel::Warning, &text)
            || self
                .pending
                .iter()
                .any(|(source, message)| source == &owner && message == &text)
        {
            return;
        }
        if self.pending.len() == MAX_NOTICES {
            self.pending.pop_front();
        }
        self.pending.push_back((owner, text));
    }

    fn clear(&mut self, matches: impl Fn(&Owner) -> bool) {
        self.pending.retain(|(owner, _)| !matches(owner));
        self.visible.retain(|item| !matches(&item.owner));
    }

    #[cfg(all(test, windows))]
    pub(super) fn latest(&self) -> Option<&GridToast> {
        self.visible.front().map(|item| &item.toast)
    }
}

/// Describe the rejected `path` by its extension without exposing unrelated filesystem errors.
pub(super) fn file_open_warning_text(path: &Path) -> String {
    let extension = path
        .extension()
        .filter(|extension| !extension.is_empty())
        .map(|extension| format!(".{}", extension.to_string_lossy().to_lowercase()))
        .unwrap_or_else(|| i18n::text("workspace.no_file_extension").to_owned());
    i18n::format(
        "workspace.file_type_unavailable",
        &[("extension", &extension)],
    )
}

impl Workspace {
    /// Show a passive file synchronization warning in the owning ordinary content area.
    pub(super) fn warn_file_change(
        &mut self,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.show_notice(MessageLevel::Warning, message, window, cx);
    }

    fn workspace_notice_owner(&self) -> Owner {
        self.file_picker.as_ref().map_or_else(
            || Owner::Workspace(self.projects.active_project().map(|p| p.plugin_scope)),
            |picker| Owner::Picker(picker.panel.entity_id()),
        )
    }

    fn present_notice(
        &mut self,
        owner: Owner,
        level: MessageLevel,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if message.trim().is_empty() {
            self.notifications.clear(|source| source == &owner);
            cx.notify();
            return;
        }
        if self.notifications.duplicate(&owner, level, &message) {
            return;
        }
        let panel = cx.new(|_| Panel::new(self.metrics));
        let id = panel.entity_id();
        let Some(toast) = GridToast::show(level, message, window, cx, move |workspace, cx| {
            workspace
                .notifications
                .visible
                .retain(|item| item.panel.entity_id() != id);
            cx.notify();
        }) else {
            return;
        };
        self.notifications.visible.push_front(Notice {
            owner,
            toast,
            panel,
        });
        self.notifications.visible.truncate(MAX_NOTICES);
        cx.notify();
    }

    fn show_owned_notice(
        &mut self,
        owner: Owner,
        level: MessageLevel,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // Earlier warnings enqueued without access to a Window must stay below this message.
        self.flush_notifications(window, cx);
        self.present_notice(owner, level, message, window, cx);
    }

    /// Cycling through all presets can revisit a name before its timer expires.
    /// Retain only the current preset and keep unrelated notifications in place.
    pub(super) fn show_cursor_notice(
        &mut self,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let owner = Owner::Cursor(self.projects.active_project().map(|p| p.plugin_scope));
        self.notifications.clear(|source| source == &owner);
        self.show_owned_notice(owner, MessageLevel::Info, message, window, cx);
    }

    pub(super) fn show_notice(
        &mut self,
        level: MessageLevel,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.show_owned_notice(self.workspace_notice_owner(), level, message, window, cx);
    }

    pub(super) fn warn_command_prompt(
        &mut self,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.show_owned_notice(
            Owner::CommandPrompt,
            MessageLevel::Warning,
            message,
            window,
            cx,
        );
    }

    pub(super) fn warn_shortcut(
        &mut self,
        label: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let owner = if self.tree_filter_active() {
            Owner::TreeFilter
        } else {
            self.workspace_notice_owner()
        };
        self.show_owned_notice(
            owner,
            MessageLevel::Warning,
            i18n::text(label).into(),
            window,
            cx,
        );
    }

    pub(super) fn clear_picker_notices(&mut self, id: gpui::EntityId) {
        self.notifications
            .clear(|owner| owner == &Owner::Picker(id));
    }

    pub(super) fn warn_restricted(&mut self, scope: u64, window: &Window, cx: &mut Context<Self>) {
        self.show_owned_notice(
            Owner::Trust(scope),
            MessageLevel::Warning,
            i18n::text("project_trust.blocked").into(),
            window,
            cx,
        );
    }

    pub(super) fn hit_restricted_notice(&self, position: gpui::Point<gpui::Pixels>) -> bool {
        let Some(trust) = self.notifications.visible.iter().find(|notice| {
            matches!(notice.owner, Owner::Trust(_)) && self.notice_current(&notice.owner)
        }) else {
            return false;
        };
        let id = trust.panel.entity_id();
        self.motion.toast_hit(id, position).unwrap_or_else(|| {
            // A shortcut may have just created the notification before its first native draw.
            self.notice_layout().iter().any(|(notice, area, _, _)| {
                notice.panel.entity_id() == id && area.pixels(self.metrics).contains(&position)
            })
        })
    }

    pub(super) fn clear_restricted_notice(&mut self) {
        self.notifications
            .clear(|owner| matches!(owner, Owner::Trust(_)));
    }

    pub(super) fn file_warning_viewport(&self, owner: FileWarningOwner) -> Option<Rect> {
        let project = self.projects.active_project();
        match owner {
            FileWarningOwner::Picker(id) => self
                .file_picker
                .as_ref()
                .filter(|picker| picker.panel.entity_id() == id)
                .map(|_| self.layout.visible_region(self.file_picker_layout().area)),
            FileWarningOwner::Manager(scope) => {
                let project = project.filter(|project| {
                    project.plugin_scope == scope
                        && project.manager.is_some()
                        && self.file_picker.is_none()
                })?;
                Some(
                    self.layout.visible_region(
                        project
                            .pane_regions_for_tabpage(project.active_page(), self.layout)
                            .0,
                    ),
                )
            }
            FileWarningOwner::Editor(scope, number) => {
                let project = project.filter(|project| {
                    project.plugin_scope == scope && self.file_picker.is_none()
                })?;
                self.editor_rects().into_iter().find_map(|(pane, area)| {
                    project
                        .editor_by_id(pane)
                        .filter(|editor| editor.vim().doc.buffer_number() == number)
                        .map(|_| self.layout.visible_region(area))
                })
            }
        }
        .filter(|area| area.w > 0 && area.h > 0)
    }

    pub(super) fn warn_owned_file_change(
        &mut self,
        owner: FileWarningOwner,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.show_owned_notice(
            Owner::File(owner),
            MessageLevel::Warning,
            message,
            window,
            cx,
        );
    }

    /// Completions belong to the saved buffer, even after another editor takes focus.
    /// Keep diagnostics for hidden files, but never replay a past success on reopening.
    pub(super) fn editor_notice(
        &mut self,
        (scope, number): (u64, u64),
        level: MessageLevel,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let owner = FileWarningOwner::Editor(scope, number);
        if self.file_warning_viewport(owner).is_some() {
            self.show_owned_notice(Owner::File(owner), level, message, window, cx);
        } else if level != MessageLevel::Info {
            self.queue_file_warning(owner, message);
        }
    }

    /// Suppress fallback text only for the same failed request, never a later call
    /// to the same command or an unrelated document that happens to be focused.
    pub(super) fn editor_failure(
        &mut self,
        request: &Invocation,
        failure: &Failure,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(scope), Some(number)) = (request.target.project, request.target.buffer_number)
        else {
            return;
        };
        let level = if failure.status == Status::Failed {
            MessageLevel::Error
        } else {
            MessageLevel::Warning
        };
        self.notifications.mark_reported(request, failure);
        self.editor_notice((scope, number), level, message, window, cx);
    }

    /// Give progress its own lifetime so a reply can retire it without hiding diagnostics.
    pub(super) fn editor_progress(
        &mut self,
        (scope, number): (u64, u64),
        message: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let owner = FileWarningOwner::Editor(scope, number);
        if message.is_empty() || self.file_warning_viewport(owner).is_some() {
            self.show_owned_notice(
                Owner::FileProgress(owner),
                MessageLevel::Info,
                message.into(),
                window,
                cx,
            );
        }
    }

    pub(super) fn manager_notice(
        &mut self,
        scope: u64,
        level: MessageLevel,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.show_owned_notice(
            Owner::File(FileWarningOwner::Manager(scope)),
            level,
            message,
            window,
            cx,
        );
    }

    /// Show a local-history failure without modifying content or taking keyboard focus.
    pub(super) fn warn_file_history(
        &mut self,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.warn_file_change(message, window, cx);
    }

    /// Credential editing and review share a protected keymap but have distinct notices.
    fn plugin_notice_mode(&self) -> &'static str {
        if self.plugins.manager_accepts_text() {
            "input"
        } else {
            self.plugin_manager_mode()
        }
    }

    /// Keep manager feedback over its own browser or dialog, including on the start page.
    pub(super) fn plugin_manager_notice(
        &mut self,
        level: MessageLevel,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(recipient) = self.plugin_manager_recipient() {
            let owner = Owner::PluginManager(recipient, self.plugin_notice_mode());
            self.show_owned_notice(owner, level, message, window, cx);
        }
    }

    /// Present close-service failures above the owning dialog without changing its rows or focus.
    pub(super) fn warn_plugin_close(
        &mut self,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let scope = self.projects.active_project().map(|p| p.plugin_scope);
        self.show_owned_notice(
            Owner::PluginClose(scope, self.plugin_notice_mode()),
            MessageLevel::Warning,
            message,
            window,
            cx,
        );
    }

    pub(super) fn warn_plugin_input(
        &mut self,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.plugin_close_warning_area().is_some() {
            self.warn_plugin_close(message, window, cx);
        } else {
            self.plugin_manager_notice(MessageLevel::Warning, message, window, cx);
        }
    }

    pub(super) fn plugin_manager_failure(
        &mut self,
        request: &Invocation,
        failure: Failure,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Failure {
        self.notifications.mark_reported(request, &failure);
        self.warn_plugin_input(message, window, cx);
        failure
    }

    pub(crate) fn warn_file_open(&mut self, path: &Path) {
        self.notifications
            .queue(self.workspace_notice_owner(), file_open_warning_text(path));
    }

    pub(super) fn warn_native_panel(&mut self, owner: Key, message: String) {
        self.notifications.queue(Owner::Native(owner), message);
    }

    /// Consume notice IDs on open and closed frames alike; closing never replays old feedback.
    pub(super) fn collect_detached_plugin_notices(
        &mut self,
        view: &nanobug::plugins::session::View,
    ) {
        self.notifications
            .detached_notices
            .retain(|key, _| view.surfaces.contains_key(key));
        for (key, surface) in &view.surfaces {
            let Some(panel) = &surface.frame.panel else {
                continue;
            };
            let Some(notice) = &panel.notice else {
                continue;
            };
            let identity = (surface.generation, notice.id);
            if self.notifications.detached_notices.get(key) == Some(&identity) {
                continue;
            }
            self.notifications
                .detached_notices
                .insert(key.clone(), identity);
            if panel.closed && key.instance.project == self.projects.active().plugin_scope {
                self.notifications
                    .queue(Owner::Detached(key.clone()), notice.message.clone());
            }
        }
    }

    /// Consume failures from the current session `view` once for the attached window.
    pub(super) fn collect_native_runtime_warning(
        &mut self,
        view: &nanobug::plugins::session::View,
    ) {
        self.notifications
            .native_failures
            .retain(|key, _| view.modules.contains_key(key));
        let Some(key) = self.native_warning_owner().cloned() else {
            return;
        };
        let Some(State::Failed(reason)) = view.modules.get(&key) else {
            self.notifications.native_failures.remove(&key);
            return;
        };
        let generation = view
            .surfaces
            .get(&key)
            .map_or(0, |surface| surface.generation);
        let failure = (generation, reason.clone());
        if self.notifications.native_failures.get(&key) == Some(&failure) {
            return;
        }
        let message = i18n::format(
            "workspace.plugin_runtime_failed",
            &[
                ("module", &key.instance.module),
                ("reason", &reason.lines().next().unwrap_or(reason)),
            ],
        );
        self.notifications
            .native_failures
            .insert(key.clone(), failure);
        self.warn_native_panel(key, message);
    }

    pub(super) fn clear_native_warning(&mut self) {
        self.notifications
            .clear(|owner| matches!(owner, Owner::Native(_)));
    }

    /// The active native attachment owns warnings even when another modal temporarily covers it.
    fn native_warning_owner(&self) -> Option<&Key> {
        let key = self.plugins.surface.key.as_ref()?;
        (key.instance.project == self.projects.active().plugin_scope
            && self.plugins.surface.native().is_some())
        .then_some(key)
    }

    fn notice_current(&self, owner: &Owner) -> bool {
        let project = self.projects.active_project().map(|p| p.plugin_scope);
        match owner {
            Owner::Workspace(scope) | Owner::Cursor(scope) => *scope == project,
            Owner::CommandPrompt => self.command_prompt.is_some(),
            Owner::TreeFilter => self.tree_filter_active(),
            Owner::Trust(scope) => Some(*scope) == project && self.project_restricted(*scope),
            Owner::Native(key) => self.native_warning_owner() == Some(key),
            Owner::Detached(key) => {
                Some(key.instance.project) == project
                    && self.notifications.detached_notices.contains_key(key)
            }
            Owner::File(file) | Owner::FileProgress(file) => {
                self.file_warning_viewport(*file).is_some()
            }
            Owner::PluginManager(recipient, mode) => {
                self.plugin_manager_recipient().as_ref() == Some(recipient)
                    && self.plugin_notice_mode() == *mode
            }
            Owner::PluginClose(scope, mode) => {
                *scope == project
                    && self.plugin_close_warning_area().is_some()
                    && self.plugin_notice_mode() == *mode
            }
            Owner::Picker(id) => self
                .file_picker
                .as_ref()
                .is_some_and(|p| p.panel.entity_id() == *id),
        }
    }

    pub(super) fn flush_notifications(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.notifications.visible.is_empty() {
            let mut visible = std::mem::take(&mut self.notifications.visible);
            visible.retain(|item| self.notice_current(&item.owner));
            self.notifications.visible = visible;
        }
        while let Some((owner, message)) = self.notifications.pending.pop_front() {
            if self.notice_current(&owner) {
                self.present_notice(owner, MessageLevel::Warning, message, window, cx);
            }
        }
    }

    fn notice_viewport(&self, owner: &Owner) -> Option<(Rect, usize)> {
        if !self.notice_current(owner) {
            return None;
        }
        // Covered notices keep their own deadline and can return when filtering ends.
        if self.tree_filter_active() && !matches!(owner, Owner::TreeFilter) {
            return None;
        }
        if self.plugin_popup_area().is_some()
            && !matches!(owner, Owner::PluginManager(..) | Owner::PluginClose(..))
        {
            return None;
        }
        let viewport = match owner {
            // Keep the warning above the question, clear of the centered dialog's controls.
            Owner::CommandPrompt => self.layout.visible_region(self.layout.pane_area()),
            Owner::File(file) | Owner::FileProgress(file) => self.file_warning_viewport(*file)?,
            Owner::PluginManager(..) | Owner::Cursor(_) if self.plugins.open => {
                self.layout.visible_region(self.plugin_manager_area())
            }
            Owner::PluginClose(..) => self
                .layout
                .visible_region(self.plugin_close_warning_area()?),
            Owner::Native(_) if self.plugin_surface_area().is_none() => return None,
            Owner::Picker(_) => {
                let picker = self.file_picker_layout();
                let viewport = self.layout.visible_region(picker.area);
                return Some((viewport, picker.preview.w.min(viewport.w)));
            }
            _ if self.file_picker.is_some() || self.plugin_close_warning_area().is_some() => {
                return None;
            }
            _ => self.layout.visible_region(self.layout.pane_area()),
        };
        Some((viewport, viewport.w))
    }

    /// Place newer messages first. Disjoint panes have independent upper-right anchors.
    fn notice_layout(&self) -> Vec<(&Notice, Rect, Rect, Frame)> {
        let mut placed: Vec<(&Notice, Rect, Rect, Frame)> = Vec::new();
        for notice in &self.notifications.visible {
            let Some((viewport, available)) = self.notice_viewport(&notice.owner) else {
                continue;
            };
            if available == 0 || viewport.w <= 4 || viewport.h == 0 {
                continue;
            }
            let (mut area, frame) = Frame::toast(&notice.toast, viewport, available, &self.spacing);
            for (_, above, _, _) in &placed {
                if above.x < area.x + area.w
                    && area.x < above.x + above.w
                    && area.y < above.y + above.h
                    && above.y < viewport.y + viewport.h
                {
                    area.y = above.y + above.h;
                }
            }
            if area.y + area.h <= viewport.y + viewport.h {
                placed.push((notice, area, viewport, frame));
            }
        }
        placed
    }

    pub(super) fn notification_layers(&self, cx: &mut Context<Self>) -> Vec<(GridLayer, Rect)> {
        self.notice_layout()
            .into_iter()
            .map(|(notice, area, viewport, frame)| {
                notice.panel.update(cx, |panel, cx| {
                    panel.set_appearance(self.metrics, cx);
                    panel.set(frame, cx);
                });
                (
                    GridLayer {
                        panel: notice.panel.clone(),
                        bounds: area.pixels(self.metrics),
                        clip: None,
                        feather: Default::default(),
                    },
                    viewport,
                )
            })
            .collect()
    }

    #[cfg(all(test, windows))]
    pub(super) fn notification_layer(&self, cx: &mut Context<Self>) -> Option<GridLayer> {
        self.notification_layers(cx)
            .into_iter()
            .next()
            .map(|(layer, _)| layer)
    }
}

#[cfg(all(test, windows))]
mod tests;
