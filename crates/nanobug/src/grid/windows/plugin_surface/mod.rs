//! Host-owned state, input layout and drawing for plugin-provided windows.

pub(in crate::grid) mod canvas;
pub(in crate::grid) use super::native_panel as native;
mod legacy;
pub(in crate::grid) mod native_field;
mod native_hit;
mod view;
pub(in crate::grid) use legacy::{LegacyPaint, PaintedSurface};
#[cfg(test)]
mod publication_tests;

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

/// A retained native window's host navigation, scoped by the surrounding project Session.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(in crate::grid) struct NativeWindowSnapshot {
    owner: SurfaceSnapshot,
    navigation: native::NativePanelSnapshot,
}

/// Preserve confirmed text and its layout while the plugin publishes replacement scenes.
#[derive(Default)]
pub(in crate::grid) struct SurfaceWindow {
    native_hits: native_hit::NativeHits,
    legacy: BTreeMap<Key, legacy::LegacyPublication>,
    /// Common lifetime fence even when a module replaces a native panel with a Canvas.
    accepted_sources: BTreeMap<Key, (u64, u64)>,
    /// Accepted native metadata supplies action guards even after a newer reply is rejected.
    native_sources: BTreeMap<Key, Surface>,
    /// All native snapshots pass the shared publication boundary before local state is reconciled.
    publication: crate::ui::update::NativePublication,
    publication_owners: BTreeMap<Key, nanobug_ui_model::OwnerContext>,
    next_publication_owner: u64,
    /// Adapter failures before a native pane exists still use the window's ordinary toast route.
    publication_error: Option<String>,
    /// Native pane state retained independently for each live project/module owner.
    native_panels: BTreeMap<Key, native::NativePanel>,
    /// Cold navigation awaiting the corresponding plugin's first complete native frame.
    pending_native: BTreeMap<Key, native::NativePanelSnapshot>,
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
            legacy: std::mem::take(&mut self.legacy),
            accepted_sources: std::mem::take(&mut self.accepted_sources),
            native_sources: std::mem::take(&mut self.native_sources),
            publication: std::mem::take(&mut self.publication),
            publication_owners: std::mem::take(&mut self.publication_owners),
            next_publication_owner: self.next_publication_owner,
            native_panels: std::mem::take(&mut self.native_panels),
            pending_native: std::mem::take(&mut self.pending_native),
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

