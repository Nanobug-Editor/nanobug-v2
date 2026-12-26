//! Native Explorer rows for choosing a scope and browsing a retained change set.

use super::{HistoryEntry, HistoryWindow, Request, Scope};
use crate::grid::windows::manager::ManagerWindow;
use nanobug::{
    filesystem::{display_path, normalized_path},
    i18n,
};
use nanobug_plugin_sdk::panel::{
    CheckState, Content, FileRow, FileStatus, KeyBinding, Pane, Row, Rows,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

/// Keep original, potentially non-UTF-8 paths outside the display-only row metadata.
pub(super) struct Browser {
    generation: u64,
    rows: Rows,
    paths: Vec<PathBuf>,
    selected: Option<String>,
}

fn file_row(
    id: String,
    path: &Path,
    depth: usize,
    expanded: Option<bool>,
    status: Option<FileStatus>,
) -> Row {
    Row {
        id,
        file: Some(FileRow {
            path: display_path(path).into_owned(),
            decoration: String::new(),
        }),
        file_status: status,
        depth,
        expanded,
        ..Default::default()
    }
}

fn tree_pane(
    id: &str,
    title: &'static str,
    rows: Rows,
    selected: Option<String>,
    actions: [&str; 3],
) -> Pane {
    let [select, activate, click] = actions;
    Pane {
        id: id.into(),
        title: i18n::text(title).into(),
        content: Content::List {
            rows,
            header: vec![],
            selected,
            on_select: Some(select.into()),
            on_activate: Some(activate.into()),
            on_reach_end: None,
        },
        on_focus: None,
        bindings: [("Click", click), ("DoubleClick", activate), ("m", "menu")]
            .into_iter()
            .map(|(key, action)| KeyBinding {
                key: key.into(),
                action: action.into(),
                argument: Value::Null,
            })
            .collect(),
    }
}

impl Browser {
    pub(super) fn pane(&self) -> Pane {
        tree_pane(
            "explorer",
            "manager.title",
            self.rows.clone(),
            self.selected.clone(),
            ["browse", "browse_open", "browse"],
        )
    }
}

impl HistoryWindow {
    pub(in crate::grid) fn target(&self) -> &Path {
        match self.scope {
            Scope::Project => &self.project,
            Scope::Directory => &self.directory,
            Scope::File => &self.path,
        }
    }

    /// Use exactly the paths and expansion state seen by the project manager.
    pub(in crate::grid) fn sync_explorer(&mut self, manager: &ManagerWindow) {
        let tree = manager.tree();
        let generation = manager.observation_generation();
        let target = normalized_path(self.target());
        // Cursor movement alone does not require cloning or formatting the entire project tree.
        if let Some(browser) = &mut self.explorer
            && browser.generation == generation
            && tree
                .entries
                .get(tree.selected)
                .is_some_and(|entry| normalized_path(&entry.path) == target)
        {
            browser.selected = Some(tree.selected.to_string());
            return;
        }
        let mut selected = None;
        let mut paths = Vec::with_capacity(tree.entries.len());
        let rows = tree
            .entries
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let id = index.to_string();
                if normalized_path(&entry.path) == target {
                    selected = Some(id.clone());
                }
                paths.push(entry.path.clone());
                let depth = entry
                    .path
                    .strip_prefix(&tree.root)
                    .map_or(0, |p| p.components().count());
                let expanded = entry.directory.then(|| tree.expanded.contains(&entry.path));
                file_row(id, &entry.path, depth, expanded, None)
            })
            .collect();
        self.explorer = Some(Browser {
            generation,
            paths,
            rows,
            selected,
        });
    }

    pub(in crate::grid) fn show_explorer(&mut self, manager: &ManagerWindow) {
        self.sync_explorer(manager);
        self.rebuild(Some("history"));
    }

    pub(super) fn browse_request(&self, action: &str, argument: &Value) -> Request {
        let Some(path) = argument["id"]
            .as_str()
            .and_then(|id| id.parse::<usize>().ok())
            .and_then(|index| self.explorer.as_ref()?.paths.get(index))
        else {
            return Request::None;
        };
        Request::Browse {
            path: path.clone(),
            activate: action == "browse_open",
        }
    }

    pub(in crate::grid) fn browse(&mut self, manager: &ManagerWindow, path: PathBuf, scope: Scope) {
        if normalized_path(self.target()) != normalized_path(&path) || self.scope != scope {
            self.selected = None;
        }
        self.scope = scope;
        self.file_target = scope == Scope::File;
        self.directory = if self.file_target {
            path.parent().unwrap_or(&self.project).to_owned()
        } else {
            path.clone()
        };
        self.path = path;
        self.sync_explorer(manager);
    }

    pub(super) fn open_record(&mut self, entry: HistoryEntry) -> Request {
        if self.scope == Scope::File {
            return Request::Compare { entry };
        }
        self.change_scope(false)
    }

    pub(super) fn change_scope(&mut self, all: bool) -> Request {
        let Some(record) = self.selected_record() else {
            return Request::None;
        };
        let outside = record.outside.iter().filter(|_| all);
        let group: Vec<_> = record
            .members
            .iter()
            .chain(outside)
            .map(|&i| &self.entries[i])
            .collect();
        let target = if all { &self.project } else { self.target() };
        let mut changes = Changes::new(&group, target, &self.project);
        changes.total = record.members.len() + record.outside.len();
        changes.all = all;
        if let Some(previous) = &self.changes {
            changes.checked.extend(
                changes
                    .files
                    .iter()
                    .filter(|(_, id, _)| previous.checked.contains(id))
                    .map(|(_, id, _)| id.clone()),
            );
            changes.rebuild();
        }
        if let Some(detail) = &self.comparison
            && changes
                .files
                .iter()
                .any(|(_, id, _)| *id == detail.entry.id)
        {
            changes.selected.clone_from(&detail.entry.id);
            self.changes = Some(changes);
            self.rebuild(Some("changes"));
            return Request::None;
        }
        let first = changes.selected.clone();
        self.changes = Some(changes);
        self.preview_file(&first)
    }

    fn preview_file(&mut self, id: &str) -> Request {
        let Some(entry) = self.entries.iter().find(|entry| entry.id == id) else {
            return Request::None;
        };
        // A failed read must never leave the previous file available for restoration.
        self.comparison = None;
        Request::Compare {
            entry: entry.clone(),
        }
    }

    pub(super) fn mark_change(&mut self, argument: &Value) {
        if let Some(changes) = &mut self.changes
            && let Some(id) = argument["id"].as_str()
            && let Some(range) = changes.spans.get(id).cloned()
        {
            let files = &changes.files[range];
            let clear = files
                .iter()
                .all(|(_, key, _)| changes.checked.contains(key));
            for (_, key, _) in files {
                if clear {
                    changes.checked.remove(key);
                } else {
                    changes.checked.insert(key.clone());
                }
            }
            changes.selected = id.to_owned();
            changes.rebuild();
            self.rebuild(Some("changes"));
        }
    }

    /// Collect by visible identity, so overlapping directory selections cannot duplicate a write.
    pub(super) fn restore_members(&self, whole: bool) -> Vec<HistoryEntry> {
        let Some(changes) = &self.changes else {
            return Vec::new();
        };
        let ids: HashSet<_> = changes
            .files
            .iter()
            .filter(|(_, id, _)| whole || changes.checked.contains(id))
            .map(|(_, id, _)| id)
            .collect();
        self.entries
            .iter()
            .filter(|entry| ids.contains(&entry.id))
            .cloned()
            .collect()
    }

    pub(super) fn change_request(&mut self, action: &str, argument: &Value) -> Request {
        let Some(changes) = &mut self.changes else {
            return Request::None;
        };
        let Some(id) = argument["id"].as_str() else {
            return Request::None;
        };
        let Some(row) = changes.rows.iter().find(|row| row.id == id) else {
            return Request::None;
        };
        changes.selected = id.to_owned();
        if row.expanded.is_some() {
            if action != "preview_change" {
                changes.toggle(id);
            }
            self.comparison = None;
            self.loading = None;
            self.previews.focus(None);
            self.rebuild(Some("changes"));
        } else if matches!(&self.loading,Some(super::Loading::Detail(key)) if key==id) {
            return Request::None;
        } else if self
            .comparison
            .as_ref()
            .is_some_and(|detail| detail.entry.id == id)
        {
            if action == "open_change" {
                self.rebuild(Some("current"));
            }
        } else {
            return self.preview_file(id);
        }
        Request::None
    }
}

