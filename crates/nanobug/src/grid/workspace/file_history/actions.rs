//! Resolve history actions against the current file state before changing any editor buffer.

use super::*;
use crate::grid::windows::{
    file_history::{Comparison, Query, Request, Scope},
    native_panel::Effect,
};
use crate::grid::workspace::layout::Focus;
use gpui::{ClipboardItem, Context, Window};
use nanobug::{document::Document, file_history::HistorySource, i18n};
use std::{io::Read, path::Path};

impl Workspace {
    /// Open history for the focused manager target or current file, falling back to the project.
    pub(in crate::grid::workspace) fn open_file_history(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from_manager = self.projects.active_project().is_some_and(|p| p.focus == Focus::Manager);
        self.open_history_for(from_manager, window, cx);
    }

    /// The activity bar follows Explorer even when a README or another editor has focus.
    pub(in crate::grid::workspace) fn open_history_for(
        &mut self,
        from_manager: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = (|| -> anyhow::Result<_> {
            let project = self
                .projects
                .active_project()
                .ok_or_else(|| anyhow::anyhow!(i18n::text("file_history.no_file")))?;
            let document = &project.editor.vim().doc;
            let manager = from_manager
                .then_some(project.manager.as_ref())
                .flatten()
                .and_then(|manager| manager.tree().entries.get(manager.tree().selected));
            let (path, scope) = if let Some(entry) = manager {
                (
                    entry.path.clone(),
                    if entry.directory {
                        if entry.path == project.root {
                            Scope::Project
                        } else {
                            Scope::Directory
                        }
                    } else {
                        Scope::File
                    },
                )
            } else if let Some(path) = &document.path {
                (path.clone(), Scope::File)
            } else {
                (project.root.clone(), Scope::Project)
            };
            let history_scope = if project.manager.is_none() && scope == Scope::File {
                path.parent().unwrap_or(&project.root).to_owned()
            } else {
                project.root.clone()
            };
            let store = self.file_history.store.clone().ok_or_else(|| {
                anyhow::anyhow!(
                    self.file_history
                        .error
                        .clone()
                        .unwrap_or_else(|| i18n::text("file_history.unavailable").into())
                )
            })?;
            let entries = match scope {
                Scope::File => {
                    let entries = store.list_file(&history_scope, &path)?;
                    let active = document
                        .path
                        .as_deref()
                        .is_some_and(|current| same_path(current, &path));
                    let checkpoint = active && document.modified();
                    if entries.is_empty() {
                        let baseline = if active {
                            Some(document.saved_version().file_bytes())
                        } else {
                            disk_bytes(&path)?
                        };
                        if let Some(bytes) = baseline {
                            store.capture(&history_scope, &path, &bytes, HistorySource::Baseline, None)?;
                        }
                    }
                    if checkpoint {
                        store.capture(
                            &history_scope,
                            &path,
                            &document.file_bytes(),
                            HistorySource::Checkpoint,
                            None,
                        )?;
                    }
                    // A publication can also compact old entries or include another writer's edits.
                    if entries.is_empty() || checkpoint {
                        store.list_file(&history_scope, &path)?
                    } else {
                        entries
                    }
                }
                Scope::Directory => store.list_scope(&history_scope, Some(&path))?,
                Scope::Project => store.list_scope(&history_scope, None)?,
            };
            Ok(HistoryWindow::new(
                history_scope,
                path,
                entries,
                scope,
                project.plugin_scope,
            ))
        })();
        match result {
            Ok(mut history) => {
                self.attach_history_explorer(&mut history, true);
                self.dismiss_activity_surface();
                self.plugins.open = false;
                self.command_window = None;
                self.vim_menu = None;
                self.prefix = None;
                self.file_history.window = Some(history);
                self.sync(window, cx);
            }
            Err(error) => self.warn_file_history(format!("{error:#}"), window, cx),
        }
    }

