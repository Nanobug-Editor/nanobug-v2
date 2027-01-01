//! Host-owned preview and execution of a plugin's project file operations.

use super::{
    Workspace,
    edits::PlanOwner,
    rows::{Row, Target, row},
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use nanobug::commands::{Execution, Failure, Invocation};
use nanobug::filesystem::{HistoryOperation, OperationHistory, PathChange, move_exclusive};
use nanobug::plugins::{
    file_operations::{
        DestinationCheck, FileContents, FileOperationIntent, FileOperationJournal, FileStamp,
        FileStepState, stamp,
    },
    project_path,
    session::Action,
};
use nanobug_plugin_sdk::FileOperation;
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub(super) struct Plan {
    owner: PlanOwner,
    root: PathBuf,
    entries: Vec<Entry>,
}

struct Entry {
    operation: FileOperation,
    sources: Vec<Observed>,
    label: String,
}

struct Observed {
    supplied: String,
    path: PathBuf,
    stamp: Option<FileStamp>,
}

impl Entry {
    fn intent(&self) -> FileOperationIntent {
        let check = match &self.operation {
            FileOperation::SetContents { path, contents, .. } => {
                contents.as_ref().map(|bytes| DestinationCheck {
                    target: path.clone(),
                    absent_source: None,
                    contents: FileContents::from_bytes(bytes),
                })
            }
            FileOperation::Create { path, text } => Some(DestinationCheck {
                target: path.clone(),
                absent_source: None,
                contents: FileContents::from_bytes(text.as_bytes()),
            }),
            FileOperation::Move { from, to } => Some(DestinationCheck {
                target: to.clone(),
                absent_source: Some(from.clone()),
                contents: self.sources[0]
                    .stamp
                    .expect("validated move source")
                    .contents,
            }),
            FileOperation::Remove { .. } => None,
        };
        FileOperationIntent {
            label: self.label.clone(),
            check,
        }
    }

    fn verify(&self, root: &Path) -> Result<()> {
        for source in &self.sources {
            ensure!(
                project_path(root, &source.supplied)? == source.path
                    && stamp(&source.path)? == source.stamp,
                "File changed after preview"
            );
        }
        Ok(())
    }

    fn apply(&self, root: &Path) -> Result<PathChange> {
        let from = &self.sources[0].path;
        match &self.operation {
            FileOperation::SetContents {
                contents,
                expected_sha256,
                executable,
                ..
            } => {
                if let Some(bytes) = contents {
                    let mut file = tempfile::NamedTempFile::new_in(
                        from.parent().context("Invalid file destination")?,
                    )?;
                    file.write_all(bytes)?;
                    file.as_file().sync_all()?;
                    self.verify(root)?;
                    if expected_sha256.is_some() {
                        file.persist(from)?;
                    } else {
                        file.persist_noclobber(from)?;
                    }
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        fs::set_permissions(
                            from,
                            fs::Permissions::from_mode(if *executable { 0o755 } else { 0o644 }),
                        )?;
                    }
                    #[cfg(not(unix))]
                    let _ = executable;
                } else {
                    trash::delete(from)?;
                }
                Ok(PathChange {
                    from: from.clone(),
                    to: contents.as_ref().map(|_| from.clone()),
                })
            }
            FileOperation::Create { text, .. } => {
                let mut file = tempfile::NamedTempFile::new_in(
                    from.parent().context("Invalid file destination")?,
                )?;
                file.write_all(text.as_bytes())?;
                file.as_file().sync_all()?;
                ensure!(
                    project_path(root, &self.sources[0].supplied)? == *from,
                    "File destination changed"
                );
                file.persist_noclobber(from)?;
                Ok(PathChange {
                    from: from.clone(),
                    to: None,
                })
            }
            FileOperation::Remove { .. } => {
                trash::delete(from)?;
                Ok(PathChange {
                    from: from.clone(),
                    to: None,
                })
            }
            FileOperation::Move { .. } => {
                let to = &self.sources[1].path;
                move_exclusive(from, to)?;
                Ok(PathChange {
                    from: from.clone(),
                    to: Some(to.clone()),
                })
            }
        }
    }
}

