//! Passive workspace feedback, including file-open failures raised outside native callbacks.

use super::Workspace;
use crate::{
    grid::render::{Frame, GridLayer, MessageLevel, Metrics, Panel, Rect},
    ui::components::grid_toast::GridToast,
};
use gpui::{AppContext, Context, Entity, Window};
use nanobug::i18n;
use nanobug::plugins::session::{Key, State};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Passive file warnings retain their actual consumer through project and panel switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum FileWarningOwner {
    Editor(u64, u64),
    Manager(u64),
    Picker(gpui::EntityId),
}

/// One queued file-open failure and the passive toast currently presented by this workspace.
pub(super) struct Notifications {
    /// Most recent failed path, retained until a callback can start the dismissal timer.
    pending_file: Option<PathBuf>,
    /// A native warning waiting for a callback, scoped to the live project/module attachment.
    pending_native: Option<(Key, String)>,
    /// Last consumed runtime failure per instance and generation, independent of toast expiry.
    native_failures: BTreeMap<Key, (u64, String)>,
    /// Closed plugin frames may report editor-command failures without opening their UI.
    detached_notices:BTreeMap<Key,(u64,u64)>,
    pending_detached:Option<(Key,String)>,
    detached_owner:Option<Key>,
    /// Native owner of the visible warning; ordinary file warnings have no panel owner.
    native_owner: Option<Key>,
    file_owner: Option<FileWarningOwner>,
    /// Only the host's blocked-command warning can open this project's trust manager.
    trust_owner: Option<u64>,
    /// A close-service warning belongs to the plugin manager dialog while it stays open.
    plugin_close: bool,
    /// Warning content and its independent two-second dismissal task.
    toast: Option<GridToast>,
    /// Retained glyphs for the upper-right message, independent of interactive popup panels.
    panel: Entity<Panel>,
}

