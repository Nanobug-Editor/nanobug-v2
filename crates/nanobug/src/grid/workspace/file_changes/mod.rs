//! Reconcile background disk observations through document and window-owned operations.

use nanobug::filesystem::display_path;
mod conflict;
mod history;
#[cfg(all(test, windows))]
mod lifecycle_tests;
#[cfg(all(test, windows))]
mod load_tests;
mod plugins;
mod resources;
#[cfg(all(test, windows))]
mod tests;

use super::Workspace;
use super::notifications::FileWarningOwner;
use gpui::{Context, Window};
use nanobug::{
    document::{DiskUpdate, MAX_FILE_BYTES},
    filesystem::{
        changes::{ChangeBatch, DirectoryInterest, FileMonitor},
        normalized_path,
    },
    vim::Action,
};
use std::{path::PathBuf, time::Duration};

/// Only scheduling state lives in Workspace; native watches and snapshots live in the worker.
#[derive(Default)]
pub(super) struct State {
    plugin_watches: plugins::Subscriptions,
    language_watches: plugins::LanguageSubscriptions,
    /// Repeated background errors remain visible without continually replacing the toast.
    warnings: std::collections::HashMap<String, std::time::Instant>,
    pending_warnings: std::collections::HashMap<FileWarningOwner, String>,
    /// Explicit conflict comparison; passive observation never opens it or takes keyboard focus.
    pub(super) conflict: Option<conflict::ConflictSession>,
    /// One explicit checktime command walks all captured conflicts, recapturing each before display.
    pub(super) conflict_queue: std::collections::VecDeque<(u64, u64)>,
    /// Invalidates a superseded asynchronous comparison request.
    request: u64,
    /// Last published versions of explicitly live resources, separate from fixed comparison inputs.
    resources: std::collections::HashMap<
        PathBuf,
        Result<nanobug::filesystem::changes::DiskVersion, String>,
    >,
    /// A weak lease in the shared image cache expires with this workspace.
    resource_owner: std::sync::Arc<()>,
    /// Preedit defers one document until composition ends, without restarting every consumer scan.
    composing: std::collections::HashSet<(u64, u64)>,
    /// Internal watcher policy; private adapters may disable native hints for deterministic recovery.
    pub(super) options: nanobug::filesystem::changes::MonitorOptions,
    /// Explicit recheck, also used after rejecting a result superseded by local input.
    pub(super) force: bool,
    /// Last applied worker batch, preventing duplicate publication.
    sequence: u64,
}

/// A document's identity and revision captured before the background disk read.
#[derive(Clone)]
struct DocumentTarget {
    /// Unique project opening; a reopened root has a different scope.
    project: u64,
    /// Session buffer identity, shared by split views.
    number: u64,
    /// Text/metadata revision that must still match at application.
    revision: u64,
    /// Saves can change the disk baseline without changing the text revision.
    save_generation: u64,
    /// Normalized target path, checked again after a move or Save As.
    path: PathBuf,
    /// The buffer-local autoread preference at request time.
    autoread: bool,
    /// Reloads can replace the accepted disk baseline without a save or text edit.
    baseline: Option<nanobug::filesystem::changes::DiskVersion>,
}

/// Lifecycle and scan revision of one directory consumer at the time the read was requested.
#[derive(Clone)]
enum DirectoryOwner {
    /// Project opening and the manager's successful scan count.
    Project(u64, u64),
    /// Picker panel identity and the picker's successful scan count.
    Picker(gpui::EntityId, u64),
}

/// A window-owned subscription group; observations cannot be applied to a reopened owner.
#[derive(Clone)]
struct DirectoryTarget {
    /// Consumer incarnation and its current scan revision.
    owner: DirectoryOwner,
    /// Only the listings requested by this consumer.
    interests: Vec<DirectoryInterest>,
}

/// Original owner revisions for reads that finish during a later worker poll.
struct Capture {
    targets: Vec<DocumentTarget>,
    directories: Vec<DirectoryTarget>,
}
type Captures = std::collections::HashMap<u64, Capture>;

impl Workspace {
    /// Keep invisible owners' feedback out of another project's window.
    fn queue_file_warning(&mut self, owner: FileWarningOwner, message: String) {
        if self.file_changes.pending_warnings.len() < 128
            || self.file_changes.pending_warnings.contains_key(&owner)
        {
            self.file_changes.pending_warnings.insert(owner, message);
        }
    }

