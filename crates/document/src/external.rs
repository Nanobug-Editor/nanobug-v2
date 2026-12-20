//! Apply checked disk versions without letting observation authorize a destructive write.

use super::{DiskVersion, Document, MAX_FILE_BYTES};
use anyhow::{Result, anyhow, ensure};
use nanobug_filesystem::{changes::FileObservation, normalized_path};

/// Observable consequence of reconciling one document with a checked disk version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskUpdate {
    /// The document already knows this disk state.
    Unchanged,
    /// Only the disk-conflict marker changed; text and undo history remain untouched.
    StatusChanged,
    /// Clean contents accepted a new disk version.
    Reloaded,
    /// Disk and the retained contents differ; the write baseline is deliberately unchanged.
    Conflict,
    /// The named file is confirmed absent, while the buffer remains available.
    Missing,
}

impl Document {
    /// Decode an already verified bounded disk snapshot for a comparison, without another read.
    pub fn observed_text(observation: &FileObservation) -> Result<Option<String>> {
        let snapshot = observation
            .result
            .as_ref()
            .map_err(|error| anyhow!("{error}"))?;
        if snapshot.version == DiskVersion::Missing {
            return Ok(None);
        }
        let bytes = snapshot
            .bytes
            .as_ref()
            .ok_or_else(|| anyhow!(nanobug_i18n::text("document.file_too_large")))?;
        Ok(Some(
            Self::from_versioned_bytes(
                observation.path.clone(),
                bytes.as_ref().clone(),
                snapshot.version,
            )?
            .text
            .clone(),
        ))
    }

    /// Current optimistic write baseline, also used to reject reads started before a reload.
    pub fn disk_baseline(&self) -> Option<DiskVersion> {
        self.content.expected_disk_version()
    }

    /// Return a genuine shared ancestor only when its encoded bytes match the save baseline.
    pub fn common_disk_base(&self) -> Option<String> {
        use sha2::{Digest, Sha256};
        let saved = self.saved_version();
        let bytes = saved.file_bytes();
        (self.disk_baseline()
            == Some(DiskVersion::Saved {
                length: bytes.len() as u64,
                digest: Sha256::digest(&bytes).into(),
            }))
        .then(|| saved.text.clone())
    }

    /// Apply an explicit reload or merged `replacement` after checking the preview's exact disk state.
    /// The owner must also check its captured buffer identity, revision, path and save baseline.
    pub fn accept_disk_choice(
        &mut self,
        observation: &FileObservation,
        replacement: Option<&str>,
    ) -> Result<()> {
        self.refresh_shared();
        let path = self
            .path
            .clone()
            .ok_or_else(|| anyhow!(nanobug_i18n::text("document.missing_filename")))?;
        ensure!(
            normalized_path(&path) == observation.path,
            nanobug_i18n::text("document.disk_changed")
        );
        let snapshot = observation
            .result
            .as_ref()
            .map_err(|error| anyhow!("{error}"))?;
        ensure!(
            super::disk_fingerprint(&path)? == snapshot.version,
            nanobug_i18n::text("document.disk_changed")
        );
        if snapshot.version == DiskVersion::Missing {
            // Exclusive publication rechecks absence atomically, even if another writer races here.
            ensure!(
                replacement.is_none(),
                nanobug_i18n::text("document.disk_changed")
            );
            return self.save_new(&path);
        }
        let bytes = snapshot
            .bytes
            .as_ref()
            .ok_or_else(|| anyhow!(nanobug_i18n::text("document.file_too_large")))?;
        let fresh = Self::from_versioned_bytes(path, bytes.as_ref().clone(), snapshot.version)?;
        self.apply_loaded_text(fresh);
        if let Some(text) = replacement {
            self.replace(0..self.text.len(), text, true);
        }
        Ok(())
    }

