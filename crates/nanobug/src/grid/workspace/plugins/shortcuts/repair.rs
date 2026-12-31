//! User-owned shortcuts outlive a missing provider. Never install or enable a package implicitly.
use super::Workspace;
use crate::grid::windows::plugin_manager::{Detail, Page};
use gpui::{Context, Window};
use nanobug::plugins::package::command_namespace;

impl Workspace {
    pub(in crate::grid::workspace) fn missing_plugin_binding(
        &self,
        id: &str,
    ) -> Option<&'static str> {
        if self.command_registry().definition(id).is_some() {
            return None;
        }
        let namespace = command_namespace(id)?;
        let installed = self
            .plugins
            .view
            .installed
            .iter()
            .find(|record| record.release.manifest.identity().namespace() == namespace);
        Some(match installed {
            None => "plugin_feedback.binding_missing",
            Some(record) if !record.enabled => "plugin_feedback.binding_disabled",
            Some(_) => "plugin_feedback.binding_unavailable",
        })
    }

    pub(in crate::grid::workspace) fn repair_plugin_binding(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(namespace) = command_namespace(id) else {
            return;
        };
        self.plugins.manager.focus_source();
        self.plugins.manager.page = Page::Installed;
        if self
            .plugins
            .view
            .installed
            .iter()
            .any(|record| record.release.manifest.identity().namespace() == namespace)
        {
            self.plugins
                .manager
                .focus_detail(namespace.into(), Detail::Overview);
        }
        self.open_plugin_manager(window, cx);
    }
}
