//! The helper sends UTF-8 text outside its application-specific metadata.
//! On success the host replaces just that value with an instance-scoped reference.
use nanobug_comparison::ChangeKind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureInput {
    /// Current text on the left.
    pub left: String,
    /// Base text on the right.
    pub right: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct CaptureResult {
    pub handle: u64,
    pub runs: Vec<ChangeRun>,
}

/// Contiguous ranges in the base and current documents. Ends are exclusive.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChangeRun {
    pub first: usize,
    pub old_start: usize,
    pub old_end: usize,
    pub new_start: usize,
    pub new_end: usize,
    pub kind: ChangeKind,
}