    /// Reconcile checked `observation`; `autoread` permits clean text replacement only.
    /// Callers must reject stale document revisions and active preedit before calling this method.
    pub fn apply_disk_observation(
        &mut self,
        observation: &FileObservation,
        autoread: bool,
    ) -> Result<DiskUpdate> {
        self.refresh_shared();
        ensure!(
            self.path
                .as_deref()
                .is_some_and(|path| normalized_path(path) == observation.path),
            "file observation belongs to another path"
        );
        let snapshot = observation
            .result
            .as_ref()
            .map_err(|error| anyhow!("{error}"))?;
        let expected = self.content.expected_disk_version();
        if expected == Some(snapshot.version) {
            if self.noticed_disk_version.take().is_some() {
                self.publish_content();
                return Ok(DiskUpdate::StatusChanged);
            }
            return Ok(DiskUpdate::Unchanged);
        }
        let newly_noticed = self.noticed_disk_version != Some(snapshot.version);
        self.noticed_disk_version = Some(snapshot.version);
        self.publish_content();
        if snapshot.version == DiskVersion::Missing {
            return Ok(if newly_noticed {
                DiskUpdate::Missing
            } else {
                DiskUpdate::Unchanged
            });
        }
        if self.is_file_surface() {
            self.disk_version = Some(snapshot.version);
            self.noticed_disk_version = None;
            self.revision += 1;
            self.saved_revision = Some(self.revision);
            self.publish_content();
            return Ok(DiskUpdate::Reloaded);
        }
        if !autoread || self.modified() {
            return Ok(if newly_noticed {
                DiskUpdate::Conflict
            } else {
                DiskUpdate::Unchanged
            });
        }
        let bytes = snapshot
            .bytes
            .as_ref()
            .ok_or_else(|| anyhow!(nanobug_i18n::text("document.file_too_large")))?;
        ensure!(
            bytes.len() <= MAX_FILE_BYTES,
            nanobug_i18n::text("document.file_too_large")
        );
        let fresh = Self::from_versioned_bytes(
            self.path.clone().expect("checked named path"),
            bytes.as_ref().clone(),
            snapshot.version,
        )?;
        self.adopt_observed_text(fresh);
        Ok(DiskUpdate::Reloaded)
    }

    /// Whether a checked external version still differs from this document's save baseline.
    pub fn has_disk_conflict(&self) -> bool {
        self.noticed_disk_version
            .is_some_and(|actual| self.content.expected_disk_version() != Some(actual))
    }