impl Plan {
    fn prepare(owner: PlanOwner, root: PathBuf, operations: Vec<FileOperation>) -> Result<Self> {
        ensure!(
            !operations.is_empty() && operations.len() <= 32,
            "Plugin file plan must contain one to 32 operations"
        );
        let mut seen = BTreeSet::new();
        let mut entries = Vec::new();
        for operation in operations {
            let (paths, label) = match &operation {
                FileOperation::SetContents {
                    path,
                    expected_sha256,
                    contents,
                    ..
                } => {
                    ensure!(
                        contents
                            .as_ref()
                            .is_none_or(|bytes| bytes.len() <= 1024 * 1024),
                        "File snapshot exceeds 1 MiB"
                    );
                    ensure!(
                        expected_sha256.as_ref().is_none_or(|hash| hash.len() == 64
                            && hash.bytes().all(|byte| byte.is_ascii_hexdigit())),
                        "Invalid expected checksum"
                    );
                    ensure!(
                        contents.is_some() || expected_sha256.is_some(),
                        "Cannot remove an absent file"
                    );
                    (
                        vec![(path.as_str(), expected_sha256.is_some())],
                        format!(
                            "{} {path}",
                            if contents.is_none() {
                                nanobug::i18n::text("plugin_feedback.file_trash")
                            } else if expected_sha256.is_some() {
                                nanobug::i18n::text("plugin_feedback.file_replace_snapshot")
                            } else {
                                nanobug::i18n::text("plugin_feedback.file_create_snapshot")
                            }
                        ),
                    )
                }
                FileOperation::Create { path, text } => {
                    ensure!(
                        text.len() <= 256 * 1024 && !text.contains('\0'),
                        "Invalid new file content"
                    );
                    (
                        vec![(path.as_str(), false)],
                        nanobug::i18n::format("plugin_feedback.file_create", &[("path", &(path))]),
                    )
                }
                FileOperation::Remove { path } => (
                    vec![(path.as_str(), true)],
                    nanobug::i18n::format("plugin_feedback.file_remove", &[("path", &(path))]),
                ),
                FileOperation::Move { from, to } => (
                    vec![(from.as_str(), true), (to.as_str(), false)],
                    nanobug::i18n::format(
                        "plugin_feedback.file_move",
                        &[("from", &(from)), ("to", &(to))],
                    ),
                ),
            };
            let mut sources = Vec::new();
            for (input, exists) in paths {
                let supplied = Path::new(input);
                ensure!(
                    supplied
                        .components()
                        .all(|part| matches!(part, std::path::Component::Normal(_)))
                        && !input.is_empty()
                        && !input.contains(':')
                        && !input.chars().any(char::is_control),
                    "File operations use project-relative paths"
                );
                if let Ok(metadata) = fs::symlink_metadata(root.join(supplied)) {
                    ensure!(
                        !metadata.file_type().is_symlink(),
                        "File operations require a regular path"
                    );
                }
                let path = project_path(&root, input)?;
                let relative = path.strip_prefix(&root)?;
                ensure!(
                    relative
                        .components()
                        .next()
                        .is_some_and(|item| !item.as_os_str().eq_ignore_ascii_case(".nb")),
                    "Use Apply to change project editor configuration"
                );
                let unique = if cfg!(windows) {
                    path.to_string_lossy().to_lowercase()
                } else {
                    path.to_string_lossy().into_owned()
                };
                ensure!(seen.insert(unique), "A file appears twice in the same plan");
                let stamp = stamp(&path)?;
                if let FileOperation::SetContents {
                    expected_sha256, ..
                } = &operation
                {
                    ensure!(
                        stamp.map(|stamp| stamp.contents.sha256()) == *expected_sha256,
                        "File changed since comparison; reopen it before applying"
                    );
                }
                ensure!(
                    stamp.is_some() == exists,
                    "File operation would overwrite a file or has a missing source"
                );
                ensure!(
                    path.parent().is_some_and(Path::is_dir),
                    "Destination parent does not exist"
                );
                sources.push(Observed {
                    supplied: input.to_owned(),
                    path,
                    stamp,
                });
            }
            entries.push(Entry {
                operation,
                sources,
                label,
            });
        }
        Ok(Self {
            owner,
            root,
            entries,
        })
    }

