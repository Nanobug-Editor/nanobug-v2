//! Host-owned state, input layout and drawing for plugin-provided windows.

pub(in crate::grid) mod canvas;
pub(in crate::grid) mod native;
pub(in crate::grid) mod native_field;
mod view;

use crate::ui::components::grid_text_field::GridTextField;
use nanobug::plugins::session::{Key, Surface};
use nanobug_plugin_sdk::{Instance, canvas::Viewport};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::rc::Rc;

/// A plugin-provided view identified without its process-local project ID.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(in crate::grid) struct SurfaceSnapshot {
    /// Owning package namespace and manifest module ID.
    namespace: String,
    module: String,
    /// Whether the user was interacting with the window.
    pub(in crate::grid) focused: bool,
}

impl SurfaceSnapshot {
    /// Capture the stable owner from a live `key` and its current `focused` state.
    pub(in crate::grid) fn new(key: &Key, focused: bool) -> Self {
        Self {
            namespace: key.namespace.clone(),
            module: key.instance.module.clone(),
            focused,
        }
    }

    /// Match the same plugin and module in the reopened `project`.
    pub(in crate::grid) fn key(&self, project: u64) -> Key {
        Key {
            namespace: self.namespace.clone(),
            instance: Instance {
                project,
                module: self.module.clone(),
            },
        }
    }
}

/// Preserve confirmed text and its layout while the plugin publishes replacement scenes.
#[derive(Default)]
pub(in crate::grid) struct SurfaceWindow {
    /// Native pane state retained independently for each live project/module owner.
    native_panels: BTreeMap<Key, native::NativePanel>,
    /// Session instance supplying the retained plugin window.
    pub(in crate::grid) key: Option<Key>,
    /// Whether input is routed to the plugin's editable field.
    pub(in crate::grid) focused: bool,
    /// Host-confirmed text, preserved across replacement scenes and worker restarts.
    pub(in crate::grid) draft: String,
    /// Grapheme caret, selection and pointer interaction within the draft.
    pub(in crate::grid) field: GridTextField,
    /// Shaped text cache for the current scene, font and draft.
    pub(in crate::grid) native_field: Option<Rc<native_field::NativeField>>,
    /// Latest submitted draft awaiting acknowledgement in the published session view.
    pub(in crate::grid) pending_draft: Option<String>,
    /// Most recent drawable viewport sent to the plugin.
    pub(in crate::grid) viewport: Option<Viewport>,
    /// Monotonic identity used to reject scenes prepared for an older viewport.
    pub(in crate::grid) viewport_id: u64,
}

impl SurfaceWindow {
    /// Reset the host view when leaving its owner, keeping viewport IDs monotonic.
    pub(in crate::grid) fn clear_attachment(&mut self) {
        *self = Self {
            native_panels: std::mem::take(&mut self.native_panels),
            viewport_id: self.viewport_id,
            ..Self::default()
        };
    }

    /// Show `surface` from `key`, requesting focus only if the frame supports input.
    pub(in crate::grid) fn attach(&mut self, key: Key, surface: &Surface, focus: bool) {
        self.clear_attachment();
        self.focused = focus
            && (surface.frame.panel.is_some()
                || surface.frame.input.is_some()
                || surface
                    .frame
                    .canvas
                    .as_ref()
                    .is_some_and(|canvas| canvas.has_input()));
        self.draft.clone_from(&surface.draft);
        self.key = Some(key);
        self.sync_native(surface);
    }

    /// Reconcile a published native scene without replacing unrelated local input state.
    pub(in crate::grid) fn sync_native(&mut self, surface: &Surface) {
        let Some(key) = self.key.clone() else {
            return;
        };
        if let Some(frame) = &surface.frame.panel {
            self.native_panels
                .entry(key)
                .and_modify(|panel| panel.sync(frame, surface.generation, &surface.draft))
                .or_insert_with(|| {
                    native::NativePanel::new(frame, surface.generation, &surface.draft)
                });
        }
    }

    /// Current native panel, keyed by its live project and module rather than display title.
    pub(in crate::grid) fn native(&self) -> Option<&native::NativePanel> {
        self.native_panels.get(self.key.as_ref()?)
    }
    /// Mutable native panel for local input and smooth viewport animation.
    pub(in crate::grid) fn native_mut(&mut self) -> Option<&mut native::NativePanel> {
        self.native_panels.get_mut(self.key.as_ref()?)
    }

    /// Release pane documents when their session owner disappears; closing a live view retains them.
    pub(in crate::grid) fn retain_native(&mut self, mut live: impl FnMut(&Key) -> bool) {
        self.native_panels.retain(|key, _| live(key));
    }
}

pub(in crate::grid) use view::input_cell;

#[cfg(test)]
mod native_lifecycle_tests {
    use super::*;
    use nanobug_plugin_sdk::{
        GridSurface,
        panel::{Content, Layout, Pane, Panel, TextDocument},
    };
    use std::sync::Arc;

    /// A close retains same-owner editing, whereas removing the owner releases its documents.
    #[test]
    fn native_documents_follow_live_surface_owners() {
        let key = Key {
            namespace: "fixture".into(),
            instance: Instance {
                project: 1,
                module: "panel".into(),
            },
        };
        let panel = Panel {
            id: "retained".into(),
            layout: Layout::Pane { id: "text".into() },
            panes: vec![Pane {
                id: "text".into(),
                title: String::new(),
                on_focus: None,
                bindings: vec![],
                content: Content::Text {
                    document: TextDocument {
                        id: "draft".into(),
                        draft: true,
                        ..Default::default()
                    },
                },
            }],
            ..Default::default()
        };
        let surface = Surface {
            generation: 1,
            revision: 1,
            frame: Arc::new(GridSurface {
                panel: Some(panel),
                ..Default::default()
            }),
            drawing: None,
            draft: "retained draft".into(),
        };
        let mut window = SurfaceWindow::default();
        window.attach(key.clone(), &surface, true);
        window.clear_attachment();
        window.retain_native(|owner| owner == &key);
        assert_eq!(window.native_panels.len(), 1);
        window.attach(key, &surface, true);
        assert_eq!(
            window.native().unwrap().editor().unwrap().vim().doc.text,
            "retained draft"
        );
        window.clear_attachment();
        window.retain_native(|_| false);
        assert!(window.native_panels.is_empty());
    }
}
