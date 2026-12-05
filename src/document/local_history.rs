//! Connect ordinary document operations to durable, installation-owned file history.

use super::Document;
use crate::file_history::{HistorySource, HistoryStore};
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
}

impl HistoryContext {
    /// Select the namespace for `path`, including a standalone Save As destination.
    fn scope_for<'a>(&'a self, path: &'a Path) -> &'a Path {
        self.scope
            .as_deref()
            .unwrap_or_else(|| path.parent().unwrap_or(path))
    }
}

impl Document {
    /// Preserve the current named draft before an explicit discard or buffer closure.
    pub fn checkpoint_history(&self) {
        if self.modified() {
            if let Some(path) = &self.path {
                self.record_history(path, &self.file_bytes(), HistorySource::Checkpoint);
            }
        }
    }

    /// Attach `store` and project `scope` to this buffer and all of its shared views.
    /// The exact original bytes are protected before any later save or reload replaces them.
    pub fn attach_history(&mut self, store: Arc<HistoryStore>, scope: PathBuf) {
        self.attach_history_context(store, Some(scope));
    }

    /// Attach `store` to a standalone buffer, using each recorded path's parent as its scope.
    pub fn attach_standalone_history(&mut self, store: Arc<HistoryStore>) {
        self.attach_history_context(store, None);
    }

    /// Share `store` with a fixed project `scope`, or follow standalone destination directories.
    fn attach_history_context(&mut self, store: Arc<HistoryStore>, scope: Option<PathBuf>) {
        self.refresh_shared();
        if self
            .history_context
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(&current.store, &store) && (current.scope == scope || current.scope.as_ref().zip(scope.as_ref()).is_some_and(|(before, after)| store.same_live_scope(before, after))))
        {
            return;
        }
        self.history_context = Some(Arc::new(HistoryContext {
            store,
            scope,
            error: Mutex::new(None),
        }));
        self.publish_content();
        if !self.is_image() {
            if let (Some(path), Some(bytes)) = (&self.path, &self.history_baseline) {
                self.record_baseline(path, bytes);
            }
        }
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
    pub(super) fn history_before_write(&self, path: &Path) {
        if self.history_context.is_none() || self.is_image() {
            return;
        }
        match std::fs::read(path) {
            Ok(bytes) => self.record_baseline(path, &bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => self.history_error(error.into()),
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
        if context.store.is_storage_path(path) || self.is_image() {
            return;
        }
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
        if context.store.is_storage_path(path) || self.is_image() {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            let digest = format!("{:x}", Sha256::digest(bytes));
            if !context
                .store
                .list_file(context.scope_for(path), path)?
                .iter()
                .any(|entry| entry.object == digest)
            {
                context.store.capture(
                    context.scope_for(path),
                    path,
                    bytes,
                    HistorySource::Baseline,
                    None,
                )?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.history_error(error);
        }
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
    use crate::file_history::{HistorySource, HistoryStore};
    use std::sync::Arc;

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

    /// Normal saves and reloads record exact disk versions, including the original baseline.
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