    pub(super) fn rows(&self) -> Vec<Row> {
        let mut rows = vec![row(
            nanobug::i18n::text("plugin_feedback.files_confirm"),
            nanobug::i18n::text("plugin_feedback.files_confirm_description"),
            Target::ApplyFiles,
        )];
        rows.extend(
            self.entries
                .iter()
                .map(|entry| row(&entry.label, &entry.label, Target::None)),
        );
        rows
    }

    /// Execute the approved plan in `profile`, optionally protecting files with durable `history`.
    fn execute(
        self,
        profile: &Path,
        history: Option<&OperationHistory>,
    ) -> (Vec<PathChange>, Vec<String>, bool) {
        let history = match history
            .map(|history| {
                let operations = self
                    .entries
                    .iter()
                    .map(|entry| match &entry.operation {
                        FileOperation::SetContents { contents, .. } => {
                            if contents.is_some() {
                                HistoryOperation::Create(entry.sources[0].path.clone())
                            } else {
                                HistoryOperation::Delete(entry.sources[0].path.clone())
                            }
                        }
                        FileOperation::Create { .. } => {
                            HistoryOperation::Create(entry.sources[0].path.clone())
                        }
                        FileOperation::Remove { .. } => {
                            HistoryOperation::Delete(entry.sources[0].path.clone())
                        }
                        FileOperation::Move { .. } => HistoryOperation::Move {
                            from: entry.sources[0].path.clone(),
                            to: entry.sources[1].path.clone(),
                        },
                    })
                    .collect::<Vec<_>>();
                history.prepare(
                    &operations,
                    nanobug::i18n::text("plugin_manager.file_operations"),
                )
            })
            .transpose()
        {
            Ok(history) => history,
            Err(error) => {
                return (
                    Vec::new(),
                    vec![nanobug::i18n::format(
                        "plugin_feedback.file_not_run_error",
                        &[("error", &(format!("{error:#}")))],
                    )],
                    false,
                );
            }
        };
        let intents = self.entries.iter().map(Entry::intent).collect();
        let mut journal = match FileOperationJournal::start(
            profile,
            &self.owner.key.namespace,
            &self.root,
            intents,
        ) {
            Ok(journal) => journal,
            Err(error) => {
                let mut report = vec![nanobug::i18n::format(
                    "plugin_feedback.file_record_failed",
                    &[("error", &(format!("{error:#}")))],
                )];
                report.extend(self.entries.iter().map(|entry| {
                    nanobug::i18n::format(
                        "plugin_feedback.file_not_run",
                        &[("label", &(entry.label))],
                    )
                }));
                return (Vec::new(), report, false);
            }
        };
        let mut changes = Vec::new();
        let mut successful = Vec::new();
        let mut report = Vec::new();
        let mut failed = false;
        for (index, entry) in self.entries.into_iter().enumerate() {
            if failed {
                report.push(nanobug::i18n::format(
                    "plugin_feedback.file_not_run",
                    &[("label", &(entry.label))],
                ));
                continue;
            }
            if let Err(error) = journal.record(index, FileStepState::Pending) {
                failed = true;
                report.push(nanobug::i18n::format(
                    "plugin_feedback.file_not_run_pending",
                    &[
                        ("label", &(entry.label)),
                        ("error", &(format!("{error:#}"))),
                    ],
                ));
                continue;
            }
            let mut attempted = false;
            match entry.verify(&self.root).and_then(|()| {
                if matches!(
                    entry.operation,
                    FileOperation::SetContents {
                        expected_sha256: Some(_),
                        ..
                    }
                ) {
                    // Text also enters local history. Binary originals retain exact recovery bytes.
                    let bytes = fs::read(&entry.sources[0].path)?;
                    let backup = profile.join("file-operation-backups");
                    fs::create_dir_all(&backup)?;
                    let destination = backup.join(FileContents::from_bytes(&bytes).sha256());
                    if !destination.exists() {
                        let mut temporary = tempfile::NamedTempFile::new_in(&backup)?;
                        temporary.write_all(&bytes)?;
                        temporary.as_file().sync_all()?;
                        match temporary.persist_noclobber(&destination) {
                            Ok(_) => {}
                            Err(error) if destination.exists() => {
                                drop(error);
                            }
                            Err(error) => return Err(error.into()),
                        }
                    }
                    ensure!(
                        fs::read(&destination)? == bytes,
                        "Original backup failed verification"
                    );
                    entry.verify(&self.root)?;
                }
                attempted = true;
                entry.apply(&self.root)
            }) {
                Ok(change) => {
                    changes.push(change);
                    successful.push(index);
                    match journal.record(index, FileStepState::Done) {
                        Ok(()) => report.push(nanobug::i18n::format(
                            "plugin_feedback.file_done",
                            &[("label", &(entry.label))],
                        )),
                        Err(error) => {
                            failed = true;
                            report.push(nanobug::i18n::format(
                                "plugin_feedback.file_outcome_failed",
                                &[
                                    ("label", &(entry.label)),
                                    ("error", &(format!("{error:#}"))),
                                ],
                            ));
                        }
                    }
                }
                Err(error) => {
                    failed = true;
                    let status = if (!attempted || entry.verify(&self.root).is_ok())
                        && journal.record(index, FileStepState::Failed).is_ok()
                    {
                        nanobug::i18n::text("plugin_feedback.file_failed")
                    } else {
                        nanobug::i18n::text("plugin_feedback.file_pending")
                    };
                    report.push(format!("{status} · {} · {error:#}", entry.label));
                }
            }
        }
        if let Some(history) = history
            && let Err(error) = history.finish(&successful)
        {
            report.push(nanobug::i18n::format(
                "plugin_feedback.file_history_warning",
                &[("error", &(format!("{error:#}")))],
            ));
        }
        (changes, report, !failed)
    }
}

