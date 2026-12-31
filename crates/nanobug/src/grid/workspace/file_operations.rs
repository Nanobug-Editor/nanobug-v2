//! Filesystem commands shared by Explorer and the picker on background workers.

mod commands;
mod mutation;
pub(super) use mutation::{Question, Stamp};
mod paths;
use crate::grid::{
    render::MessageLevel,
    windows::{PathChange, file_picker::Delete},
};
use anyhow::{Context, Result, ensure};
pub(super) use commands::{default_bindings, register_commands};
use nanobug::commands::{Cancellation, Failure, Status};
use nanobug::filesystem::display_path;
use nanobug::filesystem::{
    FileTransfers, HistoryOperation, OperationHistory, PreparedHistory, move_exclusive,
};
use nanobug::i18n;
#[cfg(test)]
pub(super) use paths::path_text;
pub(super) use paths::tab_path_command;
use std::{
    fs::{self, OpenOptions},
    io,
    path::{Component, Path, PathBuf},
};

impl super::Workspace {
    /// The picker and Explorer must protect the same set of open project directories.
    pub(super) fn file_operation_roots(&self) -> Vec<PathBuf> {
        self.projects
            .ordered()
            .filter(|project| project.manager.is_some())
            .map(|project| project.root.clone())
            .collect()
    }

    /// Reconcile editor and Explorer state for visible path `changes`.
    pub(super) fn reconcile_file_operations(&mut self, changes: &[PathChange]) {
        if changes.is_empty() {
            return;
        }
        self.projects.apply_path_changes(changes);
        for project in self.projects.iter_mut() {
            let Some(manager) = &mut project.manager else {
                continue;
            };
            for change in changes {
                manager.invalidate_history(&change.from);
                if let Some(path) = &change.to {
                    manager.invalidate_history(path);
                }
            }
            if changes.iter().any(|change| {
                change.from.starts_with(&project.root)
                    || change
                        .to
                        .as_ref()
                        .is_some_and(|path| path.starts_with(&project.root))
            }) {
                let _ = manager.refresh();
            }
        }
    }
}

/// Filesystem action captured before it leaves the UI thread.
pub(super) enum Operation {
    /// Create a file, or a directory when the name ends in a slash.
    Create(String),
    /// Change the basename of this path.
    Rename(PathBuf, String),
    /// Delete the confirmed selection.
    Delete(Delete),
    /// Paste the captured paths into the current directory.
    Paste,
    /// Replay this picker's own paste transaction.
    Replay(bool),
    /// Open the selected path using the system's file association.
    External(PathBuf),
}

/// Effects to apply after an operation, including paths changed before any batch failure.
pub(super) struct Outcome {
    /// Paths for workspace buffer and tree reconciliation.
    pub changes: Vec<PathChange>,
    /// New selection, if the action created or renamed a visible row.
    pub select: Option<PathBuf>,
    /// Localized operation feedback.
    pub status: String,
    /// Severity of the operation feedback, including failures after partial changes.
    pub level: MessageLevel,
}

impl Outcome {
    /// Publish confirmed effects after disk success; a history failure only changes the feedback.
    fn record_history(mut self, history: Option<PreparedHistory>, successful: &[usize]) -> Self {
        if let Some(history) = history
            && let Err(error) = history.finish(successful)
        {
            if self.level != MessageLevel::Error {
                self.level = MessageLevel::Warning;
            }
            self.status.push_str(&format!(" · {error:#}"));
        }
        self
    }

    /// Build feedback of `level` with no filesystem changes.
    fn message(level: MessageLevel, status: String) -> Self {
        Self {
            changes: Vec::new(),
            select: None,
            status,
            level,
        }
    }
}

fn require_active(request: &Cancellation) -> Result<()> {
    if request.is_cancelled() {
        return Err(Failure::cancelled().into());
    }
    Ok(())
}