    /// Accept a complete legacy scene before reconciling any local window or input state.
    pub(in crate::grid) fn sync_native(&mut self, surface: &Surface) {
        let Some(key) = self.key.clone() else {
            return;
        };
        let source = (surface.generation, surface.revision);
        if let Some(previous) = self.accepted_sources.get(&key) {
            if source == *previous {
                return;
            }
            if source < *previous {
                self.publication_error = Some("插件场景版本已过期，保留当前界面".into());
                return;
            }
        }
        if surface.frame.panel.is_none() {
            match self.legacy.entry(key.clone()).or_default().accept(surface) {
                Err(error) => self.publication_error = Some(error),
                Ok(()) => {
                    self.accepted_sources.insert(key.clone(), source);
                    self.native_panels.remove(&key);
                    self.native_sources.remove(&key);
                    if let Some(owner) = self.publication_owners.remove(&key) {
                        self.publication.close_owner(owner);
                    }
                }
            }
            return;
        }
        if let Some(frame) = &surface.frame.panel {
            let generation = surface.generation.max(1);
            let previous = self.publication_owners.get(&key).copied();
            if previous.is_some_and(|owner| owner.generation > generation) {
                return;
            }
            if let Some(panel) = self.native_panels.get_mut(&key)
                && let Err(error) = panel.validate_publication(frame, surface.generation)
            {
                panel.set_error(error);
                return;
            }
            let restarting = previous.is_some_and(|owner| owner.generation != generation);
            let owner = if let Some(owner) = previous.filter(|owner| owner.generation == generation)
            {
                owner
            } else {
                self.next_publication_owner = self
                    .next_publication_owner
                    .checked_add(1)
                    .expect("UI owner exhausted");
                nanobug_ui_model::OwnerContext::new(self.next_publication_owner, generation)
            };
            if surface.publication.is_some() {
                // This declaration was atomically prepared by the same runtime in the Session.
                // Do not create a second local transaction or independently acknowledge its pixels.
                if let Some(previous) = previous {
                    self.publication.close_owner(previous);
                }
            } else {
                match self.publication.publish(owner, surface.revision, frame) {
                    Ok(false) => return,
                    Err(error) => {
                        if let Some(panel) = self.native_panels.get_mut(&key) {
                            panel.set_error(error);
                        } else {
                            self.publication_error = Some(error);
                        }
                        return;
                    }
                    Ok(true) => {}
                }
            }
            self.publication_owners.insert(key.clone(), owner);
            self.accepted_sources.insert(key.clone(), source);
            self.native_sources.insert(key.clone(), surface.clone());
            self.legacy.remove(&key);
            if let Some(previous) = previous.filter(|previous| *previous != owner) {
                self.publication.close_owner(previous);
            }
            let retained_draft = restarting
                .then(|| {
                    self.native_panels
                        .get(&key)
                        .and_then(native::NativePanel::draft_text)
                        .map(str::to_owned)
                })
                .flatten();
            let draft = retained_draft.as_deref().unwrap_or(&surface.draft);
            match self.native_panels.entry(key.clone()) {
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    entry.get_mut().sync(frame, surface.generation, draft);
                }
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let mut panel = native::NativePanel::new(frame, surface.generation, draft);
                    if let Some(snapshot) = self.pending_native.remove(&key) {
                        panel.restore_navigation(snapshot);
                    }
                    entry.insert(panel);
                }
            }
        }
    }

    pub(in crate::grid) fn begin_publication_frame(
        &self,
    ) -> Option<crate::ui::update::PaintCompletion> {
        if let Some(frame) = self
            .accepted_surface()
            .and_then(|source| source.publication.clone())
        {
            return Some(crate::ui::update::PaintCompletion::shared(frame));
        }
        self.publication
            .begin_frame(*self.publication_owners.get(self.key.as_ref()?)?)
    }

    /// Route local navigation to the shared presentation epoch without republishing guest data.
    pub(in crate::grid) fn invalidate_native(&self) {
        if let Some(owner) = self
            .key
            .as_ref()
            .and_then(|key| self.publication_owners.get(key))
        {
            self.publication.invalidate_local(*owner);
        }
    }

    pub(in crate::grid) fn accepted_surface(&self) -> Option<&Surface> {
        self.native_sources
            .get(self.key.as_ref()?)
            .or_else(|| self.accepted_legacy())
    }

    pub(in crate::grid) fn take_publication_error(&mut self) -> Option<String> {
        self.publication_error.take()
    }

    pub(in crate::grid) fn accepted_legacy(&self) -> Option<&Surface> {
        self.legacy.get(self.key.as_ref()?)?.accepted()
    }
    pub(in crate::grid) fn painted_legacy(&self) -> Option<PaintedSurface> {
        self.legacy.get(self.key.as_ref()?)?.painted()
    }
    pub(in crate::grid) fn begin_legacy_frame(
        &self,
        bounds: gpui::Bounds<gpui::Pixels>,
        input: Option<gpui::Bounds<gpui::Pixels>>,
    ) -> Option<LegacyPaint> {
        self.legacy
            .get(self.key.as_ref()?)?
            .begin_frame(bounds, input)
    }

    #[cfg(all(test, windows))]
    pub(in crate::grid) fn publication_settled(&self) -> bool {
        self.publication.settled()
    }

    /// Capture inactive as well as attached windows so closing a popup does not erase its position.
    pub(in crate::grid) fn native_project_snapshot(
        &self,
        project: u64,
    ) -> Vec<NativeWindowSnapshot> {
        let mut snapshots = self
            .pending_native
            .iter()
            .filter(|(key, _)| key.instance.project == project)
            .map(|(key, navigation)| (key.clone(), navigation.clone()))
            .collect::<BTreeMap<_, _>>();
        snapshots.extend(
            self.native_panels
                .iter()
                .filter(|(key, _)| key.instance.project == project)
                .map(|(key, panel)| (key.clone(), panel.navigation_snapshot())),
        );
        snapshots
            .into_iter()
            .take(64)
            .map(|(key, navigation)| NativeWindowSnapshot {
                owner: SurfaceSnapshot::new(&key, false),
                navigation,
            })
            .collect()
    }

    /// Stage cold-start navigation without replacing newer in-memory UI state on project switches.
    pub(in crate::grid) fn restore_native_project(
        &mut self,
        project: u64,
        snapshots: Vec<NativeWindowSnapshot>,
    ) {
        for snapshot in snapshots.into_iter().take(64) {
            let key = snapshot.owner.key(project);
            if !self.native_panels.contains_key(&key) {
                self.pending_native
                    .entry(key)
                    .or_insert(snapshot.navigation);
            }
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
        self.legacy.retain(|key, _| live(key));
        self.accepted_sources.retain(|key, _| live(key));
        self.native_sources.retain(|key, _| live(key));
        self.native_panels.retain(|key, _| live(key));
        self.publication_owners.retain(|key, owner| {
            if live(key) {
                true
            } else {
                self.publication.close_owner(*owner);
                false
            }
        });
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

    #[test]
    fn closed_native_navigation_survives_project_reopen_without_storing_contents() {
        let key = Key {
            namespace: "fixture".into(),
            instance: Instance {
                project: 1,
                module: "main".into(),
            },
        };
        let frame: Panel = serde_json::from_value(serde_json::json!({
            "id":"history", "focus":"diff", "layout":{"type":"pane","id":"diff"},
            "panes":[{"id":"diff","title":"Diff","content":{"type":"text","document":{
                "id":"snapshot-a", "revision":2, "text":"private text\nnext", "read_only":true
            }}}]
        }))
        .unwrap();
        let surface = Surface {
            publication: None,
            generation: 1,
            revision: 1,
            drawing: None,
            draft: String::new(),
            frame: Arc::new(GridSurface {
                panel: Some(frame),
                ..Default::default()
            }),
        };
        let mut window = SurfaceWindow::default();
        window.attach(key.clone(), &surface, true);
        window
            .native_mut()
            .unwrap()
            .editor_mut()
            .unwrap()
            .jump_to(14);
        let cursor = window.native().unwrap().editor().unwrap().vim().doc.cursor;
        window.clear_attachment();
        let saved = serde_json::to_string(&window.native_project_snapshot(1)).unwrap();
        assert!(!saved.contains("private text"));
        assert!(window.native_project_snapshot(2).is_empty());
        let mut restored = SurfaceWindow::default();
        restored.restore_native_project(2, serde_json::from_str(&saved).unwrap());
        assert_eq!(
            restored.native_project_snapshot(2).len(),
            1,
            "not-yet-opened navigation survives another save"
        );
        let mut new_key = key;
        new_key.instance.project = 2;
        restored.attach(new_key.clone(), &surface, true);
        assert_eq!(
            restored
                .native()
                .unwrap()
                .editor()
                .unwrap()
                .vim()
                .doc
                .cursor,
            cursor
        );
        restored
            .native_mut()
            .unwrap()
            .editor_mut()
            .unwrap()
            .jump_to(0);
        restored.restore_native_project(2, serde_json::from_str(&saved).unwrap());
        restored.attach(new_key, &surface, true);
        assert_eq!(
            restored
                .native()
                .unwrap()
                .editor()
                .unwrap()
                .vim()
                .doc
                .cursor,
            0,
            "live navigation wins over the saved snapshot"
        );
    }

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
                    }
                    .into(),
                },
            }],
            ..Default::default()
        };
        let surface = Surface {
            publication: None,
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
