//! Bounded plugin-owned checkpoints, committed by an atomic manifest over immutable values.

use crate::filesystem::ExclusiveFileLock;
use crate::plugins::package::{hash_bytes, read_json, read_limited, write_bytes};
use anyhow::{Context, Result, ensure};
use nanobug_plugin_sdk::ui_state::{MAX_BYTES, MAX_KEYS, Snapshot, validate_patch};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

const MANIFEST_LIMIT: u64 = 64 * 1024;
const MEMORY_LIMIT: usize = 128 * 1024 * 1024;

/// The host supplies every scope component; guest keys never become filesystem paths.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub(super) struct Slot {
    pub namespace: String,
    pub project: String,
    pub module: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Blob {
    digest: String,
    bytes: usize,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u32,
    slot: Slot,
    values: BTreeMap<String, Blob>,
}

/// Keep parsed values for Open and only changed serialized values for the next disk transaction.
#[derive(Default)]
struct Entry {
    values: BTreeMap<String, Value>,
    sizes: BTreeMap<String, usize>,
    pending: BTreeMap<String, Option<Vec<u8>>>,
    // A corrupt manifest remains untouched rather than silently replacing a user's old cache.
    blocked: bool,
    /// Report one save failure until a later flush succeeds, retaining the dirty transaction.
    write_failed: bool,
}

/// This rebuildable cache is independent from durable drafts and never blocks editor shutdown.
pub(super) struct UiState {
    root: PathBuf,
    entries: BTreeMap<Slot, Entry>,
    warnings: Vec<String>,
}

impl UiState {
    pub(super) fn new(root: PathBuf) -> Self {
        Self {
            root: root.join("ui-state"),
            entries: BTreeMap::new(),
            warnings: Vec::new(),
        }
    }

    fn directory(&self, slot: &Slot) -> PathBuf {
        self.root
            .join(hash_bytes(slot.namespace.as_bytes()))
            .join(hash_bytes(
                format!("{}\0{}", slot.project, slot.module).as_bytes(),
            ))
    }

    /// Restore once per live scope; a missing or malformed cache is a cache miss, not plugin failure.
    pub(super) fn snapshot(&mut self, slot: Slot) -> Snapshot {
        self.load(&slot);
        Snapshot {
            values: self.entries[&slot].values.clone(),
        }
    }

    fn load(&mut self, slot: &Slot) {
        if self.entries.contains_key(slot) {
            return;
        }
        let directory = self.directory(slot);
        let result = (|| -> Result<Entry> {
            if !directory.exists() {
                return Ok(Entry::default());
            }
            let _lock = lock(&directory)?;
            let manifest = manifest(&directory, slot)?;
            let mut entry = Entry::default();
            for (key, blob) in manifest.values {
                let bytes = read_limited(
                    &directory.join(format!("{}.json", blob.digest)),
                    MAX_BYTES as u64,
                )?;
                ensure!(
                    bytes.len() == blob.bytes && hash_bytes(&bytes) == blob.digest,
                    "Checkpoint value checksum mismatch"
                );
                let value: Value = serde_json::from_slice(&bytes)?;
                ensure!(!value.is_null(), "Checkpoint contains a deleted value");
                entry.sizes.insert(key.clone(), bytes.len());
                entry.values.insert(key, value);
            }
            ensure!(
                self.total_bytes() + entry.sizes.values().sum::<usize>() <= MEMORY_LIMIT,
                "Plugin checkpoint memory budget exceeded"
            );
            Ok(entry)
        })();
        let entry = match result {
            Ok(entry) => entry,
            Err(error) => {
                self.warnings.push(format!(
                    "Could not restore plugin UI state for {}: {error:#}; saved data was kept",
                    slot.namespace
                ));
                Entry {
                    blocked: true,
                    ..Default::default()
                }
            }
        };
        self.entries.insert(slot.clone(), entry);
    }

    fn total_bytes(&self) -> usize {
        self.entries
            .values()
            .flat_map(|entry| entry.sizes.values())
            .sum()
    }

    /// Validate the complete merged snapshot before changing memory or scheduling any disk writes.
    pub(super) fn record(&mut self, slot: Slot, patch: BTreeMap<String, Value>) -> Result<()> {
        validate_patch(&patch).map_err(anyhow::Error::msg)?;
        self.load(&slot);
        let total = self.total_bytes();
        let entry = self.entries.get_mut(&slot).unwrap();
        if entry.blocked {
            return Ok(());
        }
        let mut sizes = entry.sizes.clone();
        let mut updates = BTreeMap::new();
        for (key, value) in patch {
            if value.is_null() {
                sizes.remove(&key);
                updates.insert(key, (value, None));
            } else if entry.values.get(&key) != Some(&value) {
                let bytes = serde_json::to_vec(&value)?;
                sizes.insert(key.clone(), bytes.len());
                updates.insert(key, (value, Some(bytes)));
            }
        }
        let size: usize = sizes.values().sum();
        ensure!(
            sizes.len() <= MAX_KEYS && snapshot_bytes(&sizes) <= MAX_BYTES,
            "Plugin UI state exceeds its scope budget"
        );
        ensure!(
            total - entry.sizes.values().sum::<usize>() + size <= MEMORY_LIMIT,
            "Plugin checkpoint memory budget exceeded"
        );
        for (key, (value, bytes)) in updates {
            if value.is_null() {
                entry.values.remove(&key);
            } else {
                entry.values.insert(key.clone(), value);
            }
            entry.pending.insert(key, bytes);
        }
        entry.sizes = sizes;
        Ok(())
    }

