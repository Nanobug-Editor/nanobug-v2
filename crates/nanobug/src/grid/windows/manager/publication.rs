//! Frozen Explorer row resources are shared by drawing and pointer hit testing.

use super::{Entry, Explorer, ManagerWindow};
use crate::grid::render::Metrics;
use crate::ui::{
    components::grid_tree::GridTree,
    update::{HostPaint, HostView},
};
use gpui::{Bounds, Pixels};
use nanobug_ui_model::*;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub(in crate::grid) struct TreeSnapshot {
    pub(super) entries: Arc<Vec<Entry>>,
    pub(super) geometry: Arc<GridTree>,
    pub(super) selected: usize,
    pub(super) ids: Arc<Vec<u64>>,
    pub(super) expanded: Arc<HashSet<PathBuf>>,
    pub(super) marked: Arc<HashSet<PathBuf>>,
}

#[derive(Default)]
pub(super) struct TreePublication {
    view: HostView<TreeSnapshot>,
    identities: EntityIdentities<PathBuf, bool>,
    source: Option<u64>,
    version: u64,
    pub(super) error: Option<String>,
    displayed: Arc<Mutex<Option<DisplayedTree>>>,
}

/// Exact geometry and immutable rows last painted; scroll animation doesn't change logical IDs.
#[derive(Clone)]
pub(super) struct DisplayedTree {
    pub(super) data: Arc<TreeSnapshot>,
    pub(super) body: Bounds<Pixels>,
    pub(super) metrics: Metrics,
    pub(super) scroll: f32,
}

pub(in crate::grid) struct TreePaint {
    publication: Option<HostPaint<TreeSnapshot>>,
    hit: DisplayedTree,
    displayed: Arc<Mutex<Option<DisplayedTree>>>,
}

impl TreePaint {
    pub(in crate::grid) fn finish(&self) -> bool {
        *self.displayed.lock().expect("displayed tree lock") = Some(self.hit.clone());
        self.publication.as_ref().is_some_and(HostPaint::finish)
    }
}

impl TreePublication {
    pub(super) fn prepare(&mut self, tree: &Explorer) -> Option<Arc<TreeSnapshot>> {
        let previous = self.view.accepted();
        let structural = previous.as_ref().is_none_or(|previous| {
            self.source != Some(tree.scan_generation) && *previous.entries != tree.entries
        });
        let contents_changed = structural
            || previous.as_ref().is_none_or(|previous| {
                *previous.expanded != tree.expanded || *previous.marked != tree.marked
            });
        if contents_changed {
            self.version = self.version.checked_add(1)?;
        }
        let (entries, geometry, ids) = if structural || previous.is_none() {
            // Forget confirmed missing children of still-expanded parents; collapsing is not deletion.
            if let Some(previous) = &previous {
                let present: HashSet<_> = tree
                    .entries
                    .iter()
                    .map(|entry| entry.path.as_path())
                    .collect();
                let removed: HashSet<_> = previous
                    .entries
                    .iter()
                    .filter(|entry| {
                        !present.contains(entry.path.as_path())
                            && entry.path.parent().is_some_and(|parent| {
                                tree.expanded.contains(parent) && present.contains(parent)
                            })
                    })
                    .map(|entry| entry.path.as_path())
                    .collect();
                self.identities
                    .retain(|path, _| !path.ancestors().any(|parent| removed.contains(parent)));
            }
            let ids: Vec<_> = tree
                .entries
                .iter()
                .map(|entry| {
                    self.identities
                        .identify(entry.path.clone(), entry.directory)
                })
                .collect();
            (
                Arc::new(tree.entries.clone()),
                Arc::new(GridTree::from_preorder(
                    tree.entries
                        .iter()
                        .enumerate()
                        .map(|(i, entry)| (i, entry.depth)),
                )),
                Arc::new(ids),
            )
        } else {
            let previous = previous.as_ref()?;
            (
                previous.entries.clone(),
                previous.geometry.clone(),
                previous.ids.clone(),
            )
        };
        let expanded = previous
            .as_ref()
            .filter(|old| *old.expanded == tree.expanded)
            .map_or_else(
                || Arc::new(tree.expanded.clone()),
                |old| old.expanded.clone(),
            );
        let marked = previous
            .as_ref()
            .filter(|old| *old.marked == tree.marked)
            .map_or_else(|| Arc::new(tree.marked.clone()), |old| old.marked.clone());
        let data = Arc::new(TreeSnapshot {
            entries,
            geometry,
            ids,
            selected: tree.selected,
            expanded,
            marked,
        });
        let rows = ResourceRef {
            id: "rows".into(),
            version: self.version,
            kind: ResourceKind::Rows,
        };
        let root = NodeSpec::new("explorer", NodeKind::Tree)
            .with_props(NodeProps {
                selection: data.ids.get(data.selected).map(|id| id.to_string()),
                ..Default::default()
            })
            .with_resource(ResourceSlot::Content, rows.clone());
        let prepared = if contents_changed {
            vec![PreparedResource {
                reference: rows,
                bytes: 0,
            }]
        } else {
            Vec::new()
        };
        match self.view.publish(root, data, prepared) {
            Ok(data) => {
                self.source = Some(tree.scan_generation);
                Some(data)
            }
            Err(error) => {
                self.error = Some(error);
                self.view.accepted()
            }
        }
    }

