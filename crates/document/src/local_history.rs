//! Connect ordinary document operations to durable, installation-owned file history.

use super::Document;
use nanobug_file_history::{ChangeInput, ChangeSetInput, HistorySource, HistoryStore, Original};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Installation history and scope, shared through the document's live content snapshots.
pub(super) struct HistoryContext {
    /// Shared installation-owned storage, with cross-process publication locking.
    store: Arc<HistoryStore>,
    /// Fixed project namespace, or `None` to follow each standalone file's parent directory.
    scope: Option<PathBuf>,
    /// Last persistence failure awaiting a passive workspace notification.
    error: Mutex<Option<String>>,
    /// Original bytes retained until the background writer or a subsequent edit boundary saves them.
    baseline: Mutex<Option<(PathBuf, Arc<Vec<u8>>)>>,
}

/// An initial file revision that the host can persist away from its input thread.
/// The document shares this job and completes it before any later history publication.
#[must_use = "persist the initial revision on a background worker"]
pub struct HistoryBaseline(Arc<HistoryContext>);

impl HistoryBaseline {
    /// Complete the initial revision once; later saves wait for the same publication if needed.
    pub fn persist(self) {
        self.0.persist_baseline();
    }
}

impl HistoryContext {
    /// Select the namespace for `path`, including a standalone Save As destination.
    fn scope_for<'a>(&'a self, path: &'a Path) -> &'a Path {
        self.scope
            .as_deref()
            .unwrap_or_else(|| path.parent().unwrap_or(path))
    }

    /// Serialize the retained original with saves/reloads, including a worker already writing it.
    fn persist_baseline(&self) {
        let mut pending = self.baseline.lock().expect("pending file history baseline");
        if let Some((path, bytes)) = pending.take() {
            self.record_baseline(&path, &bytes);
        }
    }

