//! Editor-facing project trust choices and their effective, profile-local state.
use std::path::PathBuf;

/// A deliberate user choice, shared by every plugin in the affected project or directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustChoice {
    /// Trust only the current project's physical root.
    Project,
    /// Trust its physical parent and descendants; clear this project's explicit restriction.
    ParentDirectory,
    /// Restrict this project even if a containing directory is trusted.
    Restricted,
    /// Remove the nearest containing trusted directory, leaving other explicit choices intact.
    RemoveTrustedDirectory,
}

/// Effective authority for an open project, without exposing mutable permission storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectTrust {
    /// Physical project directory shown in the confirmation.
    pub root: PathBuf,
    /// Physical parent offered as the optional development-directory scope.
    pub parent: Option<PathBuf>,
    /// Nearest trusted containing directory, also available when an exact restriction overrides it.
    pub trusted_directory: Option<PathBuf>,
    /// Whether native tools and language servers may run for this project.
    pub trusted: bool,
    /// Whether a saved choice or directory rule already resolves the initial prompt.
    pub decided: bool,
}