    /// Match an editor target without replacing the manager's previous selection on open.
    fn attach_history_explorer(&mut self, history: &mut HistoryWindow, opening: bool) {
        let Some(manager) = self.projects.active_mut().manager.as_mut() else { return };
        let previous = manager.tree().entries.get(manager.tree().selected).map(|e| e.path.clone());
        let target = nanobug::filesystem::normalized_path(history.target());
        let root = nanobug::filesystem::normalized_path(&manager.tree().root);
        if let Ok(relative) = target.strip_prefix(root) {
            let path = manager.tree().root.join(relative);
            if !manager.select_path(&path) && path.exists() {
                let _ = manager.reveal_path(&path);
            }
        }
        if opening {
            if let Some(previous) = previous {
                manager.select_path(&previous);
            }
            history.show_explorer(manager);
        } else {
            history.sync_explorer(manager);
        }
    }

    /// Execute queued native actions; browsing never writes a source file.
    pub(in crate::grid::workspace) fn flush_file_history_actions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let effects = self
            .file_history
            .window
            .as_mut()
            .map(|history| std::mem::take(&mut history.pending))
            .unwrap_or_default();
        for effect in effects {
            let result = match effect {
                Effect::Action {
                    action, argument, ..
                } => self.file_history_action(&action, argument, window, cx),
                Effect::Clipboard(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    Ok(())
                }
                Effect::OpenUrl(url) => {
                    cx.open_url(&url);
                    Ok(())
                }
                Effect::Close => {
                    self.file_history.window = None;
                    Ok(())
                }
                Effect::Draft(_) => Ok(()),
            };
            if let Err(error) = result {
                self.warn_file_history(format!("{error:#}"), window, cx);
            }
        }
        self.refresh_footer(cx);
    }

    /// Apply one semantic `action` using its native `argument` and checked current document.
    fn file_history_action(
        &mut self,
        action: &str,
        argument: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let store = self
            .file_history
            .store
            .clone()
            .ok_or_else(|| anyhow::anyhow!(i18n::text("file_history.unavailable")))?;
        let Some(mut history) = self.file_history.window.take() else {
            return Ok(());
        };
        let result = (|| -> anyhow::Result<bool> {
            match history.handle_action(action, &argument)? {
                Request::None => {}
                Request::Close => return Ok(false),
                Request::Browse { path, activate } => {
                    let manager = self.projects.active_mut().manager.as_mut()
                        .ok_or_else(|| anyhow::anyhow!(i18n::text("file_history.stale")))?;
                    anyhow::ensure!(manager.select_path(&path), i18n::text("file_history.stale"));
                    let tree = manager.tree();
                    let directory = tree.entries[tree.selected].directory;
                    let scope = if !directory {
                        Scope::File
                    } else if path == tree.root {
                        Scope::Project
                    } else {
                        Scope::Directory
                    };
                    if directory && activate {
                        manager.key("enter", None);
                    }
                    let entries = match scope {
                        Scope::File => store.list_file(history.project(), &path)?,
                        Scope::Directory => store.list_scope(history.project(), Some(&path))?,
                        Scope::Project => store.list_scope(history.project(), None)?,
                    };
                    history.browse(manager, path, scope, entries, activate && !directory);
                }
                Request::Compare { entry } => {
                    anyhow::ensure!(
                        entry.size <= nanobug::document::MAX_FILE_BYTES as u64,
                        i18n::text("document.file_too_large")
                    );
                    let (path, bytes) = history.load_snapshot(&store, &entry)?;
                    let (current, modified, buffer) =
                        self.history_current_bytes(history.owner(), &path, None)?;
                    checked_text(&bytes)?;
                    let current_text = checked_text(&current)?;
                    let disk = disk_bytes(&path)?;
                    history.show_comparison(Comparison::new(
                        entry, bytes, current, disk, path, modified, buffer,
                    ));
                    history.preload_versions(Arc::clone(&store), current_text);
                }
                Request::Restore => {
                    let detail = history
                        .comparison()
                        .ok_or_else(|| anyhow::anyhow!(i18n::text("file_history.empty")))?;
                    let (current, _, _) = self.history_current_bytes(
                        history.owner(),
                        &detail.path,
                        Some(detail.buffer),
                    )?;
                    anyhow::ensure!(
                        same_path(&store.current_path(&detail.entry)?, &detail.path)
                            && current == detail.current
                            && disk_bytes(&detail.path)? == detail.disk,
                        i18n::text("file_history.stale")
                    );
                    store.capture(
                        history.project(),
                        &detail.path,
                        &current,
                        HistorySource::BeforeRestore,
                        None,
                    )?;
                    self.restore_file_history(
                        history.owner(),
                        detail.buffer,
                        &detail.path,
                        detail.restore_bytes(),
                    )?;
                    return Ok(false);
                }
                Request::OpenSnapshot => {
                    let detail = history
                        .comparison()
                        .ok_or_else(|| anyhow::anyhow!(i18n::text("file_history.select_first")))?;
                    let document = Document::new(&checked_text(&detail.bytes)?);
                    let buffer = crate::grid::windows::editor::Buffer::read_only_document(document);
                    let editor = &mut self.projects.active_mut().editor;
                    let index = editor.retain_buffer_view(buffer);
                    let id = editor.buffers()[index].id;
                    editor.select_buffer(id, self.scroll_epoch.elapsed().as_secs_f64());
                    return Ok(false);
                }
                Request::Checkpoint { path, entry, label } => {
                    let path = if let Some(entry) = entry {
                        store.current_path(&entry)?
                    } else {
                        path
                    };
                    let (bytes, _, buffer) =
                        self.history_current_bytes(history.owner(), &path, None)?;
                    anyhow::ensure!(
                        buffer.is_some() || disk_bytes(&path)?.is_some(),
                        i18n::text("file_history.missing_checkpoint")
                    );
                    store.capture(
                        history.project(),
                        &path,
                        &bytes,
                        HistorySource::ManualLabel,
                        Some(&label),
                    )?;
                    history.set_entries(query_entries(&store, &history)?);
                }
                Request::FocusFile(entry) => {
                    history.focus_file(store.current_path(&entry)?);
                    self.attach_history_explorer(&mut history, false);
                    history.set_entries(query_entries(&store, &history)?);
                }
                Request::Refresh => {
                    self.attach_history_explorer(&mut history, false);
                    history.set_entries(query_entries(&store, &history)?);
                }
            }
            Ok(true)
        })();
        match result {
            Ok(false) => {
                self.sync(window, cx);
                Ok(())
            }
            Ok(true) => {
                self.file_history.window = Some(history);
                Ok(())
            }
            Err(error) => {
                history.action_failed();
                self.file_history.window = Some(history);
                Err(error)
            }
        }
    }

    /// Read only the opening project's buffer. `expected` pins a prior buffer number or disk-only preview.
    fn history_current_bytes(
        &self,
        owner: u64,
        path: &Path,
        expected: Option<Option<u64>>,
    ) -> anyhow::Result<(Vec<u8>, bool, Option<u64>)> {
        let stale = i18n::text("file_history.stale");
        let project = self
            .projects
            .ordered()
            .find(|project| project.plugin_scope == owner)
            .ok_or_else(|| anyhow::anyhow!(stale))?;
        let buffers = project.session_buffer_entries();
        let matches = |number: u64, buffer: &crate::grid::windows::editor::Buffer| {
            project.session_buffer_loaded(number)
                && buffer.supports_shared_view()
                && buffer
                    .vim
                    .doc
                    .path
                    .as_deref()
                    .is_some_and(|current| same_path(current, path))
        };
        let number = if let Some(Some(number)) = expected {
            anyhow::ensure!(
                buffers
                    .get(&number)
                    .is_some_and(|buffer| matches(number, buffer)),
                stale
            );
            Some(number)
        } else {
            let candidates: Vec<_> = buffers
                .iter()
                .filter(|(number, buffer)| matches(**number, buffer))
                .map(|(number, _)| *number)
                .collect();
            if expected == Some(None) {
                anyhow::ensure!(candidates.is_empty(), stale);
                None
            } else {
                let active = project.editor.vim().doc.buffer_number();
                if candidates.contains(&active) {
                    Some(active)
                } else {
                    anyhow::ensure!(candidates.len() <= 1, stale);
                    candidates.first().copied()
                }
            }
        };
        if let Some(number) = number {
            let document = &buffers[&number].vim.doc;
            Ok((document.file_bytes(), document.modified(), Some(number)))
        } else {
            Ok((disk_bytes(path)?.unwrap_or_default(), false, None))
        }
    }

    /// Apply validated bytes to the exact previewed project and buffer, never another path match.
    fn restore_file_history(
        &mut self,
        owner: u64,
        buffer: Option<u64>,
        path: &Path,
        bytes: &[u8],
    ) -> anyhow::Result<()> {
        checked_text(bytes)?;
        let stale = i18n::text("file_history.stale");
        let tab = self
            .projects
            .indexed()
            .find(|(_, project)| project.plugin_scope == owner)
            .map(|(tab, _)| tab)
            .ok_or_else(|| anyhow::anyhow!(stale))?;
        if !path.exists() {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?;
            use std::io::Write;
            file.write_all(bytes)?;
            file.sync_all()?;
            nanobug::filesystem::changes::record_changed(path);
        }
        self.projects.select(tab);
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let project = self.projects.active_mut();
        if let Some(number) = buffer {
            anyhow::ensure!(project.select_session_buffer(number, now), stale);
        } else {
            project.open_editor_file(path.to_owned(), now)?;
        }
        let document = &project.editor.vim().doc;
        anyhow::ensure!(
            document
                .path
                .as_deref()
                .is_some_and(|current| same_path(current, path))
                && buffer.is_none_or(|number| number == document.buffer_number()),
            stale
        );
        project.editor.restore_history_bytes(bytes)?;
        project.focus_pane(Focus::Editor);
        Ok(())
    }
}

