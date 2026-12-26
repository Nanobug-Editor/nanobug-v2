//! Bounded history retention and crash-safe metadata checkpoint compaction.

mod plan;
use super::{
    HistoryEntry, HistoryStore, MAX_HISTORY_BYTES, PruneReport, RetentionPolicy, objects,
    state::State,
    store::{event_files, now_ms, write_json},
};
use anyhow::{Context, Result, ensure};
use plan::Cleanup;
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

/// Current compressed object use, counted once for all retained references.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryUsage {
    pub policy: RetentionPolicy,
    pub used_bytes: u64,
}

/// Carry the exact scope and affected revision identities through confirmation.
/// Changing data, policy, or expiry invalidates the decision even when totals coincide.
#[derive(Debug, PartialEq, Eq)]
pub struct PolicyPreview {
    root: std::path::PathBuf,
    sequence: u64,
    previous: RetentionPolicy,
    next: RetentionPolicy,
    cleanup: Cleanup,
}

impl PolicyPreview {
    pub fn previous_usage(&self) -> HistoryUsage {
        HistoryUsage {
            policy: self.previous.clone(),
            used_bytes: self.cleanup.used_bytes,
        }
    }

    pub fn previous_policy(&self) -> &RetentionPolicy {
        &self.previous
    }
    pub fn report(&self) -> &PruneReport {
        &self.cleanup.report
    }
    pub fn released_bytes(&self) -> u64 {
        self.cleanup.used_bytes - self.cleanup.report.retained_bytes
    }
    pub fn policy(&self) -> &RetentionPolicy {
        &self.next
    }
    pub fn decreases_capacity(&self) -> bool {
        self.next.max_bytes < self.previous.max_bytes
    }
}

impl HistoryStore {
    /// A portable policy file is shared by open stores, including periodic maintenance.
    pub(super) fn current_policy(&self) -> Result<RetentionPolicy> {
        let mut policy = if let Some(policy) = self.policy_override.lock().unwrap().as_ref() {
            policy.clone()
        } else {
            let path = self.root.join("policy.json");
            match fs::read(&path) {
                Ok(bytes) => serde_json::from_slice(&bytes)
                    .with_context(|| format!("Read local history policy {}", path.display()))?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => RetentionPolicy::default(),
                Err(e) => return Err(e.into()),
            }
        };
        // A legacy zero disabled the limit. It now selects the maximum supported budget.
        if policy.max_bytes == 0 || policy.max_bytes > MAX_HISTORY_BYTES {
            policy.max_bytes = MAX_HISTORY_BYTES;
        }
        Ok(policy)
    }

    pub fn usage(&self) -> Result<HistoryUsage> {
        let _lock = self.lock()?;
        let policy = self.current_policy()?;
        let used_bytes = Cleanup::compute(self, &self.load()?, &policy, now_ms(), true)?.used_bytes;
        Ok(HistoryUsage { policy, used_bytes })
    }

    fn plan_policy(&self, state: &State, next: RetentionPolicy, now: u64) -> Result<PolicyPreview> {
        ensure!(
            (1..=MAX_HISTORY_BYTES).contains(&next.max_bytes),
            "Invalid local history capacity"
        );
        let previous = self.current_policy()?;
        let raising = next.max_bytes > previous.max_bytes
            && next.max_age_days == previous.max_age_days
            && next.max_entries_per_file == previous.max_entries_per_file
            && next.max_snapshot_hours == previous.max_snapshot_hours;
        let cleanup = Cleanup::compute(self, state, &next, now, raising)?;
        Ok(PolicyPreview {
            root: self.root.clone(),
            sequence: state.sequence,
            previous,
            next,
            cleanup,
        })
    }

    pub fn preview_policy(&self, next: RetentionPolicy) -> Result<PolicyPreview> {
        let _lock = self.lock()?;
        self.plan_policy(&self.load()?, next, now_ms())
    }

    /// Compare under the writer lock, never trusting quantities supplied by a caller.
    pub fn apply_policy(&self, preview: &PolicyPreview) -> Result<PruneReport> {
        let _lock = self.lock()?;
        let state = self.load()?;
        let fresh = self.plan_policy(&state, preview.next.clone(), now_ms())?;
        ensure!(
            fresh == *preview,
            "History changed; preview the new cleanup before confirming"
        );
        if fresh.cleanup.removed.is_empty() {
            self.publish_policy(&fresh.next, None)?;
            return Ok(fresh.cleanup.report);
        }
        self.compact(state, fresh.cleanup, Some(&fresh.next))
    }

