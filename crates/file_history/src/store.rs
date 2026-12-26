//! Cross-process storage and exact-byte revision retrieval.

use super::{
    Before, ChangeInput, ChangeKind, ChangeSetInput, HistoryEntry, HistorySource, RestorePlan,
    RetentionPolicy, objects,
    state::{State, absolute, in_directory, same_path},
};
use anyhow::{Context, Result, ensure};
use nanobug_filesystem::display_path;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// One durable operation, published only after all referenced objects exist.
#[derive(Deserialize, Serialize)]
struct ChangeSet {
    /// Optional namespace moves; older event files deserialize with no aliases.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scope_aliases: Vec<(PathBuf, PathBuf)>,
    /// Storage contract version, checked before replaying any entries.
    version: u32,
    /// Monotonic operation number allocated under the store's process lock.
    sequence: u64,
    /// Revisions belonging to this one operation.
    entries: Vec<HistoryEntry>,
}

#[cfg(test)]
mod observation_tests {
    use super::*;
    use nanobug_filesystem::{changes::FileObservation, normalized_path};

    #[test]
    fn file_sync_history_disk_precondition_releases_lock_and_rejects_newer_save() -> Result<()> {
        let root = tempfile::tempdir()?;
        let history = tempfile::tempdir()?;
        let path = root.path().join("tracked.txt");
        fs::write(&path, "external")?;
        let store = HistoryStore::open(history.path())?;
        store.capture(root.path(), &path, b"base", HistorySource::Baseline, None)?;
        let observed = FileObservation::read(normalized_path(&path), 1024);
        let input = ChangeSetInput {
            scope: root.path().into(),
            source: HistorySource::ExternalChange,
            label: None,
            timestamp_ms: None,
            changes: vec![ChangeInput::snapshot(&path, b"external".to_vec())],
        };
        let result = store.commit_observation_checked(input, &observed, || {
            // A save racing with slow external verification must acquire the store independently.
            fs::write(&path, "new saved")?;
            store.capture(root.path(), &path, b"new saved", HistorySource::Saved, None)?;
            Ok(observed.result.as_ref().unwrap().version)
        });
        assert!(result.is_err());
        let entries = store.list_file(root.path(), &path)?;
        assert_eq!(store.read(&entries[0])?, b"new saved");
        Ok(())
    }
}

/// An installation-owned local history store, shared safely by editor instances.
#[derive(Clone)]
pub struct HistoryStore {
    /// Canonical caller-selected root, independent of the current working directory.
    pub(super) root: PathBuf,
    /// A process-local invalidation hint. Reads still take the normal cross-process lock.
    generation: std::sync::Arc<AtomicU64>,
    /// Cache each project's last valid background capture policy independently.
    pub(super) filters: std::sync::Arc<super::observe::CaptureRules>,
    /// Cleanup policy applied by explicit maintenance and periodic compaction.
    pub(super) policy_override: std::sync::Arc<std::sync::Mutex<Option<RetentionPolicy>>>,
    /// In-memory mirror of durable root aliases; publication precedes the UI handoff.
    scope_aliases: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<PathBuf, PathBuf>>>,
    pending_paths: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<PathBuf, PathBuf>>>,
}

impl HistoryStore {
    /// Detect publications by this handle and its clones without polling the file system.
    /// Explicit reads always see other processes too, independently of this hint.
    pub fn local_generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    pub(super) fn notify_publication(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// Open or create `root` with the standard retention policy.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let store = Self::initialize(root.as_ref(), None)?;
        store.current_policy()?;
        Ok(store)
    }

    /// Open caller-owned `root` with explicit time, count and compressed-size limits.
    pub fn with_policy(root: impl AsRef<Path>, policy: RetentionPolicy) -> Result<Self> {
        Self::initialize(root.as_ref(), Some(policy))
    }

