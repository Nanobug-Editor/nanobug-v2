//! Observe disk changes to already tracked files without confusing unsaved checkpoints with saves.

use super::HistoryStore;
use anyhow::Result;
use nanobug_filesystem::{
    MAX_TEXT_FILE_BYTES,
    changes::{ChangeBatch, FileObservation},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Mutex, RwLock},
};

/// Per-installation runtime exclusions never depend on a project's directory names.
#[derive(Default)]
pub(super) struct CaptureRules {
    runtime: RwLock<Vec<PathBuf>>,
    projects: Mutex<BTreeMap<PathBuf, nanobug_filesystem::changes::ProjectFileFilter>>,
}

impl HistoryStore {
    /// The host supplies its actual data, plugins and custom state roots. Manual saves
    /// deliberately bypass automatic capture filters, but never record the history store.
    pub fn set_runtime_roots(&self, paths: &[PathBuf]) {
        let mut roots = self.filters.runtime.write().unwrap();
        if *roots != paths {
            *roots = paths
                .iter()
                .map(|p| nanobug_filesystem::normalized_path(p))
                .collect();
        }
    }

    pub(super) fn filter_observations<T>(
        &self,
        scope: &Path,
        files: &mut BTreeMap<PathBuf, T>,
    ) -> Result<()> {
        let root = nanobug_filesystem::normalized_path(scope);
        let mut filters = self.filters.projects.lock().unwrap();
        let filter = filters.entry(root.clone()).or_default();
        if let Some(warning) = filter.refresh(&root) {
            anyhow::bail!("{warning}");
        }
        let runtime = self.filters.runtime.read().unwrap().clone();
        files.retain(|path, _| {
            !self.is_storage_path(path)
                && !runtime
                    .iter()
                    .any(|dir| super::state::in_directory(path, dir))
                && path
                    .strip_prefix(&root)
                    .map_or(true, |relative| filter.allows(relative))
        });
        Ok(())
    }
}

/// Periodic disk observation, scoped to files which already have recoverable history.
/// It records states actually observed while running, not intermediate offline writes.
#[derive(Default)]
pub struct HistoryObserver;

impl HistoryObserver {
    /// Preserve externally changed or deleted disk versions for each active project in `scopes`.
    /// Disk-only sources form the baseline; unsaved checkpoints never look like external edits.
    pub fn observe(&mut self, store: &HistoryStore, scopes: &[PathBuf]) -> Result<()> {
        let observed_at = super::store::now_ms();
        for path in self.subscribed_paths(store, scopes)? {
            // Keep at most one full file in memory while reusing the notification checks.
            let batch = ChangeBatch {
                files: vec![FileObservation::read(path, MAX_TEXT_FILE_BYTES)],
                ..Default::default()
            };
            self.apply_observations_at(store, scopes, &batch, observed_at)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChangeKind, HistorySource};
    use std::fs;

    #[test]
    fn automatic_history_honors_project_watch_rules_but_keeps_manual_versions() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let store = HistoryStore::open(tmp.path().join("history"))?;
        let mut batch = ChangeBatch::default();
        let scopes = [tmp.path().join("one"), tmp.path().join("two")];
        fs::create_dir_all(scopes[0].join(".nb"))?;
        fs::write(
            scopes[0].join(".nb/file-watch.toml"),
            "[fileWatch]\nexclude = ['out/**']\ninclude = ['target/allowed.rs']\n",
        )?;
        for root in &scopes {
            for name in [
                "target/skip.rs",
                "target/allowed.rs",
                "sub/node_modules/a",
                "__pycache__/a",
                "target2/a",
                "out/a",
                "dist/data/a",
                "src/a",
            ] {
                let path = root.join(name);
                fs::create_dir_all(path.parent().unwrap())?;
                fs::write(&path, "manual")?;
                store.capture(root, &path, b"manual", HistorySource::Saved, None)?;
                fs::write(&path, "automatic")?;
                batch.files.push(FileObservation::read(path, 1024));
            }
        }
        store.set_runtime_roots(&[scopes[0].join("dist/data")]);
        let paths = HistoryObserver.subscribed_paths(&store, &scopes)?;
        assert!(!paths.contains(&scopes[0].join("target/skip.rs")));
        HistoryObserver.apply_observations(&store, &scopes, &batch)?;
        for (index, root) in scopes.iter().enumerate() {
            for (name, watched) in [
                ("target/skip.rs", false),
                ("sub/node_modules/a", false),
                ("__pycache__/a", false),
                ("target2/a", true),
                ("src/a", true),
                ("out/a", index == 1),
                ("target/allowed.rs", index == 0),
                ("dist/data/a", index == 1),
            ] {
                let file = root.join(name);
                assert_eq!(paths.contains(&file), watched, "{index} {name}");
                let versions = store.list_file(root, &file)?;
                assert_eq!(
                    versions.len(),
                    if watched { 2 } else { 1 },
                    "{index} {name}"
                );
                assert_eq!(store.read(versions.last().unwrap())?, b"manual");
            }
        }
        Ok(())
    }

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
        fs::write(&path, b"outside twice\r\n")?;
        observer.observe(&store, std::slice::from_ref(&scope))?;
        let next = &store.list_file(&scope, &path)?[0];
        assert_eq!(next.change_set, observed[0].change_set);
        assert_eq!(store.read_before(next)?.unwrap(), b"saved\r\n");
        fs::remove_file(&path)?;
        observer.observe(&store, std::slice::from_ref(&scope))?;
        observer.observe(&store, std::slice::from_ref(&scope))?;
        let deleted = store.list_file(&scope, &path)?;
        assert_eq!(deleted.len(), 5);
        assert_eq!(deleted[0].kind, ChangeKind::Deleted);
        assert_eq!(store.read(&deleted[0])?, b"outside twice\r\n");
        fs::write(&path, b"recreated")?;
        observer.observe(&store, std::slice::from_ref(&scope))?;
        let recreated = &store.list_file(&scope, &path)?[0];
        assert_ne!(recreated.file_id, next.file_id);
        assert_ne!(recreated.change_set, next.change_set);
        assert_eq!(recreated.before, crate::Before::Absent);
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
