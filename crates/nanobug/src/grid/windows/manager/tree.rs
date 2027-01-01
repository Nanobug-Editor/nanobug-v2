//! Lazily expanded filesystem tree with persistent path-based marks.
use crate::ui::components::grid_tree::GridTree;
use anyhow::Result;
use nanobug::filesystem::{DirectoryOptions, read_directory};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

/// One visible file-manager entry.
#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    /// Full filesystem path.
    pub path: PathBuf,
    /// Zero-based nesting depth, with the project directory itself at depth zero.
    pub(super) depth: usize,
    /// Whether this entry is an actual directory rather than a followed symlink.
    pub directory: bool,
}

/// Project tree state, retained while focus moves into the editor.
pub struct Explorer {
    /// Successful listing installation counter, rejecting background reads older than navigation.
    pub(super) scan_generation: u64,
    /// Current project directory.
    pub root: PathBuf,
    /// Flattened visible tree, sorted with directories first.
    pub entries: Vec<Entry>,
    /// Row geometry derived from the same successful directory scan as the entries.
    pub(super) visible: GridTree,
    /// Selected visible entry.
    pub selected: usize,
    /// Files and directories marked for a batch operation, including collapsed descendants.
    pub marked: HashSet<PathBuf>,
    /// Directories whose immediate children have been requested.
    pub expanded: HashSet<PathBuf>,
}

impl Explorer {
    /// Show `root` as an expanded first-level node and scan its immediate children.
    pub fn new(root: PathBuf) -> Self {
        let mut tree = Self::empty(root);
        tree.expanded.insert(tree.root.clone());
        let _ = tree.refresh();
        tree
    }

    /// Read the immediate children of `root` in the same order as a new Explorer.
    pub(in crate::grid) fn preview(root: PathBuf) -> Result<Vec<Entry>> {
        Self::directory_preview(root, false, &|_| true)
    }

    /// Read `root` with optional `follow_directory_links` and the `include_file` predicate.
    fn directory_preview(
        root: PathBuf,
        follow_directory_links: bool,
        include_file: &impl Fn(&Path) -> bool,
    ) -> Result<Vec<Entry>> {
        let tree = Self::empty(root);
        let mut entries = Vec::new();
        tree.walk(
            &tree.root,
            0,
            &mut entries,
            follow_directory_links,
            include_file,
        )?;
        Ok(entries)
    }

    /// Prepare a tree at `root` before reading its directory.
    fn empty(root: PathBuf) -> Self {
        Self {
            scan_generation: 0,
            root,
            entries: Vec::new(),
            visible: GridTree::from_preorder([]),
            selected: 0,
            marked: HashSet::new(),
            expanded: HashSet::new(),
        }
    }

    /// Refresh visible entries and retain the selected path when it still exists.
    pub fn refresh(&mut self) -> Result<()> {
        let selected = self
            .entries
            .get(self.selected)
            .map(|e| (e.path.clone(), e.directory));
        let mut entries = vec![Entry {
            path: self.root.clone(),
            depth: 0,
            directory: true,
        }];
        if self.expanded.contains(&self.root) {
            self.walk(&self.root, 1, &mut entries, false, &|_| true)?;
        }
        self.visible = GridTree::from_preorder(
            entries
                .iter()
                .enumerate()
                .map(|(id, entry)| (id, entry.depth)),
        );
        let kinds: std::collections::HashMap<_, _> = entries
            .iter()
            .map(|entry| (entry.path.as_path(), entry.directory))
            .collect();
        let replaced: HashSet<_> = self
            .entries
            .iter()
            .filter(|old| {
                kinds
                    .get(old.path.as_path())
                    .is_some_and(|directory| *directory != old.directory)
            })
            .map(|old| old.path.as_path())
            .collect();
        self.marked
            .retain(|path| !path.ancestors().any(|parent| replaced.contains(parent)));
        self.expanded
            .retain(|path| !path.ancestors().any(|parent| replaced.contains(parent)));
        self.entries = entries;
        self.scan_generation += 1;
        self.selected = selected
            .and_then(|(path, directory)| {
                self.entries
                    .iter()
                    .position(|e| e.path == path && e.directory == directory)
            })
            .unwrap_or(0);
        self.marked.retain(|path| !matches!(fs::symlink_metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound));
        Ok(())
    }

    /// Toggle a child entry's transfer mark; the project root remains a navigation target.
    /// Return the number of marked paths.
    pub fn toggle_mark(&mut self) -> usize {
        if let Some(entry) = self.entries.get(self.selected)
            && entry.path != self.root
            && !self.marked.remove(&entry.path)
        {
            self.marked.insert(entry.path.clone());
        }
        self.marked.len()
    }

    /// Use the current directory, or the containing directory of a file, as the paste destination.
    pub fn directory(&self) -> &Path {
        match self.entries.get(self.selected) {
            Some(entry) if entry.directory => &entry.path,
            Some(entry) => entry.path.parent().unwrap_or(&self.root),
            None => &self.root,
        }
    }