impl Workspace {
    pub(super) fn preview_file_operations(
        &mut self,
        owner: PlanOwner,
        request: u64,
        operations: Vec<FileOperation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scope = owner.key.instance.project;
        let recipient = self.plugin_manager_recipient();
        let Some(root) = self
            .projects
            .ordered()
            .find(|project| project.plugin_scope == scope)
            .map(|project| project.root.clone())
        else {
            return;
        };
        let job = cx
            .background_executor()
            .spawn(async move { Plan::prepare(owner, root.canonicalize()?, operations) });
        cx.spawn_in(window, async move |workspace, cx| {
            let result = job.await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    if workspace.plugins.request_id != request
                        || workspace.plugins.active != Some(scope)
                    {
                        return;
                    }
                    let warning = match result {
                        Ok(plan) if plan.owner.current(&workspace.plugins.view) => {
                            workspace.plugins.file_plan = Some(plan);
                            workspace.plugins.file_report.clear();
                            workspace.plugins.open = true;
                            workspace.plugins.manager.selection = 0;
                            workspace.plugins.manager.offset = 0;
                            None
                        }
                        Ok(_) => Some(nanobug::i18n::text("plugin_feedback.files_changed").into()),
                        Err(error) => Some(format!("{error:#}")),
                    };
                    if let Some(message) = warning
                        && workspace.plugin_manager_recipient() == recipient
                    {
                        let level = crate::grid::render::MessageLevel::Warning;
                        if recipient.is_some() {
                            workspace.plugin_manager_notice(level, message, window, cx);
                        } else if !workspace.plugins.open {
                            workspace.show_notice(level, message, window, cx);
                        }
                    }
                    workspace.plugin_refresh(window, cx);
                })
            });
        })
        .detach();
    }

    fn file_plan_clean(&self, plan: &Plan) -> bool {
        let dirty = self.projects.dirty_paths().collect::<BTreeSet<_>>();
        !plan
            .entries
            .iter()
            .flat_map(|entry| &entry.sources)
            .any(|source| dirty.contains(&source.path))
    }

    pub(super) fn apply_plugin_files(
        &mut self,
        req: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let Some(plan) = self.plugins.file_plan.take() else {
            return Execution::failure(Failure::unavailable("no_file_plan"));
        };
        let scope = Some(plan.owner.key.instance.project);
        if self.plugins.active != scope || !plan.owner.current(&self.plugins.view) {
            return Execution::failure(self.plugin_manager_failure(
                req,
                Failure::unavailable("stale_plugin_plan"),
                nanobug::i18n::text("plugin_feedback.files_changed_other").into(),
                window,
                cx,
            ));
        }
        let Some(profile) = self.plugins.view.operation_root.clone() else {
            self.plugins.file_plan = Some(plan);
            return Execution::failure(self.plugin_manager_failure(
                req,
                Failure::unavailable("file_history_unavailable"),
                nanobug::i18n::text("plugin_feedback.files_history_unavailable").into(),
                window,
                cx,
            ));
        };
        if !self.file_plan_clean(&plan) {
            self.plugins.file_plan = Some(plan);
            return Execution::failure(self.plugin_manager_failure(
                req,
                Failure::unavailable("dirty_file"),
                nanobug::i18n::text("plugin_feedback.files_save_buffers").into(),
                window,
                cx,
            ));
        }
        let (lease, ended) = async_channel::bounded(1);
        let (reply, response) = async_channel::bounded(1);
        if !self.plugins.send(Action::BeginFileWrite {
            owner: plan.owner.key.clone(),
            digest: plan.owner.digest.clone(),
            generation: plan.owner.generation,
            ended,
            reply,
        }) {
            self.plugins.file_plan = Some(plan);
            return Execution::failure(Failure::unavailable("plugin_busy"));
        }
        self.plugins.file_busy = true;
        let (task, done) = req.pending();
        let history = self
            .file_history
            .store
            .as_ref()
            .map(|store| OperationHistory::new(store.clone(), plan.root.clone()));
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |workspace, cx| {
            let permitted = response.recv().await.unwrap_or_else(|_| {
                Err(nanobug::i18n::text("plugin_feedback.files_manager_stopped").into())
            });
            // A file can become dirty while the session is acquiring our write lease.
            // That lease keeps the release alive through the last journal entry.
            let ready = workspace
                .read_with(cx, |ws, _| {
                    !done.is_cancelled()
                        && ws.plugins.active == scope
                        && plan.owner.current(&ws.plugins.view)
                        && ws.file_plan_clean(&plan)
                })
                .unwrap_or(false);
            let (changes, report, success) = match permitted {
                Ok(()) if ready => {
                    background
                        .spawn(async move {
                            let outcome = plan.execute(&profile, history.as_ref());
                            drop(lease);
                            outcome
                        })
                        .await
                }
                Ok(()) => (
                    Vec::new(),
                    vec![nanobug::i18n::text("plugin_feedback.files_changed").into()],
                    false,
                ),
                Err(error) => (Vec::new(), vec![error], false),
            };
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.plugins.file_busy = false;
                    workspace.projects.apply_path_changes(&changes);
                    for manager in workspace
                        .projects
                        .iter_mut()
                        .filter_map(|project| project.manager.as_mut())
                    {
                        let _ = manager.refresh();
                    }
                    workspace.plugins.file_report = report;
                    workspace.plugins.manager.selection = 0;
                    workspace.plugins.manager.offset = 0;
                    workspace.sync(window, cx);
                    done.finish(if success {
                        Ok(())
                    } else {
                        Err(Failure::failed("file_plan_failed"))
                    });
                    if let Some(target) = workspace.plugins.file_close.take() {
                        workspace.request_close(target, window, cx);
                    }
                })
            });
        })
        .detach();
        task
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug::{i18n, plugins::session::Key};
    use nanobug_plugin_sdk::Instance;

    #[test]
    fn fixed_binary_file_plan_preserves_original_and_refuses_stale_bytes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().canonicalize()?;
        let profile = tempfile::tempdir()?;
        let old = b"\0original\xff";
        fs::write(root.join("picture.bin"), old)?;
        let hash = FileContents::from_bytes(old).sha256();
        let operation = FileOperation::SetContents {
            path: "picture.bin".into(),
            expected_sha256: Some(hash.clone()),
            contents: Some(b"\0replacement\xfe".to_vec()),
            executable: false,
        };
        let plan = Plan::prepare(owner(), root.clone(), vec![operation.clone()])?;
        fs::write(root.join("picture.bin"), b"external")?;
        let (changes, _, _) = plan.execute(profile.path(), None);
        assert!(changes.is_empty());
        assert_eq!(fs::read(root.join("picture.bin"))?, b"external");
        assert!(Plan::prepare(owner(), root.clone(), vec![operation.clone()]).is_err());
        fs::write(root.join("picture.bin"), old)?;
        let plan = Plan::prepare(owner(), root.clone(), vec![operation])?;
        let (changes, report, _) = plan.execute(profile.path(), None);
        assert_eq!(changes.len(), 1, "{report:?}");
        assert_eq!(fs::read(root.join("picture.bin"))?, b"\0replacement\xfe");
        assert_eq!(
            fs::read(profile.path().join("file-operation-backups").join(hash))?,
            old
        );
        let create = FileOperation::SetContents {
            path: "absent.bin".into(),
            expected_sha256: None,
            contents: Some(old.to_vec()),
            executable: false,
        };
        let plan = Plan::prepare(owner(), root.clone(), vec![create])?;
        fs::write(root.join("absent.bin"), b"collision")?;
        assert!(plan.execute(profile.path(), None).0.is_empty());
        assert_eq!(fs::read(root.join("absent.bin"))?, b"collision");
        Ok(())
    }

    /// One approved plugin batch becomes one grouped history event after its exact effects succeed.
    #[test]
    fn plugin_file_batch_records_shared_change_set_and_move_lineage() -> Result<()> {
        use nanobug::file_history::{ChangeKind, HistoryStore};
        use std::sync::Arc;
        let project = tempfile::tempdir()?;
        let root = project.path().canonicalize()?;
        let store = Arc::new(HistoryStore::open(root.join("history"))?);
        fs::write(root.join("old.txt"), b"old\r\n")?;
        let plan = Plan::prepare(
            owner(),
            root.clone(),
            vec![
                FileOperation::Move {
                    from: "old.txt".into(),
                    to: "new.txt".into(),
                },
                FileOperation::Create {
                    path: "created.txt".into(),
                    text: "created".into(),
                },
            ],
        )?;
        let profile = tempfile::tempdir()?;
        let history = OperationHistory::new(store.clone(), root.clone());
        let (changes, report, _) = plan.execute(profile.path(), Some(&history));
        assert_eq!(changes.len(), 2, "{report:?}");
        let moved = store.list_file(&root, &root.join("new.txt"))?;
        let created = store.list_file(&root, &root.join("created.txt"))?;
        assert_eq!(moved[0].kind, ChangeKind::Moved);
        assert_eq!(moved[0].file_id, moved[1].file_id);
        assert_eq!(moved[0].change_set, created[0].change_set);
        assert_eq!(store.read(&moved[0])?, b"old\r\n");
        Ok(())
    }

    fn owner() -> PlanOwner {
        PlanOwner {
            key: Key {
                namespace: "1".repeat(64),
                instance: Instance {
                    project: 1,
                    module: "test".into(),
                },
            },
            digest: "digest".into(),
            generation: 1,
        }
    }

    #[test]
    fn a_changed_file_stops_the_remaining_confirmed_operations() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path().canonicalize()?;
        let source = root.join("old.txt");
        fs::write(&source, "before")?;
        let modified = fs::metadata(&source)?.modified()?;
        let plan = Plan::prepare(
            owner(),
            root.clone(),
            vec![
                FileOperation::Create {
                    path: "first.txt".into(),
                    text: "created".into(),
                },
                FileOperation::Move {
                    from: "old.txt".into(),
                    to: "moved.txt".into(),
                },
                FileOperation::Create {
                    path: "last.txt".into(),
                    text: "must remain absent".into(),
                },
            ],
        )?;
        fs::write(&source, "edited")?;
        fs::OpenOptions::new()
            .write(true)
            .open(&source)?
            .set_times(fs::FileTimes::new().set_modified(modified))?;
        let profile = tempfile::tempdir()?;
        let done = i18n::format(
            "plugin_feedback.file_done",
            &[("label", &plan.entries[0].label)],
        );
        let skipped = i18n::format(
            "plugin_feedback.file_not_run",
            &[("label", &plan.entries[2].label)],
        );
        let (changes, status, _) = plan.execute(profile.path(), None);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].from, root.join("first.txt"));
        assert!(changes[0].to.is_none());
        assert_eq!(status[0], done);
        assert!(status[1].starts_with(i18n::text("plugin_feedback.file_failed")));
        assert_eq!(status[2], skipped);
        assert_eq!(fs::read_to_string(root.join("first.txt"))?, "created");
        assert!(!root.join("last.txt").exists());
        assert_eq!(fs::read_to_string(&source)?, "edited");
        let receipts =
            nanobug::plugins::file_operations::review(profile.path(), &owner().key.namespace)?;
        assert_eq!(receipts.len(), 1);
        let states: Vec<_> = receipts[0].steps.iter().map(|step| step.state).collect();
        assert_eq!(
            states,
            [
                FileStepState::Done,
                FileStepState::Failed,
                FileStepState::NotRun
            ]
        );
        Ok(())
    }

    #[test]
    fn a_destination_created_after_preview_is_never_overwritten() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path().canonicalize()?;
        let from = root.join("source.txt");
        let to = root.join("target.txt");
        fs::write(&from, "source text")?;
        let operation = FileOperation::Move {
            from: "source.txt".into(),
            to: "target.txt".into(),
        };
        let plan = Plan::prepare(owner(), root.clone(), vec![operation.clone()])?;
        fs::write(&to, "user's target")?;
        assert!(Plan::prepare(owner(), root, vec![operation]).is_err());
        let profile = tempfile::tempdir()?;
        let (changes, status, _) = plan.execute(profile.path(), None);
        assert!(changes.is_empty());
        assert!(status[0].starts_with(i18n::text("plugin_feedback.file_failed")));
        assert_eq!(fs::read_to_string(from)?, "source text");
        assert_eq!(fs::read_to_string(to)?, "user's target");
        Ok(())
    }

    #[test]
    fn an_unwritable_receipt_prevents_the_confirmed_file_plan_from_starting() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path().canonicalize()?;
        let profile = tempfile::tempdir()?;
        fs::write(profile.path().join("operations"), "not a directory")?;
        let plan = Plan::prepare(
            owner(),
            root.clone(),
            vec![FileOperation::Create {
                path: "new.txt".into(),
                text: "planned".into(),
            }],
        )?;
        let skipped = i18n::format(
            "plugin_feedback.file_not_run",
            &[("label", &plan.entries[0].label)],
        );
        let (changes, report, _) = plan.execute(profile.path(), None);
        assert!(changes.is_empty());
        assert!(report.contains(&skipped));
        assert!(!root.join("new.txt").exists());
        Ok(())
    }
}