    fn initialize(root: &Path, policy: Option<RetentionPolicy>) -> Result<Self> {
        fs::create_dir_all(root)?;
        let root = root.canonicalize()?;
        fs::create_dir_all(root.join("events"))?;
        fs::create_dir_all(root.join("objects"))?;
        let store = Self {
            root,
            policy_override: std::sync::Arc::new(std::sync::Mutex::new(policy)),
            generation: Default::default(),
            filters: Default::default(),
            scope_aliases: Default::default(),
            pending_paths: Default::default(),
        };
        *store.scope_aliases.lock().unwrap() = store.load()?.scope_aliases;
        Ok(store)
    }

    /// Whether `path` belongs to this store's own files and must be excluded from capture.
    pub fn is_storage_path(&self, path: &Path) -> bool {
        absolute(path)
            .ok()
            .zip(absolute(&self.root).ok())
            .is_some_and(|(path, root)| in_directory(&path, &root))
    }

    /// Preserve `bytes` for `path` in `scope`, annotated with `source` and optional `label`.
    /// Unchanged ordinary captures return `None`; explicit labels and restore backups remain visible.
    pub fn capture(
        &self,
        scope: &Path,
        path: &Path,
        bytes: &[u8],
        source: HistorySource,
        label: Option<&str>,
    ) -> Result<Option<HistoryEntry>> {
        Ok(self
            .commit(ChangeSetInput {
                scope: scope.to_owned(),
                source,
                label: label.map(str::to_owned),
                timestamp_ms: None,
                changes: vec![ChangeInput::snapshot(path, bytes.to_vec())],
            })?
            .into_iter()
            .next())
    }

    /// Record the successful move from `from` to `to` within `scope`, retaining `bytes`.
    pub fn record_move(
        &self,
        scope: &Path,
        from: &Path,
        to: &Path,
        bytes: &[u8],
        source: HistorySource,
        label: Option<&str>,
    ) -> Result<HistoryEntry> {
        self.commit(ChangeSetInput {
            scope: scope.to_owned(),
            source,
            label: label.map(str::to_owned),
            timestamp_ms: None,
            changes: vec![ChangeInput::moved(from, to, bytes.to_vec())],
        })?
        .into_iter()
        .next()
        .context("Move did not produce a history revision")
    }

    /// Record removal of `path` in `scope`, retaining its `before_bytes` for recovery.
    pub fn record_delete(
        &self,
        scope: &Path,
        path: &Path,
        before_bytes: &[u8],
        source: HistorySource,
        label: Option<&str>,
    ) -> Result<HistoryEntry> {
        self.commit(ChangeSetInput {
            scope: scope.to_owned(),
            source,
            label: label.map(str::to_owned),
            timestamp_ms: None,
            changes: vec![ChangeInput::deleted(path, before_bytes.to_vec())],
        })?
        .into_iter()
        .next()
        .context("Deletion did not produce a history revision")
    }

    /// Publish all of `input` under one operation ID after its content objects are durable.
    /// A rejected operation never exposes partial metadata, even when its objects were staged.
    pub fn commit(&self, input: ChangeSetInput) -> Result<Vec<HistoryEntry>> {
        self.commit_when(input, false, |_, _| Ok(true))
    }

    /// Keep old immutable revisions readable through a verified project's new root, across restarts.
    pub(super) fn record_scope_move(&self, from: &Path, to: &Path) -> Result<()> {
        let from = absolute(from)?;
        let to = absolute(to)?;
        let _lock = self.lock()?;
        let state = self.load()?;
        let source = state.resolve_scope(&from);
        let target = state.resolve_scope(&to);
        if same_path(&source, &target) {
            self.scope_aliases.lock().unwrap().insert(to, source);
            self.notify_publication();
            return Ok(());
        }
        ensure!(
            !state
                .files
                .values()
                .any(|file| same_path(&file.scope, &target)),
            "Moved project destination already has independent history"
        );
        let sequence = state
            .sequence
            .checked_add(1)
            .context("History operation counter exhausted")?;
        publish_json(
            &self.root.join("events"),
            &format!("{sequence:020}.json"),
            &ChangeSet {
                version: 1,
                sequence,
                entries: Vec::new(),
                scope_aliases: vec![(to.clone(), source.clone())],
            },
        )?;
        self.scope_aliases.lock().unwrap().insert(to, source);
        Ok(())
    }

