//! Durable local file revisions, independent of document undo and crash recovery.

mod objects;
mod observe;
mod synchronization;
mod retention;
mod state;
mod store;
mod types;

pub use observe::HistoryObserver;

pub use store::HistoryStore;
pub use types::{
    ChangeInput, ChangeKind, ChangeSetInput, HistoryEntry, HistorySource, PruneReport, RestorePlan,
    RetentionPolicy,
};

#[cfg(test)]
mod tests;
