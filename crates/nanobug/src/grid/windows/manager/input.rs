//! File-tree operations independent of the active keyboard profile.
use super::ManagerWindow;
use std::path::PathBuf;

impl ManagerWindow {
    pub(in crate::grid) fn select_row(&mut self, row: usize) {
        if row < self.tree.entries.len() {
            self.tree.selected = row;
        }
    }
    pub(in crate::grid) fn push_count(&mut self, digit: u8) {
        self.count = (self.count * 10 + usize::from(digit)).min(9999);
    }

    pub(in crate::grid) fn move_row(&mut self, up: bool, count: usize) {
        let delta = if up {
            -(count as isize)
        } else {
            count as isize
        };
        self.tree.selected = self
            .tree
            .visible
            .offset(self.tree.selected, delta)
            .unwrap_or(0);
    }

    pub(in crate::grid) fn move_edge(&mut self, last: bool) {
        self.tree.selected = if last {
            self.tree.entries.len().saturating_sub(1)
        } else {
            0
        };
    }

    pub(in crate::grid) fn branch(&mut self, expand: bool) {
        self.tree.branch(expand);
    }

    pub(in crate::grid) fn activate(&mut self) -> Option<PathBuf> {
        self.tree.activate()
    }

    pub(in crate::grid) fn toggle_mark(&mut self) -> usize {
        self.tree.toggle_mark()
    }

    pub(in crate::grid) fn clear_marks(&mut self) {
        self.tree.marked.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All fold keys reset descendants durably without affecting sibling trees or transfer marks.
    #[test]
    fn collapse_commands_reset_descendants_and_persist() -> anyhow::Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path();
        let parent = root.join("parent");
        let child = parent.join("child");
        let deep = child.join("deep");
        let leaf = deep.join("file.rs");
        let sibling = root.join("parent-other/nested/file.rs");
        std::fs::create_dir_all(&deep)?;
        std::fs::create_dir(parent.join("closed"))?;
        std::fs::create_dir_all(sibling.parent().unwrap())?;
        for path in [&leaf, &sibling, &parent.join("direct.txt")] {
            std::fs::write(path, "")?;
        }

        for (key, selected) in [
            ("h", "parent"),
            ("left", "parent"),
            ("l", "parent"),
            ("enter", "parent"),
            ("h", "parent/direct.txt"),
            ("left", "parent/closed"),
        ] {
            let mut manager = ManagerWindow::new(root.into());
            assert!(manager.reveal_path(&leaf)?);
            manager.toggle_mark();
            assert!(manager.reveal_path(&sibling)?);
            assert!(manager.select_path(&root.join(selected)));
            if matches!(key, "l" | "enter") {
                manager.activate();
            } else {
                manager.branch(false);
            }
            assert_eq!(manager.tree.entries[manager.tree.selected].path, parent);
            assert!(!manager.select_path(&child));
            assert!(
                manager
                    .tree
                    .entries
                    .iter()
                    .any(|entry| entry.path == sibling)
            );

            let saved = serde_json::to_value(manager.project_snapshot())?;
            let mut reopened = ManagerWindow::new(root.into());
            reopened.restore_project_snapshot(serde_json::from_value(saved)?);
            assert_eq!(reopened.tree.entries[reopened.tree.selected].path, parent);
            reopened.branch(true);
            assert!(reopened.select_path(&child));
            assert!(
                !reopened.select_path(&deep),
                "{key} on {selected} retained child expansion"
            );
            reopened.branch(true);
            assert!(reopened.select_path(&deep));
            assert!(
                !reopened.select_path(&leaf),
                "{key} on {selected} retained deeper expansion"
            );
            reopened.branch(true);
            assert!(reopened.select_path(&leaf));
            assert!(reopened.tree.marked.contains(&leaf));
            assert!(
                reopened
                    .tree
                    .entries
                    .iter()
                    .any(|entry| entry.path == sibling)
            );
        }
        Ok(())
    }
}
