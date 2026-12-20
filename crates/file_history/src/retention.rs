//! Bounded history retention and crash-safe metadata checkpoint compaction.

use super::{
    HistoryStore, PruneReport, objects,
    state::State,
    store::{event_files, now_ms, write_json},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
};

/// A complete metadata baseline; immutable events after `state.sequence` extend it.
#[derive(Deserialize, Serialize)]
struct Checkpoint {
    /// Persistent format version for the reconstructed index.
    version: u32,
    /// Retained revisions and their path lineages.
    state: State,
}

impl HistoryStore {
    /// Apply this store's policy and collect unreferenced objects under its process lock.
    pub fn prune(&self) -> Result<PruneReport> {
        let _lock = self.lock()?;
        self.prune_state(self.load()?, now_ms())
    }

    /// Load the last atomic metadata baseline, or begin before the first operation.
    pub(super) fn load_checkpoint(&self) -> Result<State> {
        let path = self.root.join("index.json");
        // Parsing directly from File would issue a system read for every JSON byte.
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(State::default());
            }
            Err(error) => return Err(error.into()),
        };
        let checkpoint: Checkpoint = serde_json::from_slice(&bytes)?;
        ensure!(checkpoint.version == 1, "Unsupported history index version");
        Ok(checkpoint.state)
    }

    /// Compact `state` at `now` after the caller acquired the store-wide lock.
    pub(super) fn prune_state(&self, mut state: State, now: u64) -> Result<PruneReport> {
        let before = state.entries.len();
        let oldest = now.saturating_sub(self.policy.max_age_days.saturating_mul(86_400_000));
        let mut counts = HashMap::<String, usize>::new();
        let mut retained = HashSet::new();
        for entry in state.entries.iter().rev() {
            if self.policy.max_age_days != 0 && entry.timestamp_ms < oldest {
                continue;
            }
            let count = counts.entry(entry.file_id.clone()).or_default();
            if self.policy.max_entries_per_file != 0 && *count >= self.policy.max_entries_per_file {
                continue;
            }
            *count += 1;
            retained.insert(entry.id.clone());
        }
        state.entries.retain(|entry| retained.contains(&entry.id));

        let mut objects_used = HashMap::<String, (u64, usize)>::new();
        for entry in &state.entries {
            let usage = match objects_used.entry(entry.object.clone()) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(slot) => slot.insert((
                    fs::metadata(objects::path(&self.root, &entry.object)?)?.len(),
                    0,
                )),
            };
            usage.1 += 1;
        }
        let mut retained_bytes: u64 = objects_used.values().map(|(bytes, _)| bytes).sum();
        let mut ordered = state
            .entries
            .iter()
            .map(|entry| (entry.timestamp_ms, entry.id.clone(), entry.object.clone()))
            .collect::<Vec<_>>();
        ordered.sort();
        for (_, id, digest) in ordered {
            if self.policy.max_bytes == 0 || retained_bytes <= self.policy.max_bytes {
                break;
            }
            retained.remove(&id);
            let (bytes, references) = objects_used.get_mut(&digest).expect("referenced content");
            *references -= 1;
            if *references == 0 {
                retained_bytes -= *bytes;
            }
        }
        state.entries.retain(|entry| retained.contains(&entry.id));
        let identities: HashSet<_> = state
            .entries
            .iter()
            .map(|entry| entry.file_id.clone())
            .collect();
        state.files.retain(|id, _| identities.contains(id));
        let used: HashSet<_> = state
            .entries
            .iter()
            .map(|entry| entry.object.clone())
            .collect();
        let sequence = state.sequence;
        let removed_entries = before - state.entries.len();

        // Replace the baseline before deleting logs or objects. Reopening can replay old logs
        // safely because their sequence numbers are already covered by this checkpoint.
        let mut staged = tempfile::Builder::new()
            .prefix("staged-index-")
            .tempfile_in(&self.root)?;
        write_json(staged.as_file_mut(), &Checkpoint { version: 1, state })?;
        staged.persist(self.root.join("index.json"))?;
        #[cfg(unix)]
        fs::File::open(&self.root)?.sync_all()?;
        for path in event_files(&self.root)? {
            let number = path
                .file_stem()
                .and_then(|name| name.to_str())
                .and_then(|name| name.parse::<u64>().ok())
                .unwrap_or(u64::MAX);
            if number <= sequence {
                fs::remove_file(path)?;
            }
        }
        let removed_objects = self.remove_unused_objects(&used)?;
        Ok(PruneReport {
            removed_entries,
            removed_objects,
            retained_bytes,
        })
    }

    /// Remove only recognized, unreferenced objects below the store's own object directory.
    fn remove_unused_objects(&self, used: &HashSet<String>) -> Result<usize> {
        let mut removed = 0;
        for shard in fs::read_dir(self.root.join("objects"))? {
            let shard = shard?;
            if !shard.file_type()?.is_dir() {
                continue;
            }
            let name = shard.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.len() != 2 || !name.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                continue;
            }
            for entry in fs::read_dir(shard.path())? {
                let entry = entry?;
                if !entry.file_type()?.is_file() {
                    continue;
                }
                let path = entry.path();
                if path.extension().is_none_or(|ext| ext != "zip") {
                    continue;
                }
                let Some(digest) = path.file_stem().and_then(|name| name.to_str()) else {
                    continue;
                };
                if objects::path(&self.root, digest).is_ok_and(|expected| expected == path)
                    && !used.contains(digest)
                {
                    fs::remove_file(path)?;
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }
}