    fn flush_file_warnings(&mut self, window: &Window, cx: &mut Context<Self>) {
        let project_scopes: std::collections::HashSet<_> = self
            .projects
            .ordered()
            .map(|project| project.plugin_scope)
            .collect();
        let buffers: std::collections::HashSet<_> = self
            .projects
            .ordered()
            .flat_map(|project| {
                project
                    .session_buffer_entries()
                    .keys()
                    .map(|number| (project.plugin_scope, *number))
                    .collect::<Vec<_>>()
            })
            .collect();
        let picker = self
            .file_picker
            .as_ref()
            .map(|picker| picker.panel.entity_id());
        self.file_changes
            .pending_warnings
            .retain(|owner, _| match owner {
                FileWarningOwner::Editor(scope, number) => buffers.contains(&(*scope, *number)),
                FileWarningOwner::Manager(scope) => project_scopes.contains(scope),
                FileWarningOwner::Picker(id) => picker == Some(*id),
            });
        let owner = self
            .file_changes
            .pending_warnings
            .keys()
            .copied()
            .find(|owner| self.file_warning_viewport(*owner).is_some());
        if let Some(owner) = owner {
            let message = self.file_changes.pending_warnings.remove(&owner).unwrap();
            let key = format!("{owner:?}:{message}");
            let now = std::time::Instant::now();
            self.file_changes
                .warnings
                .retain(|_, at| now.duration_since(*at) < Duration::from_secs(60));
            if !self.file_changes.warnings.contains_key(&key)
                && self.file_changes.warnings.len() < 128
            {
                self.file_changes.warnings.insert(key, now);
                self.warn_owned_file_change(owner, message, window, cx);
            }
        }
    }
    /// A shared document resumes only after every split view has finished its native preedit.
    fn resume_composed_file_changes(&mut self) {
        let projects = &self.projects;
        let mut resumed = false;
        self.file_changes.composing.retain(|&(scope, number)| {
            let Some(project) = projects
                .ordered()
                .find(|project| project.plugin_scope == scope)
            else {
                return false;
            };
            if project.session_buffer(number).is_none() {
                return false;
            }
            let composing = project.editors().any(|(_, editor)| {
                editor
                    .buffers()
                    .iter()
                    .any(|buffer| buffer.vim.doc.buffer_number() == number)
                    && !editor.composition().is_empty()
            });
            resumed |= !composing;
            composing
        });
        self.file_changes.force |= resumed;
    }

    /// Deduplicate only passive failures; an explicit command still gets its own response.
    pub(super) fn warn_observed_file_change(
        &mut self,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let now = std::time::Instant::now();
        self.file_changes
            .warnings
            .retain(|_, at| now.duration_since(*at) < Duration::from_secs(60));
        if self.file_changes.warnings.contains_key(&message) {
            return;
        }
        if self.file_changes.warnings.len() >= 128 {
            return;
        }
        self.file_changes.warnings.insert(message.clone(), now);
        self.warn_file_change(message, window, cx);
    }