/// A sorted snapshot independent of today's filesystem, including deleted and moved files.
pub(super) struct Changes {
    files: Vec<(PathBuf, String, FileStatus)>,
    total: usize,
    pub(super) all: bool,
    folded: HashSet<String>,
    checked: HashSet<String>,
    spans: HashMap<String, std::ops::Range<usize>>,
    selected: String,
    rows: Rows,
}

impl Changes {
    fn new(group: &[&HistoryEntry], target: &Path, project: &Path) -> Self {
        let target = normalized_path(target);
        let project = normalized_path(project);
        // A transaction may touch the same logical file more than once.
        let mut seen = HashSet::new();
        let mut files: Vec<_> = group
            .iter()
            .filter(|entry| seen.insert(&entry.file_id))
            .map(|entry| {
                let path = normalized_path(&entry.path);
                let relative = path
                    .strip_prefix(&target)
                    .ok()
                    .or_else(|| entry.previous_path.as_deref()?.strip_prefix(&target).ok())
                    .or_else(|| path.strip_prefix(&project).ok())
                    .unwrap_or(&path)
                    .to_owned();
                (relative, entry.id.clone(), super::records::status(entry))
            })
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut result = Self {
            total: files.len(),
            all: false,
            selected: files[0].1.clone(),
            files,
            folded: HashSet::new(),
            checked: HashSet::new(),
            spans: HashMap::new(),
            rows: Rows::default(),
        };
        result.rebuild();
        result
    }

