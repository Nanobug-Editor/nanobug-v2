//! Preview, revalidate and apply a history operation to the opening project's documents.
mod disk;
use super::{
    HistoryStore, HistoryWindow, Workspace,
    actions::{disk_bytes, same_path},
};
use crate::grid::{
    windows::{
        editor::{EditReceipt, HistoryChange},
        file_history::{RestoreOptions, Review, ReviewItem},
    },
    workspace::{editor_splits::PaneId, layout::Focus},
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use nanobug::{
    document::Document,
    file_history::{Before, HistoryEntry, HistorySource, RestoreBackup, RestoreLocation},
    filesystem::{changes::FileIdentity, display_path},
    i18n,
};
use std::path::{Path, PathBuf};

#[derive(PartialEq, Eq)]
pub(super) struct Disk {
    pub(super) identity: Option<FileIdentity>,
    pub(super) bytes: Option<Vec<u8>>,
}

impl Disk {
    fn follows_rename(&self, original: &Self) -> bool {
        self.bytes == original.bytes
            && self
                .identity
                .zip(original.identity)
                .is_some_and(|(a, b)| a.same_object_after_rename(b))
    }

    pub(super) fn read(path: &Path) -> Result<Self> {
        disk::check_parents(path)?;
        let identity = FileIdentity::at(path);
        if identity.is_none() {
            disk::vacant(path)?;
        }
        let bytes = disk_bytes(path)?;
        ensure!(
            identity == FileIdentity::at(path) && identity.is_some() == bytes.is_some(),
            i18n::text("file_history.stale")
        );
        Ok(Self { identity, bytes })
    }
}

struct Target {
    location: RestoreLocation,
    buffer: Option<u64>,
    version: Option<(u64, u64, u64)>,
    current: Vec<u8>,
    disk: Disk,
    bytes: Vec<u8>,
}

struct UndoTarget {
    path: PathBuf,
    disk: Disk,
    number: u64,
    saved: u64,
}

struct Member {
    entry: HistoryEntry,
    target: Option<Target>,
    conflict: Option<String>,
    option_error: Option<String>,
}

pub(super) struct Plan {
    owner: u64,
    before: bool,
    members: Vec<Member>,
    options: RestoreOptions,
}

pub(super) struct Undo {
    owner: u64,
    pane: PaneId,
    receipt: EditReceipt,
    disks: Vec<UndoTarget>,
}

impl Member {
    fn added(&self, before: bool) -> bool {
        before && self.entry.before == Before::Absent
    }
    fn original(&self, before: bool) -> Option<&Path> {
        let target = self.target.as_ref()?;
        let original = if before {
            self.entry
                .previous_path
                .as_ref()
                .unwrap_or(&self.entry.path)
        } else {
            &self.entry.path
        };
        (!self.added(before) && !same_path(original, &target.location.path)).then_some(original)
    }
    fn conflict(&self) -> Option<&String> {
        self.conflict.as_ref().or(self.option_error.as_ref())
    }
}

impl Plan {
    /// For a visual selection the document adapter has already mapped the complete blocks.
    pub(super) fn single(&mut self, bytes: &[u8]) {
        let member = &mut self.members[0];
        if !member.added(self.before)
            && let Some(target) = &mut member.target
        {
            target.bytes = bytes.to_vec();
        }
    }

    pub(super) fn failure(&self) -> String {
        self.members
            .iter()
            .find_map(|m| {
                m.conflict()
                    .map(|reason| format!("{} · {}", display_path(&m.entry.path), reason))
            })
            .unwrap_or_else(|| i18n::text("file_history.stale").into())
    }

    pub(super) fn review(&self) -> Review {
        let items = self
            .members
            .iter()
            .map(|m| {
                let destination = m
                    .original(self.before)
                    .filter(|_| self.options.paths)
                    .map(Path::to_owned);
                let effect = if m.added(self.before) {
                    if self.options.remove {
                        "file_history.restore_delete"
                    } else {
                        "file_history.restore_keep"
                    }
                } else if m.target.as_ref().is_some_and(|t| t.disk.bytes.is_none()) {
                    "file_history.restore_create"
                } else if destination.is_some() {
                    "file_history.restore_move"
                } else {
                    "file_history.restore_draft"
                };
                ReviewItem {
                    path: m
                        .target
                        .as_ref()
                        .map_or(&m.entry.path, |t| &t.location.path)
                        .clone(),
                    destination,
                    effect,
                    conflict: m.conflict().cloned(),
                }
            })
            .collect();
        Review {
            items,
            before: self.before,
            has_moves: self
                .members
                .iter()
                .any(|m| m.original(self.before).is_some()),
            has_creations: self.members.iter().any(|m| m.added(self.before)),
        }
    }
}

impl Workspace {
    fn validate_restore_options(
        &self,
        owner: u64,
        m: &Member,
        before: bool,
        options: RestoreOptions,
    ) -> Result<()> {
        let Some(t) = &m.target else { return Ok(()) };
        if m.added(before) && options.remove {
            ensure!(
                !t.location.changed_since_creation
                    && t.disk.bytes.as_deref() == Some(t.bytes.as_slice())
                    && t.current == t.bytes,
                i18n::text("file_history.restore_edited")
            );
        }
        if options.paths
            && let Some(original) = m.original(before)
        {
            disk::vacant(original)?;
            ensure!(
                self.history_current_bytes(owner, original, None)?
                    .2
                    .is_none(),
                i18n::text("file_history.restore_occupied")
            );
        }
        Ok(())
    }

    pub(super) fn update_restore_options(&self, plan: &mut Plan, options: RestoreOptions) {
        plan.options = options;
        for m in &mut plan.members {
            m.option_error = self
                .validate_restore_options(plan.owner, m, plan.before, options)
                .err()
                .map(|e| format!("{e:#}"));
        }
    }

    pub(super) fn prepare_history_plan(
        &self,
        store: &HistoryStore,
        history: &HistoryWindow,
        entries: Vec<HistoryEntry>,
        before: bool,
    ) -> Result<Plan> {
        let owner = history.owner();
        let stale = i18n::text("file_history.stale");
        ensure!(
            self.projects.active().plugin_scope == owner && !entries.is_empty(),
            stale
        );
        let sources =
            store.restore_sources(&entries, before, nanobug::document::MAX_FILE_BYTES as u64)?;
        let members = entries
            .into_iter()
            .zip(sources)
            .map(|(entry, source)| {
                let result = (|| -> Result<Target> {
                    let nanobug::file_history::RestoreSource { location, bytes } =
                        source.map_err(|error| {
                            anyhow::anyhow!(
                                "{} · {error:#}",
                                i18n::text("file_history.restore_missing")
                            )
                        })?;
                    Document::validate_history_bytes(&bytes)?;
                    let path = &location.path;
                    let disk = Disk::read(path)?;
                    let (current, _, buffer) =
                        self.history_current_with(owner, path, None, || {
                            Ok(disk.bytes.clone().unwrap_or_default())
                        })?;
                    Document::validate_history_bytes(&current)?;
                    let version = self.history_document_version(owner, buffer);
                    ensure!(
                        !location.deleted || disk.bytes.is_none(),
                        i18n::text("file_history.restore_occupied")
                    );
                    if let Some(detail) = history.comparison().filter(|d| d.entry.id == entry.id) {
                        ensure!(
                            same_path(path, &detail.path)
                                && buffer == detail.buffer
                                && version == detail.document_version
                                && disk.identity == detail.disk_identity
                                && disk.bytes == detail.disk
                                && current == detail.current,
                            stale
                        );
                    }
                    Ok(Target {
                        location,
                        buffer,
                        version,
                        current,
                        disk,
                        bytes,
                    })
                })();
                match result {
                    Ok(target) => Member {
                        entry,
                        option_error: None,
                        target: Some(target),
                        conflict: None,
                    },
                    Err(error) => Member {
                        entry,
                        option_error: None,
                        target: None,
                        conflict: Some(format!("{error:#}")),
                    },
                }
            })
            .collect();
        Ok(Plan {
            owner,
            before,
            members,
            options: RestoreOptions::default(),
        })
    }

    fn check_history_target(&self, owner: u64, target: &Target) -> Result<()> {
        let stale = i18n::text("file_history.stale");
        let path = &target.location.path;
        let disk = Disk::read(path)?;
        ensure!(
            target.version == self.history_document_version(owner, target.buffer)
                && disk == target.disk
                && self
                    .history_current_with(owner, path, Some(target.buffer), || Ok(disk
                        .bytes
                        .unwrap_or_default()))?
                    .0
                    == target.current,
            stale
        );
        Ok(())
    }

    /// Return false to display an updated conflict list. Never silently widen the set to skip.
    pub(super) fn apply_history_plan(
        &mut self,
        store: &HistoryStore,
        history: &HistoryWindow,
        plan: &mut Plan,
        skip: bool,
        save: bool,
    ) -> Result<bool> {
        let stale = i18n::text("file_history.stale");
        ensure!(
            self.projects.active().plugin_scope == plan.owner && history.owner() == plan.owner,
            stale
        );
        let mut review = !skip && plan.members.iter().any(|m| m.conflict().is_some());
        for member in &mut plan.members {
            if member.conflict().is_none()
                && let Some(target) = &member.target
                && let Err(error) = self
                    .check_history_target(plan.owner, target)
                    .and_then(|()| {
                        self.validate_restore_options(plan.owner, member, plan.before, plan.options)
                    })
            {
                member.conflict = Some(format!("{error:#}"));
                review = true;
            }
        }
        if review {
            return Ok(false);
        }
        let targets: Vec<_> = plan
            .members
            .iter()
            .filter(|m| m.conflict().is_none() && (!m.added(plan.before) || plan.options.remove))
            .filter_map(|m| Some((m, m.target.as_ref()?)))
            .collect();
        if targets.is_empty() {
            return Ok(true);
        }
        let backups: Vec<_> = targets
            .iter()
            .map(|(member, target)| RestoreBackup {
                entry: &member.entry,
                location: &target.location,
                current: (target.buffer.is_some() || target.disk.bytes.is_some())
                    .then_some(target.current.as_slice()),
            })
            .collect();
        let names = |items: &[(&Member, &Target)]| {
            items
                .iter()
                .map(|(_, t)| display_path(&t.location.path).into_owned())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let failed = i18n::text("file_history.restore_failed");
        let conflicts = store
            .backup_restore(history.project(), &backups)
            .with_context(|| format!("{failed} · {}", names(&targets)))?;
        if !conflicts.is_empty() {
            for member in &mut plan.members {
                if conflicts.contains(&member.entry.id) {
                    member.conflict = Some(stale.to_owned());
                }
            }
            return Ok(false);
        }
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let project = self.projects.active_mut();
        let mut edits = Vec::new();
        let mut disks = Vec::new();
        let operation = DiskOperation {
            store,
            scope: history.project(),
            before: plan.before,
            options: plan.options,
            now,
        };
        for (index, (member, target)) in targets.iter().copied().enumerate() {
            let guard = operation
                .prepare(project, member, target)
                .with_context(|| format!("{failed} · {}", names(&targets[index..])))?;
            if let Some(guard) = guard {
                let doc = &project.editor.vim().doc;
                edits.push(HistoryChange {
                    opening: doc.opening,
                    revision: doc.revision,
                    bytes: &target.bytes,
                });
                disks.push(guard);
            }
        }
        let receipt = project
            .editor
            .apply_history_changes(&edits)
            .with_context(|| format!("{failed} · {}", names(&targets)))?;
        if save {
            let mut failed_paths = Vec::new();
            for guard in &mut disks {
                let write = (|| -> Result<()> {
                    let index = project
                        .editor
                        .buffers()
                        .iter()
                        .position(|b| b.vim.doc.buffer_number() == guard.number)
                        .ok_or_else(|| anyhow::anyhow!(stale))?;
                    ensure!(Disk::read(&guard.path)? == guard.disk, stale);
                    if project.editor.buffers()[index].vim.doc.modified() {
                        project.editor.save(index, None, false)?;
                        guard.saved = project.editor.buffers()[index].vim.doc.save_generation();
                        guard.disk = Disk::read(&guard.path)?;
                    }
                    Ok(())
                })();
                if let Err(error) = write {
                    failed_paths.push(format!("{} · {error:#}", display_path(&guard.path)));
                }
            }
            if !failed_paths.is_empty() {
                if receipt.grouped() {
                    self.file_history.undo = Some(Undo {
                        owner: plan.owner,
                        pane: project.active_editor_id(),
                        receipt,
                        disks,
                    });
                }
                anyhow::bail!("{failed} · {}", failed_paths.join(", "));
            }
        }
        if receipt.grouped() {
            self.file_history.undo = Some(Undo {
                owner: plan.owner,
                pane: project.active_editor_id(),
                receipt,
                disks,
            });
        }
        if !edits.is_empty() {
            project.focus_pane(Focus::Editor);
        }
        Ok(true)
    }

    /// Only plain normal-mode undo on the original post-edit revision targets this group.
    pub(in crate::grid::workspace) fn undo_history_group(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(group) = self.file_history.undo.as_ref() else {
            return false;
        };
        let project = self.projects.active_mut();
        let vim = project.editor.vim();
        if project.plugin_scope != group.owner
            || vim.mode != nanobug::vim::Mode::Normal
            || vim.awaiting_key()
            || !group.receipt.includes(&vim.doc)
        {
            return false;
        }
        let valid = group.disks.iter().all(|item| {
            project.session_buffer(item.number).is_some_and(|buffer| {
                let doc = &buffer.vim.doc;
                doc.save_generation() == item.saved
                    && doc.path.as_ref().is_some_and(|p| same_path(p, &item.path))
                    && Disk::read(&item.path).is_ok_and(|now| now == item.disk)
            })
        });
        if valid
            && project
                .editor_by_id_mut(group.pane)
                .is_some_and(|editor| editor.undo_text_changes(&group.receipt))
        {
            self.file_history.undo = None;
            self.sync(window, cx);
        } else {
            self.warn_file_history(
                i18n::text("file_history.restore_undo_stale").into(),
                window,
                cx,
            );
        }
        true
    }
}

struct DiskOperation<'a> {
    store: &'a HistoryStore,
    scope: &'a Path,
    before: bool,
    options: RestoreOptions,
    now: f64,
}

impl DiskOperation<'_> {
    fn prepare(
        &self,
        project: &mut crate::grid::workspace::projects::Project,
        member: &Member,
        target: &Target,
    ) -> Result<Option<UndoTarget>> {
        use nanobug::filesystem::{changes::FileObservation, normalized_path};
        let stale = i18n::text("file_history.stale");
        let source = &target.location.path;
        let path = member
            .original(self.before)
            .filter(|_| self.options.paths)
            .unwrap_or(source);
        ensure!(Disk::read(source)? == target.disk, stale);
        if member.added(self.before) {
            ensure!(
                self.options.remove
                    && target.disk.bytes.as_deref() == Some(target.bytes.as_slice()),
                stale
            );
            disk::remove_created(source, &target.disk)?;
            if let Some(buffer) = target.buffer {
                project.remove_session_buffer(buffer, self.now);
            }
            self.store.record_delete(
                self.scope,
                source,
                &target.bytes,
                HistorySource::FileOperation,
                None,
            )?;
            return Ok(None);
        }
        if target.disk.bytes.is_none() {
            disk::recreate(path, &target.bytes)?;
            self.store
                .record_recreation(&member.entry, path, &target.bytes)?;
        } else if !same_path(source, path) {
            disk::relocate(source, path, &target.disk)?;
            let moved = self.store.record_move(
                self.scope,
                source,
                path,
                target.disk.bytes.as_deref().unwrap_or_default(),
                HistorySource::FileOperation,
                None,
            );
            if let Err(error) = moved {
                let moved = Disk::read(path)?;
                ensure!(moved.follows_rename(&target.disk), stale);
                disk::relocate(path, source, &moved)?;
                return Err(error);
            }
        }
        if let Some(buffer) = target.buffer {
            if !same_path(source, path) {
                project.relocate_observed_buffer(buffer, &path.canonicalize()?);
            }
            ensure!(project.select_session_buffer(buffer, self.now), stale);
        } else {
            project.open_editor_file(path.to_owned(), self.now)?;
        }
        let doc = &project.editor.vim().doc;
        ensure!(
            doc.path.as_deref().is_some_and(|p| same_path(path, p))
                && target
                    .version
                    .is_none_or(|v| v == (doc.opening, doc.revision, doc.save_generation()))
                && (target.disk.bytes.is_none() && target.buffer.is_none()
                    || doc.file_bytes() == target.current),
            stale
        );
        if target.disk.bytes.is_none() {
            if target.buffer.is_some() {
                let observed =
                    FileObservation::read(normalized_path(path), nanobug::document::MAX_FILE_BYTES);
                ensure!(
                    Disk::read(path)?.bytes.as_deref() == Some(target.bytes.as_slice()),
                    stale
                );
                let mut accepted = Ok(());
                project.editor.edit(|vim, _| {
                    accepted = vim.doc.accept_disk_choice(&observed, None);
                    nanobug::vim::Action::None
                });
                accepted?;
            }
            return Ok(None);
        }
        let disk = Disk::read(path)?;
        ensure!(
            if same_path(source, path) {
                disk == target.disk
            } else {
                disk.follows_rename(&target.disk)
            },
            stale
        );
        Ok(Some(UndoTarget {
            path: path.to_owned(),
            disk,
            number: doc.buffer_number(),
            saved: doc.save_generation(),
        }))
    }
}