impl Operation {
    /// Execute this action in `directory` using `transfers`, protecting `dirty` buffers and project `roots`.
    pub(super) fn run(
        self,
        directory: Option<&Path>,
        transfers: &mut FileTransfers,
        dirty: &[PathBuf],
        roots: &[PathBuf],
        request: &Cancellation,
    ) -> Outcome {
        let mut outcome = match self.apply(directory, transfers, dirty, roots, request) {
            Ok(outcome) => outcome,
            Err(error)
                if error
                    .downcast_ref::<Failure>()
                    .is_some_and(|f| f.status == Status::Cancelled) =>
            {
                Outcome::message(
                    MessageLevel::Info,
                    i18n::text("file_actions.cancelled").into(),
                )
            }
            Err(error) => Outcome::message(MessageLevel::Error, format!("{error:#}")),
        };
        if let Some(warning) = transfers.take_history_warning() {
            if outcome.level != MessageLevel::Error {
                outcome.level = MessageLevel::Warning;
            }
            outcome.status.push_str(&format!(" · {warning}"));
        }
        outcome
    }

    /// Apply the operation and collect all visible changes for the workspace.
    fn apply(
        self,
        directory: Option<&Path>,
        transfers: &mut FileTransfers,
        dirty: &[PathBuf],
        roots: &[PathBuf],
        request: &Cancellation,
    ) -> Result<Outcome> {
        require_active(request)?;
        if let Self::External(path) = self {
            open::that_detached(&path).with_context(|| display_path(&path).into_owned())?;
            return Ok(Outcome::message(
                MessageLevel::Info,
                i18n::text("picker.external_opened").into(),
            ));
        }
        let directory = directory.context(i18n::text("picker.no_directory"))?;
        ensure!(
            fs::canonicalize(directory)? == directory,
            i18n::text("picker.path_changed")
        );
        match self {
            Self::Create(value) => {
                let folder = value.ends_with('/') || cfg!(windows) && value.ends_with('\\');
                let name = if folder {
                    &value[..value.len() - 1]
                } else {
                    &value
                };
                let path = child_path(directory, name)?;
                guard_dirty(&path, dirty)?;
                let history = transfers
                    .history()
                    .map(|history| {
                        history.prepare(&[HistoryOperation::Create(path.clone())], "创建文件")
                    })
                    .transpose()?;
                require_active(request)?;
                if folder {
                    fs::create_dir(&path)?;
                } else {
                    OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&path)?;
                }
                Ok(Outcome {
                    changes: vec![PathChange {
                        from: path.clone(),
                        to: None,
                    }],
                    select: Some(path),
                    status: i18n::text("picker.created").into(),
                    level: MessageLevel::Info,
                }
                .record_history(history, &[0]))
            }
            Self::Rename(path, name) => {
                validate_parent(&path)?;
                let target = child_path(path.parent().expect("validated parent"), &name)?;
                if path == target {
                    return Ok(Outcome::message(MessageLevel::Info, String::new()));
                }
                guard_move(&path, roots)?;
                guard_dirty(&path, dirty)?;
                guard_dirty(&target, dirty)?;
                let stamp = Stamp::read(&path)?;
                let history = transfers
                    .history()
                    .map(|history| {
                        history.prepare(
                            &[HistoryOperation::Move {
                                from: path.clone(),
                                to: target.clone(),
                            }],
                            "重命名文件",
                        )
                    })
                    .transpose()?;
                validate_parent(&path)?;
                ensure!(stamp.unchanged(), i18n::text("picker.path_changed"));
                require_active(request)?;
                move_exclusive(&path, &target).with_context(|| {
                    i18n::format(
                        "manager.move_failed",
                        &[
                            ("source", &display_path(&path)),
                            ("destination", &display_path(&target)),
                        ],
                    )
                })?;
                Ok(Outcome {
                    changes: vec![PathChange {
                        from: path,
                        to: Some(target.clone()),
                    }],
                    select: Some(target),
                    status: i18n::text("picker.renamed").into(),
                    level: MessageLevel::Info,
                }
                .record_history(history, &[0]))
            }
            Self::Delete(delete) => {
                delete_paths(delete, dirty, roots, transfers.history(), request)
            }
            Self::Replay(redo) => {
                let changes = transfers.replay(redo, dirty)?;
                let status = i18n::text(if redo {
                    "manager.paste_redone"
                } else {
                    "manager.paste_undone"
                })
                .into();
                Ok(Outcome {
                    changes,
                    select: None,
                    status,
                    level: MessageLevel::Info,
                })
            }
            Self::Paste => {
                for path in transfers.cut_paths() {
                    guard_move(path, roots)?;
                }
                let changes = transfers.paste_browser(directory, dirty)?;
                let select = changes
                    .first()
                    .map(|change| change.to.as_ref().unwrap_or(&change.from).clone());
                Ok(Outcome {
                    changes,
                    select,
                    status: i18n::text("manager.pasted").into(),
                    level: MessageLevel::Info,
                })
            }
            Self::External(_) => {
                unreachable!("external open was handled before directory validation")
            }
        }
    }
}

