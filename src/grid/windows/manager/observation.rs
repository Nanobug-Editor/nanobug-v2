//! Apply confirmed directory listings without rescanning or losing local navigation state.

use super::{Entry, ManagerWindow};
use crate::ui::components::grid_tree::GridTree;
use nanobug::filesystem::{
    DirectoryEntry,
    changes::{DirectoryInterest, DirectoryObservation},
    normalized_path,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

impl ManagerWindow {
    /// Retarget known tree navigation after a verified move, without synchronously rescanning it.
    pub(in crate::grid) fn observe_move(
        &mut self,
        change: &nanobug::filesystem::changes::VerifiedMove,
    ) -> bool {
        let tree = &mut self.tree;
        let mut changed = false;
        if let Some(path) = change.destination(&tree.root) {
            tree.root = path;
            changed = true;
        }
        for entry in &mut tree.entries {
            if let Some(path) = change.destination(&entry.path) {
                entry.path = path;
                changed = true;
            }
        }
        tree.expanded = tree
            .expanded
            .iter()
            .map(|path| change.destination(path).unwrap_or_else(|| path.clone()))
            .collect();
        tree.marked = tree
            .marked
            .iter()
            .map(|path| change.destination(path).unwrap_or_else(|| path.clone()))
            .collect();
        if changed {
            tree.scan_generation += 1;
        }
        changed
    }

    /// Generation of the currently installed tree, independent of mere selection movement.
    pub(in crate::grid) fn observation_generation(&self) -> u64 {
        let (seen, epoch) = self.observation_epoch.get();
        let epoch = epoch + u64::from(seen != self.tree.scan_generation);
        self.observation_epoch
            .set((self.tree.scan_generation, epoch));
        epoch
    }

    /// Demand only the currently expanded, visible branches, retaining the project's root scope.
    pub(in crate::grid) fn observed_directories(&self) -> Vec<DirectoryInterest> {
        let mut paths = vec![DirectoryInterest::new(&self.tree.root, false)];
        paths.extend(
            self.tree
                .entries
                .iter()
                .filter(|entry| entry.directory && self.tree.expanded.contains(&entry.path))
                .map(|entry| DirectoryInterest::new(&entry.path, false)),
        );
        paths.sort_by(|a, b| a.path.cmp(&b.path));
        paths.dedup();
        paths
    }

    /// Apply `observations` for still-visible branches, retaining valid selection, marks and anchor.
    pub(in crate::grid) fn observe_directories(
        &mut self,
        observations: &[DirectoryObservation],
    ) -> bool {
        let request_epoch = self.observation_generation();
        let interests = self.observed_directories();
        let root = normalized_path(&self.tree.root);
        let applicable: Vec<_> = observations
            .iter()
            .filter(|observation| interests.contains(&observation.interest))
            .filter_map(|observation| {
                observation
                    .result
                    .as_ref()
                    .ok()
                    .map(|entries| (&observation.interest.path, entries))
            })
            .collect();
        if applicable.is_empty() {
            return false;
        }
        let tree = &mut self.tree;
        let selected = tree
            .entries
            .get(tree.selected)
            .map(|entry| (entry.path.clone(), entry.directory));
        let old_row = self.scroll.y().first_cell();
        let anchor = tree.entries.get(old_row).map(|entry| entry.path.clone());
        let mut children = HashMap::<PathBuf, Vec<DirectoryEntry>>::new();
        for entry in tree.entries.iter().skip(1) {
            if let Some(parent) = entry.path.parent() {
                children
                    .entry(parent.into())
                    .or_default()
                    .push(DirectoryEntry {
                        path: entry.path.clone(),
                        directory: entry.directory,
                    });
            }
        }
        for (directory, entries) in applicable {
            let Ok(relative) = directory.strip_prefix(&root) else {
                continue;
            };
            let directory = tree.root.join(relative);
            let entries: Vec<_> = entries
                .iter()
                .filter_map(|entry| {
                    let relative = entry.path.strip_prefix(&root).ok()?;
                    Some(DirectoryEntry {
                        path: tree.root.join(relative),
                        directory: entry.directory,
                    })
                })
                .collect();
            let present: HashSet<_> = entries.iter().map(|entry| entry.path.clone()).collect();
            let old_kinds: HashMap<_, _> = children
                .get(&directory)
                .into_iter()
                .flatten()
                .map(|entry| (entry.path.as_path(), entry.directory))
                .collect();
            let replaced: HashSet<_> = entries
                .iter()
                .filter(|entry| {
                    old_kinds
                        .get(entry.path.as_path())
                        .is_some_and(|kind| *kind != entry.directory)
                })
                .map(|entry| entry.path.as_path())
                .collect();
            let remains = |path: &Path| {
                !path.ancestors().any(|parent| replaced.contains(parent))
                    && path
                        .strip_prefix(&directory)
                        .ok()
                        .and_then(|relative| relative.components().next())
                        .is_none_or(|first| present.contains(&directory.join(first)))
            };
            tree.marked.retain(|path| remains(path));
            tree.expanded.retain(|path| remains(path));
            children.insert(directory, entries);
        }
        let mut entries = vec![Entry {
            path: tree.root.clone(),
            depth: 0,
            directory: true,
        }];
        if tree.expanded.contains(&tree.root) {
            append_branch(&tree.root, 1, &children, &tree.expanded, &mut entries);
        }
        tree.selected = selected
            .as_ref()
            .and_then(|(path, directory)| {
                entries
                    .iter()
                    .position(|entry| entry.path == *path && entry.directory == *directory)
            })
            .or_else(|| {
                selected.as_ref().and_then(|(path, _)| {
                    path.ancestors()
                        .skip(1)
                        .find_map(|parent| entries.iter().position(|entry| entry.path == parent))
                })
            })
            .unwrap_or(0);
        if old_row > 0
            && let Some(new_row) =
                anchor.and_then(|path| entries.iter().position(|entry| entry.path == path))
        {
            self.scroll
                .y_mut()
                .rebase(new_row as isize - old_row as isize);
        }
        tree.visible = GridTree::from_preorder(
            entries
                .iter()
                .enumerate()
                .map(|(id, entry)| (id, entry.depth)),
        );
        tree.entries = entries;
        // Background completion is not a new navigation request. Other directories from
        // the same capture remain valid; explicit navigation/refresh advances the generation.
        tree.scan_generation += 1;
        self.observation_epoch
            .set((tree.scan_generation, request_epoch));
        true
    }
}

/// Project already-scanned `children` under `directory`, following only `expanded` tree branches.
fn append_branch(
    directory: &Path,
    depth: usize,
    children: &HashMap<PathBuf, Vec<DirectoryEntry>>,
    expanded: &HashSet<PathBuf>,
    output: &mut Vec<Entry>,
) {
    if depth > 32 {
        return;
    }
    for child in children.get(directory).into_iter().flatten() {
        if output.len() >= 10_000 {
            return;
        }
        output.push(Entry {
            path: child.path.clone(),
            depth,
            directory: child.directory,
        });
        if child.directory && expanded.contains(&child.path) {
            append_branch(&child.path, depth + 1, children, expanded, output);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug::filesystem::{DirectoryOptions, read_directory};

    #[test]
    fn file_sync_directory_slices_share_generation_and_deleted_child_selects_parent()
    -> anyhow::Result<()> {
        let temporary = tempfile::tempdir()?;
        let root = temporary.path().canonicalize()?;
        for index in 0..12 {
            let path = root.join(format!("dir-{index}"));
            std::fs::create_dir(&path)?;
            std::fs::write(path.join("leaf.txt"), "x")?;
        }
        let mut manager = ManagerWindow::new(root.clone());
        for index in 0..12 {
            manager
                .tree
                .expanded
                .insert(root.join(format!("dir-{index}")));
        }
        manager.refresh()?;
        let generation = manager.observation_generation();
        let interests = manager.observed_directories();
        assert_eq!(interests.len(), 13);
        for interest in interests {
            let entry = interest.path.join("new.txt");
            std::fs::write(&entry, "new")?;
            let entries = read_directory(
                &interest.path,
                DirectoryOptions {
                    follow_directory_links: false,
                    hide_transfer_staging: true,
                },
                |_| true,
            )?;
            manager.observe_directories(&[DirectoryObservation {
                interest,
                result: Ok(std::sync::Arc::new(entries)),
            }]);
            assert_eq!(
                manager.observation_generation(),
                generation,
                "one completed slice invalidated other captured directories"
            );
        }
        let parent = root.join("dir-7");
        let leaf = parent.join("leaf.txt");
        manager.tree.selected = manager
            .tree
            .entries
            .iter()
            .position(|entry| entry.path == leaf)
            .unwrap();
        std::fs::remove_file(&leaf)?;
        let interest = DirectoryInterest::new(&parent, false);
        let entries = read_directory(&parent, DirectoryOptions::default(), |_| true)?;
        manager.observe_directories(&[DirectoryObservation {
            interest,
            result: Ok(std::sync::Arc::new(entries)),
        }]);
        assert_eq!(manager.tree.entries[manager.tree.selected].path, parent);
        Ok(())
    }
}
