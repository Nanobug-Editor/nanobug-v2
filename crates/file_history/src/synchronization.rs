//! Project-owned subscriptions consume the same checked disk versions as editor windows.

use super::{
    ChangeInput, ChangeKind, ChangeSetInput, HistoryEntry, HistoryObserver, HistorySource,
    HistoryStore, objects,
};
use anyhow::Result;
use nanobug_filesystem::display_path;
use nanobug_filesystem::{
    changes::{ChangeBatch, DiskVersion, FileObservation},
    normalized_path,
};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

/// Resolve the latest location and latest actual disk revision independently from draft checkpoints.
fn entries(
    store: &HistoryStore,
    scope: &std::path::Path,
) -> Result<BTreeMap<PathBuf, (HistoryEntry, Option<HistoryEntry>)>> {
    let entries = store.list_scope(scope, None)?;
    let mut seen = HashSet::new();
    let mut result = BTreeMap::new();
    let mut disks = BTreeMap::new();
    for entry in &entries {
        if entry.source.is_disk() {
            disks.entry(&entry.file_id).or_insert(entry);
        }
    }
    for current in &entries {
        if !seen.insert(&current.file_id) {
            continue;
        }
        let disk = disks.get(&current.file_id).map(|entry| (*entry).clone());
        result
            .entry(normalized_path(&current.path))
            .or_insert((current.clone(), disk));
    }
    store.filter_observations(scope, &mut result)?;
    Ok(result)
}

impl HistoryObserver {
    /// Stage identity handoffs on the coordinator before a foreground save can use the new path.
    pub fn stage_moves(&self, store: &HistoryStore, _scopes: &[PathBuf], batch: &ChangeBatch) {
        for change in &batch.moves {
            store.stage_file_move(&change.from, &change.to);
        }
    }

