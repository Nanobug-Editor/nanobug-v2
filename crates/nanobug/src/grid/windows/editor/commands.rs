//! Buffer opening, saving and reconciliation after filesystem changes.

use super::{Buffer, EditorWindow};
use crate::grid::windows::PathChange;
use nanobug::document::Document;
use std::path::PathBuf;

impl EditorWindow {
    /// Consume one live preview failure without placing its diagnostic inside the content canvas.
    pub(in crate::grid) fn take_file_resource_error(&mut self) -> Option<(u64, String)> {
        self.buffers.iter_mut().find_map(|buffer| {
            buffer
                .file_surface
                .as_mut()?
                .take_error()
                .map(|error| (buffer.vim.doc.buffer_number(), error))
        })
    }

    /// Invalidate live preview data for `path` while preserving each view's independent controls.
    pub(in crate::grid) fn invalidate_file_resource(&mut self, path: &std::path::Path) {
        for buffer in &mut self.buffers {
            if buffer
                .vim
                .doc
                .path
                .as_deref()
                .is_some_and(|current| nanobug::filesystem::normalized_path(current) == path)
                && let Some(surface) = &mut buffer.file_surface
            {
                surface.invalidate();
            }
        }
    }

    /// Apply historical `bytes` to the active document as one ordinary editor operation.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn restore_history_bytes(&mut self, bytes: &[u8]) -> anyhow::Result<()> {
        let mut result = Ok(());
        self.edit(|vim, _| {
            result = vim.doc.restore_history_bytes(bytes);
            nanobug::vim::Action::None
        });
        result
    }

    /// Attach `store` with project `scope` (or standalone paths) and drain initial background writes.
    pub(in crate::grid) fn attach_file_history(
        &mut self,
        store: std::sync::Arc<nanobug::file_history::HistoryStore>,
        scope: Option<PathBuf>,
    ) -> Vec<nanobug::document::HistoryBaseline> {
        self.file_history = Some((store.clone(), scope.clone()));
        for buffer in &mut self.buffers {
            if buffer.supports_shared_view() {
                self.history_baselines.extend(
                    buffer
                        .vim
                        .doc
                        .attach_history_deferred(store.clone(), scope.clone()),
                );
            }
        }
        std::mem::take(&mut self.history_baselines)
    }

    /// Format command or search input with preedit and any completion output after the prompt.
    pub(in crate::grid) fn command_text(&self) -> String {
        self.vim()
            .command_display(&self.composition.text, self.register())
            .0
    }

    /// Command-line text up to the logical caret, for the IME candidate anchor.
    pub(in crate::grid) fn command_caret_text(&self) -> String {
        let (mut text, caret) = self
            .vim()
            .command_display(&self.composition.text, self.register());
        text.truncate(caret);
        text
    }

    /// Open `path` at animation time `now`, reusing an existing buffer and retaining unsaved text.
    pub(in crate::grid) fn open(&mut self, path: PathBuf, now: f64) -> anyhow::Result<()> {
        self.open_shared(path, None, now)
    }

    /// Open a matching `view` from this Session, or load `path` on a fresh buffer.
    pub(in crate::grid) fn open_shared(
        &mut self,
        path: PathBuf,
        view: Option<Buffer>,
        now: f64,
    ) -> anyhow::Result<()> {
        let previous = self.buffer().id;
        let replace_empty = self.buffers.len() == 1
            && !self.buffer().pinned()
            && self.terminal().is_none()
            && self.buffer().vim.doc.path.is_none()
            && self.buffer().vim.doc.text.is_empty()
            && !self.buffer().vim.doc.modified();
        let index = self.open_buffer(path, view)?;
        let id = self.buffers[index].id;
        self.select_buffer(id, now);
        if replace_empty && previous != id {
            self.remove_buffer_tab(previous, now);
        }
        self.composition.clear();
        Ok(())
    }

    /// Find or load a buffer for `path` in this window.
    fn open_buffer(&mut self, path: PathBuf, view: Option<Buffer>) -> anyhow::Result<usize> {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        if let Some(index) = self
            .buffers
            .iter()
            .position(|buffer| buffer.vim.doc.path.as_ref() == Some(&path))
        {
            return Ok(index);
        } else {
            let buffer = match view {
                Some(view) => view,
                None => Buffer::new(Document::open(&path)?),
            };
            self.push_buffer(buffer);
        }
        Ok(self.buffers.len() - 1)
    }

    /// Retain a prepared `doc` in this window without changing focus or doing disk I/O.
    pub(in crate::grid) fn retain_document(&mut self, doc: Document) -> usize {
        self.retain_buffer_view(Buffer::new(doc))
    }

    /// Retain a new `view` of a Session buffer without changing the active label.
    pub(in crate::grid) fn retain_buffer_view(&mut self, view: Buffer) -> usize {
        let mut view = view;
        let pinned = std::mem::take(&mut view.pinned);
        let id = view.id;
        self.push_buffer(view);
        if !pinned {
            return self.buffers.len() - 1;
        }
        self.set_tab_pinned(id, true);
        self.buffer_index(id).unwrap()
    }

    /// Synchronize shared text, file names, and dirty status before consuming this pane's state.
    pub(in crate::grid) fn refresh_shared_documents(&mut self) {
        for buffer in &mut self.buffers {
            let previous = buffer.vim.doc.path.clone();
            buffer.refresh_shared_document();
            if buffer.vim.doc.path != previous {
                let doc = &buffer.vim.doc;
                self.jump_history
                    .update_path(doc.opening, doc.path.as_deref());
            }
        }
    }

    /// Reuse a restored buffer for each canonical filename while keeping window view state.
    pub(in crate::grid) fn join_restored_buffers(
        &mut self,
        owners: &mut std::collections::HashMap<PathBuf, Buffer>,
    ) {
        use std::collections::hash_map::Entry;
        for buffer in &mut self.buffers {
            let Some(path) = buffer
                .vim
                .doc
                .path
                .clone()
                .filter(|_| buffer.supports_file_view())
            else {
                continue;
            };
            match owners.entry(path) {
                Entry::Occupied(owner) => {
                    let source = owner.get();
                    buffer.vim.doc.join_buffer(&source.vim.doc);
                    buffer.share_buffer_options(source);
                    buffer.file_surface = source
                        .file_surface
                        .as_ref()
                        .map(super::file_surface::FileSurface::shared_view);
                }
                Entry::Vacant(entry) => {
                    entry.insert(buffer.shared_view());
                }
            }
        }
    }

    /// Remove all local labels for the shared buffer `number`.
    pub(in crate::grid) fn remove_session_buffer(&mut self, number: u64) -> bool {
        let before = self.buffers.len();
        let was_active = self.buffer().id;
        self.buffers
            .retain(|buffer| buffer.vim.doc.buffer_number() != number);
        let changed = self.buffers.len() != before;
        if changed {
            self.reconcile_buffers(was_active);
        }
        changed
    }

    /// Move buffer `index` to another tab, retaining a valid editor in this tab.
    pub(in crate::grid) fn take_buffer(&mut self, index: usize) -> Buffer {
        let was_active = self.buffer().id;
        let mut buffer = self.buffers.remove(index);
        buffer.vim.cancel_pending();
        if let Some(surface) = &mut buffer.file_surface {
            surface.release();
        }
        self.reconcile_buffers(was_active);
        buffer
    }

    /// Save buffer `index` to `path` or its filename, returning the path whose transfer history is stale.
    /// `exclusive` requires an explicit, vacant destination.
    pub(in crate::grid) fn save(
        &mut self,
        index: usize,
        path: Option<PathBuf>,
        exclusive: bool,
    ) -> anyhow::Result<Option<PathBuf>> {
        anyhow::ensure!(
            !self.buffers[index].vim.doc.is_file_surface(),
            nanobug::i18n::text("editor.read_only_preview")
        );
        let doc = &mut self.buffers[index].vim.doc;
        doc.refresh_shared();
        let previous = doc.path.clone();
        let dirty = doc.modified();
        if exclusive {
            doc.save_new(path.as_deref().expect("explicit save target"))?;
        } else {
            doc.save(path.as_deref())?;
        }
        if doc.path != previous {
            self.jump_history
                .update_path(doc.opening, doc.path.as_deref());
        }
        Ok(if dirty || doc.path != previous {
            doc.path.clone()
        } else {
            None
        })
    }

    /// Restore the saved state of buffer `index` in every Session view.
    pub(in crate::grid) fn discard(&mut self, index: usize) {
        let buffer = &mut self.buffers[index];
        buffer.vim.discard_changes();
        buffer.set_presentation(None);
    }

    /// Files with unsaved edits must not be overwritten by manager transfers.
    pub(in crate::grid) fn dirty_paths(&self) -> Vec<PathBuf> {
        self.buffers
            .iter()
            .filter(|buffer| buffer.vim.doc.modified())
            .filter_map(|buffer| buffer.vim.doc.path.clone())
            .collect()
    }

    /// Include unnamed modified buffers when guarding application exit.
    pub(in crate::grid) fn modified(&self) -> bool {
        self.buffers.iter().any(|buffer| buffer.vim.doc.modified())
    }

    /// Retarget one verified external move without closing a separate destination buffer.
    pub(in crate::grid) fn relocate_observed_buffer(
        &mut self,
        number: u64,
        path: &std::path::Path,
    ) {
        for buffer in &mut self.buffers {
            if buffer.vim.doc.buffer_number() != number {
                continue;
            }
            buffer.vim.doc.relocate(path.to_owned());
            if buffer.vim.doc.is_file_surface() {
                buffer.reset_file_surface();
            }
            let doc = &buffer.vim.doc;
            self.jump_history
                .update_path(doc.opening, doc.path.as_deref());
        }
    }

    /// Retarget buffers after moves in `changes` and drop stale views of replaced paths.
    /// Return whether changes were applied, requiring the workspace to rebase its cursor.
    pub(in crate::grid) fn apply_path_changes(&mut self, changes: &[PathChange]) -> bool {
        if changes.is_empty() {
            return false;
        }
        let was_active = self.buffer().id;
        self.buffers.retain_mut(|buffer| {
            if let Some((change, relative)) = buffer.vim.doc.path.as_ref().and_then(|path| {
                changes.iter().find_map(|change| {
                    path.strip_prefix(&change.from)
                        .ok()
                        .map(|relative| (change, relative))
                })
            }) {
                if let Some(to) = &change.to {
                    let path = if relative.as_os_str().is_empty() {
                        to.clone()
                    } else {
                        to.join(relative)
                    };
                    buffer.vim.doc.relocate(path);
                    if buffer.vim.doc.is_file_surface() {
                        buffer.reset_file_surface();
                    }
                    let doc = &buffer.vim.doc;
                    self.jump_history
                        .update_path(doc.opening, doc.path.as_deref());
                    return true;
                }
            } else if !buffer.vim.doc.path.as_ref().is_some_and(|path| {
                changes
                    .iter()
                    .any(|change| change.to.as_ref().is_some_and(|to| path.starts_with(to)))
            }) {
                return true;
            }
            false
        });
        self.reconcile_buffers(was_active);
        true
    }

    /// Remove a file label and its buffer after the caller resolves unsaved changes.
    pub(in crate::grid) fn remove_buffer_tab(&mut self, id: u64, _now: f64) -> bool {
        let Some(index) = self.buffer_index(id) else {
            return false;
        };
        self.take_buffer(index);
        true
    }

    /// Preserve the active buffer when possible, otherwise select its neighbor or create a blank.
    fn reconcile_buffers(&mut self, was_active: u64) {
        if self.buffers.is_empty() {
            self.push_buffer(Buffer::new(Document::new("")));
        }
        let active = self.buffer_index(was_active);
        self.active = active.unwrap_or_else(|| self.active.min(self.buffers.len() - 1));
        self.alternate = self.alternate.filter(|&id| {
            self.buffer_index(id)
                .is_some_and(|index| index != self.active)
        });
        if active.is_none() {
            self.reset_buffer_input();
        }
    }
}