    /// Merge dirty keys with the latest disk manifest, preserving other editors' independent keys.
    pub(super) fn flush(&mut self) {
        let slots: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, entry)| !entry.pending.is_empty())
            .map(|(slot, _)| slot.clone())
            .collect();
        for slot in slots {
            let directory = self.directory(&slot);
            let entry = self.entries.get_mut(&slot).unwrap();
            let result = (|| -> Result<()> {
                let _lock = lock(&directory)?;
                let mut current = manifest(&directory, &slot)?;
                for (key, bytes) in &entry.pending {
                    if let Some(bytes) = bytes {
                        current.values.insert(
                            key.clone(),
                            Blob {
                                digest: hash_bytes(bytes),
                                bytes: bytes.len(),
                            },
                        );
                    } else {
                        current.values.remove(key);
                    }
                }
                validate_manifest(&current, &slot)?;
                for bytes in entry.pending.values().flatten() {
                    let path = directory.join(format!("{}.json", hash_bytes(bytes)));
                    if !path.exists() {
                        write_bytes(&path, bytes)?;
                    }
                }
                // Existing keys point to immutable blobs: a small cursor patch never rewrites a diff.
                write_bytes(
                    &directory.join("manifest.json"),
                    &serde_json::to_vec(&current)?,
                )?;
                entry.pending.clear();
                entry.write_failed = false;
                // Every reader holds this same nonblocking lock across manifest and blob reads.
                for file in fs::read_dir(&directory)? {
                    let file = file?;
                    let name = file.file_name();
                    let Some(name) = name.to_str() else {
                        continue;
                    };
                    if let Some(digest) = name.strip_suffix(".json")
                        && digest.len() == 64
                        && digest.bytes().all(|b| b.is_ascii_hexdigit())
                        && !current.values.values().any(|blob| blob.digest == digest)
                    {
                        let _ = fs::remove_file(file.path());
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                if !entry.write_failed {
                    self.warnings.push(format!(
                        "Could not save plugin UI state for {}: {error:#}",
                        slot.namespace
                    ));
                }
                entry.write_failed = true;
            }
        }
    }

    pub(super) fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// Explicit uninstall-data cleanup removes only the host-derived namespace directory.
    pub(super) fn clean(&mut self, namespace: &str) -> Result<()> {
        let path = self.root.join(hash_bytes(namespace.as_bytes()));
        if path.exists() {
            fs::remove_dir_all(path)?;
        }
        self.entries.retain(|slot, _| slot.namespace != namespace);
        Ok(())
    }
}

fn manifest(directory: &Path, slot: &Slot) -> Result<Manifest> {
    let saved =
        read_json(&directory.join("manifest.json"), MANIFEST_LIMIT)?.unwrap_or_else(|| Manifest {
            schema: 1,
            slot: slot.clone(),
            values: BTreeMap::new(),
        });
    validate_manifest(&saved, slot)?;
    Ok(saved)
}

fn validate_manifest(saved: &Manifest, slot: &Slot) -> Result<()> {
    ensure!(
        saved.schema == 1 && &saved.slot == slot,
        "Incompatible plugin checkpoint scope or schema"
    );
    ensure!(saved.values.len() <= MAX_KEYS, "Too many checkpoint keys");
    let mut total = 0usize;
    for (key, blob) in &saved.values {
        validate_patch(&BTreeMap::from([(key.clone(), Value::Null)]))
            .map_err(anyhow::Error::msg)?;
        ensure!(
            blob.digest.len() == 64 && blob.digest.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "Invalid checkpoint blob identity"
        );
        total = total
            .checked_add(blob.bytes)
            .context("Checkpoint size overflow")?;
        ensure!(total <= MAX_BYTES, "Checkpoint exceeds its scope budget");
    }
    let sizes = saved
        .values
        .iter()
        .map(|(key, blob)| (key.clone(), blob.bytes))
        .collect();
    ensure!(
        snapshot_bytes(&sizes) <= MAX_BYTES,
        "Checkpoint exceeds its serialized scope budget"
    );
    Ok(())
}

/// Keys are restricted to unescaped ASCII; count braces, quotes, colons and commas as well.
fn snapshot_bytes(sizes: &BTreeMap<String, usize>) -> usize {
    2 + sizes
        .iter()
        .map(|(key, size)| key.len() + 3 + size)
        .sum::<usize>()
        + sizes.len().saturating_sub(1)
}

/// Never wait behind another process on the supervisor thread or the editor's exit path.
fn lock(directory: &Path) -> Result<ExclusiveFileLock> {
    fs::create_dir_all(directory)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("state.lock"))?;
    ExclusiveFileLock::try_lock(file).context("Plugin checkpoint is busy in another editor")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn slot(project: &str) -> Slot {
        Slot {
            namespace: "fixture".into(),
            project: project.into(),
            module: "ui".into(),
        }
    }

    #[cfg(windows)]
    #[test]
    fn long_profile_restores_a_checkpoint_after_an_update() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("窗口状态".repeat(24));
        let mut state = UiState::new(root.clone());
        for row in [2, 7] {
            state.record(slot("one"), BTreeMap::from([("row".into(), json!(row))]))?;
            state.flush();
            let warnings = state.take_warnings();
            assert!(warnings.is_empty(), "{warnings:?}");
        }
        assert_eq!(
            UiState::new(root).snapshot(slot("one")).values["row"],
            json!(7)
        );
        Ok(())
    }

    #[test]
    fn checkpoints_restore_atomic_values_and_merge_independent_sessions() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut left = UiState::new(root.path().into());
        let mut right = UiState::new(root.path().into());
        right.snapshot(slot("project"));
        left.record(
            slot("project"),
            BTreeMap::from([("data".into(), json!({"history":[1,2,3]}))]),
        )?;
        left.flush();
        right.record(
            slot("project"),
            BTreeMap::from([("view".into(), json!({"row":2}))]),
        )?;
        right.flush();
        let mut reopened = UiState::new(root.path().into());
        let saved = reopened.snapshot(slot("project"));
        assert_eq!(saved.values["data"], json!({"history":[1,2,3]}));
        assert_eq!(saved.values["view"], json!({"row":2}));
        assert!(reopened.snapshot(slot("other")).values.is_empty());
        reopened.record(
            slot("project"),
            BTreeMap::from([("view".into(), Value::Null)]),
        )?;
        reopened.flush();
        assert_eq!(
            UiState::new(root.path().into())
                .snapshot(slot("project"))
                .values
                .len(),
            1
        );
        Ok(())
    }

    #[test]
    fn cursor_updates_do_not_rewrite_the_immutable_data_blob() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut state = UiState::new(root.path().into());
        state.record(
            slot("one"),
            BTreeMap::from([("data".into(), json!("x".repeat(512 * 1024)))]),
        )?;
        state.flush();
        let directory = state.directory(&slot("one"));
        let data = manifest(&directory, &slot("one"))?.values["data"].clone();
        let path = directory.join(format!("{}.json", data.digest));
        let before = fs::metadata(&path)?.modified()?;
        state.record(
            slot("one"),
            BTreeMap::from([("view".into(), json!({"row":3}))]),
        )?;
        state.flush();
        assert_eq!(fs::metadata(path)?.modified()?, before);
        assert!(state.take_warnings().is_empty());
        Ok(())
    }

    #[test]
    fn corrupt_or_locked_cache_is_a_nonblocking_miss_and_keeps_saved_data() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut state = UiState::new(root.path().into());
        let directory = state.directory(&slot("one"));
        fs::create_dir_all(&directory)?;
        fs::write(directory.join("manifest.json"), b"invalid")?;
        assert!(state.snapshot(slot("one")).values.is_empty());
        state.record(slot("one"), BTreeMap::from([("view".into(), json!(42))]))?;
        state.flush();
        assert_eq!(fs::read(directory.join("manifest.json"))?, b"invalid");
        assert_eq!(state.take_warnings().len(), 1);
        let directory = state.directory(&slot("two"));
        let _held = lock(&directory)?;
        let start = std::time::Instant::now();
        assert!(state.snapshot(slot("two")).values.is_empty());
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
        Ok(())
    }

    #[test]
    fn locked_flush_retries_and_oversize_patch_never_partially_changes_state() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut state = UiState::new(root.path().into());
        state.record(slot("one"), BTreeMap::from([("view".into(), json!(1))]))?;
        let directory = state.directory(&slot("one"));
        let held = lock(&directory)?;
        // A child can still have a copy of the outgoing writer's file description.
        let duplicate = held.as_file().try_clone()?;
        state.flush();
        assert_eq!(state.take_warnings().len(), 1);
        state.flush();
        assert!(state.take_warnings().is_empty());
        drop(held);
        state.flush();
        let successor = lock(&directory)?;
        drop(duplicate);
        assert!(lock(&directory).is_err());
        drop(successor);
        assert_eq!(
            UiState::new(root.path().into())
                .snapshot(slot("one"))
                .values["view"],
            json!(1)
        );
        let before = state.snapshot(slot("one")).values;
        let large = BTreeMap::from([
            ("view".into(), json!(2)),
            ("data".into(), json!("x".repeat(MAX_BYTES))),
        ]);
        assert!(state.record(slot("one"), large).is_err());
        assert_eq!(state.snapshot(slot("one")).values, before);
        Ok(())
    }
}
