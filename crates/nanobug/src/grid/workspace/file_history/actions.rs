//! Resolve history actions against the current file state before changing any editor buffer.

use super::*;
use crate::grid::windows::{
    file_history::{Request, Scope},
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
        let from_manager = self
            .projects
            .active_project()
            .is_some_and(|p| p.focus == Focus::Manager);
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
            self.file_history.store.as_ref().ok_or_else(|| {
                anyhow::anyhow!(
                    self.file_history
                        .error
                        .clone()
                        .unwrap_or_else(|| i18n::text("file_history.unavailable").into())
                )
            })?;
            Ok(HistoryWindow::new(
                history_scope,
                path,
                Vec::new(),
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
                self.file_history.close();
                self.request_history_index(&mut history, loading::Index::Open, window, cx);
                self.file_history.window = Some(history);
                self.sync(window, cx);
            }
            Err(error) => self.warn_file_history(format!("{error:#}"), window, cx),
        }
    }

    /// Match an editor target without replacing the manager's previous selection on open.
    pub(super) fn attach_history_explorer(&mut self, history: &mut HistoryWindow, opening: bool) {
        let Some(manager) = self.projects.active_mut().manager.as_mut() else {
            return;
        };
        let previous = manager
            .tree()
            .entries
            .get(manager.tree().selected)
            .map(|e| e.path.clone());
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

    /// Scrolling can move a list caret as each animation frame reaches the viewport edge.
    pub(in crate::grid::workspace) fn follow_history_scroll(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(history) = self.file_history.window.as_mut() {
            let effects = history.panel.take_scroll_selections();
            if !effects.is_empty() {
                history.pending.extend(effects);
                self.flush_file_history_actions(window, cx);
                self.sync_native_plugin_panel();
            }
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
                    self.file_history.close();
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
            if action == "cancel" {
                self.file_history.restore = None;
            }
            match history.handle_action(action, &argument)? {
                Request::None => {}
                Request::Close => return Ok(false),
                Request::Browse { path, activate } => {
                    let manager = self
                        .projects
                        .active_mut()
                        .manager
                        .as_mut()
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
                    let enter_list = if argument["wheel"] == true {
                        history.panel.focus() == "history"
                    } else {
                        activate && !directory
                    };
                    history.browse(manager, path, scope);
                    let mode = if enter_list {
                        loading::Index::Refresh
                    } else {
                        loading::Index::Explorer
                    };
                    self.request_history_index(&mut history, mode, window, cx);
                }
                Request::Compare { entry } => {
                    self.request_history_preview(&mut history, entry, window, cx);
                }
                Request::Prepare { entries, before } => {
                    let plan = self.prepare_history_plan(&store, &history, entries, before)?;
                    history.review_restore(plan.review());
                    self.file_history.restore = Some(plan);
                }
                Request::Recheck(options) => {
                    let mut plan = self
                        .file_history
                        .restore
                        .take()
                        .ok_or_else(|| anyhow::anyhow!(i18n::text("file_history.stale")))?;
                    self.update_restore_options(&mut plan, options);
                    history.review_restore(plan.review());
                    self.file_history.restore = Some(plan);
                }
                Request::ApplyPlan { skip, save } => {
                    let mut plan = self
                        .file_history
                        .restore
                        .take()
                        .ok_or_else(|| anyhow::anyhow!(i18n::text("file_history.stale")))?;
                    if self.apply_history_plan(&store, &history, &mut plan, skip, save)? {
                        return Ok(false);
                    }
                    history.review_restore(plan.review());
                    self.file_history.restore = Some(plan);
                }
                Request::Restore { save, options } => {
                    let detail = history
                        .comparison()
                        .ok_or_else(|| anyhow::anyhow!(i18n::text("file_history.empty")))?;
                    let mut plan = self.prepare_history_plan(
                        &store,
                        &history,
                        vec![detail.entry.clone()],
                        detail.restore_before,
                    )?;
                    plan.single(detail.restore_bytes());
                    self.update_restore_options(&mut plan, options);
                    if !self.apply_history_plan(&store, &history, &mut plan, false, save)? {
                        anyhow::bail!("{}", plan.failure());
                    }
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
                    self.request_history_index(&mut history, loading::Index::Refresh, window, cx);
                }
                Request::FocusFile(entry) => {
                    self.request_history_index(
                        &mut history,
                        loading::Index::Focus(Box::new(entry)),
                        window,
                        cx,
                    );
                }
                Request::Refresh => {
                    self.attach_history_explorer(&mut history, false);
                    self.request_history_index(&mut history, loading::Index::Refresh, window, cx);
                }
            }
            Ok(true)
        })();
        match result {
            Ok(false) => {
                self.file_history.close();
                self.sync(window, cx);
                Ok(())
            }
            Ok(true) => {
                if !history.loading() {
                    self.file_history.reads.cancel();
                }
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

    pub(super) fn history_document_version(
        &self,
        owner: u64,
        number: Option<u64>,
    ) -> Option<(u64, u64, u64)> {
        let project = self.projects.ordered().find(|p| p.plugin_scope == owner)?;
        let document = &project.session_buffer(number?)?.vim.doc;
        Some((
            document.opening,
            document.revision,
            document.save_generation(),
        ))
    }

    /// Read only the opening project's buffer. `expected` pins a prior buffer number or disk-only preview.
    pub(super) fn history_current_bytes(
        &self,
        owner: u64,
        path: &Path,
        expected: Option<Option<u64>>,
    ) -> anyhow::Result<(Vec<u8>, bool, Option<u64>)> {
        self.history_current_with(owner, path, expected, || {
            Ok(disk_bytes(path)?.unwrap_or_default())
        })
    }

    /// Preview workers supply an already sampled disk image. Read the live document only at delivery.
    pub(super) fn history_current_with(
        &self,
        owner: u64,
        path: &Path,
        expected: Option<Option<u64>>,
        fallback: impl FnOnce() -> anyhow::Result<Vec<u8>>,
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
            Ok((fallback()?, false, None))
        }
    }
}

/// Preserve presence separately from contents so a newly created empty file fails stale checks.
pub(super) fn disk_bytes(path: &Path) -> anyhow::Result<Option<Vec<u8>>> {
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
pub(super) fn same_path(left: &Path, right: &Path) -> bool {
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
pub(super) fn checked_text(bytes: &[u8]) -> anyhow::Result<String> {
    anyhow::ensure!(
        bytes.len() <= nanobug::document::MAX_FILE_BYTES,
        i18n::text("document.file_too_large")
    );
    let text = std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))?;
    anyhow::ensure!(!text.contains('\0'), i18n::text("document.binary_file"));
    Ok(text.replace("\r\n", "\n"))
}
