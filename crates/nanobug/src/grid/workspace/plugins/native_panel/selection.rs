//! A keyboard burst changes the local list cursor immediately. Only its final
//! position is reported, before a gesture on that row or at the end of the turn.

use super::*;
use nanobug::plugins::session::Surface;
use nanobug_plugin_sdk::GridSurface;
use std::sync::Weak;

pub(in crate::grid::workspace::plugins) struct Selection {
    frame: Weak<GridSurface>,
    request: Box<Action>,
}

impl Selection {
    pub(super) fn new(surface: &Surface, request: Action) -> Self {
        Self {
            frame: Arc::downgrade(&surface.frame),
            request: Box::new(request),
        }
    }
}

impl PluginCoordinator {
    /// Do not coalesce activations, focus changes, pointer input or arbitrary bindings.
    pub(super) fn can_defer_selection(&self, request: &Action) -> bool {
        let Action::PanelAction {
            pane,
            action,
            argument,
            ..
        } = request
        else {
            return false;
        };
        self.surface
            .native()
            .is_some_and(|native| native.checkbox_cursor_report(pane, action, argument))
    }

    /// Even within a single turn another action can move focus or replace the panel.
    pub(in crate::grid::workspace::plugins) fn take_selection(&mut self) -> Option<Box<Action>> {
        let Selection { frame, request } = self.pending_selection.take()?;
        let Action::PanelAction {
            key,
            generation,
            surface_revision,
            panel_revision,
            ..
        } = &*request
        else {
            return None;
        };
        let surface = self.surface.accepted_surface()?;
        (!self.open
            && self.surface.focused
            && self.active == Some(key.instance.project)
            && self.surface.key.as_ref() == Some(key)
            && *generation == surface.generation
            && *surface_revision == surface.revision
            && self.surface.native()?.frame().revision == *panel_revision
            && frame.ptr_eq(&Arc::downgrade(&surface.frame))
            && self.can_defer_selection(&request))
        .then_some(request)
    }
}