/// Preserve presence separately from contents so a newly created empty file fails stale checks.
fn disk_bytes(path: &Path) -> anyhow::Result<Option<Vec<u8>>> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let limit = nanobug::document::MAX_FILE_BYTES;
    anyhow::ensure!(
        file.metadata()?.len() <= limit as u64,
        i18n::text("document.file_too_large")
    );
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() <= limit, i18n::text("document.file_too_large"));
    Ok(Some(bytes))
}

/// Match ordinary and verbatim Windows paths even after deletion, following history's case rule.
fn same_path(left: &Path, right: &Path) -> bool {
    let left = nanobug::filesystem::normalized_path(left);
    let right = nanobug::filesystem::normalized_path(right);
    #[cfg(windows)]
    {
        left.to_string_lossy().to_lowercase() == right.to_string_lossy().to_lowercase()
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

/// Decode a supported historical text version without silently replacing invalid bytes.
fn checked_text(bytes: &[u8]) -> anyhow::Result<String> {
    anyhow::ensure!(
        bytes.len() <= nanobug::document::MAX_FILE_BYTES,
        i18n::text("document.file_too_large")
    );
    let text = std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))?;
    anyhow::ensure!(!text.contains('\0'), i18n::text("document.binary_file"));
    Ok(text.replace("\r\n", "\n"))
}

/// Execute the window's read-only query through the workspace-owned store.
fn query_entries(
    store: &HistoryStore,
    history: &HistoryWindow,
) -> anyhow::Result<Vec<nanobug::file_history::HistoryEntry>> {
    match history.query() {
        Query::File(path) => store.list_file(history.project(), path),
        Query::Directory(path) => store.list_scope(history.project(), Some(path)),
        Query::Project => store.list_scope(history.project(), None),
    }
}
