//! Editor-facing project trust choices and their effective, profile-local state.
use std::path::PathBuf;

/// A deliberate user choice, shared by every plugin in the affected project or directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustChoice {
    /// Trust only the current project's physical root.
    Project,
    /// Trust the physical parent and descendants, preserving every explicit project choice.
    ParentDirectory,
    /// Clear this project's override and use its trusted containing directory.
    InheritDirectory,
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
    /// An outer grant that would still apply after removing the nearest directory.
    pub outer_directory: Option<PathBuf>,
    /// An exact project choice takes precedence over all directory grants.
    pub explicit: bool,
    /// Whether native tools and language servers may run for this project.
    pub trusted: bool,
    /// Whether a saved choice or directory rule already resolves the initial prompt.
    pub decided: bool,
}
