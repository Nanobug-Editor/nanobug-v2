//! Share host scheduling with provider comparisons while keeping history membership checks local.
use super::{HistoryEntry, HistoryWindow};
use nanobug::{comparison_service, document::MAX_FILE_BYTES, file_history::HistoryStore};
use std::{path::PathBuf, sync::Arc};

impl HistoryWindow {
    /// Revalidate even a cached revision's membership and current path after moves or pruning.
    pub(in crate::grid) fn load_snapshot(
        &self,
        store: &HistoryStore,
        entry: &HistoryEntry,
    ) -> anyhow::Result<(PathBuf, Arc<Vec<u8>>)> {
        self.previews.focus(Some(entry));
        if let Some(bytes) = self.previews.get(entry) {
            return Ok((store.current_path(entry)?, bytes));
        }
        let (path, bytes) = store.read_with_path(entry)?;
        let bytes = Arc::new(bytes);
        self.previews
            .insert(entry.clone(), Arc::clone(&bytes), bytes.capacity());
        Ok((path, bytes))
    }

    /// Warm only revisions of the same logical file; a rename can change paths across versions.
    pub(in crate::grid) fn preload_versions(&self, store: Arc<HistoryStore>, current: String) {
        let Some(detail) = &self.comparison else {
            return;
        };
        let Some(index) = self.entries.iter().position(|entry| entry == &detail.entry) else {
            return;
        };
        let same_file = |entry: &&HistoryEntry| {
            entry.file_id == detail.entry.file_id
                && entry.size <= MAX_FILE_BYTES as u64
                && !entry.object.is_empty()
        };
        let mut before = self.entries[..index].iter().rev().filter(same_file);
        let mut after = self.entries[index + 1..].iter().filter(same_file);
        let mut neighbors = Vec::new();
        for _ in 0..2 {
            neighbors.extend([after.next(), before.next()].into_iter().flatten().cloned());
        }
        self.previews.preload(neighbors, move |entry, cancel| {
            if cancel.cancelled() {
                return None;
            }
            let bytes = store.read(entry).ok()?;
            if !cancel.cancelled() && !bytes.contains(&0) && std::str::from_utf8(&bytes).is_ok() {
                comparison_service::warm_alignment(&current, &super::view::text(&bytes), cancel);
            }
            let size = bytes.capacity();
            Some((Arc::new(bytes), size))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::windows::file_history::{Comparison, Scope};
    use nanobug::file_history::HistorySource;
    use std::time::{Duration, Instant};

    #[test]
    fn history_prefetch_is_file_scoped_and_refresh_drops_old_entries() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        std::fs::create_dir(&project)?;
        let file = project.join("a.txt");
        let other = project.join("b.txt");
        let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
        let mut entries = Vec::new();
        for (path, content) in [
            (&file, "a1\n"),
            (&other, "x\n"),
            (&file, "a2\n"),
            (&file, "a3\n"),
            (&file, "a4\n"),
        ] {
            entries.push(
                store
                    .capture(
                        &project,
                        path,
                        content.as_bytes(),
                        HistorySource::ManualLabel,
                        Some(content.trim()),
                    )?
                    .unwrap(),
            );
        }
        let mut window = HistoryWindow::new(project, file.clone(), entries.clone(), Scope::File, 1);
        let (path, bytes) = window.load_snapshot(&store, &entries[0])?;
        assert_eq!(path, file);
        window.show_comparison(Comparison::new(
            entries[0].clone(),
            bytes,
            b"current\n".to_vec(),
            None,
            file,
            false,
            None,
        ));
        window.preload_versions(Arc::clone(&store), "current\n".into());
        let start = Instant::now();
        while window.previews.get(&entries[3]).is_none() {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "history prediction did not complete"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let cached = window.previews.get(&entries[2]).unwrap();
        assert!(window.previews.get(&entries[1]).is_none());
        assert!(window.previews.get(&entries[4]).is_none());
        // A second editor can move or prune this identity while its preview stays warm.
        let external = HistoryStore::with_policy(
            temp.path().join("history"),
            nanobug::file_history::RetentionPolicy {
                max_entries_per_file: 1,
                ..Default::default()
            },
        )?;
        let entry = &entries[2];
        let moved = entry.scope.join("renamed.txt");
        external.record_move(
            &entry.scope,
            &entry.path,
            &moved,
            b"a3\n",
            HistorySource::FileOperation,
            None,
        )?;
        let (path, reopened) = window.load_snapshot(&store, entry)?;
        assert_eq!(path, moved);
        assert!(Arc::ptr_eq(&cached, &reopened));
        assert_eq!(reopened.as_slice(), b"a2\n");
        external.prune()?;
        assert!(window.load_snapshot(&store, entry).is_err());
        window.set_entries(vec![]);
        assert!(window.previews.get(&entries[2]).is_none());
        Ok(())
    }
}

impl Drop for HistoryWindow {
    fn drop(&mut self) {
        self.previews.focus(None);
    }
}
