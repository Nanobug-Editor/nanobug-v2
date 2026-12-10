//! Sample immutable loaded-buffer checkpoints without doing compression on the foreground thread.

use super::*;
use gpui::{Context, Window};
use nanobug::file_history::{ChangeInput, ChangeSetInput, HistorySource};
use std::{
    collections::BTreeMap,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// One background publication and the revisions acknowledged only after it succeeds.
struct Batch {
    /// One atomic checkpoint group for each project containing modified buffers.
    groups: Vec<ChangeSetInput>,
    /// Sampled revisions, retained even if the live document changes during publication.
    records: HashMap<u64, (u64, u64, Option<PathBuf>)>,
}

/// Successful draft acknowledgements are independent from external-observation warnings.
struct Publication {
    /// Revisions whose checkpoint groups were all committed successfully.
    records: HashMap<u64, (u64, u64, Option<PathBuf>)>,
    /// Combined storage or observation errors, shown once through the passive notice channel.
    error: Option<String>,
}

impl Batch {
    /// Publish draft checkpoints and maintain retention; disk observation has its own subscriber.
    fn publish(self, store: &HistoryStore) -> Publication {
        let mut errors = Vec::new();
        let mut checkpoints_saved = true;
        for group in self.groups {
            if let Err(error) = store.commit(group) {
                checkpoints_saved = false;
                errors.push(format!("{error:#}"));
            }
        }
        if let Err(error) = store.prune() {
            errors.push(format!("{error:#}"));
        }
        Publication {
            records: if checkpoints_saved {
                self.records
            } else {
                HashMap::new()
            },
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
            loop {
                executor.timer(Duration::from_secs(30)).await;
                let Ok(Ok(batch)) = cx
                    .update(|_, cx| view.update(cx, |workspace, _| workspace.file_history_batch()))
                else {
                    break;
                };
                let store = store.clone();
                let publication = executor.spawn(async move { batch.publish(&store) }).await;
                let _ = cx.update(|window, cx| {
                    view.update(cx, |workspace, cx| {
                        workspace.file_history.recorded.extend(publication.records);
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

    /// Freeze modified shared buffers, including hidden buffers, before background I/O.
    /// A failed write leaves the previous acknowledgement intact, so the next tick retries it.
    fn file_history_batch(&self) -> Batch {
        Batch::collect(
            &self.projects,
            self.file_history.store.as_deref(),
            &self.file_history.recorded,
        )
    }
}

impl Batch {
    /// Collect loaded named drafts using the same fixed-project or per-file scope as document saves.
    fn collect(
        projects: &crate::grid::workspace::projects::WorkspaceTabs,
        store: Option<&HistoryStore>,
        recorded: &HashMap<u64, (u64, u64, Option<PathBuf>)>,
    ) -> Self {
        let mut groups = BTreeMap::<PathBuf, Vec<ChangeInput>>::new();
        let mut records = HashMap::new();
        for project in projects.ordered() {
            for (id, buffer) in project.session_buffer_entries() {
                if !buffer.supports_shared_view() || !project.session_buffer_loaded(id) {
                    continue;
                }
                let document = &buffer.vim.doc;
                let Some(path) = &document.path else { continue };
                if store.is_some_and(|store| store.is_storage_path(path)) {
                    continue;
                }
                let scope = if project.manager.is_some() {
                    project.root.clone()
                } else {
                    path.parent().unwrap_or(&project.root).to_owned()
                };
                let record = (
                    document.revision,
                    document.save_generation(),
                    Some(path.clone()),
                );
                if recorded.get(&id) == Some(&record) {
                    continue;
                }
                if document.modified() {
                    groups
                        .entry(scope)
                        .or_default()
                        .push(ChangeInput::snapshot(path, document.file_bytes()));
                }
                records.insert(id, record);
            }
        }
        let timestamp_ms = Some(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
                .min(u128::from(u64::MAX)) as u64,
        );
        let groups = groups
            .into_iter()
            .map(|(scope, changes)| ChangeSetInput {
                scope,
                source: HistorySource::Checkpoint,
                label: None,
                timestamp_ms,
                changes,
            })
            .collect();
        Batch {
            groups,
            records,
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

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
        let batch = Batch::collect(&projects, Some(&store), &HashMap::new());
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
            records: HashMap::from([(7, (1, 0, Some(draft.clone())))]),
        }
        .publish(&store);
        assert!(result.error.is_none());
        assert!(nanobug::file_history::HistoryObserver.observe(&store, &[scope.clone()]).is_err());
        assert!(result.records.contains_key(&7));
        let entries = store.list_file(&scope, &draft)?;
        assert_eq!(entries[0].source, HistorySource::Checkpoint);
        assert_eq!(store.read(&entries[0])?, b"unsaved draft");
        Ok(())
    }
}
