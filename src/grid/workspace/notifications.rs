//! Passive workspace feedback, including file-open failures raised outside native callbacks.

use super::Workspace;
use crate::{
    grid::render::{Frame, GridLayer, MessageLevel, Metrics, Panel, Rect},
    ui::components::grid_toast::GridToast,
};
use gpui::{AppContext, Context, Entity, Window};
use nanobug::i18n;
use nanobug::plugins::session::Key;
use std::path::{Path, PathBuf};

/// One queued file-open failure and the passive toast currently presented by this workspace.
pub(super) struct Notifications {
    /// Most recent failed path, retained until a callback can start the dismissal timer.
    pending_file: Option<PathBuf>,
    /// A native warning waiting for a callback, scoped to the live project/module attachment.
    pending_native: Option<(Key, String)>,
    /// Native owner of the visible warning; ordinary file warnings have no panel owner.
    native_owner: Option<Key>,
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
            native_owner: None,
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
    /// Show a local-history failure without modifying content or taking keyboard focus.
    pub(super) fn warn_file_history(&mut self, message: String, window: &Window, cx: &mut Context<Self>) {
        self.notifications.native_owner = None;
        self.notifications.plugin_close = false;
        self.notifications.toast = GridToast::show(MessageLevel::Warning, message, window, cx, |workspace, cx| {
            workspace.notifications.toast = None;
            cx.notify();
        });
        cx.notify();
    }
    /// Present close-service failures above the owning dialog without changing its rows or focus.
    pub(super) fn warn_plugin_close(
        &mut self,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.notifications.native_owner = None;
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
        let message = if let Some(path) = self.notifications.pending_file.take() {
            self.notifications.native_owner = None;
            Some(file_open_warning_text(&path))
        } else if let Some((pending_owner, message)) = self.notifications.pending_native.take() {
            (Some(&pending_owner) == owner.as_ref()).then(|| {
                self.notifications.native_owner = Some(pending_owner);
                message
            })
        } else {
            None
        };
        let Some(message) = message else {
            return;
        };
        self.notifications.plugin_close = false;
        self.notifications.toast = GridToast::show(
            MessageLevel::Warning,
            message,
            window,
            cx,
            |workspace, cx| {
                workspace.notifications.toast = None;
                workspace.notifications.native_owner = None;
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Message viewport and width match the picker preview when it owns the workspace.
    fn notification_viewport(&self) -> (Rect, usize) {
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
