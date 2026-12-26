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
    /// A short-lived intermediate revision, never an editing boundary or a disk update.
    Protection,
    /// Current text protected before applying an older version.
    BeforeRestore,
    /// A version observed after a change made outside the editor.
    ExternalChange,
    /// A create, move or delete requested through the editor.
    FileOperation,
    /// A user-labelled point that must not be coalesced with its neighbour.
    ManualLabel,
}

impl HistorySource {
    /// These events describe disk contents rather than independent unsaved buffers.
    pub fn is_disk(self) -> bool {
        matches!(
            self,
            Self::Baseline | Self::Saved | Self::ExternalChange | Self::FileOperation
        )
    }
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

/// Ten binary gigabytes of compressed, deduplicated content.
pub const MAX_HISTORY_BYTES: u64 = 10 * 1024 * 1024 * 1024;

/// Limits applied to retained metadata and compressed content objects.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct RetentionPolicy {
    /// Maximum elapsed age in days; zero disables age-based expiry.
    pub max_age_days: u64,
    /// Lifetime of intermediate content, independently of formal version count.
    pub max_snapshot_hours: u64,
    /// Soft maximum number of formal operations per logical file. Zero preserves old unlimited settings.
    pub max_entries_per_file: usize,
    /// Maximum total compressed object bytes. Legacy zero values use the hard limit.
    pub max_bytes: u64,
}

impl Default for RetentionPolicy {
    /// Keep thirty days of formal history, one day of protection, and up to ten GiB.
    fn default() -> Self {
        Self {
            max_age_days: 30,
            max_snapshot_hours: 24,
            max_entries_per_file: 200,
            max_bytes: MAX_HISTORY_BYTES,
        }
    }
}

/// A known empty file still owns an object. Absence and unknown legacy state are distinct.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Before {
    /// No trusted preimage was recorded, as with old logs and first observations.
    #[default]
    Unknown,
    /// The operation created the path.
    Absent,
    /// Original bytes deduplicated with other content in this store.
    Content { object: String, size: u64 },
}

impl Before {
    fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown)
    }

    pub(super) fn from_entry(entry: &HistoryEntry) -> Self {
        Self::Content {
            object: entry.object.clone(),
            size: entry.size,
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
    /// Only verified external notifications carry this marker. Legacy events never coalesce.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_start_ms: Option<u64>,
    /// A later observation in the same operation superseded these bytes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub superseded: bool,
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
    /// Per-file state at the start of the operation, independent from the preceding row.
    #[serde(default, skip_serializing_if = "Before::is_unknown")]
    pub before: Before,
}

impl HistoryEntry {
    /// A move remains discoverable from both the source and the destination subtree.
    pub fn touches(&self, directory: &std::path::Path) -> bool {
        super::state::in_directory(&self.path, directory)
            || self
                .previous_path
                .as_deref()
                .is_some_and(|old| super::state::in_directory(old, directory))
    }

    /// Short-lived protection records can be inspected independently of formal operations.
    pub fn is_intermediate(&self) -> bool {
        self.source == HistorySource::Protection || self.superseded
    }

    /// Supersession changes presentation, never the immutable revision behind a handle.
    pub(super) fn retains(&self, requested: &Self) -> bool {
        if self.id != requested.id {
            return false;
        }
        if self.superseded == requested.superseded {
            return self == requested;
        }
        let mut original = self.clone();
        original.superseded = requested.superseded;
        original == *requested
    }

    /// Referenced objects, counting each distinct object once per entry.
    pub(super) fn objects(&self) -> impl Iterator<Item = &String> {
        let prior = match &self.before {
            Before::Content { object, .. } if object != &self.object => Some(object),
            _ => None,
        };
        std::iter::once(&self.object).chain(prior)
    }
}

/// Direct knowledge of the target before a write. Overrides reconstructed disk history.
#[derive(Clone, Debug, Default)]
pub enum Original {
    #[default]
    Unobserved,
    Absent,
    Bytes(Vec<u8>),
}

/// Last known path and presence of a retained file identity at restore time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreLocation {
    pub path: PathBuf,
    pub deleted: bool,
    /// An explicit creation may be removed only if no later retained change superseded it.
    pub changed_since_creation: bool,
}

/// The live path and both historical sides belong to one retained revision.
/// A caller with the immutable body already cached can omit its second decompression.
pub struct PreviewSource {
    pub path: PathBuf,
    pub before: Option<Vec<u8>>,
    pub body: Option<Vec<u8>>,
}

/// The revision and location the user reviewed, and any existing content to protect.
pub struct RestoreBackup<'a> {
    pub entry: &'a HistoryEntry,
    pub location: &'a RestoreLocation,
    /// None only when both the file and its buffer are absent.
    pub current: Option<&'a [u8]>,
}

/// Verified bytes and their live identity from one metadata generation.
pub struct RestoreSource {
    pub location: RestoreLocation,
    pub bytes: Vec<u8>,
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
    /// Optional exact preimage supplied by the operation owner.
    pub original: Original,
}

impl ChangeInput {
    /// Attach the exact state observed before this operation.
    pub fn with_original(mut self, original: Original) -> Self {
        self.original = original;
        self
    }

    /// Capture `bytes` at `path` without changing its recorded location.
    pub fn snapshot(path: impl Into<PathBuf>, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            previous_path: None,
            kind: ChangeKind::Snapshot,
            bytes: bytes.into(),
            original: Original::Unobserved,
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
            original: Original::Unobserved,
        }
    }

    /// Retain `before_bytes` after the caller removes `path`.
    pub fn deleted(path: impl Into<PathBuf>, before_bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            previous_path: None,
            kind: ChangeKind::Deleted,
            bytes: before_bytes.into(),
            original: Original::Unobserved,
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
    /// Number of visible operations and individually retained protection snapshots removed.
    pub removed_records: usize,
    /// Number of unreferenced compressed objects removed.
    pub removed_objects: usize,
    /// Compressed bytes still referenced after cleanup.
    pub retained_bytes: u64,
    /// The policy and index are committed. A later maintenance pass can reclaim leftover files.
    pub deferred_cleanup: Option<String>,
}
