//! Native Explorer rows for choosing a scope and browsing a retained change set.

use super::{HistoryEntry, HistoryWindow, Request, Scope};
use crate::grid::windows::manager::ManagerWindow;
use nanobug::{
    file_history::{ChangeKind, HistorySource},
    filesystem::{display_path, normalized_path},
    i18n,
};
use nanobug_plugin_sdk::panel::{Content, FileRow, FileStatus, KeyBinding, Pane, Row, Rows};
use serde_json::Value;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Keep original, potentially non-UTF-8 paths outside the display-only row metadata.
pub(super) struct Browser {
    generation: u64,
    rows: Rows,
    paths: Vec<PathBuf>,
    selected: Option<String>,
}

fn file_row(id: String, path: &Path, depth: usize, expanded: Option<bool>, status: Option<FileStatus>) -> Row {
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

    pub(in crate::grid) fn browse(
        &mut self,
        manager: &ManagerWindow,
        path: PathBuf,
        scope: Scope,
        entries: Vec<HistoryEntry>,
        enter_list: bool,
    ) {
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
        self.replace_entries(entries, if enter_list { "history" } else { "explorer" });
    }

    pub(super) fn open_record(&mut self, entry: HistoryEntry) -> Request {
        if self.scope == Scope::File {
            return Request::Compare { entry };
        }
        let Some(record) = self.selected_record() else {
            return Request::None;
        };
        let group = &self.entries[record.range.clone()];
        let changes = Changes::new(
            group,
            self.target(),
            &self.project,
            record.expanded.is_some(),
        );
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
                self.rebuild(Some("changes"));
            }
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
    folded: HashSet<String>,
    selected: String,
    rows: Rows,
}

fn change_status(kind: ChangeKind, source: HistorySource) -> FileStatus {
    match (kind, source) {
        (ChangeKind::Deleted, _) => FileStatus::Deleted,
        (ChangeKind::Snapshot, HistorySource::FileOperation) => FileStatus::Added,
        (ChangeKind::Snapshot | ChangeKind::Moved, _) => FileStatus::Modified,
    }
}

impl Changes {
    fn new(group: &[HistoryEntry], target: &Path, project: &Path, summary: bool) -> Self {
        let target = normalized_path(target);
        let project = normalized_path(project);
        // A summary previews the newest version of each file. Children keep every version.
        let mut seen = HashSet::new();
        let mut files: Vec<_> = group
            .iter()
            .filter(|entry| !summary || seen.insert(&entry.file_id))
            .map(|entry| {
                let path = normalized_path(&entry.path);
                let relative = path
                    .strip_prefix(&target)
                    .or_else(|_| path.strip_prefix(&project))
                    .unwrap_or(&path)
                    .to_owned();
                (relative, entry.id.clone(), change_status(entry.kind, entry.source))
            })
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut result = Self {
            selected: files[0].1.clone(),
            files,
            folded: HashSet::new(),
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
        let mut previous = Vec::new();
        'files: for (index, (path, id, status)) in self.files.iter().enumerate() {
            let mut parts = path.iter().peekable();
            let mut depth = 0;
            while let Some(name) = parts.next() {
                if parts.peek().is_none() {
                    rows.push(file_row(id.clone(), path, depth, None, Some(*status)));
                    previous.truncate(depth);
                    continue 'files;
                }
                if previous.get(depth).is_none_or(|(part, _)| *part != name) {
                    previous.truncate(depth);
                    let key = format!("dir-{index}-{depth}");
                    let expanded = !self.folded.contains(&key);
                    rows.push(file_row(key, Path::new(name), depth, Some(expanded), None));
                    previous.push((name, expanded));
                }
                if !previous[depth].1 {
                    continue 'files;
                }
                depth += 1;
            }
        }
        self.rows = rows.into();
    }

    pub(super) fn pane(&self) -> Pane {
        tree_pane(
            "changes",
            "file_history.changes",
            self.rows.clone(),
            Some(self.selected.clone()),
            ["preview_change", "open_change", "click_change"],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_uses_shared_file_status_without_suffixes() {
        use ChangeKind::*;
        use HistorySource::*;
        for (kind, source, status) in [
            (Snapshot, FileOperation, FileStatus::Added),
            (Snapshot, Saved, FileStatus::Modified),
            (Moved, FileOperation, FileStatus::Modified),
            (Deleted, ExternalChange, FileStatus::Deleted),
        ] {
            let row = file_row("id".into(), Path::new("a"), 0, None, Some(change_status(kind, source)));
            assert_eq!(row.file_status, Some(status));
            assert!(row.file.unwrap().decoration.is_empty());
        }
    }
}
