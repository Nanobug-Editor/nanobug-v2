//! Cross-process storage and exact-byte revision retrieval.

use nanobug_filesystem::display_path;
use super::{
    ChangeInput, ChangeKind, ChangeSetInput, HistoryEntry, HistorySource, RestorePlan,
    RetentionPolicy, objects,
    state::{State, absolute, in_directory, same_path},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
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
    /// Cleanup policy applied by explicit maintenance and periodic compaction.
    pub(super) policy: RetentionPolicy,
    /// In-memory mirror of durable root aliases; publication precedes the UI handoff.
    scope_aliases: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<PathBuf, PathBuf>>>,
    pending_paths: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<PathBuf, PathBuf>>>,
}

impl HistoryStore {
    /// Open or create `root` with the standard retention policy.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let path = root.as_ref().join("policy.json");
        let policy = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("Read local history policy {}", display_path(&path)))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                RetentionPolicy::default()
            }
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("Open local history policy {}", display_path(&path)));
            }
        };
        Self::with_policy(root, policy)
    }

    /// Open caller-owned `root` with explicit time, count and compressed-size limits.
    pub fn with_policy(root: impl AsRef<Path>, policy: RetentionPolicy) -> Result<Self> {
        fs::create_dir_all(root.as_ref())?;
        let root = root.as_ref().canonicalize()?;
        fs::create_dir_all(root.join("events"))?;
        fs::create_dir_all(root.join("objects"))?;
        let store = Self {
            root,
            policy,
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
        self.commit_when(input, |_| Ok(true))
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
        self.commit_when(input, |state| {
            ensure!(
                state.sequence == sequence,
                "History changed while checking an external revision; retry observation"
            );
            Ok(true)
        })
    }

    fn commit_when(
        &self,
        mut input: ChangeSetInput,
        current: impl FnOnce(&State) -> Result<bool>,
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
        if !current(&state)? {
            return Ok(Vec::new());
        }
        let scope = self.resolve_scope(&state, &scope);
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
        let sequence = state
            .sequence
            .checked_add(1)
            .context("History operation counter exhausted")?;
        let timestamp_ms = input.timestamp_ms.unwrap_or_else(now_ms);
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
            if change.kind == ChangeKind::Snapshot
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
                                            HistorySource::Checkpoint | HistorySource::Baseline
                                        ))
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
            let file_id = current
                .map(|(id, _)| id.to_owned())
                .unwrap_or_else(|| format!("file-{sequence:020}-{ordinal:06}"));
            let entry = HistoryEntry {
                id: format!("{sequence:020}-{ordinal:06}"),
                change_set: format!("{sequence:020}"),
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
                    && directory.as_ref().is_none_or(|dir| {
                        in_directory(&entry.path, dir)
                            || entry
                                .previous_path
                                .as_ref()
                                .is_some_and(|path| in_directory(path, dir))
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

    /// The caller holds the store lock through any subsequent object read.
    fn retained_path(&self, entry: &HistoryEntry) -> Result<PathBuf> {
        let state = self.load()?;
        ensure!(
            state.entries.iter().any(|retained| retained == entry),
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

    /// Read and verify the original bytes belonging to a retained `entry`.
    pub fn read(&self, entry: &HistoryEntry) -> Result<Vec<u8>> {
        let _lock = self.lock()?;
        ensure!(
            self.load()?
                .entries
                .iter()
                .any(|retained| retained == entry),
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
                    entry.change_set == format!("{:020}", group.sequence),
                    "History operation identity mismatch"
                );
                objects::path(&self.root, &entry.object)?;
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
