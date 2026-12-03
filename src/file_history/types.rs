//! Public values shared by history producers, browsers and restoration callers.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The operation which made a recoverable version worth retaining.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HistorySource {
    /// The disk contents first observed before Nanobug changes them.
    Baseline,
    /// Contents successfully written to the file.
    Saved,
    /// A periodic checkpoint of unsaved editor text.
    Checkpoint,
    /// Current text protected before applying an older version.
    BeforeRestore,
    /// A version observed after a change made outside the editor.
    ExternalChange,
    /// A create, move or delete requested through the editor.
    FileOperation,
    /// A user-labelled point that must not be coalesced with its neighbour.
    ManualLabel,
}

/// The effect of one recorded change on a file's identity and location.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// New contents at the current path.
    Snapshot,
    /// The same logical file now has another path.
    Moved,
    /// The file was removed; its last contents remain recoverable.
    Deleted,
}

/// Limits applied to retained metadata and compressed content objects.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct RetentionPolicy {
    /// Maximum elapsed age in days; zero disables age-based expiry.
    pub max_age_days: u64,
    /// Maximum number of versions per logical file; zero disables this limit.
    pub max_entries_per_file: usize,
    /// Maximum total compressed object bytes; zero disables this limit.
    pub max_bytes: u64,
}

impl Default for RetentionPolicy {
    /// Keep thirty days, two hundred versions per file and one GiB of objects.
    fn default() -> Self {
        Self {
            max_age_days: 30,
            max_entries_per_file: 200,
            max_bytes: 1024 * 1024 * 1024,
        }
    }
}

/// One immutable revision returned by file, directory and project queries.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct HistoryEntry {
    /// Opaque revision identifier, stable across cleanup and reopening.
    pub id: String,
    /// Shared operation identifier for a multi-file change.
    pub change_set: String,
    /// Stable logical identity, retained through recorded moves and deletion.
    pub file_id: String,
    /// Absolute project or standalone-file scope supplied by the caller.
    pub scope: PathBuf,
    /// Absolute file path at this point in its history.
    pub path: PathBuf,
    /// Original path for a move; otherwise absent.
    pub previous_path: Option<PathBuf>,
    /// Whether this revision changed contents, location or existence.
    pub kind: ChangeKind,
    /// Why this revision was captured.
    pub source: HistorySource,
    /// Optional human-readable operation or checkpoint label.
    pub label: Option<String>,
    /// Capture time as milliseconds since the Unix epoch.
    pub timestamp_ms: u64,
    /// Original byte length, before compression.
    pub size: u64,
    /// SHA-256 of the exact stored bytes, including encoding markers and line endings.
    pub object: String,
}

/// A file event prepared before publishing one atomic operation record.
#[derive(Clone, Debug)]
pub struct ChangeInput {
    /// Absolute current or destination path of the logical file.
    pub path: PathBuf,
    /// Original absolute path when recording a move.
    pub previous_path: Option<PathBuf>,
    /// File event represented by these contents.
    pub kind: ChangeKind,
    /// Exact bytes to preserve; deletion keeps the contents before removal.
    pub bytes: Vec<u8>,
}

impl ChangeInput {
    /// Capture `bytes` at `path` without changing its recorded location.
    pub fn snapshot(path: impl Into<PathBuf>, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            previous_path: None,
            kind: ChangeKind::Snapshot,
            bytes: bytes.into(),
        }
    }

    /// Keep one identity while moving `from` to `to`, preserving `bytes`.
    pub fn moved(
        from: impl Into<PathBuf>,
        to: impl Into<PathBuf>,
        bytes: impl Into<Vec<u8>>,
    ) -> Self {
        Self {
            path: to.into(),
            previous_path: Some(from.into()),
            kind: ChangeKind::Moved,
            bytes: bytes.into(),
        }
    }

    /// Retain `before_bytes` after the caller removes `path`.
    pub fn deleted(path: impl Into<PathBuf>, before_bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            previous_path: None,
            kind: ChangeKind::Deleted,
            bytes: before_bytes.into(),
        }
    }
}

/// A caller-defined operation published entirely or not at all.
#[derive(Clone, Debug)]
pub struct ChangeSetInput {
    /// Project root used to isolate histories with the same relative filenames.
    pub scope: PathBuf,
    /// Shared reason for this operation's file revisions.
    pub source: HistorySource,
    /// Optional description attached to each revision in the group.
    pub label: Option<String>,
    /// Event time when known; `None` uses the time of publication.
    pub timestamp_ms: Option<u64>,
    /// Ordered file events; each event sees preceding events in this group.
    pub changes: Vec<ChangeInput>,
}

/// A version-bound restoration request; applying it to a document remains the caller's job.
#[derive(Clone, Debug)]
pub struct RestorePlan {
    /// Retained revision whose exact bytes should be restored.
    pub entry: HistoryEntry,
    /// SHA-256 of the current contents when the caller prepared the request.
    pub expected_current: String,
}

/// Observable cleanup results for storage reporting and focused tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PruneReport {
    /// Number of revisions removed by the configured limits.
    pub removed_entries: usize,
    /// Number of unreferenced compressed objects removed.
    pub removed_objects: usize,
    /// Compressed bytes still referenced after cleanup.
    pub retained_bytes: u64,
}