    /// Archive exact `bytes` at `path` only when this lineage does not already retain them.
    fn record_baseline(&self, path: &Path, bytes: &[u8]) {
        if self.store.is_storage_path(path) {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            let digest = format!("{:x}", Sha256::digest(bytes));
            if !self
                .store
                .list_file(self.scope_for(path), path)?
                .iter()
                .any(|entry| entry.object == digest)
            {
                self.store.capture(
                    self.scope_for(path),
                    path,
                    bytes,
                    HistorySource::Baseline,
                    None,
                )?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            *self.error.lock().expect("file history notification") = Some(format!("{error:#}"));
        }
    }
}

impl Document {
    /// Record one validated edit transaction per store and project, using actual buffer
    /// contents from immediately before each replacement (including unpublished edits).
    pub fn checkpoint_batch<'a>(changes: impl IntoIterator<Item = (&'a Self, Vec<u8>)>) {
        let mut groups: Vec<(&HistoryContext, ChangeSetInput)> = Vec::new();
        for (doc, before) in changes {
            let (Some(context), Some(path)) = (&doc.history_context, &doc.path) else {
                continue;
            };
            if doc.is_file_surface() || context.store.is_storage_path(path) {
                continue;
            }
            let after = doc.file_bytes();
            if after == before {
                continue;
            }
            context.persist_baseline();
            let scope = context.scope_for(path);
            let input = ChangeInput::snapshot(path, after).with_original(Original::Bytes(before));
            if let Some((_, group)) = groups.iter_mut().find(|(owner, group)| {
                Arc::ptr_eq(&context.store, &owner.store) && group.scope == scope
            }) {
                group.changes.push(input);
            } else {
                groups.push((
                    context,
                    ChangeSetInput {
                        scope: scope.to_owned(),
                        source: HistorySource::Checkpoint,
                        label: None,
                        timestamp_ms: None,
                        changes: vec![input],
                    },
                ));
            }
        }
        for (context, group) in groups {
            if let Err(error) = context.store.commit(group) {
                *context.error.lock().expect("file history notification") =
                    Some(format!("{error:#}"));
            }
        }
    }

    /// Preserve the current named draft before an explicit discard or buffer closure.
    pub fn checkpoint_history(&self) {
        if self.modified()
            && let Some(path) = &self.path
        {
            self.record_history(path, &self.file_bytes(), HistorySource::Checkpoint);
        }
    }

    /// Attach `store` and project `scope` to this buffer and all of its shared views.
    /// The exact original bytes are protected before any later save or reload replaces them.
    pub fn attach_history(&mut self, store: Arc<HistoryStore>, scope: PathBuf) {
        let _ = self.attach_history_deferred(store, Some(scope));
        if let Some(context) = &self.history_context {
            context.persist_baseline();
        }
    }

    /// Attach `store` to a standalone buffer, using each recorded path's parent as its scope.
    pub fn attach_standalone_history(&mut self, store: Arc<HistoryStore>) {
        let _ = self.attach_history_deferred(store, None);
        if let Some(context) = &self.history_context {
            context.persist_baseline();
        }
    }

    /// Attach `store` without history I/O and return the initial revision for a background worker.
    /// `scope` fixes the project namespace; `None` follows standalone file destinations.
    /// Saves and reloads complete the shared initial revision before publishing newer bytes.
    pub fn attach_history_deferred(
        &mut self,
        store: Arc<HistoryStore>,
        scope: Option<PathBuf>,
    ) -> Option<HistoryBaseline> {
        self.refresh_shared();
        if self.history_context.as_ref().is_some_and(|current| {
            Arc::ptr_eq(&current.store, &store)
                && (current.scope == scope
                    || current
                        .scope
                        .as_ref()
                        .zip(scope.as_ref())
                        .is_some_and(|(before, after)| store.same_live_scope(before, after)))
        }) {
            return None;
        }
        let baseline = (!self.is_file_surface())
            .then(|| self.path.clone().zip(self.history_baseline.clone()))
            .flatten();
        let pending = baseline.is_some();
        let context = Arc::new(HistoryContext {
            store,
            scope,
            error: Mutex::new(None),
            baseline: Mutex::new(baseline),
        });
        self.history_context = Some(context.clone());
        self.publish_content();
        pending.then_some(HistoryBaseline(context))
    }

    /// Consume one shared history-write failure without changing document text or save state.
    pub fn take_history_error(&self) -> Option<String> {
        let content = self.shared.latest().unwrap_or_else(|| self.content.clone());
        content
            .history_context
            .as_ref()?
            .error
            .lock()
            .expect("file history notification")
            .take()
    }

    /// Capture the target's current disk bytes before overwriting `path`, including Save As targets.
    pub(super) fn history_before_write(&self, path: &Path) -> Original {
        if self.history_context.is_none() || self.is_file_surface() {
            return Original::Unobserved;
        }
        match std::fs::File::open(path).and_then(|file| {
            use std::io::Read;
            let mut bytes = Vec::new();
            file.take(super::MAX_FILE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            Ok(bytes)
        }) {
            Ok(bytes) if bytes.len() <= super::MAX_FILE_BYTES => Original::Bytes(bytes),
            Ok(_) => Original::Unobserved,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Original::Absent,
            Err(error) => {
                self.history_error(error.into());
                Original::Unobserved
            }
        }
    }

    /// Publish a successful changed save even if a protected draft already has these bytes.
    pub(super) fn record_saved_history(&self, path: &Path, bytes: &[u8], original: Original) {
        let Some(context) = &self.history_context else {
            return;
        };
        if context.store.is_storage_path(path) || self.is_file_surface() {
            return;
        }
        context.persist_baseline();
        if let Original::Bytes(previous) = &original {
            if previous == bytes {
                return;
            }
            // Only publish the observed target once its replacement succeeded.
            context.record_baseline(path, previous);
        }
        if let Err(error) = context.store.commit(ChangeSetInput {
            scope: context.scope_for(path).to_owned(),
            source: HistorySource::Saved,
            label: None,
            timestamp_ms: None,
            changes: vec![ChangeInput::snapshot(path, bytes.to_vec()).with_original(original)],
        }) {
            self.history_error(error);
        }
    }

    /// Protect unpublished text before a caller explicitly accepts a newly read disk version.
    pub(super) fn history_before_reload(&self) {
        if let Some(path) = &self.path {
            if self.modified() {
                self.record_history(path, &self.file_bytes(), HistorySource::Checkpoint);
            } else if let Some(bytes) = &self.history_baseline {
                self.record_baseline(path, bytes);
            }
        }
    }

    /// Preserve the exact bytes successfully loaded from an external file change.
    pub(super) fn history_after_reload(&self) {
        if let (Some(path), Some(bytes)) = (&self.path, &self.history_baseline) {
            self.record_history(path, bytes, HistorySource::ExternalChange);
        }
    }

    /// Retain `bytes` for `path` with `source`, keeping failures separate from file-save success.
    pub(super) fn record_history(&self, path: &Path, bytes: &[u8], source: HistorySource) {
        let Some(context) = &self.history_context else {
            return;
        };
        if context.store.is_storage_path(path) || self.is_file_surface() {
            return;
        }
        context.persist_baseline();
        if let Err(error) =
            context
                .store
                .capture(context.scope_for(path), path, bytes, source, None)
        {
            self.history_error(error);
        }
    }

    /// Add a missing original version without reintroducing already retained disk bytes.
    fn record_baseline(&self, path: &Path, bytes: &[u8]) {
        let Some(context) = &self.history_context else {
            return;
        };
        if context.store.is_storage_path(path) || self.is_file_surface() {
            return;
        }
        context.persist_baseline();
        context.record_baseline(path, bytes);
    }

    /// Publish the latest `error` once to every view of this logical document.
    fn history_error(&self, error: anyhow::Error) {
        if let Some(context) = &self.history_context {
            *context.error.lock().expect("file history notification") = Some(format!("{error:#}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Document;
    use nanobug_file_history::{HistorySource, HistoryStore};
    use std::sync::Arc;

    /// An immediate Save As from another pane archives the source before a delayed worker runs.
    #[test]
    fn deferred_history_save_as_preserves_original_and_publication_order() -> anyhow::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("original.txt");
        let target = fixture.path().join("saved.txt");
        let original = b"\xef\xbb\xbforiginal\r\n";
        std::fs::write(&path, original)?;
        let store = Arc::new(HistoryStore::open(fixture.path().join("history"))?);
        let mut doc = Document::open(&path)?;
        let pending = doc.attach_history_deferred(store.clone(), None).unwrap();
        let mut view = doc.shared_view();
        assert!(view.attach_history_deferred(store.clone(), None).is_none());
        assert!(store.list_file(fixture.path(), &path)?.is_empty());
        view.replace(0..view.text.len(), "saved\n", true);
        view.save(Some(&target))?;
        pending.persist();
        let before = store.list_file(fixture.path(), &path)?;
        let after = store.list_file(fixture.path(), &target)?;
        assert_eq!(before.len(), 1);
        assert_eq!(after.len(), 1);
        assert_eq!(store.read(&before[0])?, original);
        assert_eq!(store.read(&after[0])?, b"\xef\xbb\xbfsaved\r\n");
        assert!(before[0].change_set < after[0].change_set);
        Ok(())
    }

    /// A reload cannot publish a newer disk version ahead of the deferred original bytes.
    #[test]
    fn deferred_history_reload_preserves_original_before_external_version() -> anyhow::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("reload.txt");
        std::fs::write(&path, b"original\r\n")?;
        let store = Arc::new(HistoryStore::open(fixture.path().join("history"))?);
        let mut doc = Document::open(&path)?;
        let pending = doc
            .attach_history_deferred(store.clone(), Some(fixture.path().into()))
            .unwrap();
        std::fs::write(&path, b"external\n")?;
        doc.reload_file()?;
        pending.persist();
        let entries = store.list_file(fixture.path(), &path)?;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].source, HistorySource::ExternalChange);
        assert_eq!(store.read(&entries[0])?, b"external\n");
        assert_eq!(store.read(&entries[1])?, b"original\r\n");
        Ok(())
    }

    /// Dropping a modified buffer after opening still protects its baseline and latest draft.
    #[test]
    fn deferred_history_close_checkpoint_retains_original_and_draft() -> anyhow::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("close.txt");
        std::fs::write(&path, b"original\n")?;
        let store = Arc::new(HistoryStore::open(fixture.path().join("history"))?);
        let mut doc = Document::open(&path)?;
        let pending = doc
            .attach_history_deferred(store.clone(), Some(fixture.path().into()))
            .unwrap();
        doc.replace(0..doc.text.len(), "draft\n", true);
        doc.checkpoint_history();
        drop(doc);
        pending.persist();
        let entries = store.list_file(fixture.path(), &path)?;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].source, HistorySource::Checkpoint);
        assert_eq!(store.read(&entries[0])?, b"draft\n");
        assert_eq!(store.read(&entries[1])?, b"original\n");
        Ok(())
    }

    /// Failed background I/O remains available to the existing passive notification consumer.
    #[test]
    fn deferred_history_failure_is_reported_without_changing_document() -> anyhow::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("failure.txt");
        let history = fixture.path().join("history");
        std::fs::write(&path, b"original\n")?;
        let store = Arc::new(HistoryStore::open(&history)?);
        let mut doc = Document::open(&path)?;
        let pending = doc.attach_history_deferred(store, None).unwrap();
        std::fs::create_dir(history.join("history.lock"))?;
        pending.persist();
        assert!(doc.take_history_error().is_some());
        assert!(doc.take_history_error().is_none());
        assert_eq!(doc.text, "original\n");
        assert!(!doc.modified());
        Ok(())
    }

    /// Standalone Save As protects both paths in their own directory's history namespace.
    #[test]
    fn standalone_save_as_keeps_target_baseline_in_its_new_scope() -> anyhow::Result<()> {
        let fixture = tempfile::tempdir()?;
        let old_scope = fixture.path().join("old");
        let new_scope = fixture.path().join("new");
        std::fs::create_dir_all(&old_scope)?;
        std::fs::create_dir_all(&new_scope)?;
        let source = old_scope.join("source.txt");
        let target = new_scope.join("target.txt");
        std::fs::write(&source, b"source original\r\n")?;
        std::fs::write(&target, b"target original\n")?;
        let store = Arc::new(HistoryStore::open(fixture.path().join("history"))?);
        let mut doc = Document::open(&source)?;
        doc.attach_standalone_history(store.clone());
        doc.replace(0..doc.text.len(), "new contents\n", true);
        doc.save(Some(&target))?;

        let old_entries = store.list_file(&old_scope, &source)?;
        assert_eq!(old_entries.len(), 1);
        assert_eq!(store.read(&old_entries[0])?, b"source original\r\n");
        let new_entries = store.list_file(&new_scope, &target)?;
        assert_eq!(new_entries.len(), 2);
        assert_eq!(new_entries[0].source, HistorySource::Saved);
        assert_eq!(store.read(&new_entries[0])?, b"new contents\r\n");
        assert_eq!(new_entries[1].source, HistorySource::Baseline);
        assert_eq!(store.read(&new_entries[1])?, b"target original\n");
        assert!(store.list_file(&old_scope, &target)?.is_empty());
        assert!(doc.take_history_error().is_none());
        Ok(())
    }

    /// A project remains the namespace even when its root equals the source file's parent.
    #[test]
    fn project_save_as_keeps_its_explicit_scope_for_outside_targets() -> anyhow::Result<()> {
        let fixture = tempfile::tempdir()?;
        let project = fixture.path().join("project");
        let outside = fixture.path().join("outside");
        std::fs::create_dir_all(&project)?;
        std::fs::create_dir_all(&outside)?;
        let source = project.join("source.txt");
        let target = outside.join("target.txt");
        std::fs::write(&source, b"project source\n")?;
        std::fs::write(&target, b"outside original\n")?;
        let store = Arc::new(HistoryStore::open(fixture.path().join("history"))?);
        let mut doc = Document::open(&source)?;
        doc.attach_history(store.clone(), project.clone());
        doc.replace(0..doc.text.len(), "saved outside\n", true);
        doc.save(Some(&target))?;

        let entries = store.list_file(&project, &target)?;
        assert_eq!(entries.len(), 2);
        assert_eq!(store.read(&entries[0])?, b"saved outside\n");
        assert_eq!(store.read(&entries[1])?, b"outside original\n");
        assert!(store.list_file(&outside, &target)?.is_empty());
        assert_eq!(store.list_file(&project, &source)?.len(), 1);
        Ok(())
    }

    /// Discarding before the periodic tick still leaves the exact unsaved version recoverable.
    #[test]
    fn discarding_a_recent_edit_retains_its_checkpoint() -> anyhow::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("draft.txt");
        std::fs::write(&path, b"saved\r\n")?;
        let store = Arc::new(HistoryStore::open(fixture.path().join("history"))?);
        let mut doc = Document::open(&path)?;
        doc.attach_history(store.clone(), fixture.path().to_owned());
        doc.replace(0..doc.text.len(), "recent edit\n", true);
        assert!(doc.discard_changes());
        assert_eq!(doc.file_bytes(), b"saved\r\n");
        let entries = store.list_file(fixture.path(), &path)?;
        assert_eq!(entries[0].source, HistorySource::Checkpoint);
        assert_eq!(store.read(&entries[0])?, b"recent edit\r\n");
        assert_eq!(std::fs::read(path)?, b"saved\r\n");
        Ok(())
    }

    /// Restoring a historical format is one undoable edit and does not silently save the file.
    #[test]
    fn history_restore_preserves_format_and_undo() -> anyhow::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("source.rs");
        std::fs::write(&path, b"current\n")?;
        let mut doc = Document::open(&path)?;
        doc.restore_history_bytes(b"\xef\xbb\xbfolder\r\n")?;
        assert_eq!(doc.file_bytes(), b"\xef\xbb\xbfolder\r\n");
        assert!(doc.modified());
        assert_eq!(std::fs::read(&path)?, b"current\n");
        doc.undo(false);
        assert_eq!(doc.file_bytes(), b"current\n");
        assert!(!doc.modified());
        doc.undo(true);
        assert_eq!(doc.file_bytes(), b"\xef\xbb\xbfolder\r\n");
        Ok(())
    }

    #[test]
    fn editing_an_excluded_file_by_hand_still_records_a_save() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("target/explicit.rs");
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, b"before")?;
        let store = Arc::new(HistoryStore::open(tmp.path().join("history"))?);
        let mut doc = Document::open(&path)?;
        doc.attach_history(store.clone(), tmp.path().to_owned());
        doc.replace(0..6, "after", true);
        doc.save(None)?;
        std::fs::write(&path, b"external")?;
        nanobug_file_history::HistoryObserver.observe(&store, &[tmp.path().to_owned()])?;
        let entries = store.list_file(tmp.path(), &path)?;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].source, HistorySource::Saved);
        assert_eq!(store.read(&entries[0])?, b"after");
        assert_eq!(store.read_before(&entries[0])?.unwrap(), b"before");
        Ok(())
    }

    /// Normal saves and reloads record exact disk versions, including the original baseline.
    #[test]
    fn saves_distinguish_no_change_creation_and_exact_preimage() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let file = temp.path().join("original.txt");
        std::fs::write(&file, "old")?;
        let history = Arc::new(HistoryStore::open(temp.path().join("history"))?);
        let mut doc = Document::open(&file)?;
        doc.attach_history(history.clone(), temp.path().to_owned());
        doc.save(None)?;
        assert_eq!(
            history.list_file(temp.path(), &file)?.len(),
            1,
            "unchanged save"
        );
        doc.replace(0..3, "changed", true);
        doc.checkpoint_history();
        doc.save(None)?;
        doc.save(None)?;
        let saved = history.list_file(temp.path(), &file)?;
        assert_eq!(
            saved
                .iter()
                .filter(|v| v.source == HistorySource::Saved)
                .count(),
            1
        );
        assert_eq!(
            history.read_before(&saved[0])?.as_deref(),
            Some(b"old".as_slice())
        );
        let created = temp.path().join("new.txt");
        doc.save_new(&created)?;
        let new = history.list_file(temp.path(), &created)?;
        assert_eq!(new[0].before, nanobug_file_history::Before::Absent);
        Ok(())
    }

    #[test]
    fn attached_history_records_saves_reload_and_failed_save_boundary() -> anyhow::Result<()> {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("source.rs");
        let baseline = b"\xef\xbb\xbfline one\r\nline two\n";
        std::fs::write(&path, baseline)?;
        let store = Arc::new(HistoryStore::open(fixture.path().join("history"))?);
        let mut doc = Document::open(&path)?;
        doc.attach_history(store.clone(), fixture.path().to_owned());
        doc.replace(0..doc.text.len(), "changed\n", true);
        doc.save(None)?;
        let entries = store.list_file(fixture.path(), &path)?;
        assert_eq!(entries.len(), 2);
        assert_eq!(store.read(&entries[1])?, baseline);
        assert_eq!(store.read(&entries[0])?, b"\xef\xbb\xbfchanged\r\n");
        assert_eq!(entries[0].source, HistorySource::Saved);
        std::fs::write(&path, b"outside\n")?;
        assert!(doc.save(None).is_err());
        assert_eq!(
            store.list_file(fixture.path(), &path)?,
            entries,
            "a rejected save must not publish a baseline"
        );
        assert_eq!(
            store
                .list_file(fixture.path(), &path)?
                .iter()
                .filter(|entry| entry.source == HistorySource::Saved)
                .count(),
            1
        );
        doc.reload_file()?;
        let entries = store.list_file(fixture.path(), &path)?;
        assert_eq!(entries[0].source, HistorySource::ExternalChange);
        assert_eq!(store.read(&entries[0])?, b"outside\n");
        assert!(doc.take_history_error().is_none());
        Ok(())
    }
}