/// Join a single native basename `name` to canonical `directory`.
fn child_path(directory: &Path, name: &str) -> Result<PathBuf> {
    let mut components = Path::new(name).components();
    ensure!(
        matches!(components.next(), Some(Component::Normal(value)) if value == name)
            && components.next().is_none()
            && !name.starts_with(".nanobug-paste-")
            && (!cfg!(windows)
                || !name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
                    && !name.ends_with([' ', '.'])),
        i18n::text("picker.invalid_name")
    );
    Ok(directory.join(name))
}

/// Verify that the parent of `path` is still the canonical directory originally listed.
fn validate_parent(path: &Path) -> Result<()> {
    let parent = path.parent().context(i18n::text("picker.no_directory"))?;
    ensure!(
        fs::canonicalize(parent)? == parent,
        i18n::text("picker.path_changed")
    );
    Ok(())
}

/// Protect any dirty buffer whose file would be affected by changing `path`.
fn guard_dirty(path: &Path, dirty: &[PathBuf]) -> Result<()> {
    ensure!(
        !dirty.iter().any(|file| file.starts_with(path)),
        i18n::text("manager.unsaved_files")
    );
    Ok(())
}

/// Protect `roots` of open projects from a move or deletion of `path`.
pub(super) fn guard_move(path: &Path, roots: &[PathBuf]) -> Result<()> {
    ensure!(
        !roots.iter().any(|root| root.starts_with(path)),
        i18n::text("picker.open_project_protected")
    );
    Ok(())
}

/// Windows can list and read a file even when another process disallows deletion.
/// Ask for delete access without deleting anything before mutating the first selected path.
#[cfg(windows)]
fn check_delete_access(path: &Path, permanent: bool, request: &Cancellation) -> Result<()> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT,
    };
    let mut queue = vec![path.to_owned()];
    while let Some(path) = queue.pop() {
        require_active(request)?;
        let meta = fs::symlink_metadata(&path)?;
        ensure!(
            meta.is_dir() || !meta.permissions().readonly(),
            i18n::text("picker.path_changed")
        );
        OpenOptions::new()
            .access_mode(DELETE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path)?;
        // Recycling moves the containing folder. A permanent removal visits the children
        // individually, so check those too, without descending into links or junctions.
        if permanent && meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
        {
            for entry in fs::read_dir(&path)? {
                require_active(request)?;
                queue.push(entry?.path());
            }
        }
    }
    Ok(())
}

