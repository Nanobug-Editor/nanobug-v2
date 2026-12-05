//! Bounded in-process receipts for completed writes and host-authorized path operations.

use super::DiskVersion;
use crate::filesystem::{PathChange, normalized_path};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

/// A completed internal effect. Disk reconciliation still verifies its current result.
#[derive(Clone, Debug)]
pub struct CommittedChange {
    /// Monotonic receipt cursor; a gap requests a scoped repair rather than silent loss.
    pub sequence: u64,
    /// Shared operation identity for all effects reported together.
    pub operation: u64,
    /// Written/removed path, or previous path of a trusted internal move.
    pub path: PathBuf,
    /// Destination for an internal move; absence requires checking current existence.
    pub destination: Option<PathBuf>,
    /// Known exact written bytes, enabling attribution without a time-based ignore window.
    pub version: Option<DiskVersion>,
}

/// Process-local bounded receipt log; it owns no watches, file bytes or window references.
#[derive(Default)]
struct Journal {
    /// Next receipt sequence, shared by all native workspaces.
    sequence: u64,
    /// Counter for grouping one call's committed effects.
    operation: u64,
    /// Latest 1,024 path receipts; lagging readers recover through disk reconciliation.
    recent: VecDeque<CommittedChange>,
}

/// Access the shared receipt journal without making filesystem callers depend on a workspace.
fn journal() -> &'static Mutex<Journal> {
    static JOURNAL: OnceLock<Mutex<Journal>> = OnceLock::new();
    JOURNAL.get_or_init(|| Mutex::new(Journal::default()))
}

/// Publish a successfully written `path` with its exact `version`, after atomic publication.
pub fn record_write(path: &Path, version: DiskVersion) {
    publish([(normalized_path(path), None, Some(version))]);
}

/// Request verification of a successful internal effect at `path` whose byte version is unknown.
pub fn record_changed(path: &Path) {
    publish([(normalized_path(path), None, None)]);
}

/// Publish actual successful `changes`, retaining trusted internal move associations as one operation.
pub fn record_path_changes(changes: &[PathChange]) {
    publish(changes.iter().map(|change| {
        (
            normalized_path(&change.from),
            change.to.as_deref().map(normalized_path),
            None,
        )
    }));
}

/// Append `effects` atomically to the bounded journal, assigning one operation and per-path sequences.
fn publish(effects: impl IntoIterator<Item = (PathBuf, Option<PathBuf>, Option<DiskVersion>)>) {
    let mut journal = journal().lock().unwrap_or_else(|error| error.into_inner());
    journal.operation += 1;
    let operation = journal.operation;
    for (path, destination, version) in effects {
        journal.sequence += 1;
        let sequence = journal.sequence;
        journal.recent.push_back(CommittedChange {
            sequence,
            operation,
            path,
            destination,
            version,
        });
        if journal.recent.len() > 1024 {
            journal.recent.pop_front();
        }
    }
}

/// Current tail for a monitor that will establish its own initial disk baseline.
pub(super) fn current_sequence() -> u64 {
    journal()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .sequence
}

/// Retain exact attribution across asynchronous read completion; no time-based ignore interval.
pub(super) fn matching_write(path: &Path, version: DiskVersion) -> Option<CommittedChange> {
    let journal = journal().lock().unwrap_or_else(|error| error.into_inner());
    journal
        .recent
        .iter()
        .rev()
        .find(|entry| entry.path == path || entry.destination.as_deref() == Some(path))
        .filter(|entry| entry.path == path && entry.version == Some(version))
        .cloned()
}

/// Return receipts after `cursor` and whether bounded retention lost part of that interval.
pub(super) fn since(cursor: &mut u64) -> (Vec<CommittedChange>, bool) {
    let journal = journal().lock().unwrap_or_else(|error| error.into_inner());
    let gap = journal
        .recent
        .front()
        .is_some_and(|entry| entry.sequence > cursor.saturating_add(1));
    let entries = journal
        .recent
        .iter()
        .filter(|entry| entry.sequence > *cursor)
        .cloned()
        .collect();
    *cursor = journal.sequence;
    (entries, gap)
}