    /// Existing document attachments need no new disk baseline during a verified root handoff.
    pub fn same_live_scope(&self, first: &Path, second: &Path) -> bool {
        let first = nanobug_filesystem::normalized_path(first);
        let second = nanobug_filesystem::normalized_path(second);
        let aliases = self.scope_aliases.lock().unwrap();
        same_path(
            aliases.get(&first).unwrap_or(&first),
            aliases.get(&second).unwrap_or(&second),
        )
    }

    fn resolve_scope(&self, state: &State, scope: &Path) -> PathBuf {
        let aliases = self.scope_aliases.lock().unwrap();
        state.resolve_scope(aliases.get(scope).map_or(scope, PathBuf::as_path))
    }

    /// Bridge a verified move until its immutable history event is persisted, without I/O.
    pub(super) fn stage_file_move(&self, from: &Path, to: &Path) {
        self.pending_paths.lock().unwrap().insert(
            nanobug_filesystem::normalized_path(to),
            nanobug_filesystem::normalized_path(from),
        );
    }

    pub(super) fn finish_file_move(&self, from: &Path, to: &Path) {
        let to = nanobug_filesystem::normalized_path(to);
        let from = nanobug_filesystem::normalized_path(from);
        let mut paths = self.pending_paths.lock().unwrap();
        if paths.get(&to) == Some(&from) {
            paths.remove(&to);
        }
    }

    /// Follow later verified moves, including evidence currently being archived by another task.
    pub(super) fn moved_path(&self, path: &Path) -> PathBuf {
        let paths = self.pending_paths.lock().unwrap();
        let mut path = nanobug_filesystem::normalized_path(path);
        let mut seen = HashSet::new();
        while seen.insert(path.clone()) && seen.len() <= paths.len() {
            let Some((to, from)) = paths
                .iter()
                .filter(|(_, from)| path.starts_with(from))
                .max_by_key(|(_, from)| from.components().count())
            else {
                break;
            };
            let Ok(relative) = path.strip_prefix(from) else {
                break;
            };
            path = to.join(relative);
        }
        path
    }

