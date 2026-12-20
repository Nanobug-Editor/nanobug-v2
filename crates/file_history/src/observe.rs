//! Observe disk changes to already tracked files without confusing unsaved checkpoints with saves.

use super::{
    ChangeInput, ChangeKind, ChangeSetInput, HistoryEntry, HistorySource, HistoryStore, objects,
};
use anyhow::Result;
use std::{collections::BTreeMap, fs, io::Read, path::PathBuf};

/// Periodic disk observation, scoped to files which already have recoverable history.
/// It records states actually observed while running, not intermediate offline writes.
#[derive(Default)]
pub struct HistoryObserver;

impl HistoryObserver {
    /// Preserve externally changed or deleted disk versions for each active project in `scopes`.
    /// Disk-only sources form the baseline; unsaved checkpoints never look like external edits.
    pub fn observe(&mut self, store: &HistoryStore, scopes: &[PathBuf]) -> Result<()> {
        for scope in scopes {
            let mut latest = BTreeMap::<PathBuf, HistoryEntry>::new();
            let mut disk_versions = BTreeMap::new();
            let mut seen = std::collections::HashSet::new();
            // Entries arrive newest first. Resolve each identity once so old rename paths
            // cannot be mistaken for a later deletion or recreation.
            let entries = store.list_scope(scope, None)?;
            for entry in &entries {
                if !matches!(
                    entry.source,
                    HistorySource::Checkpoint
                        | HistorySource::BeforeRestore
                        | HistorySource::ManualLabel
                ) {
                    disk_versions.entry(entry.file_id.clone()).or_insert(entry);
                }
                if !seen.insert(entry.file_id.clone()) {
                    continue;
                }
                latest
                    .entry(entry.path.clone())
                    .or_insert_with(|| entry.clone());
            }
            let mut changes = Vec::new();
            let mut baselines = Vec::new();
            for (path, current) in latest {
                let durable = disk_versions.get(&current.file_id).copied();
                match fs::symlink_metadata(&path) {
                    Ok(metadata) => {
                        if !metadata.is_file()
                            || metadata.file_type().is_symlink()
                            || metadata.len() > nanobug_filesystem::MAX_TEXT_FILE_BYTES as u64
                        {
                            continue;
                        }
                        #[cfg(windows)]
                        {
                            use std::os::windows::fs::MetadataExt;
                            if metadata.file_attributes() & 0x400 != 0 {
                                continue;
                            }
                        }
                        let mut bytes = Vec::new();
                        fs::File::open(&path)?
                            .take(nanobug_filesystem::MAX_TEXT_FILE_BYTES as u64 + 1)
                            .read_to_end(&mut bytes)?;
                        let after = fs::metadata(&path)?;
                        if bytes.len() > nanobug_filesystem::MAX_TEXT_FILE_BYTES
                            || metadata.len() != after.len()
                            || metadata.modified().ok() != after.modified().ok()
                        {
                            continue;
                        }
                        // The observed file may have become binary after its text history began.
                        // Keep exact bytes so recovering the prior text remains possible.
                        if durable.is_none() {
                            // Retention may remove every prior disk anchor while retaining newer drafts.
                            baselines.push(ChangeInput::snapshot(path, bytes));
                        } else if durable.is_some_and(|entry| {
                            entry.kind == ChangeKind::Deleted
                                || objects::digest(&bytes) != entry.object
                        }) {
                            changes.push(ChangeInput::snapshot(path, bytes));
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        if let Some(durable) =
                            durable.filter(|entry| entry.kind != ChangeKind::Deleted)
                        {
                            changes.push(ChangeInput::deleted(path, store.read(durable)?));
                        }
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            if !baselines.is_empty() {
                store.commit(ChangeSetInput {
                    scope: scope.clone(),
                    source: HistorySource::Baseline,
                    label: None,
                    timestamp_ms: None,
                    changes: baselines,
                })?;
            }
            if !changes.is_empty() {
                store.commit(ChangeSetInput {
                    scope: scope.clone(),
                    source: HistorySource::ExternalChange,
                    label: None,
                    timestamp_ms: None,
                    changes,
                })?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expiring every disk anchor must not make a retained unsaved draft look like a disk write.
    #[test]
    fn observation_reestablishes_a_pruned_disk_anchor() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let scope = fixture.path();
        let path = scope.join("draft.txt");
        fs::write(&path, b"disk")?;
        let store = HistoryStore::with_policy(
            scope.join("history"),
            super::super::RetentionPolicy {
                max_entries_per_file: 1,
                ..Default::default()
            },
        )?;
        store.capture(scope, &path, b"disk", HistorySource::Baseline, None)?;
        store.capture(scope, &path, b"draft", HistorySource::Checkpoint, None)?;
        store.prune()?;
        HistoryObserver.observe(&store, &[scope.to_owned()])?;
        let entries = store.list_file(scope, &path)?;
        assert_eq!(entries[0].source, HistorySource::Baseline);
        assert_eq!(store.read(&entries[0])?, b"disk");
        assert!(
            !entries
                .iter()
                .any(|entry| entry.source == HistorySource::ExternalChange)
        );
        Ok(())
    }

    /// Unsaved checkpoints do not manufacture disk edits; actual edits and deletion remain recoverable.
    #[test]
    fn external_observation_keeps_disk_and_unsaved_versions_distinct() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let scope = fixture.path().join("project");
        fs::create_dir(&scope)?;
        let path = scope.join("file.txt");
        fs::write(&path, b"saved\r\n")?;
        let store = HistoryStore::open(fixture.path().join("history"))?;
        store.capture(&scope, &path, b"saved\r\n", HistorySource::Baseline, None)?;
        store.capture(&scope, &path, b"unsaved", HistorySource::Checkpoint, None)?;
        let mut observer = HistoryObserver;
        observer.observe(&store, std::slice::from_ref(&scope))?;
        assert_eq!(store.list_file(&scope, &path)?.len(), 2);
        fs::write(&path, b"outside\r\n")?;
        observer.observe(&store, std::slice::from_ref(&scope))?;
        let observed = store.list_file(&scope, &path)?;
        assert_eq!(observed[0].source, HistorySource::ExternalChange);
        assert_eq!(store.read(&observed[0])?, b"outside\r\n");
        fs::remove_file(&path)?;
        observer.observe(&store, std::slice::from_ref(&scope))?;
        observer.observe(&store, std::slice::from_ref(&scope))?;
        let deleted = store.list_file(&scope, &path)?;
        assert_eq!(deleted.len(), 4);
        assert_eq!(deleted[0].kind, ChangeKind::Deleted);
        assert_eq!(store.read(&deleted[0])?, b"outside\r\n");
        Ok(())
    }

    /// Observing after a recorded rename must not recreate the obsolete path in the history index.
    #[test]
    fn observation_follows_current_identity_after_move() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let scope = fixture.path();
        let old = scope.join("old.txt");
        let new = scope.join("new.txt");
        fs::write(&old, b"contents")?;
        let store = HistoryStore::open(scope.join("history"))?;
        store.capture(scope, &old, b"contents", HistorySource::Baseline, None)?;
        fs::rename(&old, &new)?;
        store.record_move(
            scope,
            &old,
            &new,
            b"contents",
            HistorySource::FileOperation,
            None,
        )?;
        HistoryObserver.observe(&store, &[scope.to_owned()])?;
        let entries = store.list_scope(scope, None)?;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].kind, ChangeKind::Moved);
        Ok(())
    }
}
