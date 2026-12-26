//! Durable local file revisions, independent of document undo and crash recovery.

mod objects;
mod observe;
mod operations;
mod retention;
#[cfg(test)]
mod retention_tests;
mod state;
mod store;
mod synchronization;
mod types;

pub use observe::HistoryObserver;
pub use operations::{OperationHistory, PreparedHistory};
pub use retention::{HistoryUsage, PolicyPreview};
pub use store::HistoryStore;
pub use types::{
    Before, ChangeInput, ChangeKind, ChangeSetInput, HistoryEntry, HistorySource,
    MAX_HISTORY_BYTES, Original, PreviewSource, PruneReport, RestoreBackup, RestoreLocation,
    RestorePlan, RestoreSource, RetentionPolicy,
};

#[cfg(test)]
mod operations_tests;
#[cfg(test)]
mod tests;
