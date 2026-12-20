//! Durable local file revisions, independent of document undo and crash recovery.

mod objects;
mod observe;
mod operations;
mod retention;
mod state;
mod store;
mod synchronization;
mod types;

pub use observe::HistoryObserver;
pub use operations::{OperationHistory, PreparedHistory};
pub use store::HistoryStore;
pub use types::{
    ChangeInput, ChangeKind, ChangeSetInput, HistoryEntry, HistorySource, PruneReport, RestorePlan,
    RetentionPolicy,
};

#[cfg(test)]
mod operations_tests;
#[cfg(test)]
mod tests;
