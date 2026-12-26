//! Sample immutable loaded-buffer checkpoints without doing compression on the foreground thread.

use super::*;
use gpui::{Context, Window};
use nanobug::file_history::{ChangeInput, ChangeSetInput, HistorySource};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const IDLE: Duration = Duration::from_secs(15);
const MAX_INTERVAL: Duration = Duration::from_secs(30);
const MAX_EDIT: Duration = Duration::from_secs(300);

/// The sampling task serializes collection and publication. Each buffer owns its deadlines.
#[derive(Default)]
struct Schedule {
    buffers: HashMap<u64, Tracked>,
}

struct Tracked {
    revision: u64,
    save_generation: u64,
    path: PathBuf,
    seen: Instant,
    edited: Instant,
    pending_since: Option<Instant>,
    protected: Option<(Instant, u64)>,
}

/// One background publication and the revisions acknowledged only after it succeeds.
struct Batch {
    /// One atomic checkpoint group for each project containing modified buffers.
    groups: Vec<ChangeSetInput>,
    /// Buffer numbers from this sample. Newer edits will be seen on the next poll.
    records: Vec<u64>,
}

/// Successful draft acknowledgements are independent from external-observation warnings.
struct Publication {
    /// Only successful publications advance that buffer's deadline.
    records: Vec<(u64, HistorySource)>,
    /// Combined storage or observation errors, shown once through the passive notice channel.
    error: Option<String>,
}

impl Batch {
    /// Publish draft checkpoints and maintain retention; disk observation has its own subscriber.
    fn publish(self, store: &HistoryStore, prune: bool) -> Publication {
        let mut errors = Vec::new();
        let mut records = Vec::new();
        for (id, group) in self.records.into_iter().zip(self.groups) {
            let source = group.source;
            match store.commit(group) {
                Ok(_) => records.push((id, source)),
                Err(error) => errors.push(format!("{error:#}")),
            }
        }
        if prune && let Err(error) = store.prune() {
            errors.push(format!("{error:#}"));
        }
        Publication {
            records,
            error: (!errors.is_empty()).then(|| errors.join("\n")),
        }
    }
}

impl Workspace {
    /// Attach save hooks immediately, archive opening baselines in the background, and surface errors.
    pub(in crate::grid::workspace) fn sync_file_history(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.file_history.store.clone() else {
            if !self.file_history.unavailable_reported {
                if let Some(message) = self.file_history.error.clone() {
                    self.warn_file_history(message, window, cx);
                }
                self.file_history.unavailable_reported = true;
            }
            return;
        };
        let mut error = None;
        let mut baselines = Vec::new();
        for project in self.projects.iter_mut() {
            baselines.extend(project.attach_file_history(store.clone()));
            if let Some(manager) = &mut project.manager {
                manager.set_file_history(Some(nanobug::filesystem::OperationHistory::new(
                    store.clone(),
                    project.root.clone(),
                )));
            }
            if let Some(message) = project.take_file_history_error() {
                error = Some(message);
            }
        }
        if !baselines.is_empty() {
            let writes = cx.background_executor().spawn(async move {
                for baseline in baselines {
                    baseline.persist();
                }
            });
            cx.spawn_in(window, async move |view, cx| {
                writes.await;
                let _ = cx.update(|window, cx| {
                    view.update(cx, |workspace, cx| {
                        workspace.sync_file_history(window, cx);
                    })
                });
            })
            .detach();
        }
        if let Some(message) = error {
            if self.file_history.error.as_ref() != Some(&message) {
                self.warn_file_history(message.clone(), window, cx);
            }
            self.file_history.error = Some(message);
        }
    }

    /// Keep periodic unsaved checkpoints while the application window is alive.
    pub(in crate::grid::workspace) fn start_file_history(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = self.file_history.store.clone() else {
            return;
        };
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |view, cx| {
            let mut schedule = Schedule::default();
            let mut last_prune = Instant::now();
            loop {
                executor.timer(Duration::from_secs(1)).await;
                let now = Instant::now();
                let Ok(Ok(batch)) = cx.update(|window, cx| {
                    view.update(cx, |workspace, cx| {
                        workspace.refresh_history_list(store.local_generation(), window, cx);
                        schedule.collect(&workspace.projects, &store, now)
                    })
                }) else {
                    break;
                };
                // More frequent revision checks must not increase retention scans or disk I/O.
                let prune = now.duration_since(last_prune) >= MAX_INTERVAL;
                if prune {
                    last_prune = now;
                } else if batch.groups.is_empty() {
                    continue;
                }
                let store = store.clone();
                let publication = executor
                    .spawn(async move { batch.publish(&store, prune) })
                    .await;
                schedule.acknowledge(publication.records);
                let _ = cx.update(|window, cx| {
                    view.update(cx, |workspace, cx| {
                        if let Some(message) = publication.error {
                            if workspace.file_history.error.as_ref() != Some(&message) {
                                workspace.warn_file_history(message.clone(), window, cx);
                            }
                            workspace.file_history.error = Some(message);
                        } else {
                            workspace.file_history.error = None;
                        }
                    })
                });
            }
        })
        .detach();
    }
}

