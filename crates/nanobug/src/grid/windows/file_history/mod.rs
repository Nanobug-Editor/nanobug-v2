//! Local revision browsing on the same native grid surface as Git comparisons.

#[cfg(test)]
mod grouping_tests;
mod interaction;
mod previews;
mod records;
mod selection;
mod trees;
mod view;

pub(in crate::grid) use interaction::{Query, Request};

use super::native_panel::{Effect, NativePanel};
use nanobug::file_history::HistoryEntry;
use std::{path::PathBuf, sync::Arc};

/// A loaded comparison and the current bytes to validate again before restoration.
pub(in crate::grid) struct Comparison {
    /// Retained historical revision being compared.
    pub entry: HistoryEntry,
    /// Exact historical bytes, including encoding markers and newline format.
    pub bytes: Arc<Vec<u8>>,
    /// Exact current buffer or disk bytes captured when the preview opened.
    pub current: Vec<u8>,
    /// Exact disk state at preview time; absence is distinct from an empty file.
    pub disk: Option<Vec<u8>>,
    /// Current live path; it may differ from the selected historical path after a move.
    pub path: PathBuf,
    /// Whether the current source contains unpublished edits.
    pub modified: bool,
    /// Exact loaded buffer number in the opening project, or disk when no buffer was loaded.
    pub buffer: Option<u64>,
    /// Snapshot line range chosen for partial restoration, absent for the complete version.
    selection: Option<std::ops::Range<usize>>,
    /// Checked replacement bytes retained while the confirmation menu owns focus.
    replacement: Option<Vec<u8>>,
}

impl Comparison {
    /// Retain immutable `entry`, historical `bytes`, live `current`, `disk`, target `path`,
    /// dirty `modified` status and the opening project's exact `buffer` number when loaded.
    pub(in crate::grid) fn new(
        entry: HistoryEntry,
        bytes: impl Into<Arc<Vec<u8>>>,
        current: Vec<u8>,
        disk: Option<Vec<u8>>,
        path: PathBuf,
        modified: bool,
        buffer: Option<u64>,
    ) -> Self {
        Self {
            entry,
            bytes: bytes.into(),
            current,
            disk,
            path,
            modified,
            buffer,
            selection: None,
            replacement: None,
        }
    }

    /// Exact checked replacement retained while the confirmation menu owns focus.
    pub(in crate::grid) fn restore_bytes(&self) -> &[u8] {
        self.replacement.as_deref().unwrap_or(&self.bytes)
    }
}

/// Scope presented in the history table, independent from its selected revision.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::grid) enum Scope {
    /// Revisions of one logical file, following its recorded renames.
    File,
    /// Revisions below the opening file's directory.
    Directory,
    /// All tracked revisions in the opening project.
    Project,
}

/// A built-in history window owns list selection, nested comparison and native input state.
pub(in crate::grid) struct HistoryWindow {
    /// Shared native window implementation, also used by external plugin panels.
    pub panel: NativePanel,
    /// Semantic operations waiting for the workspace's file and buffer adapter.
    pub pending: Vec<Effect>,
    /// Project whose history this window displays.
    project: PathBuf,
    /// Live workspace project identity, independent from normalized persistent history scope.
    owner: u64,
    /// File selected when opening, retained while changing history scope.
    path: PathBuf,
    /// Directory anchor retained independently of subsequent scope switches.
    directory: PathBuf,
    /// Whether the opening target was a file rather than a directory or project.
    file_target: bool,
    /// Current query scope.
    scope: Scope,
    /// Immutable, verified history objects. The live side is always read afresh.
    previews: nanobug::comparison_service::PreviewCache<HistoryEntry, Vec<u8>>,
    /// Newest-first query results.
    entries: Vec<HistoryEntry>,
    /// Original operations and optional summary rows over the current scope.
    records: Vec<records::Record>,
    /// Snapshot of the manager's visible rows. The manager still owns navigation.
    explorer: Option<trees::Browser>,
    /// Detail navigation is restricted to the selected operation and queried subtree.
    changes: Option<trees::Changes>,
    /// Stable revision selection restored after closing nested detail.
    selected: Option<String>,
    /// Loaded detail, absent while browsing the table.
    comparison: Option<Comparison>,
    /// Whether the explicit restore decision is currently shown.
    confirming: bool,
    /// Context operations displayed through the common native menu.
    menu: bool,
    /// Unsaved single-line checkpoint label while the native input frame is open.
    label_prompt: Option<String>,
    /// Revision of the complete declarative frame.
    revision: u64,
}

impl HistoryWindow {
    /// Inspect the same declarative frame published to the native renderer in interface tests.
    #[cfg(test)]
    pub(in crate::grid) fn snapshot(&self) -> nanobug_plugin_sdk::panel::Panel {
        self.frame(None)
    }

    /// Open `entries` for `path` in persistent `project` and `scope`, binding the live project `owner`.
    pub(in crate::grid) fn new(
        project: PathBuf,
        path: PathBuf,
        entries: Vec<HistoryEntry>,
        scope: Scope,
        owner: u64,
    ) -> Self {
        let file_target = scope == Scope::File;
        let directory = if file_target {
            path.parent().unwrap_or(&project).to_owned()
        } else {
            path.clone()
        };
        let mut result = Self {
            panel: NativePanel::new(&nanobug_plugin_sdk::panel::Panel::default(), 1, ""),
            pending: Vec::new(),
            project,
            owner,
            path,
            directory,
            file_target,
            entries,
            records: Vec::new(),
            explorer: None,
            changes: None,
            previews: nanobug::comparison_service::PreviewCache::new(8, 64 * 1024 * 1024),
            selected: None,
            scope,
            comparison: None,
            confirming: false,
            menu: false,
            label_prompt: None,
            revision: 0,
        };
        result.index_records();
        result.rebuild(Some("history"));
        result
    }

    /// Resolve the selected immutable entry without exposing native list state.
    fn selected_entry(&self) -> Option<&HistoryEntry> {
        self.entries.get(self.selected_record()?.range.start)
    }

    /// Resolve the file whose current contents will receive a manual checkpoint.
    fn label_path(&self) -> Option<&std::path::Path> {
        self.comparison
            .as_ref()
            .map(|detail| detail.path.as_path())
            .or_else(|| {
                (self.scope == Scope::File && self.file_target).then_some(self.path.as_path())
            })
            .or_else(|| self.selected_entry().map(|entry| entry.path.as_path()))
    }

    /// Replace query results while retaining the selected identity whenever still available.
    pub(in crate::grid) fn set_entries(&mut self, entries: Vec<HistoryEntry>) {
        self.replace_entries(entries, "history");
    }

    fn replace_entries(&mut self, entries: Vec<HistoryEntry>, focus: &str) {
        self.previews.retain(|_| false);
        self.entries = entries;
        self.index_records();
        self.changes = None;
        self.comparison = None;
        self.label_prompt = None;
        self.confirming = false;
        self.menu = false;
        self.rebuild(Some(focus));
    }

    /// Publish a new frame; `focus` requests a one-time native focus change.
    fn rebuild(&mut self, focus: Option<&str>) {
        self.revision += 1;
        let frame = self.frame(focus);
        self.panel.sync(&frame, 1, "");
    }
}