    pub(super) fn displayed(&self) -> Option<DisplayedTree> {
        self.displayed.lock().expect("displayed tree lock").clone()
    }
}

impl ManagerWindow {
    pub(in crate::grid) fn begin_publication_frame(
        &self,
        body: Bounds<Pixels>,
        metrics: Metrics,
    ) -> Option<TreePaint> {
        let publication = self.publication.borrow();
        Some(TreePaint {
            publication: publication.view.begin_frame(),
            displayed: publication.displayed.clone(),
            hit: DisplayedTree {
                data: publication.view.accepted()?,
                body,
                metrics,
                scroll: self.scroll.y().position(),
            },
        })
    }
    pub(in crate::grid) fn take_publication_error(&self) -> Option<String> {
        self.publication.borrow_mut().error.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::render::Rect;
    use gpui::{MouseDownEvent, point, px};

    /// A directory refresh between draw and click must not open the row's new occupant.
    #[test]
    fn reorder_keeps_ids_and_clicks_use_the_last_painted_entity() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let a = temp.path().join("b.rs");
        let b = temp.path().join("c.rs");
        std::fs::write(&a, "")?;
        std::fs::write(&b, "")?;
        let mut manager = ManagerWindow::new(temp.path().into());
        let area = Rect {
            x: 0,
            y: 0,
            w: 30,
            h: 12,
        };
        let metrics = Metrics {
            cw: 8.,
            lh: 16.,
            font_size: 14.,
            origin: point(px(0.), px(0.)),
        };
        let first = manager
            .publication
            .borrow_mut()
            .prepare(&manager.tree)
            .unwrap();
        manager
            .begin_publication_frame(ManagerWindow::body(area).pixels(metrics), metrics)
            .unwrap()
            .finish();
        let id = first.ids[2];
        manager.scroll.y_mut().snap(2, 0.);
        std::fs::write(temp.path().join("a.rs"), "")?;
        manager.refresh()?;
        assert_eq!(
            manager.scroll.y().first_cell(),
            3,
            "refresh retains the visible entity anchor"
        );
        let second = manager
            .publication
            .borrow_mut()
            .prepare(&manager.tree)
            .unwrap();
        assert_eq!(second.ids[3], id);
        let body = ManagerWindow::body(area);
        let event = MouseDownEvent {
            position: metrics.at((body.x + 2) as f32, body.y as f32 + 2.5),
            click_count: 2,
            ..Default::default()
        };
        let hit = manager
            .press(&event, area, metrics, Some(b.clone()), 0.)
            .unwrap();
        manager.select_row(hit.row);
        assert!(hit.activate);
        assert_eq!(manager.activate(), Some(b.clone()));
        assert_eq!(manager.tree.entries[manager.tree.selected].path, b);
        let selection = manager
            .publication
            .borrow_mut()
            .prepare(&manager.tree)
            .unwrap();
        assert!(Arc::ptr_eq(&second.entries, &selection.entries));
        assert!(Arc::ptr_eq(&second.geometry, &selection.geometry));
        manager.tree.toggle_mark();
        std::fs::remove_file(&b)?;
        std::fs::create_dir(&b)?;
        manager.tree.refresh()?;
        assert!(!manager.tree.marked.contains(&b));
        assert_eq!(
            manager.tree.selected, 0,
            "a different entity kind cannot inherit selection"
        );
        let replaced = manager
            .publication
            .borrow_mut()
            .prepare(&manager.tree)
            .unwrap();
        let index = replaced
            .entries
            .iter()
            .position(|entry| entry.path == b)
            .unwrap();
        assert_ne!(replaced.ids[index], id);
        Ok(())
    }
}
