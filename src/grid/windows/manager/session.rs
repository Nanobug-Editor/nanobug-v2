//! Keep tree selection, transfer history and pending input under the manager's ownership.

use super::{Explorer, ManagerWindow};
use gpui::Task;
use nanobug::animation::scroll::{GridScroll, ScrollInput};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
};

/// File-manager navigation saved relative to its project root.
#[derive(PartialEq, Eq, Deserialize, Serialize)]
pub(in crate::grid) struct ExplorerSnapshot {
    /// Older snapshots had a fixed root label and therefore always showed its children.
    #[serde(default)]
    root_collapsed: bool,
    /// Expanded directories, including branches nested below collapsed parents.
    expanded: BTreeSet<PathBuf>,
    /// Paths marked for batch selection.
    marked: BTreeSet<PathBuf>,
    /// Selected entry, identified by path so inserting a sibling keeps the selection stable.
    selected: Option<PathBuf>,
    /// First visible entry and a fallback row when that entry disappears.
    top: Option<PathBuf>,
    row: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Root selection/collapse survives a round trip, while old snapshots start expanded.
    #[test]
    fn root_navigation_round_trips_and_migrates_old_snapshots() -> anyhow::Result<()> {
        let project = tempfile::tempdir()?;
        std::fs::create_dir(project.path().join("src"))?;
        let mut manager = ManagerWindow::new(project.path().into());
        manager.key("enter", None);
        let saved = serde_json::to_value(manager.project_snapshot())?;
        let mut reopened = ManagerWindow::new(project.path().into());
        reopened.restore_project_snapshot(serde_json::from_value(saved)?);
        assert_eq!(reopened.tree.entries.len(), 1);
        assert_eq!(
            reopened.tree.entries[reopened.tree.selected].path,
            project.path()
        );
        reopened.key("enter", None);
        assert_eq!(reopened.tree.entries.len(), 2);

        let old = serde_json::json!({
            "expanded": [], "marked": [], "selected": "src", "top": "src", "row": 0,
        });
        reopened.restore_project_snapshot(serde_json::from_value(old)?);
        assert!(reopened.tree.expanded.contains(project.path()));
        assert_eq!(
            reopened.tree.entries[reopened.tree.selected].path,
            project.path().join("src")
        );
        assert_eq!(reopened.scroll.y().target(), 0);
        assert!(project_entry(project.path(), Path::new("../outside")).is_none());
        Ok(())
    }
}

/// Resolve a saved relative `path` within `root`; an empty path identifies the root node.
fn project_entry(root: &Path, path: &Path) -> Option<PathBuf> {
    path.components()
        .all(|part| matches!(part, Component::Normal(_)))
        .then(|| root.join(path))
}

impl ManagerWindow {
    /// Capture the Explorer's tree and viewport without retaining pending file operations.
    pub(in crate::grid) fn project_snapshot(&self) -> ExplorerSnapshot {
        let tree = &self.tree;
        let relative = |path: &Path| path.strip_prefix(&tree.root).ok().map(Path::to_path_buf);
        let at = |row: usize| {
            tree.entries
                .get(row)
                .and_then(|entry| relative(&entry.path))
        };
        let row = self.scroll.y().target();
        ExplorerSnapshot {
            root_collapsed: !tree.expanded.contains(&tree.root),
            expanded: tree
                .expanded
                .iter()
                .filter(|path| **path != tree.root)
                .filter_map(|path| relative(path))
                .collect(),
            marked: tree
                .marked
                .iter()
                .filter_map(|path| relative(path))
                .collect(),
            selected: at(tree.selected),
            top: at(row),
            row,
        }
    }

