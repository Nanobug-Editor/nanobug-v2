//! Opt-in disk invalidations. A batch is a hint to requery, never a document edit or transaction log.

pub use nanobug_ui_model::display_path;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// Manifest experiment and host-confirmed input capability.
pub const CONTRACT: &str = "file-changes-2026-12-05-1";
/// Bound per-instance demand and pending transport independently from project size.
pub const MAX_SUBSCRIPTIONS: usize = 32;
pub const MAX_CHANGES: usize = 256;

/// Fixed, host-scheduled file decoration query. The guest cannot choose arguments or stdin.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StatusProvider {
    pub module: String,
    /// Static disk interest for the host query, independent of any open guest panel.
    pub watch: Watch,
    /// Bundled helper invoked with the single argument STATUS_ARGUMENT.
    pub tool: String,
    /// Optional user-configured executable passed as a JSON string on stdin.
    pub path_setting: Option<String>,
}

pub const STATUS_ARGUMENT: &str = "--file-status";
/// A complete replacement. Keys use project-relative paths, including deleted files.
pub type StatusSnapshot = std::collections::BTreeMap<String, crate::panel::FileStatus>;

/// A project-relative file or directory; explicit subscriptions bypass display/noise exclusions.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Watch {
    pub path: PathBuf,
    #[serde(default)]
    pub recursive: bool,
    /// Empty means all kinds. Only explicit exclusions below suppress matching descendants.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<Kind>,
    /// Project-relative subtrees excluded by this subscription, not by other subscriptions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<PathBuf>,
}

/// Confirmed existence after a coalesced platform/internal hint; consumers reread their own state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Created,
    Changed,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Change {
    pub path: PathBuf,
    pub kind: Kind,
}

/// Sequence is monotonic per monitor; rescan requires requerying the entire subscribed scope.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Batch {
    pub sequence: u64,
    #[serde(default)]
    pub rescan: bool,
    #[serde(default)]
    pub changes: Vec<Change>,
}

impl Batch {
    /// Coalesce while a guest is busy; overflow retains an explicit repair obligation.
    pub fn merge(&mut self, newer: &Self) {
        if newer.sequence < self.sequence {
            return;
        }
        self.sequence = newer.sequence;
        self.rescan |= newer.rescan;
        if self.rescan {
            self.changes.clear();
            return;
        }
        for change in &newer.changes {
            self.changes.retain(|old| old.path != change.path);
            if self.changes.len() >= MAX_CHANGES {
                self.rescan = true;
                self.changes.clear();
                break;
            }
            self.changes.push(change.clone());
        }
    }
}

impl Watch {
    /// Match a normalized project-relative path without reading any file.
    pub fn matches(&self, change: &Change) -> bool {
        let normalized: PathBuf = self
            .path
            .components()
            .filter(|part| *part != Component::CurDir)
            .collect();
        let root = normalized.as_path();
        (change.path == root
            || change.path.starts_with(root)
                && (self.recursive || change.path.parent() == Some(root)))
            && (self.kinds.is_empty() || self.kinds.contains(&change.kind))
            && !self.exclude.iter().any(|path| {
                let path: PathBuf = path
                    .components()
                    .filter(|part| *part != Component::CurDir)
                    .collect();
                change.path.starts_with(path)
            })
    }
}

/// Validate before installing subscriptions; this contract never grants new file permissions.
pub fn validate(watches: &[Watch]) -> Result<(), String> {
    fn relative(path: &Path) -> bool {
        path.as_os_str().len() <= 4096
            && !path.as_os_str().is_empty()
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
    }
    if watches.len() > MAX_SUBSCRIPTIONS {
        return Err("Too many file subscriptions".into());
    }
    for watch in watches {
        if !relative(&watch.path)
            || watch.kinds.len() > 3
            || watch.exclude.len() > 32
            || !watch.exclude.iter().all(|path| relative(path))
        {
            return Err("File subscriptions must use bounded project-relative paths".into());
        }
    }
    Ok(())
}
