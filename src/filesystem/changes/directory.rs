//! Shallow, policy-specific directory observations for active browsing scopes.

use crate::filesystem::{DirectoryEntry, DirectoryOptions, normalized_path, read_directory};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// A directory listing needed by an owner, independent of its selection and expanded tree.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DirectoryInterest {
    /// Lexically normalized directory; absent directories remain valid interests.
    pub path: PathBuf,
    /// File pickers may enter directory links; project trees keep their non-following policy.
    pub follow_directory_links: bool,
}

impl DirectoryInterest {
    /// Observe `path` using the caller's `follow_directory_links` navigation policy.
    pub fn new(path: &Path, follow_directory_links: bool) -> Self {
        Self {
            path: normalized_path(path),
            follow_directory_links,
        }
    }
}

/// A completed shallow scan; failed reads preserve consumers' last successful projection.
#[derive(Clone, Debug)]
pub struct DirectoryObservation {
    /// The exact scope and link policy that produced these entries.
    pub interest: DirectoryInterest,
    /// Sorted current children or a read error; errors never become an empty directory.
    pub result: Result<Arc<Vec<DirectoryEntry>>, String>,
}

impl DirectoryObservation {
    /// Read `interest` in the background, using shared ordering and staging visibility rules.
    pub(super) fn read(interest: DirectoryInterest) -> Self {
        let result = read_directory(
            &interest.path,
            DirectoryOptions {
                follow_directory_links: interest.follow_directory_links,
                hide_transfer_staging: true,
            },
            |_| true,
        )
        .map(Arc::new)
        .map_err(|error| format!("{error:#}"));
        Self { interest, result }
    }
}