    /// Append children of `directory` at `depth` to `output`, applying `include_file` before sorting.
    /// `follow_directory_links` treats links to directories as navigable entries.
    fn walk(
        &self,
        directory: &Path,
        depth: usize,
        output: &mut Vec<Entry>,
        follow_directory_links: bool,
        include_file: &impl Fn(&Path) -> bool,
    ) -> Result<()> {
        if depth > 32 || output.len() >= 10_000 {
            return Ok(());
        }
        let children = read_directory(
            directory,
            DirectoryOptions {
                follow_directory_links,
                hide_transfer_staging: directory == self.root,
            },
            include_file,
        )?;
        for nanobug::filesystem::DirectoryEntry { path, directory } in children {
            if output.len() >= 10_000 {
                break;
            }
            let open = directory && self.expanded.contains(&path);
            output.push(Entry {
                path: path.clone(),
                depth,
                directory,
            });
            if open {
                let _ = self.walk(
                    &path,
                    depth + 1,
                    output,
                    follow_directory_links,
                    include_file,
                );
            }
        }
        Ok(())
    }

    /// Activate the selected entry; return a file to open or toggle a directory, folding descendants too.
    pub fn activate(&mut self) -> Option<PathBuf> {
        let entry = self.entries.get(self.selected)?;
        if !entry.directory {
            return Some(entry.path.clone());
        }
        let path = entry.path.clone();
        if self.expanded.contains(&path) {
            self.collapse(&path);
        } else {
            self.expanded.insert(path);
        }
        let _ = self.refresh();
        None
    }

    /// Expand the selected directory when `expand` is true; otherwise recursively fold the nearest branch.
    pub fn branch(&mut self, expand: bool) {
        let Some(entry) = self.entries.get(self.selected) else {
            return;
        };
        let path = entry.path.clone();
        if expand && entry.directory {
            self.expanded.insert(path);
        } else if !expand {
            if self.expanded.contains(&path) {
                self.collapse(&path);
            } else if let Some(parent) = path.parent()
                && let Some(index) = self.entries.iter().position(|e| e.path == parent)
            {
                self.selected = index;
                self.collapse(parent);
            }
        }
        let _ = self.refresh();
    }

    /// Forget expansion for `path` and its descendants, preserving sibling branches and transfer marks.
    fn collapse(&mut self, path: &Path) {
        self.expanded.retain(|expanded| !expanded.starts_with(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The project is a real root node; folding it resets nested expansion but not preview semantics.
    #[test]
    fn project_root_is_selectable_and_expanded_by_default() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path();
        fs::create_dir(root.join("src"))?;
        fs::write(root.join("src/main.rs"), "")?;
        let mut tree = Explorer::new(root.into());
        assert_eq!(tree.entries[0].path, root);
        assert_eq!(tree.entries[0].depth, 0);
        assert_eq!(tree.entries[1].depth, 1);
        assert_eq!(tree.selected, 0);
        assert_eq!(tree.directory(), root);
        assert_eq!(tree.toggle_mark(), 0);

        tree.selected = 1;
        tree.activate();
        assert_eq!(tree.entries[2].depth, 2);
        tree.selected = 0;
        tree.activate();
        assert_eq!(tree.entries.len(), 1);
        tree.branch(false);
        assert_eq!(tree.entries[tree.selected].path, root);
        tree.branch(true);
        assert_eq!(tree.entries.len(), 2);
        assert!(!tree.expanded.contains(&root.join("src")));
        let preview = Explorer::preview(root.into())?;
        assert_eq!(preview.len(), 1);
        assert_eq!(preview[0].path, root.join("src"));
        Ok(())
    }

    /// Guides continue across nested rows and stop at each group's last visible sibling.
    #[test]
    fn guide_continuations_follow_visible_siblings() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path();
        for leaf in ["first/nested/leaf", "first/sibling", "last/nested/leaf"] {
            fs::create_dir_all(root.join(leaf))?;
        }
        let mut explorer = Explorer::new(root.to_path_buf());
        explorer.expanded.extend(
            ["first", "first/nested", "last", "last/nested"].map(|directory| root.join(directory)),
        );
        explorer.refresh()?;
        let rows = |tree: &Explorer| {
            tree.visible
                .visible_rows(0, tree.entries.len())
                .map(|(_, row)| {
                    let mut continuations = 0;
                    row.guides(row.content_column(), |column, continues, _| {
                        if continues {
                            continuations |= 1 << ((column - 1) / 2);
                        }
                    });
                    (tree.entries[row.id()].depth, continuations)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            rows(&explorer),
            [
                (0, 0),
                (1, 0b01),
                (2, 0b11),
                (3, 0b11),
                (2, 0b01),
                (1, 0),
                (2, 0),
                (3, 0)
            ]
        );
        explorer.selected = 1;
        explorer.branch(false);
        assert_eq!(rows(&explorer), [(0, 0), (1, 1), (1, 0), (2, 0), (3, 0)]);
        Ok(())
    }
}
