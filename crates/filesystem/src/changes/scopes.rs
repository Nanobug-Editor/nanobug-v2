//! Bounded invalidations for explicit recursive subscribers, without a full project index.

use std::{collections::HashSet, path::PathBuf};

/// A metadata-only observation scope; subscribing never opens file contents.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScopeInterest {
    pub path: PathBuf,
    pub recursive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeChangeKind {
    Created,
    Changed,
    Removed,
}

#[derive(Clone, Debug)]
pub struct ScopeChange {
    pub path: PathBuf,
    pub kind: ScopeChangeKind,
}

/// Scoped paths with confirmed existence, or an explicit obligation to requery after loss.
#[derive(Clone, Debug)]
pub struct ScopeObservation {
    pub interest: ScopeInterest,
    pub changes: Vec<ScopeChange>,
    pub rescan: bool,
}

impl ScopeInterest {
    pub fn contains(&self, path: &std::path::Path) -> bool {
        path == self.path
            || path.starts_with(&self.path)
                && (self.recursive || path.parent() == Some(self.path.as_path()))
    }
}

/// Read existence only after coalescing; missing and unreadable remain distinct.
pub(super) fn observe(
    scopes: &HashSet<ScopeInterest>,
    pending: &HashSet<PathBuf>,
    created: &HashSet<PathBuf>,
    committed: &[super::CommittedChange],
    rescan: bool,
) -> Vec<ScopeObservation> {
    let mut changed = Vec::new();
    let mut repair = rescan;
    if pending.len() > 256 {
        repair = true;
    }
    if !repair {
        for path in pending
            .iter()
            .filter(|path| scopes.iter().any(|scope| scope.contains(path)))
        {
            let kind = match std::fs::symlink_metadata(path) {
                Ok(_) if created.contains(path) => ScopeChangeKind::Created,
                Ok(_) => ScopeChangeKind::Changed,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    ScopeChangeKind::Removed
                }
                Err(_) => {
                    repair = true;
                    continue;
                }
            };
            changed.push(ScopeChange {
                path: path.clone(),
                kind,
            });
        }
    }
    scopes
        .iter()
        .filter_map(|scope| {
            let repair = repair
                || committed.iter().any(|receipt| {
                    std::iter::once(&receipt.path)
                        .chain(receipt.destination.iter())
                        .any(|path| scope.contains(path) || scope.path.starts_with(path))
                });
            let changes: Vec<_> = changed
                .iter()
                .filter(|change| scope.contains(&change.path))
                .cloned()
                .collect();
            (repair || !changes.is_empty()).then(|| ScopeObservation {
                interest: scope.clone(),
                changes,
                rescan: repair,
            })
        })
        .collect()
}
