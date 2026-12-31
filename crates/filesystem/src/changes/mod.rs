//! Bounded native hints and on-demand disk observations, independent of windows and documents.

mod committed;
mod directory;
mod hints;
mod identity;
mod monitor;
mod moves;
mod native_filter;
mod pattern_worker;
mod patterns;
mod reader;
mod scopes;
mod snapshot;
mod stats;
pub use hints::DirectoryHints;
pub use identity::FileIdentity;
pub use moves::VerifiedMove;
pub use patterns::{PatternInterest, PatternObservation, ProjectFileFilter};
pub use scopes::{ScopeChange, ScopeChangeKind, ScopeInterest, ScopeObservation};

pub use committed::{CommittedChange, record_changed, record_path_changes, record_write};
pub use directory::{DirectoryInterest, DirectoryObservation};
pub use monitor::{ChangeBatch, FileMonitor, MonitorOptions};
pub use snapshot::{DiskSnapshot, DiskVersion, FileObservation};
