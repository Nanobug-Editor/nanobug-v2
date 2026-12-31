//! Local revision browsing on the same native grid surface as Git comparisons.

mod commands;
mod filter;
#[cfg(test)]
mod grouping_tests;
mod interaction;
mod previews;
mod records;
mod restore;
pub(in crate::grid) use restore::{Options as RestoreOptions, Review, ReviewItem};
mod selection;
mod trees;
mod view;

pub(in crate::grid) use interaction::{Query, Request};
pub(in crate::grid) use previews::Snapshot;

enum Loading {
    Index,
    Detail(String),
}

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
    /// Retained comparison base. None means there is no reliable historical preimage.
    before: Option<Vec<u8>>,
    /// Current content is an alternate view, never the implied target of a historical edit.
    live: bool,
    /// Exact disk state at preview time; absence is distinct from an empty file.
    pub disk: Option<Vec<u8>>,
    /// Current live path; it may differ from the selected historical path after a move.
    pub path: PathBuf,
    /// Whether the current source contains unpublished edits.
    pub modified: bool,
    /// Exact loaded buffer number in the opening project, or disk when no buffer was loaded.
    pub buffer: Option<u64>,
    /// Snapshot the file and document identities independently from their text.
    pub disk_identity: Option<nanobug::filesystem::changes::FileIdentity>,
    pub document_version: Option<(u64, u64, u64)>,
    pub restore_before: bool,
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
            before: None,
            live: true,
            disk,
            path,
            modified,
            buffer,
            disk_identity: None,
            document_version: None,
            restore_before: false,
            selection: None,
            replacement: None,
        }
    }

    pub(in crate::grid) fn with_before(mut self, before: Option<Vec<u8>>) -> Self {
        self.live = before.is_none();
        self.before = before;
        self
    }

    /// Exact checked replacement retained while the confirmation menu owns focus.
    pub(in crate::grid) fn restore_bytes(&self) -> &[u8] {
        self.replacement.as_deref().unwrap_or_else(|| {
            if self.restore_before {
                self.before.as_deref().unwrap_or(&self.bytes)
            } else {
                &self.bytes
            }
        })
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
    /// One flat row per visible operation in the current scope.
    records: Vec<records::Record>,
    summary_locale: nanobug::i18n::Locale,
    /// Reattach after switching away from a filter, label editor or restoration review.
    ink: Arc<std::collections::HashMap<String, super::native_panel::ColumnInk>>,
    filter: filter::Filter,
    filter_draft: Option<filter::Filter>,
    all_snapshots: bool,
    formal_selection: Option<String>,
    /// Snapshot of the manager's visible rows. The manager still owns navigation.
    explorer: Option<trees::Browser>,
    /// Detail navigation is restricted to the selected operation and queried subtree.
    changes: Option<trees::Changes>,
    /// Stable revision selection restored after closing nested detail.
    selected: Option<String>,
    loading: Option<Loading>,
    /// Loaded detail, absent while browsing the table.
    comparison: Option<Comparison>,
    /// Whether the explicit restore decision is currently shown.
    confirming: bool,
    review: Option<Review>,
    options: RestoreOptions,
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
            summary_locale: nanobug::i18n::locale(),
            ink: Default::default(),
            filter: filter::Filter::default(),
            filter_draft: None,
            all_snapshots: false,
            formal_selection: None,
            explorer: None,
            changes: None,
            previews: nanobug::comparison_service::PreviewCache::new(8, 64 * 1024 * 1024),
            selected: None,
            scope,
            comparison: None,
            loading: None,
            confirming: false,
            review: None,
            options: RestoreOptions::default(),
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
        self.entries.get(self.selected_record()?.members[0])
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

    /// Show a pending query without keeping the previous scope's rows actionable.
    pub(in crate::grid) fn start_index(&mut self, focus_explorer: bool) {
        self.loading = Some(Loading::Index);
        self.previews.retain(|_| false);
        self.entries.clear();
        self.records.clear();
        self.changes = None;
        self.comparison = None;
        self.menu = false;
        self.label_prompt = None;
        self.confirming = false;
        self.review = None;
        self.rebuild(Some(if focus_explorer {
            "explorer"
        } else {
            "history"
        }));
    }

    pub(in crate::grid) fn start_preview(&mut self, entry: &HistoryEntry) {
        self.loading = Some(Loading::Detail(entry.id.clone()));
        self.comparison = None;
        self.rebuild(Some(if self.changes.is_some() {
            "changes"
        } else {
            "history-detail-header"
        }));
    }

    /// A background index update must never retarget a preview, prompt or restore action.
    pub(in crate::grid) fn browsing_list(&self) -> bool {
        self.loading.is_none()
            && self.comparison.is_none()
            && self.changes.is_none()
            && self.filter_draft.is_none()
            && self.label_prompt.is_none()
            && !self.menu
            && !self.confirming
            && self.review.is_none()
    }

    pub(in crate::grid) fn loading(&self) -> bool {
        self.loading.is_some()
    }

    pub(in crate::grid) fn finish_loading(&mut self) {
        self.loading = None;
    }

    /// A pending read only returns raw metadata. Reapply the current filter, preserving
    /// input, menu, and keyboard focus if the user has continued navigating meanwhile.
    pub(in crate::grid) fn receive_entries(&mut self, entries: Vec<HistoryEntry>) {
        self.entries = entries;
        self.index_records();
        if self.filter_draft.is_none() && self.label_prompt.is_none() {
            self.rebuild(None);
        }
    }

    /// Replace query results while retaining the selected identity whenever still available.
    #[cfg(test)]
    pub(in crate::grid) fn set_entries(&mut self, entries: Vec<HistoryEntry>) {
        self.start_index(false);
        self.finish_loading();
        self.receive_entries(entries);
    }

    /// Publish a new frame; `focus` requests a one-time native focus change.
    fn rebuild(&mut self, focus: Option<&str>) {
        if self.summary_locale != nanobug::i18n::locale() {
            self.index_records();
        }
        self.revision += 1;
        let frame = self.frame(focus);
        self.panel.sync(&frame, 1, "");
        self.panel.set_column_ink(Arc::clone(&self.ink));
    }
}