/// Delete the confirmed selection after checking all `dirty` paths and project `roots`.
fn delete_paths(
    delete: Delete,
    dirty: &[PathBuf],
    roots: &[PathBuf],
    history: Option<&OperationHistory>,
    request: &Cancellation,
) -> Result<Outcome> {
    let mut files = Vec::with_capacity(delete.paths.len());
    for path in &delete.paths {
        require_active(request)?;
        validate_parent(path)?;
        guard_dirty(path, dirty)?;
        guard_move(path, roots)?;
        files.push(Stamp::read(path)?);
        #[cfg(windows)]
        check_delete_access(path, delete.permanent, request)?;
    }
    require_active(request)?;
    let history = history
        .map(|history| {
            history.prepare(
                &delete
                    .paths
                    .iter()
                    .cloned()
                    .map(HistoryOperation::Delete)
                    .collect::<Vec<_>>(),
                "删除文件",
            )
        })
        .transpose()?;
    // A locked history store can keep the backup waiting while a path is replaced.
    // Validate the entire batch again before deleting the first item.
    for file in &files {
        require_active(request)?;
        validate_parent(&file.path)?;
        ensure!(file.unchanged(), i18n::text("picker.path_changed"));
    }
    let mut outcome = Outcome::message(MessageLevel::Info, i18n::text("picker.deleted").into());
    for path in delete.paths {
        if request.is_cancelled() {
            if outcome.changes.is_empty() {
                return Err(Failure::cancelled().into());
            }
            // Preserve the real, already committed prefix for both history and workspace updates.
            outcome.level = MessageLevel::Warning;
            outcome.status = i18n::format(
                "file_actions.delete_stopped",
                &[("count", &outcome.changes.len())],
            );
            break;
        }
        let result = if delete.permanent {
            permanently_delete(&path).map_err(anyhow::Error::from)
        } else {
            trash::delete(&path).map_err(anyhow::Error::from)
        };
        match result {
            Ok(()) => outcome.changes.push(PathChange {
                from: path,
                to: None,
            }),
            Err(error) => {
                outcome.level = MessageLevel::Error;
                outcome.status = i18n::format(
                    "picker.delete_failed",
                    &[("path", &display_path(&path)), ("error", &error)],
                );
                break;
            }
        }
    }
    let successful = (0..outcome.changes.len()).collect::<Vec<_>>();
    Ok(outcome.record_history(history, &successful))
}