    /// Start background observation tied to this workspace's lifetime in `window` and `cx`.
    pub(super) fn start_file_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |view, cx| {
            let Ok(Ok((options, store))) = cx.update(|_, cx| {
                view.update(cx, |workspace, _| {
                    (
                        workspace.file_changes.options,
                        workspace.file_history.store.clone(),
                    )
                })
            }) else {
                return;
            };
            let history = store.map(|store| history::HistoryFeed::new(store, &executor));
            let (mut monitor, runtime_roots) = executor
                .spawn(async move {
                    let mut roots = Vec::new();
                    if let Ok(exe) = std::env::current_exe()
                        && let Ok(storage) = nanobug::app_data::storage_root_for(&exe)
                    {
                        roots.push(normalized_path(&storage.join("data")));
                        roots.push(normalized_path(&storage.join("plugins")));
                    }
                    (FileMonitor::with_options(options), roots)
                })
                .await;
            let mut captures = Captures::new();
            let mut previous_owners = std::collections::HashSet::new();
            loop {
                let Ok(Ok((
                    targets,
                    directories,
                    scopes,
                    resources,
                    plugin_targets,
                    language_targets,
                    plugin_state,
                    mut force,
                ))) = cx.update(|window, cx| {
                    view.update(cx, |workspace, cx| {
                        workspace.poll_file_resource_errors(window, cx);
                        workspace.resume_composed_file_changes();
                        workspace.flush_file_warnings(window, cx);
                        let mut scopes: Vec<_> = workspace
                            .projects
                            .ordered()
                            .flat_map(|project| {
                                std::iter::once(project.root.clone())
                                    .chain(
                                        project
                                            .session_buffer_entries()
                                            .into_values()
                                            .filter(|_| project.manager.is_none())
                                            .filter_map(|buffer| {
                                                buffer
                                                    .vim
                                                    .doc
                                                    .path
                                                    .as_deref()?
                                                    .parent()
                                                    .map(PathBuf::from)
                                            }),
                                    )
                                    .map(|path| history::Owner {
                                        project: project.plugin_scope,
                                        path,
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .collect();
                        scopes.sort();
                        scopes.dedup();
                        (
                            workspace.file_change_targets(),
                            workspace.file_change_directories(),
                            scopes,
                            workspace.file_change_resources(cx),
                            workspace.file_plugin_targets(),
                            workspace.file_language_targets(),
                            workspace.preview_session_view().operation_root.clone(),
                            std::mem::take(&mut workspace.file_changes.force),
                        )
                    })
                })
                else {
                    break;
                };
                let owners: std::collections::HashSet<_> = targets
                    .iter()
                    .map(|target| (target.project, target.number, target.path.clone()))
                    .collect();
                force |= owners != previous_owners;
                previous_owners = owners;
                let mut paths = targets
                    .iter()
                    .map(|target| target.path.clone())
                    .collect::<Vec<_>>();
                paths.extend(resources);
                let mut excluded = runtime_roots.clone();
                if let Some(root) = plugin_state {
                    let root = normalized_path(&root);
                    if !excluded.iter().any(|dir| root.starts_with(dir)) {
                        excluded.push(root);
                    }
                }
                let mut approved_roots = Vec::new();
                if let Some(history) = &history {
                    history.set_runtime_roots(&excluded);
                    let (tracked, error, retry, approved) = history.paths(&scopes);
                    approved_roots = approved;
                    force |= !approved_roots.is_empty();
                    paths.extend(tracked);
                    force |= retry;
                    if let Some(error) = error {
                        let _ = cx.update(|window, cx| {
                            view.update(cx, |workspace, cx| {
                                workspace.warn_observed_file_change(error, window, cx)
                            })
                        });
                    }
                }
                let interests = directories
                    .iter()
                    .flat_map(|target| target.interests.clone())
                    .collect::<Vec<_>>();
                let patterns = language_targets
                    .values()
                    .flat_map(|owner| owner.patterns.clone())
                    .collect();
                let plugin_interests = plugins::interests(&plugin_targets);
                let (next, mut batch) = executor
                    .spawn(async move {
                        monitor.set_runtime_roots(&excluded);
                        monitor.set_scopes(plugin_interests);
                        monitor.set_patterns(patterns);
                        let batch = monitor.observe(&paths, &interests, MAX_FILE_BYTES, force);
                        (monitor, batch)
                    })
                    .await;
                monitor = next;
                captures.insert(
                    batch.request,
                    Capture {
                        targets: targets.clone(),
                        directories,
                    },
                );
                let pending = batch.pending_epochs.clone();
                if !batch.files.is_empty()
                    || !batch.directories.is_empty()
                    || !batch.committed.is_empty()
                    || !batch.moves.is_empty()
                    || !batch.scopes.is_empty()
                    || !batch.patterns.is_empty()
                    || !approved_roots.is_empty()
                {
                    let retry = history.as_ref().is_some_and(|history| {
                        !history.publish(scopes.clone(), &targets, batch.clone())
                    });
                    if history.is_some() {
                        batch.moves.retain(|change| {
                            !scopes
                                .iter()
                                .any(|scope| change.destination(&scope.path).is_some())
                        });
                    }
                    let result = cx.update(|window, cx| {
                        view.update(cx, |workspace, cx| {
                            workspace.file_changes.force |= retry;
                            workspace.dispatch_language_files(&language_targets, &batch);
                            workspace.dispatch_file_plugins(&plugin_targets, &batch);
                            workspace.apply_file_changes(
                                &targets,
                                &captures,
                                batch,
                                approved_roots,
                                window,
                                cx,
                            );
                        })
                    });
                    if !matches!(result, Ok(Ok(()))) {
                        break;
                    }
                }
                captures.retain(|epoch, _| pending.contains(epoch));
                executor.timer(Duration::from_millis(80)).await;
            }
        })
        .detach();
    }

    /// Capture loaded document versions without reading the filesystem on the UI thread.
    fn file_change_targets(&self) -> Vec<DocumentTarget> {
        self.projects
            .ordered()
            .flat_map(|project| {
                project
                    .session_buffer_entries()
                    .into_iter()
                    .filter_map(|(number, buffer)| {
                        if !project.session_buffer_loaded(number) || !buffer.supports_file_view() {
                            return None;
                        }
                        let doc = &buffer.vim.doc;
                        Some(DocumentTarget {
                            project: project.plugin_scope,
                            number,
                            revision: doc.revision,
                            save_generation: doc.save_generation(),
                            path: normalized_path(doc.path.as_deref()?),
                            autoread: buffer.vim.autoread(),
                            baseline: doc.disk_baseline(),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Collect current shallow browsing interests; windows keep selection and expansion ownership.
    fn file_change_directories(&self) -> Vec<DirectoryTarget> {
        let mut targets: Vec<_> = self
            .projects
            .ordered()
            .filter_map(|project| {
                project.manager.as_ref().map(|manager| DirectoryTarget {
                    owner: DirectoryOwner::Project(
                        project.plugin_scope,
                        manager.observation_generation(),
                    ),
                    interests: manager.observed_directories(),
                })
            })
            .collect();
        if let Some(picker) = &self.file_picker {
            let (id, generation, interests) = picker.file_watch_scope();
            targets.push(DirectoryTarget {
                owner: DirectoryOwner::Picker(id, generation),
                interests,
            });
        }
        targets
    }

    /// Apply `batch` only to captured `targets` still alive and unchanged, then publish their view.
    fn apply_file_changes(
        &mut self,
        targets: &[DocumentTarget],
        captures: &Captures,
        batch: ChangeBatch,
        approved_roots: Vec<history::ApprovedMove>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if batch.sequence <= self.file_changes.sequence {
            return;
        }
        self.file_changes.sequence = batch.sequence;
        let mut edits = Vec::new();
        let warnings: Vec<_> = batch
            .patterns
            .iter()
            .filter_map(|pattern| pattern.error.clone())
            .collect();
        let mut changed = false;
        let mut relocated = std::collections::HashSet::new();
        let groups = batch
            .moves
            .iter()
            .map(|change| (change, targets, None))
            .chain(approved_roots.iter().map(|approved| {
                (
                    &approved.change,
                    approved.targets.as_slice(),
                    Some(approved.owners.as_slice()),
                )
            }));
        for (change, move_targets, owners) in groups {
            for target in move_targets {
                if owners.is_some_and(|owners| {
                    !owners.iter().any(|owner| owner.project == target.project)
                }) {
                    continue;
                }
                let Some(project) = self.projects.project_by_scope_mut(target.project) else {
                    continue;
                };
                let Some(buffer) = project.session_buffer(target.number) else {
                    continue;
                };
                if buffer.vim.doc.save_generation() != target.save_generation
                    || (owners.is_none()
                        && buffer.vim.doc.path.as_deref().map(normalized_path).as_ref()
                            != Some(&target.path)
                        && !relocated.contains(&(target.project, target.number)))
                {
                    continue;
                }
                let Some(destination) = buffer
                    .vim
                    .doc
                    .path
                    .as_deref()
                    .and_then(|path| change.destination(path))
                else {
                    continue;
                };
                project.relocate_observed_buffer(target.number, &destination);
                relocated.insert((target.project, target.number));
                changed = true;
            }
            for project in self.projects.iter_mut() {
                if owners.is_some_and(|owners| {
                    !owners
                        .iter()
                        .any(|owner| owner.project == project.plugin_scope)
                }) {
                    continue;
                }
                if let Some(root) = change.destination(&project.root) {
                    project.root = root;
                    changed = true;
                }
                if let Some(manager) = &mut project.manager {
                    changed |= manager.observe_move(change);
                }
            }
            self.file_changes.force = true;
        }
        for (epoch, target) in captures.iter().flat_map(|(epoch, capture)| {
            capture
                .directories
                .iter()
                .map(move |target| (*epoch, target))
        }) {
            let observations: Vec<_> = batch
                .directories
                .iter()
                .filter(|observation| {
                    batch.directory_epochs.get(&observation.interest) == Some(&epoch)
                        && target.interests.contains(&observation.interest)
                })
                .cloned()
                .collect();
            if observations.is_empty() {
                continue;
            }
            match target.owner {
                DirectoryOwner::Project(scope, generation) => {
                    let Some(manager) = self
                        .projects
                        .project_by_scope_mut(scope)
                        .and_then(|project| project.manager.as_mut())
                    else {
                        self.file_changes.force = true;
                        continue;
                    };
                    if manager.observation_generation() != generation {
                        self.file_changes.force = true;
                        continue;
                    }
                    changed |= manager.observe_directories(&observations);
                }
                DirectoryOwner::Picker(id, generation) => {
                    changed |=
                        self.observe_picker_directories(id, generation, &observations, window, cx);
                }
            }
            for directory in &observations {
                if let Err(error) = &directory.result {
                    let owner = match target.owner {
                        DirectoryOwner::Project(scope, _) => FileWarningOwner::Manager(scope),
                        DirectoryOwner::Picker(id, _) => FileWarningOwner::Picker(id),
                    };
                    self.queue_file_warning(
                        owner,
                        format!("{}: {error}", display_path(&directory.interest.path)),
                    );
                }
            }
        }
        for observed in &batch.files {
            let observed_targets = batch
                .file_epochs
                .get(&observed.path)
                .and_then(|epoch| captures.get(epoch))
                .map(|capture| capture.targets.as_slice())
                .unwrap_or(&[]);
            for target in observed_targets
                .iter()
                .filter(|target| target.path == observed.path)
            {
                let Some(project) = self.projects.project_by_scope_mut(target.project) else {
                    continue;
                };
                let Some(buffer) = project.session_buffer(target.number) else {
                    continue;
                };
                let doc = &buffer.vim.doc;
                if !project.session_buffer_loaded(target.number)
                    || doc.revision != target.revision
                    || doc.save_generation() != target.save_generation
                    || doc.disk_baseline() != target.baseline
                    || doc.path.as_deref().map(normalized_path).as_ref() != Some(&target.path)
                {
                    self.file_changes.force = true;
                    continue;
                }
                if project.editors().any(|(_, editor)| {
                    editor
                        .buffers()
                        .iter()
                        .any(|buffer| buffer.vim.doc.buffer_number() == target.number)
                        && !editor.composition().is_empty()
                }) {
                    self.file_changes
                        .composing
                        .insert((target.project, target.number));
                    continue;
                }
                let location = project
                    .session_buffers()
                    .into_iter()
                    .find(|&(pane, index)| {
                        project.editor_by_id(pane).expect("retained pane").buffers()[index]
                            .vim
                            .doc
                            .buffer_number()
                            == target.number
                    });
                let result = if let Some((pane, index)) = location {
                    let editor = project.editor_by_id_mut(pane).expect("retained pane");
                    if !editor.composition().is_empty() {
                        self.file_changes.force = true;
                        continue;
                    }
                    let mut result = Ok(DiskUpdate::Unchanged);
                    edits.push(editor.edit_buffer(index, |vim, _| {
                        result = vim
                            .doc
                            .apply_disk_observation(observed, target.autoread && vim.autoread());
                        Action::None
                    }));
                    result
                } else if let Some(doc) = project.detached_document_mut(target.number) {
                    doc.apply_disk_observation(observed, target.autoread)
                } else {
                    continue;
                };
                match result {
                    Ok(DiskUpdate::Unchanged) => (),
                    Ok(DiskUpdate::Reloaded | DiskUpdate::StatusChanged) => changed = true,
                    Ok(DiskUpdate::Conflict | DiskUpdate::Missing) => {
                        changed = true;
                        self.queue_file_warning(
                            FileWarningOwner::Editor(target.project, target.number),
                            format!(
                                "{}: {}",
                                display_path(&observed.path),
                                nanobug::i18n::text("document.disk_changed")
                            ),
                        );
                    }
                    Err(error) => self.queue_file_warning(
                        FileWarningOwner::Editor(target.project, target.number),
                        format!("{}: {error}", display_path(&observed.path)),
                    ),
                }
            }
        }
        for edit in edits {
            self.apply_edit(edit, window, cx);
        }
        changed |= self.apply_file_resource_changes(&batch.files, window, cx);
        if let Some(message) = warnings.into_iter().next() {
            self.warn_observed_file_change(message, window, cx);
        }
        if changed {
            for project in self.projects.iter_mut() {
                project.refresh_shared_documents();
            }
            self.sync_plugin_projects();
            self.refresh_document_presentation();
            self.repaint(
                [nanobug::animation::scroll::ScrollInput::Advance; 3],
                window,
                cx,
            );
            cx.notify();
        }
    }
}
