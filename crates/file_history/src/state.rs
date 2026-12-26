//! Replayable metadata derived from immutable grouped operations.

use super::{ChangeKind, HistoryEntry};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

/// Retained versions plus the file identities needed to follow earlier paths.
#[derive(Default, Deserialize, Serialize)]
pub(super) struct State {
    /// Durable root aliases preserve the logical history namespace after a verified project move.
    #[serde(default)]
    pub(super) scope_aliases: BTreeMap<PathBuf, PathBuf>,
    /// Last published operation, including operations whose entries were pruned.
    pub(super) sequence: u64,
    /// Versions in publication order, oldest first.
    pub(super) entries: Vec<HistoryEntry>,
    /// Logical identities and their current or deleted locations.
    pub(super) files: BTreeMap<String, Identity>,
}

/// Path lineage independent of whether every intermediate version remains retained.
#[derive(Deserialize, Serialize)]
pub(super) struct Identity {
    /// Project identity supplied with the original capture.
    pub(super) scope: PathBuf,
    /// Latest path of this logical file.
    pub(super) path: PathBuf,
    /// Every recorded location used to find the retained lineage.
    pub(super) aliases: Vec<PathBuf>,
    /// Whether the latest operation removed the path.
    pub(super) deleted: bool,
    /// Last content digest, used to skip unchanged automatic checkpoints.
    pub(super) object: String,
}

impl State {
    /// Alias targets are flattened on publication; old immutable entries keep their original scope.
    pub(super) fn resolve_scope(&self, scope: &Path) -> PathBuf {
        self.scope_aliases
            .iter()
            .find(|(alias, _)| same_path(alias, scope))
            .map_or_else(|| scope.to_owned(), |(_, original)| original.clone())
    }

    /// Find a currently existing identity at `path` within `scope`.
    pub(super) fn current(&self, scope: &Path, path: &Path) -> Option<(&str, &Identity)> {
        self.files
            .iter()
            .find(|(_, file)| {
                !file.deleted && same_path(&file.scope, scope) && same_path(&file.path, path)
            })
            .map(|(id, file)| (id.as_str(), file))
    }

    /// Only observations carrying an explicit operation marker can extend a live batch.
    /// Unrelated scope notifications and background draft samples do not end a batch.
    pub(super) fn external_operation(&self, scope: &Path, now: u64) -> Option<(String, u64)> {
        use super::HistorySource;
        let last = self.entries.iter().rev().find(|entry| {
            !matches!(
                entry.source,
                HistorySource::Protection | HistorySource::Checkpoint | HistorySource::Baseline
            ) && same_path(&entry.scope, scope)
        })?;
        let start = last.external_start_ms?;
        (now.checked_sub(last.timestamp_ms)? < 10_000 && now.checked_sub(start)? < 60_000)
            .then(|| (last.change_set.clone(), start))
    }

    /// Apply one committed `entry` to identities before retaining its visible metadata.
    pub(super) fn apply(&mut self, entry: HistoryEntry) {
        let identity = self
            .files
            .entry(entry.file_id.clone())
            .or_insert_with(|| Identity {
                scope: entry.scope.clone(),
                path: entry.path.clone(),
                aliases: Vec::new(),
                deleted: false,
                object: entry.object.clone(),
            });
        for path in entry
            .previous_path
            .iter()
            .chain(std::iter::once(&entry.path))
        {
            if !identity.aliases.iter().any(|prior| same_path(prior, path)) {
                identity.aliases.push(path.clone());
            }
        }
        identity.path.clone_from(&entry.path);
        identity.deleted = entry.kind == ChangeKind::Deleted;
        identity.object.clone_from(&entry.object);
        if entry.external_start_ms.is_some()
            && let Some(previous) = self.entries.iter_mut().rev().find(|previous| {
                previous.change_set == entry.change_set && previous.file_id == entry.file_id
            })
        {
            previous.superseded = true;
        }
        self.entries.push(entry);
    }
}

/// Normalize an absolute path without requiring the file to survive deletion.
pub(super) fn absolute(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "History paths must be absolute");
    let path = nanobug_filesystem::normalized_path(path);
    let mut normalized = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    Ok(normalized)
}

/// Compare normalized paths using Windows' usual case-insensitive spelling.
pub(super) fn same_path(left: &Path, right: &Path) -> bool {
    #[cfg(windows)]
    {
        left.as_os_str().to_string_lossy().to_lowercase()
            == right.as_os_str().to_string_lossy().to_lowercase()
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

/// Whether `path` belongs to the inclusive `directory` subtree, component by component.
pub(super) fn in_directory(path: &Path, directory: &Path) -> bool {
    #[cfg(windows)]
    {
        PathBuf::from(path.to_string_lossy().to_lowercase())
            .starts_with(PathBuf::from(directory.to_string_lossy().to_lowercase()))
    }
    #[cfg(not(windows))]
    {
        path.starts_with(directory)
    }
}