    /// Whether observation confirmed that the document's named file is currently absent.
    pub fn disk_missing(&self) -> bool {
        self.noticed_disk_version == Some(DiskVersion::Missing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_sync_auto_reload_never_waits_for_history_storage_lock() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let history = tempfile::tempdir()?;
        let path = directory.path().join("live.txt");
        std::fs::write(&path, "before")?;
        let store = std::sync::Arc::new(nanobug_file_history::HistoryStore::open(history.path())?);
        let mut doc = Document::open(&path)?;
        doc.attach_history(store, directory.path().into());
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(history.path().join("history.lock"))?;
        lock.lock()?;
        std::fs::write(&path, "after")?;
        let observation = FileObservation::read(normalized_path(&path), MAX_FILE_BYTES);
        let (sender, receiver) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let result = doc.apply_disk_observation(&observation, true);
            sender.send(result).ok();
        });
        let ready = receiver.recv_timeout(std::time::Duration::from_secs(1));
        drop(lock);
        worker.join().unwrap();
        assert_eq!(ready??, DiskUpdate::Reloaded);
        Ok(())
    }

    #[test]
    fn file_sync_noautoread_and_atomic_replacement_keep_identity_encoding_and_undo() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("format.txt");
        std::fs::write(&path, b"\xef\xbb\xbfbase\r\n")?;
        let mut doc = Document::open(&path)?;
        let number = doc.buffer_number();
        let replacement = directory.path().join("replacement.txt");
        std::fs::write(&replacement, b"\xef\xbb\xbfnext\r\n")?;
        std::fs::remove_file(&path)?;
        std::fs::rename(&replacement, &path)?;
        let snapshot = FileObservation::read(normalized_path(&path), MAX_FILE_BYTES);
        assert_eq!(
            doc.apply_disk_observation(&snapshot, false)?,
            DiskUpdate::Conflict
        );
        assert_eq!(doc.text, "base\n");
        assert!(!doc.modified());
        assert!(doc.save(None).is_err());
        assert_eq!(
            doc.apply_disk_observation(&snapshot, true)?,
            DiskUpdate::Reloaded
        );
        assert_eq!(doc.buffer_number(), number);
        assert_eq!(doc.text, "next\n");
        assert!(!doc.modified());
        doc.replace(0..4, "edit", true);
        doc.save(None)?;
        assert_eq!(std::fs::read(&path)?, b"\xef\xbb\xbfedit\r\n");
        doc.undo(false);
        assert_eq!(doc.text, "next\n");
        Ok(())
    }

    #[test]
    fn file_sync_disk_returns_to_baseline_republishes_status() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("draft.txt");
        std::fs::write(&path, "base")?;
        let mut doc = Document::open(&path)?;
        doc.replace(0..4, "draft", true);
        std::fs::write(&path, "other")?;
        doc.apply_disk_observation(
            &FileObservation::read(normalized_path(&path), MAX_FILE_BYTES),
            true,
        )?;
        assert!(doc.has_disk_conflict());
        std::fs::write(&path, "base")?;
        let result = doc.apply_disk_observation(
            &FileObservation::read(normalized_path(&path), MAX_FILE_BYTES),
            true,
        )?;
        assert_ne!(
            result,
            DiskUpdate::Unchanged,
            "removing a disk-change marker must publish a new frame"
        );
        assert!(!doc.has_disk_conflict());
        assert_eq!(doc.text, "draft");
        assert!(doc.modified());
        Ok(())
    }

    /// Automatic observation must not consume the user's later explicit conflict check.
    #[test]
    fn file_sync_conflict_can_be_reopened_without_losing_draft_or_save_guard() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("shared.txt");
        std::fs::write(&path, "base\n")?;
        let mut doc = Document::open(&path)?;
        doc.replace(0..4, "draft", true);
        std::fs::write(&path, "disk\n")?;
        let observed = FileObservation::read(normalized_path(&path), MAX_FILE_BYTES);
        assert_eq!(
            doc.apply_disk_observation(&observed, true)?,
            DiskUpdate::Conflict
        );
        assert_eq!(doc.text, "draft\n");
        assert!(doc.save(None).is_err());
        assert_eq!(doc.check_external_change()?, Some(false));
        doc.undo(false);
        assert_eq!(doc.text, "base\n");
        assert!(doc.has_disk_conflict());
        Ok(())
    }

    /// A stale comparison cannot replace new disk contents; a valid merge adopts only its checked base.
    #[test]
    fn file_sync_decisions_recheck_disk_and_preserve_merge_undo() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("merge.txt");
        std::fs::write(&path, "base\n")?;
        let mut doc = Document::open(&path)?;
        doc.replace(0..4, "ours", true);
        assert_eq!(doc.common_disk_base().as_deref(), Some("base\n"));
        std::fs::write(&path, "disk\n")?;
        let old = FileObservation::read(normalized_path(&path), MAX_FILE_BYTES);
        std::fs::write(&path, "newer\n")?;
        assert!(doc.accept_disk_choice(&old, None).is_err());
        assert_eq!(doc.text, "ours\n");
        let current = FileObservation::read(normalized_path(&path), MAX_FILE_BYTES);
        doc.accept_disk_choice(&current, Some("merged\n"))?;
        assert!(doc.modified());
        assert_eq!(std::fs::read_to_string(&path)?, "newer\n");
        doc.save(None)?;
        assert_eq!(std::fs::read_to_string(&path)?, "merged\n");
        doc.undo(false);
        assert_eq!(doc.text, "newer\n");
        doc.undo(false);
        assert_eq!(doc.text, "ours\n");
        Ok(())
    }

    /// Missing state is passive; only an explicit exclusive recreation can publish the retained text.
    #[test]
    fn file_sync_missing_recreation_never_overwrites_an_intervening_file() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("missing.txt");
        std::fs::write(&path, "kept")?;
        let mut doc = Document::open(&path)?;
        std::fs::remove_file(&path)?;
        let missing = FileObservation::read(normalized_path(&path), MAX_FILE_BYTES);
        assert_eq!(
            doc.apply_disk_observation(&missing, true)?,
            DiskUpdate::Missing
        );
        assert!(doc.disk_missing());
        assert!(!path.exists());
        assert!(!doc.modified());
        std::fs::write(&path, "another writer")?;
        assert!(doc.accept_disk_choice(&missing, None).is_err());
        assert_eq!(std::fs::read_to_string(&path)?, "another writer");
        std::fs::remove_file(&path)?;
        doc.accept_disk_choice(&missing, None)?;
        assert_eq!(std::fs::read_to_string(&path)?, "kept");
        assert!(!doc.disk_missing());
        Ok(())
    }
}