    fn current_for_path<'a>(
        &self,
        state: &'a State,
        scope: &Path,
        path: &Path,
    ) -> Option<(&'a str, &'a super::state::Identity)> {
        if let Some(current) = state.current(scope, path) {
            return Some(current);
        }
        let paths = self.pending_paths.lock().unwrap();
        let mut path = path.to_owned();
        let mut seen = HashSet::new();
        while seen.insert(path.clone()) && seen.len() <= paths.len() {
            let (to, from) = paths
                .iter()
                .filter(|(to, _)| path.starts_with(to))
                .max_by_key(|(to, _)| to.components().count())?;
            path = from.join(path.strip_prefix(to).ok()?);
            if let Some(current) = state.current(scope, &path) {
                return Some(current);
            }
        }
        None
    }

    /// Recheck bytes outside the storage lock, then reject an intervening history publication.
    /// A slow target cannot hold unrelated draft checkpoints behind its disk read.
    pub(super) fn commit_observation(
        &self,
        input: ChangeSetInput,
        observed: &nanobug_filesystem::changes::FileObservation,
    ) -> Result<Vec<HistoryEntry>> {
        self.commit_observation_checked(input, observed, || {
            nanobug_filesystem::changes::FileObservation::read(observed.path.clone(), 0)
                .result
                .map(|snapshot| snapshot.version)
                .map_err(anyhow::Error::msg)
        })
    }

    fn commit_observation_checked(
        &self,
        input: ChangeSetInput,
        observed: &nanobug_filesystem::changes::FileObservation,
        check: impl FnOnce() -> Result<nanobug_filesystem::changes::DiskVersion>,
    ) -> Result<Vec<HistoryEntry>> {
        let expected = observed
            .result
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error}"))?
            .version;
        let sequence = {
            let _lock = self.lock()?;
            self.load()?.sequence
        };
        if check()? != expected {
            return Ok(Vec::new());
        }
        self.commit_when(input, true, |state, _| {
            ensure!(
                state.sequence == sequence,
                "History changed while checking an external revision; retry observation"
            );
            Ok(true)
        })
    }

    /// Associate an exclusive recreation with its deleted lineage only after the disk write.
    pub fn record_recreation(&self, entry: &HistoryEntry, path: &Path, bytes: &[u8]) -> Result<()> {
        let input = ChangeSetInput {
            scope: entry.scope.clone(),
            source: HistorySource::FileOperation,
            label: None,
            timestamp_ms: None,
            changes: vec![
                ChangeInput::snapshot(path, bytes).with_original(super::Original::Absent),
            ],
        };
        self.publish_operation(input, false, Some(entry), |_, _| Ok(true))?;
        Ok(())
    }

    fn commit_when(
        &self,
        input: ChangeSetInput,
        observation: bool,
        current: impl FnOnce(&State, &Path) -> Result<bool>,
    ) -> Result<Vec<HistoryEntry>> {
        self.publish_operation(input, observation, None, current)
    }

    fn publish_operation(
        &self,
        mut input: ChangeSetInput,
        observation: bool,
        recreation: Option<&HistoryEntry>,
        current: impl FnOnce(&State, &Path) -> Result<bool>,
    ) -> Result<Vec<HistoryEntry>> {
        let scope = absolute(&input.scope)?;
        let own_root = absolute(&self.root)?;
        for change in &mut input.changes {
            change.path = absolute(&change.path)?;
            ensure!(
                !in_directory(&change.path, &own_root),
                "History storage cannot record its own files"
            );
            change.previous_path = change.previous_path.as_deref().map(absolute).transpose()?;
            ensure!(
                (change.kind == ChangeKind::Moved) == change.previous_path.is_some(),
                "Only moves provide an original path"
            );
            if let Some(from) = &change.previous_path {
                ensure!(from != &change.path, "A history move must change the path");
            }
        }
        let _lock = self.lock()?;
        let mut state = self.load()?;
        // Maintain older versions before this publication so the entries returned by a
        // successful operation cannot be immediately removed by its own compaction.
        if state
            .sequence
            .checked_add(1)
            .is_some_and(|next| next.is_multiple_of(64))
        {
            if let Err(error) = self.prune_state(state, now_ms()) {
                eprintln!("Could not compact local file history: {error:#}");
            }
            state = self.load()?;
        }
        // Validate the retained generation that will actually receive this operation.
        let scope = self.resolve_scope(&state, &scope);
        if !current(&state, &scope)? {
            return Ok(Vec::new());
        }
        let sequence = state
            .sequence
            .checked_add(1)
            .context("History operation counter exhausted")?;
        let timestamp_ms = input.timestamp_ms.unwrap_or_else(now_ms);
        let extend = observation
            && input.source == HistorySource::ExternalChange
            && input.label.is_none()
            && input
                .changes
                .iter()
                .all(|change| change.kind == ChangeKind::Snapshot);
        let (change_set, start) = if extend {
            state.external_operation(&scope, timestamp_ms)
        } else {
            None
        }
        .unwrap_or_else(|| (format!("{sequence:020}"), timestamp_ms));
        let mut entries = Vec::new();
        for (ordinal, change) in input.changes.into_iter().enumerate() {
            let original = change.previous_path.as_deref().unwrap_or(&change.path);
            let current = self.current_for_path(&state, &scope, original).or_else(|| {
                (change.kind == ChangeKind::Moved)
                    .then(|| state.current(&scope, &change.path))
                    .flatten()
                    .filter(|(_, file)| file.aliases.iter().any(|alias| same_path(alias, original)))
            });
            let object = objects::digest(&change.bytes);
            let explicit_change = match &change.original {
                super::Original::Bytes(previous) => previous != &change.bytes,
                super::Original::Absent => true,
                super::Original::Unobserved => false,
            };
            if change.kind == ChangeKind::Snapshot
                && !explicit_change
                && !matches!(
                    input.source,
                    HistorySource::ManualLabel | HistorySource::BeforeRestore
                )
                && current.is_some_and(|(id, file)| {
                    file.object == object
                        && state
                            .entries
                            .iter()
                            .rev()
                            .find(|entry| entry.file_id == id)
                            .is_some_and(|entry| {
                                entry.object == object
                                    && (entry.source == input.source
                                        || matches!(
                                            input.source,
                                            HistorySource::Protection | HistorySource::Baseline
                                        )
                                        || (input.source == HistorySource::Checkpoint
                                            && entry.source != HistorySource::Protection))
                            })
                })
            {
                continue;
            }
            if change.kind == ChangeKind::Moved {
                ensure!(
                    state.current(&scope, &change.path).is_none_or(
                        |(target, _)| current.is_some_and(|(source, _)| source == target)
                    ),
                    "History move destination already has another identity"
                );
            }
            let file_id = if let Some(entry) = recreation {
                ensure!(
                    state.entries.iter().any(|e| e.retains(entry)),
                    "History revision is no longer retained"
                );
                let file = state
                    .files
                    .get(&entry.file_id)
                    .context("History identity is missing")?;
                ensure!(
                    same_path(&file.scope, &scope)
                        && (current.is_none() && file.deleted
                            || current.is_some_and(|(id, _)| id == entry.file_id)),
                    "History path already belongs to another file"
                );
                entry.file_id.clone()
            } else {
                current
                    .map(|(id, _)| id.to_owned())
                    .unwrap_or_else(|| format!("file-{sequence:020}-{ordinal:06}"))
            };
            let previous = state.entries.iter().rev().find(|entry| {
                entry.file_id == file_id
                    && (entry.source.is_disk() || !input.source.is_disk())
                    && (input.source != HistorySource::Checkpoint
                        || entry.source != HistorySource::Protection)
            });
            let initial =
                extend
                    .then(|| {
                        state.entries.iter().rev().find(|entry| {
                            entry.file_id == file_id && entry.change_set == change_set
                        })
                    })
                    .flatten();
            let before = if let Some(first) = initial {
                first.before.clone()
            } else {
                match change.original {
                    super::Original::Absent => Before::Absent,
                    super::Original::Bytes(bytes) => Before::Content {
                        object: objects::put(&self.root, &bytes)?,
                        size: bytes.len() as u64,
                    },
                    super::Original::Unobserved => match change.kind {
                        ChangeKind::Deleted => Before::Content {
                            object: object.clone(),
                            size: change.bytes.len() as u64,
                        },
                        ChangeKind::Snapshot
                            if input.source == HistorySource::FileOperation
                                && current.is_none() =>
                        {
                            Before::Absent
                        }
                        ChangeKind::Snapshot if input.source == HistorySource::Baseline => {
                            Before::Unknown
                        }
                        _ => previous.map(Before::from_entry).unwrap_or_default(),
                    },
                }
            };
            let entry = HistoryEntry {
                before,
                external_start_ms: extend.then_some(start),
                superseded: false,
                id: format!("{sequence:020}-{ordinal:06}"),
                change_set: change_set.clone(),
                file_id,
                scope: scope.clone(),
                path: change.path,
                previous_path: change.previous_path,
                kind: change.kind,
                source: input.source,
                label: input.label.clone(),
                timestamp_ms,
                size: change.bytes.len() as u64,
                object: objects::put(&self.root, &change.bytes)?,
            };
            state.apply(entry.clone());
            entries.push(entry);
        }
        if !entries.is_empty() {
            let group = ChangeSet {
                version: 1,
                sequence,
                entries: entries.clone(),
                scope_aliases: Vec::new(),
            };
            publish_json(
                &self.root.join("events"),
                &format!("{sequence:020}.json"),
                &group,
            )?;
            self.notify_publication();
        }
        Ok(entries)
    }

    /// Return newest-first revisions for `path`, following its recorded lineage in `scope`.
    pub fn list_file(&self, scope: &Path, path: &Path) -> Result<Vec<HistoryEntry>> {
        let _lock = self.lock()?;
        let scope = absolute(scope)?;
        let path = absolute(path)?;
        let state = self.load()?;
        let scope = self.resolve_scope(&state, &scope);
        let identities: HashSet<_> = state
            .files
            .iter()
            .filter(|(_, file)| {
                same_path(&file.scope, &scope)
                    && file.aliases.iter().any(|alias| same_path(alias, &path))
            })
            .map(|(id, _)| id.clone())
            .collect();
        Ok(state
            .entries
            .into_iter()
            .rev()
            .filter(|entry| identities.contains(&entry.file_id))
            .collect())
    }

    /// Return newest-first revisions in `scope`, optionally restricted to a `directory` subtree.
    /// A move matches both its source and destination directory.
    pub fn list_scope(&self, scope: &Path, directory: Option<&Path>) -> Result<Vec<HistoryEntry>> {
        let _lock = self.lock()?;
        let scope = absolute(scope)?;
        let directory = directory.map(absolute).transpose()?;
        let state = self.load()?;
        let scope = self.resolve_scope(&state, &scope);
        Ok(state
            .entries
            .into_iter()
            .rev()
            .filter(|entry| {
                same_path(&entry.scope, &scope)
                    && directory.as_ref().is_none_or(|dir| entry.touches(dir))
            })
            .collect())
    }

    /// Under one lock, revalidate every reviewed revision after maintenance and publish
    /// one backup. A nonempty set lists stale entry IDs and means nothing was backed up.
    pub fn backup_restore(
        &self,
        scope: &Path,
        targets: &[super::RestoreBackup<'_>],
    ) -> Result<HashSet<String>> {
        let mut seen = HashSet::new();
        let mut changes = Vec::new();
        for target in targets {
            ensure!(
                seen.insert(&target.entry.file_id),
                "Duplicate restore target"
            );
            if let Some(bytes) = target.current {
                let path = &target.location.path;
                changes.push(if target.location.deleted {
                    ChangeInput::deleted(path, bytes)
                } else {
                    ChangeInput::snapshot(path, bytes)
                });
            }
        }
        let count = changes.len();
        let input = ChangeSetInput {
            scope: scope.to_owned(),
            source: HistorySource::BeforeRestore,
            label: None,
            timestamp_ms: None,
            changes,
        };
        let mut stale = HashSet::new();
        let written = self.commit_when(input, false, |state, resolved| {
            let locations = Self::locations(state, targets.iter().map(|t| t.entry));
            for (target, location) in targets.iter().zip(locations) {
                if !same_path(&target.entry.scope, resolved)
                    || location.as_ref() != Some(target.location)
                {
                    stale.insert(target.entry.id.clone());
                }
            }
            Ok(stale.is_empty())
        })?;
        ensure!(
            !stale.is_empty() || written.len() == count,
            "Incomplete history backup"
        );
        Ok(stale)
    }

    fn locations<'a>(
        state: &State,
        entries: impl IntoIterator<Item = &'a HistoryEntry>,
    ) -> Vec<Option<super::RestoreLocation>> {
        let retained: std::collections::HashMap<_, _> =
            state.entries.iter().map(|e| (&e.id, e)).collect();
        entries
            .into_iter()
            .map(|entry| {
                let file = state.files.get(&entry.file_id)?;
                if !retained.get(&entry.id)?.retains(entry)
                    || !same_path(&file.scope, &entry.scope)
                    || (file.deleted && state.current(&file.scope, &file.path).is_some())
                {
                    return None;
                }
                let changed_since_creation = entry.before == Before::Absent
                    && state
                        .entries
                        .iter()
                        .rev()
                        .take_while(|e| e.id != entry.id)
                        .any(|e| {
                            e.file_id == entry.file_id
                                && (e.object != entry.object || e.kind != ChangeKind::Snapshot)
                        });
                Some(super::RestoreLocation {
                    path: file.path.clone(),
                    deleted: file.deleted,
                    changed_since_creation,
                })
            })
            .collect()
    }

    /// Return individual failures so a user can explicitly skip unavailable members.
    /// Bytes come from the retained record, never a neighbouring revision or an unverified id.
    pub fn restore_sources(
        &self,
        entries: &[HistoryEntry],
        before: bool,
        limit: u64,
    ) -> Result<Vec<Result<super::RestoreSource>>> {
        let _guard = self.lock()?;
        let state = self.load()?;
        let locations = Self::locations(&state, entries);
        Ok(entries
            .iter()
            .zip(locations)
            .map(|(entry, location)| {
                let location = location.context("History revision is no longer available")?;
                let (object, size) = if before {
                    match &entry.before {
                        Before::Unknown => anyhow::bail!("Missing original version"),
                        Before::Content { object, size } => (object, *size),
                        Before::Absent => (&entry.object, entry.size),
                    }
                } else {
                    (&entry.object, entry.size)
                };
                ensure!(size <= limit, "File too large to restore");
                Ok(super::RestoreSource {
                    location,
                    bytes: objects::read(&self.root, object, size)?,
                })
            })
            .collect())
    }

    /// Resolve the latest location of `entry`'s identity, including its last path after deletion.
    pub fn current_path(&self, entry: &HistoryEntry) -> Result<PathBuf> {
        let _lock = self.lock()?;
        self.retained_path(entry)
    }

    /// Resolve and verify a preview under one lock, even if another editor is renaming files.
    pub fn read_with_path(&self, entry: &HistoryEntry) -> Result<(PathBuf, Vec<u8>)> {
        let _lock = self.lock()?;
        let path = self.retained_path(entry)?;
        let bytes = objects::read(&self.root, &entry.object, entry.size)?;
        Ok((path, bytes))
    }

    /// Read both sides against the same index, including membership on a cache hit.
    pub fn read_comparison(
        &self,
        entry: &HistoryEntry,
        need_body: bool,
    ) -> Result<super::PreviewSource> {
        let _lock = self.lock()?;
        let path = self.retained_path(entry)?;
        let before = self.original_bytes(entry)?;
        let body = need_body
            .then(|| objects::read(&self.root, &entry.object, entry.size))
            .transpose()?;
        Ok(super::PreviewSource { path, before, body })
    }

    /// The caller holds the store lock through any subsequent object read.
    fn retained_path(&self, entry: &HistoryEntry) -> Result<PathBuf> {
        let state = self.load()?;
        ensure!(
            state.entries.iter().any(|retained| retained.retains(entry)),
            "History revision is no longer retained"
        );
        let file = state
            .files
            .get(&entry.file_id)
            .context("History file identity is missing")?;
        ensure!(
            same_path(&file.scope, &entry.scope),
            "History file scope changed"
        );
        Ok(file.path.clone())
    }

    /// Read the operation's initial bytes. A known creation compares against an empty side.
    /// Legacy entries without a reliable base must compare against the working copy instead.
    pub fn read_before(&self, entry: &HistoryEntry) -> Result<Option<Vec<u8>>> {
        let _lock = self.lock()?;
        self.retained_path(entry)?;
        self.original_bytes(entry)
    }

    fn original_bytes(&self, entry: &HistoryEntry) -> Result<Option<Vec<u8>>> {
        match &entry.before {
            Before::Unknown => Ok(None),
            Before::Absent => Ok(Some(Vec::new())),
            Before::Content { object, size } => objects::read(&self.root, object, *size).map(Some),
        }
    }

    /// Read and verify the original bytes belonging to a retained `entry`.
    pub fn read(&self, entry: &HistoryEntry) -> Result<Vec<u8>> {
        let _lock = self.lock()?;
        ensure!(
            self.load()?
                .entries
                .iter()
                .any(|retained| retained.retains(entry)),
            "History revision is no longer retained"
        );
        objects::read(&self.root, &entry.object, entry.size)
    }

    /// Bind retained `entry` to the caller's `current_bytes` before a restoration confirmation.
    pub fn prepare_restore(
        &self,
        entry: &HistoryEntry,
        current_bytes: &[u8],
    ) -> Result<RestorePlan> {
        self.read(entry)?;
        Ok(RestorePlan {
            entry: entry.clone(),
            expected_current: objects::digest(current_bytes),
        })
    }

    /// Return the requested version only if `current_bytes` still match the prepared `plan`.
    /// The caller must atomically recheck its document revision when applying these bytes,
    /// and capture a `BeforeRestore` backup before changing that document or its disk file.
    pub fn restore_bytes(&self, plan: &RestorePlan, current_bytes: &[u8]) -> Result<Vec<u8>> {
        ensure!(
            objects::digest(current_bytes) == plan.expected_current,
            "Restore target changed after the history preview"
        );
        self.read(&plan.entry)
    }

    /// Serialize reads, publication and cleanup with every process using this root.
    pub(super) fn lock(&self) -> Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join("history.lock"))?;
        file.lock()?;
        Ok(file)
    }

    /// Replay immutable operation files in publication order after the latest checkpoint.
    pub(super) fn load(&self) -> Result<State> {
        let mut state = self.load_checkpoint()?;
        for file in event_files(&self.root)? {
            let sequence = file
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| stem.parse::<u64>().ok())
                .context("Invalid history operation filename")?;
            if sequence <= state.sequence {
                continue;
            }
            let group: ChangeSet = serde_json::from_slice(&fs::read(&file)?)
                .with_context(|| format!("Read history operation {}", display_path(&file)))?;
            ensure!(
                group.version == 1 && group.sequence == sequence && group.sequence > state.sequence,
                "Unsupported or unordered history operation"
            );
            for entry in group.entries {
                ensure!(
                    entry.change_set == format!("{:020}", group.sequence)
                        || (entry.source == HistorySource::ExternalChange
                            && entry.external_start_ms.is_some()
                            && entry.kind == ChangeKind::Snapshot
                            && entry.id.starts_with(&format!("{sequence:020}-"))
                            && entry.change_set.len() == 20
                            && entry
                                .change_set
                                .parse::<u64>()
                                .is_ok_and(|first| first > 0 && first < sequence)),
                    "History operation identity mismatch"
                );
                for object in entry.objects() {
                    objects::path(&self.root, object)?;
                }
                state.apply(entry);
            }
            state.scope_aliases.extend(group.scope_aliases);
            state.sequence = group.sequence;
        }
        Ok(state)
    }
}

/// Return only fully published operation filenames, sorted oldest first.
pub(super) fn event_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(root.join("events"))? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.len() == 25
            && name.ends_with(".json")
            && name[..20].bytes().all(|byte| byte.is_ascii_digit())
            && entry.file_type()?.is_file()
        {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

/// Return a nonnegative millisecond timestamp for a newly captured operation.
pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

/// Coalesce the serializer's small writes, then durably flush before either kind of publication.
pub(super) fn write_json(file: &mut File, value: &impl Serialize) -> Result<()> {
    let mut writer = BufWriter::new(file);
    serde_json::to_writer(&mut writer, value)?;
    writer.flush()?;
    writer.get_ref().sync_all()?;
    Ok(())
}

/// Flush `value` then publish a new immutable `name` within `directory`.
pub(super) fn publish_json(directory: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    let mut staged = tempfile::Builder::new()
        .prefix("staged-")
        .tempfile_in(directory)?;
    write_json(staged.as_file_mut(), value)?;
    staged.persist_noclobber(directory.join(name))?;
    #[cfg(unix)]
    File::open(directory)?.sync_all()?;
    Ok(())
}