impl Schedule {
    /// Failed groups stay pending. No second sample runs during publication.
    fn acknowledge(&mut self, records: Vec<(u64, HistorySource)>) {
        for (id, source) in records {
            if let Some(buffer) = self.buffers.get_mut(&id) {
                if source == HistorySource::Protection {
                    buffer.protected = Some((buffer.seen, buffer.revision));
                } else {
                    buffer.pending_since = None;
                    buffer.protected = None;
                }
            }
        }
    }

    /// Collect loaded named drafts using the same fixed-project or per-file scope as document saves.
    fn collect(
        &mut self,
        projects: &crate::grid::workspace::projects::WorkspaceTabs,
        store: &HistoryStore,
        now: Instant,
    ) -> Batch {
        let mut groups = Vec::new();
        let mut records = Vec::new();
        for project in projects.ordered() {
            for (id, buffer) in project.session_buffer_entries() {
                if !buffer.supports_shared_view() || !project.session_buffer_loaded(id) {
                    continue;
                }
                let document = &buffer.vim.doc;
                let Some(path) = &document.path else { continue };
                let saved = document.save_generation();
                let state = self.buffers.entry(id).or_insert_with(|| Tracked {
                    revision: document.revision,
                    save_generation: saved,
                    path: path.clone(),
                    seen: now,
                    edited: now,
                    pending_since: document.modified().then_some(now),
                    protected: None,
                });
                state.seen = now;
                if state.revision != document.revision
                    || state.save_generation != saved
                    || state.path != *path
                {
                    if state.save_generation != saved || state.path != *path {
                        state.pending_since = None;
                        state.protected = None;
                        state.save_generation = saved;
                        state.path.clone_from(path);
                    }
                    state.revision = document.revision;
                    state.edited = now;
                    state.pending_since = document
                        .modified()
                        .then_some(state.pending_since.unwrap_or(now));
                }
                let Some(start) = state.pending_since else {
                    state.protected = None;
                    continue;
                };
                let source = if now.duration_since(state.edited) >= IDLE
                    || now.duration_since(start) >= MAX_EDIT
                {
                    HistorySource::Checkpoint
                } else if now.duration_since(state.protected.map_or(start, |p| p.0)) >= MAX_INTERVAL
                    && state
                        .protected
                        .is_none_or(|(_, revision)| revision != state.revision)
                {
                    HistorySource::Protection
                } else {
                    continue;
                };
                if store.is_storage_path(path) {
                    state.pending_since = None;
                    continue;
                }
                let scope = if project.manager.is_some() {
                    project.root.clone()
                } else {
                    path.parent().unwrap_or(&project.root).to_owned()
                };
                groups.push(ChangeSetInput {
                    scope,
                    source,
                    label: None,
                    timestamp_ms: Some(
                        SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as u64,
                    ),
                    changes: vec![ChangeInput::snapshot(path, document.file_bytes())],
                });
                records.push(id);
            }
        }
        self.buffers.retain(|_, state| state.seen == now);
        Batch { groups, records }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn draft_checkpoints_wait_for_idle_and_bound_continuous_edits() -> anyhow::Result<()> {
        use crate::grid::workspace::projects::WorkspaceTabs;
        use nanobug::vim::Action;
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("draft.txt");
        std::fs::write(&path, b"0")?;
        let store = HistoryStore::open(temp.path().join("history"))?;
        let mut projects = WorkspaceTabs::new(Vec::new());
        let tab = projects.add_file(&path)?;
        projects.select(tab);
        let start = std::time::Instant::now();
        let mut schedule = Schedule::default();
        let mut sample = |seconds, edit: Option<&str>| {
            if let Some(text) = edit {
                projects.active_mut().editor.edit(|vim, _| {
                    vim.doc.replace(0..1, text, true);
                    Action::None
                });
            }
            let batch = schedule.collect(&projects, &store, start + Duration::from_secs(seconds));
            let count = batch.groups.len();
            let result = batch.publish(&store, false);
            assert!(result.error.is_none());
            schedule.acknowledge(result.records);
            count
        };
        assert_eq!(sample(0, Some("1")), 0);
        assert_eq!(sample(10, Some("2")), 0);
        assert_eq!(sample(24, None), 0);
        assert_eq!(sample(25, None), 1);
        assert_eq!(sample(40, None), 0);
        assert_eq!(sample(50, Some("3")), 0);
        assert_eq!(sample(60, Some("4")), 0);
        assert_eq!(sample(70, Some("5")), 0);
        assert_eq!(sample(79, Some("6")), 0);
        assert_eq!(sample(80, Some("7")), 1);
        assert_eq!(sample(94, None), 0);
        assert_eq!(
            sample(95, None),
            1,
            "idle must finalize the protected bytes"
        );
        assert_eq!(sample(96, None), 0);
        let entries = store.list_file(temp.path(), &path)?;
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].source, HistorySource::Checkpoint);
        assert_ne!(entries[1].source, HistorySource::Checkpoint);
        assert_eq!(store.read(&entries[0])?, b"7");
        assert_eq!(store.read(&entries[1])?, b"7");
        assert_eq!(store.read_before(&entries[0])?.unwrap(), b"2");
        assert_eq!(store.read(&entries[2])?, b"2");
        Ok(())
    }

    #[test]
    fn continuous_edits_finalize_after_five_minutes_and_retry_failed_samples() -> anyhow::Result<()>
    {
        use crate::grid::workspace::projects::WorkspaceTabs;
        use nanobug::vim::Action;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("continuous.rs");
        let root = dir.path().join("history");
        std::fs::write(&path, "0")?;
        let store = HistoryStore::open(&root)?;
        let mut projects = WorkspaceTabs::new(Vec::new());
        let tab = projects.add_file(&path)?;
        projects.select(tab);
        let start = Instant::now();
        let mut schedule = Schedule::default();
        let mut tick = |sec: u64, edit: bool| {
            if edit {
                projects.active_mut().editor.edit(|vim, _| {
                    vim.doc
                        .replace(0..vim.doc.text.len(), &format!("edit {sec}"), true);
                    Action::None
                });
            }
            let result = schedule
                .collect(&projects, &store, start + Duration::from_secs(sec))
                .publish(&store, false);
            schedule.acknowledge(result.records);
            result.error
        };
        for sec in (0..=290).step_by(10) {
            assert!(tick(sec, true).is_none());
        }
        assert!(tick(299, true).is_none());
        let list = store.list_file(dir.path(), &path)?;
        assert_eq!(list.len(), 9);
        assert!(list.iter().all(|e| e.source == HistorySource::Protection));
        assert!(tick(300, true).is_none());
        let last = &store.list_file(dir.path(), &path)?[0];
        assert_eq!(last.source, HistorySource::Checkpoint);
        assert_eq!(store.read(last)?, b"edit 300");
        assert!(tick(301, true).is_none());
        let exclusive = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(root.join("history.lock"))?;
        assert!(tick(316, false).is_some());
        drop(exclusive);
        assert!(tick(317, false).is_none());
        assert!(tick(360, false).is_none());
        let reopened = HistoryStore::open(&root)?;
        let list = reopened.list_file(dir.path(), &path)?;
        assert_eq!(list.len(), 11);
        assert_eq!(reopened.read(&list[0])?, b"edit 301");
        assert_eq!(reopened.read_before(&list[0])?.unwrap(), b"edit 300");
        Ok(())
    }

    /// Hidden standalone buffers in other directories retain the same scope as their save hooks.
    #[test]
    fn standalone_checkpoints_keep_each_buffers_directory_scope() -> anyhow::Result<()> {
        use crate::grid::workspace::projects::WorkspaceTabs;
        use nanobug::{document::Document, vim::Action};
        let fixture = tempfile::tempdir()?;
        let first_dir = fixture.path().join("first");
        let second_dir = fixture.path().join("second");
        std::fs::create_dir_all(&first_dir)?;
        std::fs::create_dir_all(&second_dir)?;
        let first = first_dir.join("one.txt");
        let second = second_dir.join("two.txt");
        std::fs::write(&first, b"one")?;
        std::fs::write(&second, b"two")?;
        let mut projects = WorkspaceTabs::new(Vec::new());
        let tab = projects.add_file(&first)?;
        projects.select(tab);
        let editor = &mut projects.active_mut().editor;
        editor.edit(|vim, _| {
            vim.doc.replace(0..3, "first draft", true);
            Action::None
        });
        let index = editor.retain_document(Document::open(&second)?);
        editor.edit_buffer(index, |vim, _| {
            vim.doc.replace(0..3, "second draft", true);
            Action::None
        });
        let store = HistoryStore::open(fixture.path().join("history"))?;
        let mut schedule = Schedule::default();
        let start = Instant::now();
        assert!(schedule.collect(&projects, &store, start).groups.is_empty());
        let batch = schedule.collect(&projects, &store, start + IDLE);
        assert_eq!(batch.groups.len(), 2);
        // Capture only the collected checkpoint groups; disk observation is independently tested.
        for group in batch.groups {
            store.commit(group)?;
        }
        assert_eq!(
            store.read(&store.list_file(&first_dir, &first)?[0])?,
            b"first draft"
        );
        assert_eq!(
            store.read(&store.list_file(&second_dir, &second)?[0])?,
            b"second draft"
        );
        assert!(store.list_file(&first_dir, &second)?.is_empty());
        Ok(())
    }

    #[test]
    fn saving_between_polls_resets_only_that_files_deadline() -> anyhow::Result<()> {
        use crate::grid::workspace::projects::WorkspaceTabs;
        use nanobug::{document::Document, vim::Action};
        let temp = tempfile::tempdir()?;
        let first = temp.path().join("one.txt");
        let second = temp.path().join("two.txt");
        std::fs::write(&first, "a")?;
        std::fs::write(&second, "b")?;
        let store = Arc::new(HistoryStore::open(temp.path().join("history"))?);
        let mut projects = WorkspaceTabs::new(Vec::new());
        let tab = projects.add_file(&first)?;
        projects.select(tab);
        let editor = &mut projects.active_mut().editor;
        editor.edit(|vim, _| {
            vim.doc.attach_standalone_history(store.clone());
            vim.doc.replace(0..1, "1", true);
            Action::None
        });
        let index = editor.retain_document(Document::open(&second)?);
        editor.edit_buffer(index, |vim, _| {
            vim.doc.replace(0..1, "2", true);
            Action::None
        });
        let start = Instant::now();
        let mut schedule = Schedule::default();
        assert!(schedule.collect(&projects, &store, start).groups.is_empty());
        projects.active_mut().editor.edit(|vim, _| {
            vim.doc.save(None).unwrap();
            vim.doc.replace(0..1, "3", true);
            Action::None
        });
        let saved = store.list_file(temp.path(), &first)?;
        assert_eq!(saved[0].source, HistorySource::Saved);
        assert_eq!(store.read(&saved[0])?, b"1");
        let batch = schedule.collect(&projects, &store, start + Duration::from_secs(15));
        let result = batch.publish(&store, false);
        assert!(result.error.is_none());
        schedule.acknowledge(result.records);
        assert_eq!(store.list_file(temp.path(), &first)?, saved);
        assert_eq!(
            store.read(&store.list_file(temp.path(), &second)?[0])?,
            b"2"
        );
        projects.active_mut().editor.edit(|vim, _| {
            vim.doc.replace(0..1, "4", true);
            Action::None
        });
        assert!(
            schedule
                .collect(&projects, &store, start + Duration::from_secs(30))
                .groups
                .is_empty()
        );
        let batch = schedule.collect(&projects, &store, start + Duration::from_secs(45));
        let result = batch.publish(&store, false);
        assert!(result.error.is_none());
        assert_eq!(store.read(&store.list_file(temp.path(), &first)?[0])?, b"4");
        Ok(())
    }

    /// A sharing violation from one observed file cannot block a different buffer's checkpoint.
    #[test]
    fn locked_external_file_does_not_block_draft_checkpoint() -> anyhow::Result<()> {
        let fixture = tempfile::tempdir()?;
        let scope = fixture.path().join("project");
        std::fs::create_dir(&scope)?;
        let path = scope.join("locked.txt");
        let draft = scope.join("draft.txt");
        std::fs::write(&path, b"locked disk")?;
        std::fs::write(&draft, b"saved")?;
        let store = HistoryStore::open(fixture.path().join("history"))?;
        store.capture(&scope, &path, b"locked disk", HistorySource::Baseline, None)?;
        store.capture(&scope, &draft, b"saved", HistorySource::Baseline, None)?;
        let _exclusive = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)?;
        let result = Batch {
            groups: vec![ChangeSetInput {
                scope: scope.clone(),
                source: HistorySource::Checkpoint,
                label: None,
                timestamp_ms: None,
                changes: vec![ChangeInput::snapshot(&draft, b"unsaved draft".to_vec())],
            }],
            records: vec![7],
        }
        .publish(&store, true);
        assert!(result.error.is_none());
        assert!(
            nanobug::file_history::HistoryObserver
                .observe(&store, std::slice::from_ref(&scope))
                .is_err()
        );
        assert!(result.records.contains(&(7, HistorySource::Checkpoint)));
        let entries = store.list_file(&scope, &draft)?;
        assert_eq!(entries[0].source, HistorySource::Checkpoint);
        assert_eq!(store.read(&entries[0])?, b"unsaved draft");
        Ok(())
    }
}
