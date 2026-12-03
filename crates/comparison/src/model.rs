//! Serializable comparison identities and source-coordinate changes shared by all consumers.

use serde::{Deserialize, Serialize};

/// One display row; missing source lines are view-only spacers without document text.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct DiffRow {
    /// Zero-based source line in the newer document.
    pub new: Option<usize>,
    /// Zero-based source line in the older document.
    pub old: Option<usize>,
    /// Change classification used by themed previews.
    pub kind: ChangeKind,
    /// Selectable change identity, valid only within this comparison fingerprint.
    pub change: Option<usize>,
}

/// A selectable replacement, added line, or removed line in physical source coordinates.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Change {
    /// Stable ordinal for the same algorithm version and exact input bytes.
    pub id: usize,
    /// Inclusive old source line.
    pub old_start: usize,
    /// Exclusive old source line.
    pub old_end: usize,
    /// Inclusive new source line.
    pub new_start: usize,
    /// Exclusive new source line.
    pub new_end: usize,
    /// Replacements are indivisible; added and removed lines may be selected separately.
    pub kind: ChangeKind,
}

/// Textual difference role, independent of any renderer or theme.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// Unchanged source text.
    Equal,
    /// Text exists only in the newer version.
    Addition,
    /// Text exists only in the older version.
    Deletion,
    /// One contiguous old range is replaced by one new range.
    Modification,
}

/// Complete immutable comparison used for both previews and selected-change application.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Comparison {
    /// Display-only alignment of the two original documents.
    pub rows: Vec<DiffRow>,
    /// All selectable changes, in source order.
    pub changes: Vec<Change>,
    /// Algorithm identity, exact input bytes, and existence flags hashed together.
    pub fingerprint: String,
}

/// Applying selected canonical changes never includes unselected source differences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedText {
    /// Original old text with exactly the requested changes applied.
    pub text: String,
    /// Whether every change was selected; callers use this for file existence or mode transitions.
    pub complete: bool,
}

/// A borrowed immutable source; absent and present-but-empty files remain distinguishable.
#[derive(Clone, Copy, Debug)]
pub struct TextSnapshot<'a> {
    /// Complete source content without alignment padding.
    pub text: &'a str,
    /// Whether the source version contains an actual file.
    pub exists: bool,
}

/// A rejected comparison or merge operation; callers decide how to display the explanation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparisonError {
    /// Human-readable reason, without filesystem or repository side effects.
    pub message: String,
}

impl std::fmt::Display for ComparisonError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.message.fmt(output)
    }
}

impl std::error::Error for ComparisonError {}

/// Construct an operation error from a reason; all errors leave caller-owned text unchanged.
pub(crate) fn failure(message: impl Into<String>) -> ComparisonError {
    ComparisonError {
        message: message.into(),
    }
}

/// One unresolved conflict; byte ranges address the current result, never the input sources.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct MergeBlock {
    /// Ordinal within the exact current result revision.
    pub id: usize,
    /// Inclusive UTF-8 byte offset of the conflict marker block.
    pub start: usize,
    /// Exclusive UTF-8 byte offset of the conflict marker block.
    pub end: usize,
    /// Current-side source text.
    pub current: String,
    /// Common ancestor text; `None` is retained only for imported two-way conflict markers.
    pub base: Option<String>,
    /// Incoming-side source text.
    pub incoming: String,
    /// Explicit current-side decision awaiting the other side, if any.
    pub current_decision: Option<SideDecision>,
    /// Explicit incoming-side decision awaiting the other side, if any.
    pub incoming_decision: Option<SideDecision>,
}

/// One side's explicit decision, distinct from resolving the whole conflict.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SideDecision {
    /// Include this source when both sides have been decided.
    Accept,
    /// Exclude this source when both sides have been decided.
    Ignore,
}

/// Deliberate and automatic operations on caller-owned merge result text.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MergeAction {
    /// Resolve one conflict using the current side.
    UseCurrent,
    /// Resolve one conflict using the incoming side.
    UseIncoming,
    /// Resolve one conflict using current text followed by incoming text.
    UseBoth,
    /// Record acceptance of the current source.
    AcceptCurrent,
    /// Record exclusion of the current source.
    IgnoreCurrent,
    /// Record acceptance of the incoming source.
    AcceptIncoming,
    /// Record exclusion of the incoming source.
    IgnoreIncoming,
    /// Restore only uncontested source changes without overwriting manual result edits.
    ApplyNonConflicting,
    /// Resolve only conflicts with a deterministic common-base combination.
    ResolveSimple,
}

/// A real three-way merge computed from one common ancestor and two complete versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergePlan {
    /// Initial merged text; unresolved regions retain editable diff3 markers.
    pub result: String,
    /// Unresolved conflicts in the exact result above.
    pub conflicts: Vec<MergeBlock>,
    /// Exact three-source identity used to reject stale operations.
    pub fingerprint: String,
}

/// Shared display row for source/result/source merge views.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreeWayRow {
    /// Physical line in the immutable current source, or a visual spacer.
    pub current: Option<usize>,
    /// Physical line in the editable result, or a visual spacer.
    pub result: Option<usize>,
    /// Physical line in the immutable incoming source, or a visual spacer.
    pub incoming: Option<usize>,
    /// Current source decoration relative to the result.
    pub current_kind: ChangeKind,
    /// Result decoration relative to both sources.
    pub result_kind: ChangeKind,
    /// Incoming source decoration relative to the result.
    pub incoming_kind: ChangeKind,
}

/// A single common display coordinate system for three real documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreeWayRows {
    /// Ordered display rows; each physical source line appears exactly once.
    pub rows: Vec<ThreeWayRow>,
}