    fn toggle(&mut self, id: &str) {
        if !self.folded.remove(id) {
            self.folded.insert(id.to_owned());
        }
        self.rebuild();
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        self.spans.clear();
        let mut previous = Vec::new();
        'files: for (index, (path, id, status)) in self.files.iter().enumerate() {
            let mut parts = path.iter().peekable();
            let mut depth = 0;
            while let Some(name) = parts.next() {
                if parts.peek().is_none() {
                    self.spans.insert(id.clone(), index..index + 1);
                    rows.push(file_row(id.clone(), path, depth, None, Some(*status)));
                    previous.truncate(depth);
                    continue 'files;
                }
                if previous.get(depth).is_none_or(|(part, _)| *part != name) {
                    previous.truncate(depth);
                    let key = format!("dir-{index}-{depth}");
                    let expanded = !self.folded.contains(&key);
                    let prefix: PathBuf = path.iter().take(depth + 1).collect();
                    let end = index
                        + self.files[index..]
                            .partition_point(|(path, _, _)| path.starts_with(&prefix));
                    self.spans.insert(key.clone(), index..end);
                    rows.push(file_row(key, Path::new(name), depth, Some(expanded), None));
                    previous.push((name, expanded));
                }
                if !previous[depth].1 {
                    continue 'files;
                }
                depth += 1;
            }
        }
        for row in &mut rows {
            let files = &self.files[self.spans[&row.id].clone()];
            let selected = files
                .iter()
                .filter(|(_, id, _)| self.checked.contains(id))
                .count();
            row.checkbox = Some(if selected == 0 {
                CheckState::Unchecked
            } else if selected == files.len() {
                CheckState::Checked
            } else {
                CheckState::Mixed
            });
        }
        self.rows = rows.into();
    }

    pub(super) fn marked(&self) -> usize {
        self.checked.len()
    }

    pub(super) fn switchable(&self) -> bool {
        self.all || self.files.len() < self.total
    }

    pub(super) fn pane(&self) -> Pane {
        let mut pane = tree_pane(
            "changes",
            "file_history.changes",
            self.rows.clone(),
            Some(self.selected.clone()),
            ["preview_change", "open_change", "click_change"],
        );
        pane.title = format!(
            "{} ({}/{})",
            i18n::text("file_history.changes"),
            self.files.len(),
            self.total
        );
        for (key, action) in [
            ("Checkbox", "mark_change"),
            ("Space", "mark_change"),
            ("r", "restore"),
            ("b", "restore_before"),
            ("x", "restore_all"),
            ("e", "restore_before_all"),
        ] {
            pane.bindings.push(KeyBinding {
                key: key.into(),
                action: action.into(),
                argument: Value::Null,
            });
        }
        if self.marked() > 0 {
            pane.title.push_str(&format!(" ☑ {}", self.marked()));
        }
        if self.switchable() {
            pane.bindings.push(KeyBinding {
                key: "a".into(),
                action: "change_scope".into(),
                argument: Value::Null,
            });
        }
        pane
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_uses_shared_file_status_without_suffixes() {
        for status in [FileStatus::Added, FileStatus::Modified, FileStatus::Deleted] {
            let row = file_row("id".into(), Path::new("a"), 0, None, Some(status));
            assert_eq!(row.file_status, Some(status));
            assert!(row.file.unwrap().decoration.is_empty());
        }
    }
}