    /// Stage both files before changing either one. Keep the previous bytes intact until
    /// the index has been replaced, so a failed replace cannot start a later silent prune.
    fn publish_policy(
        &self,
        next: &RetentionPolicy,
        index: Option<tempfile::NamedTempFile>,
    ) -> Result<()> {
        let path = self.root.join("policy.json");
        let mut staged = tempfile::Builder::new()
            .prefix("staged-policy-")
            .tempfile_in(&self.root)?;
        write_json(staged.as_file_mut(), next)?;
        let rollback = if index.is_some() && path.try_exists()? {
            let mut copy = tempfile::Builder::new()
                .prefix("old-policy-")
                .tempfile_in(&self.root)?;
            std::io::copy(&mut fs::File::open(&path)?, copy.as_file_mut())?;
            copy.as_file().sync_all()?;
            Some(copy)
        } else {
            None
        };
        staged.persist(&path)?;
        if let Some(index) = index
            && let Err(error) = index.persist(self.root.join("index.json"))
        {
            let result = match rollback {
                Some(copy) => copy.persist(&path).map(drop).map_err(|err| err.error),
                None => fs::remove_file(&path),
            };
            result.with_context(|| {
                format!("Publish history index failed ({error}); restore previous policy")
            })?;
            return Err(error.into());
        }
        *self.policy_override.lock().unwrap() = None;
        Ok(())
    }

    /// Apply this store's policy and collect unreferenced objects under its process lock.
    pub fn prune(&self) -> Result<PruneReport> {
        let _lock = self.lock()?;
        self.prune_state(self.load()?, now_ms())
    }

    #[cfg(test)]
    pub(crate) fn prune_at(&self, now: u64) -> Result<PruneReport> {
        let _lock = self.lock()?;
        self.prune_state(self.load()?, now)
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
    pub(super) fn prune_state(&self, state: State, now: u64) -> Result<PruneReport> {
        let cleanup = Cleanup::compute(self, &state, &self.current_policy()?, now, false)?;
        self.compact(state, cleanup, None)
    }

    fn compact(
        &self,
        mut state: State,
        cleanup: Cleanup,
        policy: Option<&RetentionPolicy>,
    ) -> Result<PruneReport> {
        state
            .entries
            .retain(|entry| !cleanup.removed.contains(&entry.id));
        let identities: HashSet<_> = state
            .entries
            .iter()
            .map(|entry| entry.file_id.clone())
            .collect();
        state.files.retain(|id, _| identities.contains(id));
        let used: HashSet<_> = state
            .entries
            .iter()
            .flat_map(HistoryEntry::objects)
            .cloned()
            .collect();
        let sequence = state.sequence;

        // Replace the baseline before deleting logs or objects. Reopening can replay old logs
        // safely because their sequence numbers are already covered by this checkpoint.
        let mut staged = tempfile::Builder::new()
            .prefix("staged-index-")
            .tempfile_in(&self.root)?;
        write_json(staged.as_file_mut(), &Checkpoint { version: 1, state })?;
        if let Some(next) = policy {
            self.publish_policy(next, Some(staged))?;
        } else {
            staged.persist(self.root.join("index.json"))?;
        }
        if !cleanup.removed.is_empty() {
            self.notify_publication();
        }
        let mut report = PruneReport {
            removed_objects: 0,
            ..cleanup.report
        };
        if let Err(error) = self.reclaim(sequence, &used, &mut report.removed_objects) {
            if policy.is_none() {
                return Err(error);
            }
            // A committed replacement must not be reported as a rejected setting or trigger
            // compensation of the other pages. The next prune retries remaining files.
            report.deferred_cleanup = Some(format!("{error:#}"));
        }
        Ok(report)
    }

    fn reclaim(&self, sequence: u64, used: &HashSet<String>, removed: &mut usize) -> Result<()> {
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
        // Remove only recognized, unreferenced objects below this store's object directory.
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
                    *removed += 1;
                }
            }
        }
        Ok(())
    }
}
