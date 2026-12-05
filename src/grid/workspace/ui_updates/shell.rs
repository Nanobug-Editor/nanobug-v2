//! One shell presentation binds window placement, local input ownership and action targets.
use super::super::{Workspace, layout::Focus};
use crate::grid::render::{GridLayer, Metrics, Rect};
use crate::ui::update::{HostPaint, HostView};
use gpui::{App, Bounds, EntityId, Pixels};
use nanobug_ui_model::{
    NodeKind, NodeSpec, PreparedResource, ResourceKind, ResourceRef, ResourceSlot,
};
use std::sync::Arc;

/// Captured by a painted action. Data-only refreshes keep it; a changed input owner invalidates it.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::grid::workspace) struct ShellStamp {
    tabs: u64,
    selected: usize,
    project: Option<u64>,
    page: usize,
    pane: usize,
    opening: u64,
    document_revision: u64,
    cursor: usize,
    focus: Option<Focus>,
    modal: bool,
    text_input: bool,
    metrics: Metrics,
    editor: Rect,
    manager: Rect,
}

#[derive(PartialEq)]
struct LayerKey(EntityId, u64, Bounds<Pixels>, Option<Bounds<Pixels>>);

/// All ordinary shell layers are drawn from this accepted placement, including start and footer.
pub(in crate::grid::workspace) struct ShellScene {
    pub stamp: ShellStamp,
    pub layers: Option<Vec<GridLayer>>,
    pub start: Vec<GridLayer>,
    keys: Vec<LayerKey>,
    tabs_revision: u64,
}

impl ShellScene {
    /// The root acknowledges only the exact child versions actually available to this paint pass.
    pub(in crate::grid::workspace) fn matches_layers(&self, cx: &App) -> bool {
        self.layers
            .iter()
            .flatten()
            .chain(&self.start)
            .zip(&self.keys)
            .all(|(layer, key)| layer.panel.read(cx).backdrop_revision() == key.1)
    }
}

#[derive(Default)]
pub(in crate::grid::workspace) struct ShellPublication {
    view: HostView<ShellScene>,
    version: u64,
}

#[cfg(all(test, windows))]
mod tests;
impl ShellPublication {
    fn publish(&mut self, scene: ShellScene) -> Arc<ShellScene> {
        if let Some(old) = self.view.accepted()
            && old.stamp == scene.stamp
            && old.keys == scene.keys
            && old.tabs_revision == scene.tabs_revision
        {
            return old;
        }
        self.version += 1;
        let resource = ResourceRef {
            id: "workspace-layers".into(),
            version: self.version,
            kind: ResourceKind::Frame,
        };
        let mut root = NodeSpec::new("workspace", NodeKind::Layout);
        root.resources
            .insert(ResourceSlot::Content, resource.clone());
        // Large glyph/document resources remain in their owning adapters. The shell retains handles.
        let bytes = scene.keys.len() * std::mem::size_of::<LayerKey>();
        self.view
            .publish(
                root,
                Arc::new(scene),
                vec![PreparedResource {
                    reference: resource,
                    bytes,
                }],
            )
            .expect("bounded workspace presentation")
    }
    pub(in crate::grid::workspace) fn begin_frame(&self) -> Option<HostPaint<ShellScene>> {
        self.view.begin_frame()
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn shell_stamp(&self) -> ShellStamp {
        let project = self.projects.active_project();
        ShellStamp {
            tabs: self.projects.revision,
            selected: self.projects.selected,
            project: project.map(|p| p.plugin_scope),
            page: project.map_or(0, |p| p.active_page()),
            pane: project.map_or(0, |p| p.active_editor_id()),
            opening: project.map_or(0, |p| p.editor.vim().doc.opening),
            document_revision: project.map_or(0, |p| p.editor.vim().doc.revision),
            cursor: project.map_or(0, |p| p.editor.vim().doc.cursor),
            focus: project.map(|p| p.focus),
            modal: self.modal_open(),
            text_input: self.accepts_native_text(),
            metrics: self.metrics,
            editor: self.layout.editor,
            manager: self.layout.tree,
        }
    }
    pub(in crate::grid::workspace) fn shell_action_is_current(&self, stamp: &ShellStamp) -> bool {
        *stamp == self.shell_stamp()
    }
    pub(in crate::grid::workspace) fn publish_shell_scene(
        &mut self,
        layers: Option<Vec<GridLayer>>,
        start: Vec<GridLayer>,
        cx: &App,
    ) -> Arc<ShellScene> {
        let keys = layers
            .iter()
            .flatten()
            .chain(&start)
            .map(|l| {
                LayerKey(
                    l.panel.entity_id(),
                    l.panel.read(cx).backdrop_revision(),
                    l.bounds,
                    l.clip,
                )
            })
            .collect();
        let scene = ShellScene {
            stamp: self.shell_stamp(),
            layers,
            start,
            keys,
            tabs_revision: self.tabs.backdrop_revision(cx),
        };
        self.shell_publication.publish(scene)
    }
}