    /// Re-resolve in-flight destinations through newer verified moves before reading or publishing.
    pub fn resolved_moves(
        &self,
        store: &HistoryStore,
        moves: &[nanobug_filesystem::changes::VerifiedMove],
    ) -> Vec<nanobug_filesystem::changes::VerifiedMove> {
        moves
            .iter()
            .map(|change| {
                let destination = store.moved_path(&change.to);
                nanobug_filesystem::changes::VerifiedMove {
                    from: change.from.clone(),
                    to: std::fs::canonicalize(&destination).unwrap_or(destination),
                }
            })
            .collect()
    }
    /// Demand previously tracked paths only for live `scopes`; private storage and links stay excluded.
    pub fn subscribed_paths(
        &self,
        store: &HistoryStore,
        scopes: &[PathBuf],
    ) -> Result<Vec<PathBuf>> {
        let mut paths = Vec::new();
        for scope in scopes {
            for path in entries(store, scope)?.into_keys() {
                if store.is_storage_path(&path) {
                    continue;
                }
                if let Ok(meta) = std::fs::symlink_metadata(&path) {
                    if !meta.is_file()
                        || meta.file_type().is_symlink()
                        || meta.len() > nanobug_filesystem::MAX_TEXT_FILE_BYTES as u64
                    {
                        continue;
                    }
                    #[cfg(windows)]
                    {
                        use std::os::windows::fs::MetadataExt;
                        if meta.file_attributes() & 0x400 != 0 {
                            continue;
                        }
                    }
                }
                paths.push(path);
            }
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    /// Archive verified `batch` independently of UI publication and draft checkpoints.
    /// Individual failures are reported together after other files have had a chance to persist.
    pub fn apply_observations(
        &self,
        store: &HistoryStore,
        scopes: &[PathBuf],
        batch: &ChangeBatch,
    ) -> Result<Vec<nanobug_filesystem::changes::VerifiedMove>> {
        self.apply_observations_at(store, scopes, batch, super::store::now_ms())
    }

    /// Capture time is common to one notification, independent of validation and disk latency.
    pub fn apply_observations_at(
        &self,
        store: &HistoryStore,
        scopes: &[PathBuf],
        batch: &ChangeBatch,
        observed_at: u64,
    ) -> Result<Vec<nanobug_filesystem::changes::VerifiedMove>> {
        let mut errors = Vec::new();
        self.stage_moves(store, scopes, batch);
        let moves = self.resolved_moves(store, &batch.moves);
        for scope in scopes {
            let tracked = match entries(store, scope) {
                Ok(entries) => entries,
                Err(error) => {
                    errors.push(error.to_string());
                    continue;
                }
            };
            let mut moved = HashSet::new();
            for change in &moves {
                if let Some(destination) = change.destination(scope)
                    && let Err(error) = store.record_scope_move(scope, &destination)
                {
                    errors.push(format!("{}: {error:#}", display_path(scope)));
                    continue;
                }
                for (path, (entry, _)) in &tracked {
                    let Some(destination) = change.destination(path) else {
                        continue;
                    };
                    let observed = FileObservation::read(
                        normalized_path(&destination),
                        nanobug_filesystem::MAX_TEXT_FILE_BYTES,
                    );
                    let result = (|| -> Result<()> {
                        let snapshot = observed.result.map_err(anyhow::Error::msg)?;
                        let bytes = snapshot.bytes.ok_or_else(|| {
                            anyhow::anyhow!(
                                "Moved file is not yet readable; retain its identity and retry"
                            )
                        })?;
                        store.record_move(
                            scope,
                            &entry.path,
                            &destination,
                            &bytes,
                            HistorySource::ExternalChange,
                            None,
                        )?;
                        moved.insert(path.clone());
                        Ok(())
                    })();
                    if let Err(error) = result {
                        errors.push(format!("{}: {error:#}", display_path(path)));
                    }
                }
            }
            for observation in &batch.files {
                if moved.contains(&observation.path) {
                    continue;
                }
                let Some((current, disk)) = tracked.get(&observation.path) else {
                    continue;
                };
                let result = (|| -> Result<()> {
                    let snapshot = observation
                        .result
                        .as_ref()
                        .map_err(|error| anyhow::anyhow!("{error}"))?;
                    let (change, source) = if snapshot.version == DiskVersion::Missing {
                        let Some(disk) = disk
                            .as_ref()
                            .filter(|entry| entry.kind != ChangeKind::Deleted)
                        else {
                            return Ok(());
                        };
                        (
                            ChangeInput::deleted(&current.path, store.read(disk)?),
                            HistorySource::ExternalChange,
                        )
                    } else {
                        let Some(bytes) = &snapshot.bytes else {
                            return Ok(());
                        };
                        if disk.as_ref().is_some_and(|entry| {
                            entry.kind != ChangeKind::Deleted
                                && entry.object == objects::digest(bytes)
                        }) {
                            return Ok(());
                        }
                        let source = if batch.committed.iter().any(|receipt| {
                            receipt.path == observation.path
                                && receipt.version == Some(snapshot.version)
                        }) {
                            HistorySource::Saved
                        } else if disk.is_none() {
                            HistorySource::Baseline
                        } else {
                            HistorySource::ExternalChange
                        };
                        let mut input =
                            ChangeInput::snapshot(&current.path, bytes.as_ref().clone());
                        if disk
                            .as_ref()
                            .is_some_and(|old| old.kind == ChangeKind::Deleted)
                        {
                            input = input.with_original(super::Original::Absent);
                        }
                        (input, source)
                    };
                    store.commit_observation(
                        ChangeSetInput {
                            scope: scope.clone(),
                            source,
                            label: None,
                            timestamp_ms: (source == HistorySource::ExternalChange)
                                .then_some(observed_at),
                            changes: vec![change],
                        },
                        observation,
                    )?;
                    Ok(())
                })();
                if let Err(error) = result {
                    errors.push(format!("{}: {error:#}", display_path(&observation.path)));
                }
            }
        }
        if errors.is_empty() {
            for change in &batch.moves {
                store.finish_file_move(&change.from, &change.to);
            }
        }
        anyhow::ensure!(errors.is_empty(), "{}", errors.join("\n"));
        Ok(moves)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_sync_inflight_root_move_follows_a_second_rename() -> Result<()> {
        use nanobug_filesystem::changes::VerifiedMove;
        let temporary = tempfile::tempdir()?;
        let a = temporary.path().join("a");
        let b = temporary.path().join("b");
        let c = temporary.path().join("c");
        std::fs::create_dir(&a)?;
        let path = a.join("tracked.txt");
        std::fs::write(&path, b"base")?;
        let store = HistoryStore::open(temporary.path().join("history"))?;
        let original = store
            .capture(&a, &path, b"base", HistorySource::Baseline, None)?
            .unwrap();
        let first = ChangeBatch {
            moves: vec![VerifiedMove {
                from: normalized_path(&a),
                to: normalized_path(&b),
            }],
            ..Default::default()
        };
        let second = ChangeBatch {
            moves: vec![VerifiedMove {
                from: normalized_path(&b),
                to: normalized_path(&c),
            }],
            ..Default::default()
        };
        std::fs::rename(&a, &b)?;
        let scopes = std::slice::from_ref(&a);
        HistoryObserver.stage_moves(&store, scopes, &first);
        // The first archive is still pending when the second native move is received.
        std::fs::rename(&b, &c)?;
        HistoryObserver.stage_moves(&store, scopes, &second);
        let approved = HistoryObserver.apply_observations(&store, scopes, &first)?;
        assert_eq!(normalized_path(&approved[0].to), normalized_path(&c));
        HistoryObserver.apply_observations(&store, scopes, &second)?;
        assert!(store.same_live_scope(&a, &c));
        let path = c.join("tracked.txt");
        std::fs::write(&path, b"saved")?;
        let saved = store
            .capture(&c, &path, b"saved", HistorySource::Saved, None)?
            .unwrap();
        assert_eq!(saved.file_id, original.file_id);
        drop(store);
        let store = HistoryStore::open(temporary.path().join("history"))?;
        assert_eq!(store.list_file(&c, &path)?[0].file_id, original.file_id);
        assert_eq!(store.read(&original)?, b"base");
        Ok(())
    }

    #[test]
    fn file_sync_root_move_rejects_an_independent_history_destination() -> Result<()> {
        use nanobug_filesystem::changes::VerifiedMove;
        let temporary = tempfile::tempdir()?;
        let a = temporary.path().join("a");
        let b = temporary.path().join("b");
        std::fs::create_dir(&a)?;
        let path = a.join("tracked.txt");
        std::fs::write(&path, b"source")?;
        let store = HistoryStore::open(temporary.path().join("history"))?;
        let source = store
            .capture(&a, &path, b"source", HistorySource::Baseline, None)?
            .unwrap();
        let other = store
            .capture(
                &b,
                &b.join("tracked.txt"),
                b"independent",
                HistorySource::Baseline,
                None,
            )?
            .unwrap();
        std::fs::rename(&a, &b)?;
        let batch = ChangeBatch {
            moves: vec![VerifiedMove {
                from: normalized_path(&a),
                to: normalized_path(&b),
            }],
            ..Default::default()
        };
        assert!(
            HistoryObserver
                .apply_observations(&store, std::slice::from_ref(&a), &batch)
                .is_err()
        );
        assert!(!store.same_live_scope(&a, &b));
        assert_eq!(store.list_file(&a, &path)?[0].file_id, source.file_id);
        assert_eq!(
            store.list_file(&b, &b.join("tracked.txt"))?[0].file_id,
            other.file_id
        );
        Ok(())
    }

    #[test]
    fn file_sync_project_root_move_preserves_history_during_save_and_after_reopen() -> Result<()> {
        use nanobug_filesystem::changes::VerifiedMove;
        let root = tempfile::tempdir()?;
        let history = tempfile::tempdir()?;
        let before = root.path().join("before");
        let after = root.path().join("after");
        std::fs::create_dir(&before)?;
        let path = before.join("kept.txt");
        std::fs::write(&path, "base")?;
        let store = HistoryStore::open(history.path())?;
        let initial = store
            .capture(&before, &path, b"base", HistorySource::Baseline, None)?
            .unwrap();
        std::fs::rename(&before, &after)?;
        let moved = after.join("kept.txt");
        let batch = ChangeBatch {
            moves: vec![VerifiedMove {
                from: normalized_path(&before),
                to: after.canonicalize()?,
            }],
            ..Default::default()
        };
        let scopes = std::slice::from_ref(&before);
        HistoryObserver.stage_moves(&store, scopes, &batch);
        HistoryObserver.apply_observations(&store, scopes, &batch)?;
        std::fs::write(&moved, "saved while moving")?;
        let saved = store
            .capture(
                &after,
                &moved,
                b"saved while moving",
                HistorySource::Saved,
                None,
            )?
            .unwrap();
        assert_eq!(saved.file_id, initial.file_id);
        HistoryObserver.apply_observations(&store, &[before], &batch)?;
        drop(store);
        let store = HistoryStore::open(history.path())?;
        let entries = store.list_file(&after, &moved)?;
        assert!(entries.iter().all(|entry| entry.file_id == initial.file_id));
        assert!(entries.iter().any(|entry| entry.id == initial.id));
        assert_eq!(store.read(&initial)?, b"base");
        assert!(
            HistoryObserver
                .subscribed_paths(&store, &[after])?
                .contains(&normalized_path(&moved))
        );
        Ok(())
    }

    #[test]
    fn external_operation_survives_reopen_and_respects_both_time_limits() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let scope = tmp.path();
        let root = scope.join("history");
        let a = scope.join("a");
        let b = scope.join("b");
        let store = HistoryStore::open(&root)?;
        for path in [&a, &b] {
            store.capture(scope, path, b"original", HistorySource::Baseline, None)?;
        }
        let start = super::super::store::now_ms();
        let write = |path: &PathBuf, ms: u64| -> Result<HistoryEntry> {
            std::fs::write(path, ms.to_string())?;
            let store = HistoryStore::open(&root)?;
            let mut batch = ChangeBatch::default();
            batch
                .files
                .push(FileObservation::read(normalized_path(path), 1024));
            HistoryObserver.apply_observations_at(&store, &[scope.into()], &batch, start + ms)?;
            Ok(HistoryStore::open(&root)?.list_file(scope, path)?.remove(0))
        };
        let first = write(&a, 0)?;
        let other = write(&b, 9_999)?;
        assert_eq!(first.change_set, other.change_set);
        for ms in [19_998, 29_997, 39_996, 49_995, 59_994, 59_999] {
            let last = write(&a, ms)?;
            assert_eq!(last.change_set, first.change_set);
            assert_eq!(store.read_before(&last)?.unwrap(), b"original");
        }
        let rows = store.list_scope(scope, None)?;
        assert_eq!(rows.iter().filter(|e| e.is_intermediate()).count(), 6);
        assert_eq!(
            store.read(&first)?,
            b"0",
            "a durable handle is still readable"
        );
        let next = write(&a, 60_000)?;
        assert_ne!(next.change_set, first.change_set);
        assert_eq!(store.read_before(&next)?.unwrap(), b"59999");
        let new = write(&b, 70_000)?;
        assert_ne!(next.change_set, new.change_set);
        store.capture(scope, &a, b"save", HistorySource::Saved, None)?;
        let saved = write(&b, 70_001)?;
        assert_ne!(saved.change_set, new.change_set);
        store.capture(
            scope,
            &a,
            b"label",
            HistorySource::ManualLabel,
            Some("named"),
        )?;
        assert_ne!(write(&b, 70_002)?.change_set, saved.change_set);
        store.prune()?;
        assert_eq!(store.read_before(&next)?.unwrap(), b"59999");
        Ok(())
    }

    #[test]
    fn external_batch_uses_one_capture_time_across_independent_writes() -> Result<()> {
        let root = tempfile::tempdir()?;
        let history = tempfile::tempdir()?;
        let store = HistoryStore::open(history.path())?;
        let mut batch = ChangeBatch::default();
        for name in ["en.toml", "zh-CN.toml", "settings.toml"] {
            let path = root.path().join(name);
            std::fs::write(&path, b"base")?;
            store.capture(root.path(), &path, b"base", HistorySource::Baseline, None)?;
            std::fs::write(&path, name)?;
            batch
                .files
                .push(FileObservation::read(normalized_path(&path), 1024));
        }
        HistoryObserver.apply_observations(&store, &[root.path().into()], &batch)?;
        let external: Vec<_> = store
            .list_scope(root.path(), None)?
            .into_iter()
            .filter(|e| e.source == HistorySource::ExternalChange)
            .collect();
        assert_eq!(external.len(), 3);
        assert!(
            external
                .iter()
                .all(|e| e.change_set == external[0].change_set),
            "one verified external batch should share an operation"
        );
        assert!(
            external
                .iter()
                .all(|e| e.timestamp_ms == external[0].timestamp_ms)
        );
        Ok(())
    }

    #[test]
    fn file_sync_late_observation_cannot_follow_a_newer_saved_revision() -> Result<()> {
        let root = tempfile::tempdir()?;
        let history = tempfile::tempdir()?;
        let path = root.path().join("tracked.txt");
        std::fs::write(&path, b"base")?;
        let store = HistoryStore::open(history.path())?;
        store.capture(root.path(), &path, b"base", HistorySource::Baseline, None)?;
        std::fs::write(&path, b"old external")?;
        let delayed = FileObservation::read(normalized_path(&path), 1024);
        std::fs::write(&path, b"new saved")?;
        store.capture(root.path(), &path, b"new saved", HistorySource::Saved, None)?;
        HistoryObserver.apply_observations(
            &store,
            &[root.path().into()],
            &ChangeBatch {
                files: vec![delayed],
                ..Default::default()
            },
        )?;
        let entries = store.list_file(root.path(), &path)?;
        assert_eq!(store.read(&entries[0])?, b"new saved");
        assert_eq!(entries[0].source, HistorySource::Saved);
        Ok(())
    }
}
