//! Cross-process storage and exact-byte revision retrieval.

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
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// One durable operation, published only after all referenced objects exist.
#[derive(Deserialize, Serialize)]
struct ChangeSet {
    /// Storage contract version, checked before replaying any entries.
    version: u32,
    /// Monotonic operation number allocated under the store's process lock.
    sequence: u64,
    /// Revisions belonging to this one operation.
    entries: Vec<HistoryEntry>,
}

/// An installation-owned local history store, shared safely by editor instances.
#[derive(Clone)]
pub struct HistoryStore {
    /// Canonical caller-selected root, independent of the current working directory.
    pub(super) root: PathBuf,
    /// Cleanup policy applied by explicit maintenance and periodic compaction.
    pub(super) policy: RetentionPolicy,
}

impl HistoryStore {
    /// Open or create `root` with the standard retention policy.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let path = root.as_ref().join("policy.json");
        let policy = match File::open(&path) {
            Ok(file) => serde_json::from_reader(file)
                .with_context(|| format!("Read local history policy {}", path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                RetentionPolicy::default()
            }
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("Open local history policy {}", path.display()));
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
        Ok(Self { root, policy })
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
    pub fn commit(&self, mut input: ChangeSetInput) -> Result<Vec<HistoryEntry>> {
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
        let sequence = state
            .sequence
            .checked_add(1)
            .context("History operation counter exhausted")?;
        let timestamp_ms = input.timestamp_ms.unwrap_or_else(now_ms);
        let mut entries = Vec::new();
        for (ordinal, change) in input.changes.into_iter().enumerate() {
            let original = change.previous_path.as_deref().unwrap_or(&change.path);
            let current = state.current(&scope, original);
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
        Ok(self
            .load()?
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
            let group: ChangeSet = serde_json::from_reader(File::open(&file)?)
                .with_context(|| format!("Read history operation {}", file.display()))?;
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

/// Flush `value` then publish a new immutable `name` within `directory`.
pub(super) fn publish_json(directory: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    let mut staged = tempfile::Builder::new()
        .prefix("staged-")
        .tempfile_in(directory)?;
    serde_json::to_writer(&mut staged, value)?;
    staged.flush()?;
    staged.as_file().sync_all()?;
    staged.persist_noclobber(directory.join(name))?;
    #[cfg(unix)]
    File::open(directory)?.sync_all()?;
    Ok(())
}