impl Notifications {
    /// Allocate the passive message panel with the workspace's initial `metrics` through `cx`.
    pub(super) fn new(metrics: Metrics, cx: &mut Context<Workspace>) -> Self {
        Self {
            pending_file: None,
            pending_native: None,
            native_failures: BTreeMap::new(),
            detached_notices:BTreeMap::new(),pending_detached:None,detached_owner:None,
            native_owner: None,
            file_owner: None,
            trust_owner: None,
            plugin_close: false,
            toast: None,
            panel: cx.new(|_| Panel::new(metrics)),
        }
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
    pub(super) fn warn_file_change(&mut self, message: String, window: &Window, cx: &mut Context<Self>) {
        self.show_notice(MessageLevel::Warning, message, window, cx);
    }

    /// Show passive feedback in the current workspace without taking keyboard focus.
    pub(super) fn show_notice(&mut self, level: MessageLevel, message: String, window: &Window, cx: &mut Context<Self>) {
        self.notifications.trust_owner = None;
        self.notifications.detached_owner = None;
        self.notifications.file_owner = None;
        self.notifications.native_owner = None;
        self.notifications.plugin_close = false;
        self.notifications.toast = GridToast::show(
            level,
            message,
            window,
            cx,
            |workspace, cx| {
                workspace.notifications.toast = None;
                workspace.notifications.trust_owner = None;
                cx.notify();
            },
        );
        cx.notify();
    }

    pub(super) fn warn_restricted(&mut self, scope: u64, window: &Window, cx: &mut Context<Self>) {
        self.warn_file_change(i18n::text("project_trust.blocked").into(), window, cx);
        self.notifications.trust_owner = Some(scope);
    }

    pub(super) fn hit_restricted_notice(&self, position: gpui::Point<gpui::Pixels>) -> bool {
        let Some(scope) = self.notifications.trust_owner else {
            return false;
        };
        let Some(toast) = self.notifications.toast.as_ref() else {
            return false;
        };
        if self
            .projects
            .active_project()
            .is_none_or(|p| p.plugin_scope != scope)
        {
            return false;
        }
        let (viewport, available) = self.notification_viewport();
        viewport.w > 0
            && viewport.h > 0
            && toast
                .layout(viewport, available, &self.spacing)
                .0
                .pixels(self.metrics)
                .contains(&position)
    }

    pub(super) fn clear_restricted_notice(&mut self) {
        if self.notifications.trust_owner.take().is_some() {
            self.notifications.toast = None;
        }
    }

    pub(super) fn file_warning_viewport(&self, owner: FileWarningOwner) -> Option<Rect> {
        let project = self.projects.active_project();
        match owner {
            FileWarningOwner::Picker(id) => self.file_picker.as_ref().filter(|picker| picker.panel.entity_id() == id).map(|_| self.layout.visible_region(self.file_picker_layout().area)),
            FileWarningOwner::Manager(scope) => {
                let project = project.filter(|project| project.plugin_scope == scope && project.manager.is_some() && self.file_picker.is_none())?;
                Some(self.layout.visible_region(project.pane_regions_for_tabpage(project.active_page(), self.layout).0))
            }
            FileWarningOwner::Editor(scope, number) => {
                let project = project.filter(|project| project.plugin_scope == scope && self.file_picker.is_none())?;
                self.editor_rects().into_iter().find_map(|(pane, area)| project.editor_by_id(pane).filter(|editor| editor.vim().doc.buffer_number() == number).map(|_| self.layout.visible_region(area)))
            }
        }.filter(|area| area.w > 0 && area.h > 0)
    }

    pub(super) fn warn_owned_file_change(&mut self, owner: FileWarningOwner, message: String, window: &Window, cx: &mut Context<Self>) {
        self.warn_file_change(message, window, cx);
        self.notifications.file_owner = Some(owner);
    }

    pub(super) fn manager_notice(
        &mut self,
        scope: u64,
        level: MessageLevel,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.show_notice(level, message, window, cx);
        self.notifications.file_owner = Some(FileWarningOwner::Manager(scope));
    }

    /// Show a local-history failure without modifying content or taking keyboard focus.
    pub(super) fn warn_file_history(&mut self, message: String, window: &Window, cx: &mut Context<Self>) {
        self.warn_file_change(message, window, cx);
    }
    /// Present close-service failures above the owning dialog without changing its rows or focus.
    pub(super) fn warn_plugin_close(
        &mut self,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.notifications.file_owner = None;
        self.notifications.native_owner = None;
        self.notifications.trust_owner = None;
        self.notifications.plugin_close = true;
        self.notifications.toast = GridToast::show(
            MessageLevel::Warning,
            message,
            window,
            cx,
            |workspace, cx| {
                workspace.notifications.toast = None;
                workspace.notifications.plugin_close = false;
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Queue a warning for rejected `path` without requiring native context or changing focus.
    pub(crate) fn warn_file_open(&mut self, path: &Path) {
        self.notifications.pending_file = Some(path.to_owned());
    }

    /// Queue newly consumed panel `message` for its `owner`, without changing layout or focus.
    pub(super) fn warn_native_panel(&mut self, owner: Key, message: String) {
        self.notifications.pending_native = Some((owner, message));
    }

    /// Consume notice IDs on open and closed frames alike; closing never replays old feedback.
    pub(super) fn collect_detached_plugin_notices(&mut self,view:&nanobug::plugins::session::View){
        self.notifications.detached_notices.retain(|key,_|view.surfaces.contains_key(key));
        for (key,surface) in &view.surfaces {
            let Some(panel)=&surface.frame.panel else{continue;};let Some(notice)=&panel.notice else{continue;};
            let identity=(surface.generation,notice.id);
            if self.notifications.detached_notices.get(key)==Some(&identity){continue;}
            self.notifications.detached_notices.insert(key.clone(),identity);
            if panel.closed&&key.instance.project==self.projects.active().plugin_scope{
                self.notifications.pending_detached=Some((key.clone(),notice.message.clone()));
            }
        }
    }

    /// Consume failures from the current session `view` once for the attached window.
    pub(super) fn collect_native_runtime_warning(&mut self, view: &nanobug::plugins::session::View) {
        self.notifications.native_failures.retain(|key, _| view.modules.contains_key(key));
        let Some(key) = self.native_warning_owner().cloned() else { return; };
        let Some(State::Failed(reason)) = view.modules.get(&key) else {
            self.notifications.native_failures.remove(&key);
            return;
        };
        let generation = view.surfaces.get(&key).map_or(0, |surface| surface.generation);
        let failure = (generation, reason.clone());
        if self.notifications.native_failures.get(&key) == Some(&failure) { return; }
        let message = i18n::format("workspace.plugin_runtime_failed", &[
            ("module", &key.instance.module), ("reason", &reason.lines().next().unwrap_or(reason)),
        ]);
        self.notifications.native_failures.insert(key.clone(), failure);
        self.warn_native_panel(key, message);
    }

    /// Drop a native warning when its owning panel closes or its project is left.
    pub(super) fn clear_native_warning(&mut self) {
        self.notifications.pending_native = None;
        if self.notifications.native_owner.take().is_some() {
            self.notifications.toast = None;
        }
    }

    /// The active native attachment owns warnings even when another modal temporarily covers it.
    fn native_warning_owner(&self) -> Option<&Key> {
        let key = self.plugins.surface.key.as_ref()?;
        (key.instance.project == self.projects.active().plugin_scope
            && self.plugins.surface.native().is_some())
        .then_some(key)
    }

    /// Start the latest queued message's timer in `window` and repaint through `cx`.
    pub(super) fn flush_notifications(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.notifications.trust_owner.is_some_and(|scope| {
            self.projects
                .active_project()
                .is_none_or(|p| p.plugin_scope != scope)
                || !self.project_restricted(scope)
        }) {
            self.clear_restricted_notice();
        }
        if self.notifications.detached_owner.as_ref().is_some_and(|key|key.instance.project!=self.projects.active().plugin_scope||!self.notifications.detached_notices.contains_key(key)){
            self.notifications.detached_owner=None;self.notifications.toast=None;
        }
        let owner = self.native_warning_owner().cloned();
        if self
            .notifications
            .native_owner
            .as_ref()
            .is_some_and(|shown| Some(shown) != owner.as_ref())
        {
            self.notifications.native_owner = None;
            self.notifications.toast = None;
        }
        // Fresh notice IDs can describe the same background failure. Keep the original timer
        // only for the same owner; changing owners must still present the new context's warning.
        let previous_owner = (self.notifications.native_owner.clone(), self.notifications.detached_owner.clone(),
            self.notifications.file_owner, self.notifications.plugin_close);
        let message = if let Some(path) = self.notifications.pending_file.take() {
            self.notifications.native_owner = None;
            self.notifications.detached_owner = None;
            Some(file_open_warning_text(&path))
        } else if let Some((pending_owner, message)) = self.notifications.pending_native.take() {
            (Some(&pending_owner) == owner.as_ref()).then(|| {
                self.notifications.native_owner = Some(pending_owner);
                self.notifications.detached_owner = None;
                message
            })
        } else if let Some((key,message))=self.notifications.pending_detached.take(){
            (key.instance.project==self.projects.active().plugin_scope&&self.notifications.detached_notices.contains_key(&key)).then(||{
                self.notifications.native_owner=None;self.notifications.detached_owner=Some(key);message
            })
        } else {
            None
        };
        let Some(message) = message else {
            return;
        };
        self.clear_restricted_notice();
        self.notifications.file_owner = None;
        self.notifications.plugin_close = false;
        let current_owner = (self.notifications.native_owner.clone(), self.notifications.detached_owner.clone(),
            self.notifications.file_owner, self.notifications.plugin_close);
        if previous_owner == current_owner && self.notifications.toast.as_ref()
            .is_some_and(|toast| toast.matches_message(MessageLevel::Warning, &message)) {
            return;
        }
        self.notifications.toast = GridToast::show(
            MessageLevel::Warning,
            message,
            window,
            cx,
            |workspace, cx| {
                workspace.notifications.toast = None;
                workspace.notifications.native_owner = None;
                workspace.notifications.detached_owner = None;
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Message viewport and width match the picker preview when it owns the workspace.
    fn notification_viewport(&self) -> (Rect, usize) {
        if let Some(area) = self.notifications.file_owner.and_then(|owner| self.file_warning_viewport(owner)) { return (area, area.w); }
        if self.notifications.plugin_close
            && let Some(area) = self.plugin_close_warning_area()
        {
            let viewport = self.layout.visible_region(area);
            (viewport, viewport.w)
        } else if self.file_picker.is_some() {
            let picker = self.file_picker_layout();
            let viewport = self.layout.visible_region(picker.area);
            (viewport, picker.preview.w.min(viewport.w))
        } else {
            let viewport = self.layout.visible_region(self.layout.pane_area());
            (viewport, viewport.w)
        }
    }

    /// Prepare a passive message layer through `cx`; the existing popup compositor clips its underlay.
    pub(super) fn notification_layer(&self, cx: &mut Context<Self>) -> Option<GridLayer> {
        if self.notifications.file_owner.is_some_and(|owner| self.file_warning_viewport(owner).is_none()) { return None; }
        if self.notifications.plugin_close && self.plugin_close_warning_area().is_none() {
            return None;
        }
        if let Some(owner) = &self.notifications.native_owner
            && (self.native_warning_owner() != Some(owner) || self.plugin_surface_area().is_none())
        {
            return None;
        }
        let toast = self.notifications.toast.as_ref()?;
        let (viewport, available) = self.notification_viewport();
        if viewport.w == 0 || viewport.h == 0 {
            return None;
        }
        let (area, frame) = Frame::toast(toast, viewport, available, &self.spacing);
        self.notifications.panel.update(cx, |panel, cx| {
            panel.set_appearance(self.metrics, cx);
            panel.set(frame, cx);
        });
        Some(GridLayer {
            panel: self.notifications.panel.clone(),
            bounds: area.pixels(self.metrics),
            clip: None,
        })
    }
}

#[cfg(all(test, windows))]
mod tests;
