//! Named executable settings and save-before-run contracts. All paths are validated by the host.
use serde::{Deserialize, Serialize};

/// Relative subdirectories of the standard Windows user and system installation roots.
/// Searched after PATH, only on an explicit request to detect the executable.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WindowsSearch {
    pub directories: Vec<String>,
}

/// A tool that needs a saved working tree. The host validates the root marker,
/// ownership, grants and outstanding document saves before starting the command.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    /// A single portable filename, which may be a directory or a file.
    pub marker: String,
    /// Error delivered to the provider if the marker is absent.
    pub missing_marker: String,
    /// Prefix for a host save failure. The underlying error follows verbatim.
    pub save_failure: String,
}