    /// Restore a saved Explorer under its current root, ignoring entries removed from disk.
    pub(in crate::grid) fn restore_project_snapshot(&mut self, snapshot: ExplorerSnapshot) {
        let tree = &mut self.tree;
        let resolve = |path: &Path| project_entry(&tree.root, path);
        tree.expanded = snapshot
            .expanded
            .iter()
            .filter_map(|path| resolve(path))
            .filter(|path| std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir()))
            .collect();
        if snapshot.root_collapsed {
            tree.expanded.remove(&tree.root);
        } else {
            tree.expanded.insert(tree.root.clone());
        }
        tree.marked = snapshot
            .marked
            .iter()
            .filter_map(|path| resolve(path))
            .filter(|path| *path != tree.root)
            .collect();
        if tree.refresh().is_err() {
            return;
        }
        let index = |path: Option<PathBuf>| {
            let path = project_entry(&tree.root, &path?)?;
            tree.entries.iter().position(|entry| entry.path == path)
        };
        tree.selected = index(snapshot.selected).unwrap_or(0);
        // A previously unscrolled tree must still show its project name after migration.
        let row = if snapshot.row == 0 {
            0
        } else {
            index(snapshot.top)
                .unwrap_or(snapshot.row)
                .min(tree.entries.len().saturating_sub(1))
        };
        self.scroll.y_mut().snap(row, 0.);
    }

    /// Inspect the visible tree without changing its selection or expansion state.
    pub(in crate::grid) fn tree(&self) -> &Explorer {
        &self.tree
    }

    /// Inspect the animated viewport for native placement and cursor effects.
    pub(in crate::grid) fn scroll(&self) -> &GridScroll {
        self.scroll.y()
    }

    /// Refresh directory contents while retaining path-based selection and marks.
    pub(in crate::grid) fn refresh(&mut self) -> anyhow::Result<()> {
        let row = self.scroll.y().first_cell();
        let anchor = self.tree.entries.get(row).map(|entry| (entry.path.clone(), entry.directory));
        self.tree.refresh()?;
        if row > 0 && let Some(next) = anchor.and_then(|(path, kind)| self.tree.entries.iter()
            .position(|entry| entry.path == path && entry.directory == kind)) {
            self.scroll.y_mut().rebase(next as isize - row as isize);
        }
        Ok(())
    }

    /// Select a visible `path`; leave the selection unchanged when it is absent.
    #[cfg(test)]
    pub(in crate::grid) fn select_path(&mut self, path: &Path) -> bool {
        if let Some(index) = self
            .tree
            .entries
            .iter()
            .position(|entry| entry.path == path)
        {
            self.tree.selected = index;
            true
        } else {
            false
        }
    }

    /// Reveal a fixture's path through the same expansion and refresh used by navigation.
    #[cfg(test)]
    pub(in crate::grid) fn reveal_path(&mut self, path: &Path) -> anyhow::Result<bool> {
        self.tree
            .expanded
            .extend(path.ancestors().skip(1).map(PathBuf::from));
        self.refresh()?;
        Ok(self.select_path(path))
    }

    /// Invalidate transfers touching `path` after an editor or another window changes it.
    pub(in crate::grid) fn invalidate_history(&mut self, path: &Path) {
        self.transfers.invalidate(path);
    }

    /// Stop waiting for a standalone undo when another input or focus change supersedes it.
    pub(in crate::grid) fn cancel_pending_undo(&mut self) {
        self.paste_timer = None;
    }

    /// Retain a delayed undo callback owned by the workspace's native event loop.
    pub(in crate::grid) fn schedule_undo(&mut self, task: Task<()>) {
        self.paste_timer = Some(task);
    }

    /// Cancel a partial repeat count without modifying selection.
    pub(in crate::grid) fn clear_count(&mut self) {
        self.count = 0;
    }

    /// Transfer the current nonzero repeat count to a workspace window command.
    pub(in crate::grid) fn take_window_count(&mut self) -> Option<usize> {
        let count = std::mem::take(&mut self.count);
        (count != 0).then_some(count)
    }

    /// Forget the first click when another window takes pointer input.
    pub(in crate::grid) fn clear_click(&mut self) {
        self.click = None;
    }

    /// Consume the prior click when deciding whether a pointer activation is a double click.
    pub(in crate::grid) fn take_click(&mut self) -> Option<PathBuf> {
        self.click.take()
    }

    /// Apply `input` at animation time `now` within `rows`, keeping selection and scroll together.
    pub(in crate::grid) fn track_view(
        &mut self,
        input: ScrollInput,
        rows: usize,
        now: f64,
    ) -> (bool, f32) {
        let (selected, delta) = self.tree.visible.track_scroll(
            &mut self.scroll,
            input,
            Some(self.tree.selected),
            rows,
            now,
        );
        let selected = selected.unwrap_or(0);
        let changed = self.tree.selected != selected;
        self.tree.selected = selected;
        (changed, delta)
    }
}