/// Remove `path` without following symbolic links.
fn permanently_delete(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        if metadata.file_type().is_symlink_dir() {
            return fs::remove_dir(path);
        }
    }
    if metadata.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rename followed by deletion remains one recoverable lineage with exact original bytes.
    #[test]
    fn picker_rename_and_delete_preserve_history_bytes_and_identity() {
        use nanobug::file_history::{ChangeKind, HistoryStore};
        use std::sync::Arc;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let store = Arc::new(HistoryStore::open(root.join("history")).unwrap());
        let source = root.join("source.txt");
        let target = root.join("renamed.txt");
        fs::write(&source, b"\xef\xbb\xbfexact\r\n").unwrap();
        let mut transfers = FileTransfers::default();
        transfers.set_history(Some(OperationHistory::new(store.clone(), root.clone())));
        let renamed = Operation::Rename(source, "renamed.txt".into()).run(
            Some(&root),
            &mut transfers,
            &[],
            &[],
            &Cancellation::default(),
        );
        assert_eq!(renamed.changes.len(), 1);
        let deleted = Operation::Delete(Delete {
            paths: vec![target.clone()],
            permanent: true,
        })
        .run(
            Some(&root),
            &mut transfers,
            &[],
            &[],
            &Cancellation::default(),
        );
        assert_eq!(deleted.changes.len(), 1);
        let entries = store.list_file(&root, &target).unwrap();
        assert_eq!(entries[0].kind, ChangeKind::Deleted);
        assert!(
            entries
                .iter()
                .all(|entry| entry.file_id == entries[0].file_id)
        );
        assert_eq!(store.read(&entries[0]).unwrap(), b"\xef\xbb\xbfexact\r\n");
    }

    /// A creation already on disk remains a reported success even when publishing its history fails.
    #[test]
    fn picker_history_publication_failure_does_not_hide_created_file() {
        use nanobug::file_history::HistoryStore;
        use std::sync::Arc;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let history_root = root.join("history");
        let store = Arc::new(HistoryStore::open(&history_root).unwrap());
        fs::remove_dir(history_root.join("events")).unwrap();
        fs::write(history_root.join("events"), b"blocked").unwrap();
        let mut transfers = FileTransfers::default();
        transfers.set_history(Some(OperationHistory::new(store, root.clone())));
        let created = Operation::Create("created.txt".into()).run(
            Some(&root),
            &mut transfers,
            &[],
            &[],
            &Cancellation::default(),
        );
        assert_eq!(created.changes.len(), 1);
        assert!(root.join("created.txt").is_file());
        assert_eq!(created.level, MessageLevel::Warning);
    }

    /// A marked batch is validated before a delete can remove even its first item.
    #[test]
    fn delete_guards_dirty_buffers_and_reconciles_removed_paths() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let first = root.join("a.txt");
        let second = root.join("b.txt");
        fs::write(&first, "first").unwrap();
        fs::write(&second, "second").unwrap();
        let paths = vec![first.clone(), second.clone()];
        let mut transfers = FileTransfers::default();
        let deleted = Operation::Delete(Delete {
            paths: paths.clone(),
            permanent: true,
        })
        .run(
            Some(&root),
            &mut transfers,
            std::slice::from_ref(&second),
            &[],
            &Cancellation::default(),
        );
        assert!(deleted.changes.is_empty());
        assert!(first.is_file() && second.is_file());
        let deleted = Operation::Delete(Delete {
            paths,
            permanent: true,
        })
        .run(
            Some(&root),
            &mut transfers,
            &[],
            &[],
            &Cancellation::default(),
        );
        assert_eq!(deleted.changes.len(), 2);
        assert!(!first.exists() && !second.exists());
    }

    #[cfg(windows)]
    #[test]
    fn permanent_delete_checks_descendant_locks_before_removing_the_first_directory() -> Result<()>
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let first = root.join("a");
        let second = root.join("b");
        fs::create_dir(&first)?;
        fs::create_dir(&second)?;
        let path = second.join("locked.txt");
        fs::write(&path, "kept")?;
        let locked = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&path)?;
        let mut transfers = FileTransfers::default();
        let mut delete = || {
            Operation::Delete(Delete {
                paths: vec![first.clone(), second.clone()],
                permanent: true,
            })
            .run(
                Some(&root),
                &mut transfers,
                &[],
                &[],
                &Cancellation::default(),
            )
        };
        assert!(delete().changes.is_empty());
        assert!(first.is_dir());
        assert_eq!(fs::read_to_string(&path)?, "kept");
        drop(locked);
        assert_eq!(delete().changes.len(), 2);
        assert!(!first.exists() && !second.exists());
        Ok(())
    }

    /// Creating and renaming use one basename and never replace a conflicting file.
    #[test]
    fn create_and_rename_reject_traversal_and_collisions() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let first = root.join("a.txt");
        let second = root.join("b.txt");
        fs::write(&first, "first").unwrap();
        fs::write(&second, "second").unwrap();
        let mut transfers = FileTransfers::default();
        let conflict = Operation::Rename(first.clone(), "b.txt".into()).run(
            Some(&root),
            &mut transfers,
            &[],
            &[],
            &Cancellation::default(),
        );
        assert!(conflict.changes.is_empty());
        assert_eq!(conflict.level, MessageLevel::Error);
        assert_eq!(fs::read_to_string(&second).unwrap(), "second");
        assert!(child_path(&root, "../escape").is_err());
        let renamed = Operation::Rename(first, "中文.txt".into()).run(
            Some(&root),
            &mut transfers,
            &[],
            &[],
            &Cancellation::default(),
        );
        assert_eq!(renamed.select, Some(root.join("中文.txt")));
        assert_eq!(renamed.level, MessageLevel::Info);
        assert_eq!(fs::read_to_string(root.join("中文.txt")).unwrap(), "first");
    }
}
