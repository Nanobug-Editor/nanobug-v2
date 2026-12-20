//! The helper sends UTF-8 text outside its application-specific metadata.
//! On success the host replaces just that value with an instance-scoped reference.
use nanobug_comparison::ChangeKind;
use serde::{Deserialize, Serialize};

/// JSON array of extensions handled by enabled preview providers in this project.
/// Only comparison tools launched by a supporting host receive this capability hint.
pub const PREVIEW_EXTENSIONS_ENV: &str = "NANOBUG_COMPARISON_PREVIEW_EXTENSIONS";

/// A previous opaque version, supplied only on a foreground revalidation.
pub const IF_VERSION_ENV: &str = "NANOBUG_COMPARISON_IF_VERSION";
/// Set to "1" on speculative reads. Never prompt or invoke side-effecting filters in this mode.
pub const SPECULATIVE_ENV: &str = "NANOBUG_COMPARISON_SPECULATIVE";

/// Opt a deterministic, read-only comparison into the host's bounded memory cache.
/// Each immutable stdin must contain all version identifiers. For mutable inputs set
/// revalidate or use CaptureComparison to bypass the preview cache entirely.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewRequest {
    pub tool: String,
    pub args: Vec<String>,
    pub pair_pointer: String,
    /// Exact input used for both the initial read and subsequent lookups.
    pub stdin: String,
    /// Always launch the provider before replay. Return top-level comparison_version (1–128
    /// printable ASCII bytes) with a complete pair. If IF_VERSION_ENV matches the current
    /// content and metadata, the provider may return only {"comparison_unchanged":"<version>"}.
    #[serde(default)]
    pub revalidate: bool,
    /// Nearest first, at most four. Same executable, arguments, project and permission grant.
    #[serde(default)]
    pub preload: Vec<String>,
    /// Optionally prime an entry from a capture already delivered with another response.
    /// In this mode no foreground tool is launched and the service returns an acknowledgement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<PreviewSeed>,
}

/// Only the originating module can re-associate its existing immutable grant with a narrower read.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewSeed {
    pub handle: u64,
    /// The provider's equivalent standalone response, with null at pair_pointer.
    pub metadata: serde_json::Value,
}

/// Optional `files` entries alongside `left` and `right` in a helper capture.
/// Use an empty string for the corresponding text. The host consumes bytes before WASM.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureFile {
    pub extension: String,
    pub base64: String,
}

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
