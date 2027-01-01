//! Shared buffers in a Session and the independent views that display them.

use super::{EditorWindow, PaneId, Project};
use crate::grid::windows::{editor::Buffer, terminal::Terminal};
use nanobug::document::Document;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

/// Buffer state retained by a Session without placing a label in a pane.
pub(super) struct DetachedBuffer {
    view: Buffer,
    loaded: bool,
    initial_line: Option<usize>,
}

impl Project {
    /// Apply successful host operations to loaded or unloaded buffers without a visible label.
    pub(in crate::grid::workspace) fn reconcile_detached_paths(
        &mut self,
        changes: &[nanobug::filesystem::PathChange],
    ) {
        for change in changes {
            self.detached_buffers.retain(|_, entry| {
                let Some(path) = entry.view.vim.doc.path.as_ref() else {
                    return true;
                };
                let Ok(relative) = path.strip_prefix(&change.from) else {
                    return true;
                };
                let Some(destination) = &change.to else {
                    return false;
                };
                let path = if relative.as_os_str().is_empty() {
                    destination.clone()
                } else {
                    destination.join(relative)
                };
                entry.view.vim.doc.relocate(path);
                true
            });
        }
    }

    /// Consume a resource failure from any retained pane for the workspace notification adapter.
    pub(in crate::grid::workspace) fn take_file_resource_error(&mut self) -> Option<(u64, String)> {
        self.editor.take_file_resource_error().or_else(|| {
            self.inactive_editors
                .values_mut()
                .find_map(|editor| editor.take_file_resource_error())
        })
    }

    /// Notify every retained image view of one live resource's changed version.
    pub(in crate::grid::workspace) fn invalidate_file_resource(&mut self, path: &Path) {
        self.editor.invalidate_file_resource(path);
        for editor in self.inactive_editors.values_mut() {
            editor.invalidate_file_resource(path);
        }
    }

    /// Keep all views of `number` and their local navigation while its verified path moves.
    pub(in crate::grid::workspace) fn relocate_observed_buffer(
        &mut self,
        number: u64,
        path: &Path,
    ) {
        self.editor.relocate_observed_buffer(number, path);
        for editor in self.inactive_editors.values_mut() {
            editor.relocate_observed_buffer(number, path);
        }
        if let Some(entry) = self.detached_buffers.get_mut(&number) {
            entry.view.vim.doc.relocate(path.to_owned());
        }
    }

    /// Attach `store` to retained Session buffers and return their initial history writes.
    pub(in crate::grid::workspace) fn attach_file_history(
        &mut self,
        store: std::sync::Arc<nanobug::file_history::HistoryStore>,
    ) -> Vec<nanobug::document::HistoryBaseline> {
        let scope = self.manager.as_ref().map(|_| self.root.clone());
        let mut baselines = self
            .editor
            .attach_file_history(store.clone(), scope.clone());
        for editor in self.inactive_editors.values_mut() {
            baselines.extend(editor.attach_file_history(store.clone(), scope.clone()));
        }
        for buffer in self.detached_buffers.values_mut() {
            if buffer.view.supports_shared_view() {
                baselines.extend(
                    buffer
                        .view
                        .vim
                        .doc
                        .attach_history_deferred(store.clone(), scope.clone()),
                );
            }
        }
        baselines
    }

    /// Consume one failure from any retained file buffer for a passive workspace toast.
    pub(in crate::grid::workspace) fn take_file_history_error(&self) -> Option<String> {
        self.session_buffer_entries()
            .values()
            .find_map(|buffer| buffer.vim.doc.take_history_error())
    }

    /// Forward a committed preferences page to every retained editor and hidden buffer.
    pub(in crate::grid::workspace) fn follow_vim_preferences(
        &mut self,
        next: &nanobug::vim::VimOptions,
        changes: &[(String, serde_json::Value)],
    ) {
        self.editor.follow_vim_preferences(next, changes);
        for editor in self.inactive_editors.values_mut() {
            editor.follow_vim_preferences(next, changes);
        }
        for buffer in self.terminal_buffers.values_mut() {
            buffer.vim.follow_preferences(next, changes);
        }
        for buffer in self.detached_buffers.values_mut() {
            buffer.view.vim.follow_preferences(next, changes);
        }
    }
    /// Remember a filename and assign its stable number without reading the file.
    pub(in crate::grid::workspace) fn list_unloaded_file(
        &mut self,
        path: PathBuf,
        line: Option<usize>,
    ) -> u64 {
        if let Some(number) = self
            .session_buffer_entries()
            .into_iter()
            .find_map(|(number, view)| view.matches_editor_path(&path).then_some(number))
        {
            return number;
        }
        let mut doc = Document::new("");
        doc.set_ex_filename(Some(path));
        let number = doc.buffer_number();
        self.detached_buffers.insert(
            number,
            DetachedBuffer {
                view: Buffer::unloaded(doc),
                loaded: false,
                initial_line: line,
            },
        );
        number
    }

    /// Resolve an already listed filename, including unloaded entries.
    pub(in crate::grid::workspace) fn number_for_path(&self, path: &Path) -> Option<u64> {
        self.session_buffer_entries()
            .into_iter()
            .find_map(|(number, view)| {
                (view.vim.doc.path.as_deref() == Some(path)).then_some(number)
            })
    }

    /// Read an unloaded buffer on its first use, retaining its original number.
    pub(in crate::grid::workspace) fn load_detached_buffer(
        &mut self,
        number: u64,
    ) -> anyhow::Result<()> {
        if let Some(entry) = self
            .detached_buffers
            .get_mut(&number)
            .filter(|entry| !entry.loaded)
        {
            if entry.view.vim.doc.path.is_some() {
                entry.view.load_file_contents()?;
            }
            if let Some(line) = entry.initial_line.take() {
                let doc = &mut entry.view.vim.doc;
                doc.cursor = doc.starts[line.saturating_sub(1).min(doc.starts.len() - 1)];
            }
            entry.loaded = true;
        }
        Ok(())
    }

    /// Materialize a previously listed filename before reusing its shared document.
    pub(super) fn load_detached_path(&mut self, path: &Path) -> anyhow::Result<()> {
        let number = self.detached_buffers.iter().find_map(|(&number, entry)| {
            (entry.view.vim.doc.path.as_deref() == Some(path) && !entry.loaded).then_some(number)
        });
        if let Some(number) = number {
            self.load_detached_buffer(number)?;
        }
        Ok(())
    }

    /// Report whether a listed buffer has loaded data to display.
    pub(in crate::grid::workspace) fn session_buffer_loaded(&self, number: u64) -> bool {
        self.detached_buffers
            .get(&number)
            .is_none_or(|entry| entry.loaded)
    }

    /// Apply `:noswapfile` only to editable buffers first materialized after `before` was collected.
    pub(in crate::grid::workspace) fn disable_swap_for_new_buffers(
        &mut self,
        before: &HashSet<u64>,
    ) {
        for editor in std::iter::once(&mut self.editor).chain(self.inactive_editors.values_mut()) {
            for index in 0..editor.buffers().len() {
                let buffer = &editor.buffers()[index];
                if buffer.supports_shared_view()
                    && !before.contains(&buffer.vim.doc.buffer_number())
                {
                    editor.edit_buffer(index, |vim, _| {
                        vim.disable_swapfile();
                        nanobug::vim::Action::None
                    });
                }
            }
        }
        for (id, entry) in &mut self.detached_buffers {
            if entry.loaded && !before.contains(id) {
                entry.view.vim.disable_swapfile();
            }
        }
    }

    /// Visit retained text for close and write-all, including buffers without any label.
    pub(in crate::grid::workspace) fn detached_documents(&self) -> impl Iterator<Item = &Document> {
        self.detached_buffers
            .values()
            .filter(|entry| entry.loaded)
            .map(|entry| &entry.view.vim.doc)
    }

    /// Save may clear the retained view's write protection after a successful forced write.
    pub(super) fn detached_buffer_mut(&mut self, number: u64) -> Option<&mut Buffer> {
        Some(&mut self.detached_buffers.get_mut(&number)?.view)
    }

    /// Mutate detached text by its stable buffer number.
    pub(in crate::grid::workspace) fn detached_document_mut(
        &mut self,
        number: u64,
    ) -> Option<&mut Document> {
        Some(&mut self.detached_buffer_mut(number)?.vim.doc)
    }

    /// Remove a buffer together with its file marks and window navigation references.
    pub(in crate::grid::workspace) fn wipe_session_buffer(&mut self, number: u64, now: f64) {
        let Some(buffer) = self.session_buffer(number) else {
            return;
        };
        let path = buffer.vim.doc.path.clone();
        self.file_marks.forget_buffer(number, path.as_deref());
        for editor in std::iter::once(&mut self.editor).chain(self.inactive_editors.values_mut()) {
            editor.forget_buffer_positions(number, path.as_deref());
        }
        self.remove_session_buffer(number, now);
    }

    /// Keep the text of a closing editor's buffers available even without pane labels.
    pub(in crate::grid::workspace) fn retain_hidden_editor(&mut self, pane: PaneId) {
        let views = self
            .editor_by_id(pane)
            .into_iter()
            .flat_map(EditorWindow::buffers)
            .filter(|buffer| buffer.supports_file_view())
            .map(|buffer| (buffer.vim.doc.buffer_number(), buffer.shared_view()))
            .collect::<Vec<_>>();
        for (number, view) in views {
            self.detached_buffers.insert(
                number,
                DetachedBuffer {
                    view,
                    loaded: true,
                    initial_line: None,
                },
            );
        }
    }

    /// Retain and remove the outgoing label after a successful `:hide {cmd}` file change.
    pub(in crate::grid::workspace) fn detach_active_label(&mut self, id: u64, now: f64) {
        let Some(index) = self.editor.buffer_index(id) else {
            return;
        };
        let buffer = &self.editor.buffers()[index];
        if buffer.supports_file_view() {
            let number = buffer.vim.doc.buffer_number();
            let view = self.editor.take_buffer(index);
            self.detached_buffers.insert(
                number,
                DetachedBuffer {
                    view,
                    loaded: true,
                    initial_line: None,
                },
            );
        } else if buffer.terminal().is_some() {
            self.editor.remove_buffer_tab(id, now);
        }
    }

    /// Drop file contents and labels while leaving the number available for reopening.
    pub(in crate::grid::workspace) fn unload_session_buffer(
        &mut self,
        number: u64,
        now: f64,
    ) -> bool {
        let Some(mut view) = self
            .session_buffer(number)
            .filter(|view| view.supports_file_view())
            .map(Buffer::shared_view)
        else {
            return self.remove_session_buffer(number, now);
        };
        self.remove_session_buffer(number, now);
        view.unload_file_contents();
        self.detached_buffers.insert(
            number,
            DetachedBuffer {
                view,
                loaded: false,
                initial_line: None,
            },
        );
        true
    }

    /// List one pane and index per buffer that has a label, in stable Ex number order.
    #[cfg(test)]
    pub(in crate::grid::workspace) fn session_buffers(&self) -> Vec<(PaneId, usize)> {
        let mut buffers = BTreeMap::new();
        for (pane, editor) in self.editors() {
            for (index, buffer) in editor.buffers().iter().enumerate() {
                let number = buffer.vim.doc.buffer_number();
                if pane == self.active_editor_id() {
                    buffers.insert(number, (pane, index));
                } else {
                    buffers.entry(number).or_insert((pane, index));
                }
            }
        }
        buffers.into_values().collect()
    }

    /// Find the buffer by its stable number, including terminals with no remaining labels.
    pub(in crate::grid::workspace) fn session_buffer(&self, number: u64) -> Option<&Buffer> {
        self.editor
            .buffers()
            .iter()
            .find(|buffer| buffer.vim.doc.buffer_number() == number)
            .or_else(|| {
                self.editors()
                    .filter(|(pane, _)| *pane != self.active_editor_id())
                    .flat_map(|(_, editor)| editor.buffers())
                    .find(|buffer| buffer.vim.doc.buffer_number() == number)
            })
            .or_else(|| self.terminal_buffers.get(&number))
            .or_else(|| self.detached_buffers.get(&number).map(|entry| &entry.view))
    }

    /// Enumerate one representative per Ex buffer, preferring the focused pane's view.
    pub(in crate::grid::workspace) fn session_buffer_entries(&self) -> BTreeMap<u64, &Buffer> {
        let active = self.active_editor_id();
        let mut buffers = BTreeMap::new();
        for (pane, editor) in self.editors() {
            for buffer in editor.buffers() {
                let number = buffer.vim.doc.buffer_number();
                if pane == active {
                    buffers.insert(number, buffer);
                } else {
                    buffers.entry(number).or_insert(buffer);
                }
            }
        }
        for (&number, buffer) in &self.terminal_buffers {
            buffers.entry(number).or_insert(buffer);
        }
        for (&number, entry) in &self.detached_buffers {
            buffers.entry(number).or_insert(&entry.view);
        }
        buffers
    }

    /// Enumerate stable Ex numbers once each, including hidden terminals.
    pub(in crate::grid::workspace) fn session_buffer_numbers(&self) -> Vec<u64> {
        self.session_buffer_entries().into_keys().collect()
    }

    /// Retain a new PTY in the Session and return the buffer number used to open its views.
    pub(in crate::grid::workspace) fn register_terminal(&mut self, terminal: Terminal) -> u64 {
        let buffer = Buffer::terminal_view(terminal);
        let number = buffer.vim.doc.buffer_number();
        self.terminal_buffers.insert(number, buffer);
        number
    }

    /// Find the Session-owned PTY independently of pane focus or retained labels.
    pub(in crate::grid::workspace) fn terminal(&self, number: u64) -> Option<&Terminal> {
        self.terminal_buffers.get(&number)?.terminal()
    }

    /// Activate buffer `number` in the current pane, adding a view when needed.
    pub(in crate::grid::workspace) fn select_session_buffer(
        &mut self,
        number: u64,
        now: f64,
    ) -> bool {
        if let Err(error) = self.load_detached_buffer(number) {
            self.status = format!("{error:#}");
            return false;
        }
        let local = self
            .editor
            .buffers()
            .iter()
            .find(|buffer| buffer.vim.doc.buffer_number() == number);
        let id = if let Some(buffer) = local {
            buffer.id
        } else {
            let Some(view) = self.session_buffer(number).and_then(Buffer::split_view) else {
                return false;
            };
            let id = view.id;
            self.editor.retain_buffer_view(view);
            id
        };
        self.editor.select_buffer(id, now);
        true
    }

    /// Forget buffer `number` and all its labels while retaining the panes themselves.
    pub(in crate::grid::workspace) fn remove_session_buffer(
        &mut self,
        number: u64,
        _now: f64,
    ) -> bool {
        let mut removed = self.terminal_buffers.remove(&number).is_some();
        removed |= self.detached_buffers.remove(&number).is_some();
        removed |= self.editor.remove_session_buffer(number);
        for editor in self.inactive_editors.values_mut() {
            removed |= editor.remove_session_buffer(number);
        }
        removed
    }

    /// Open `path` in the current pane and share contents with any existing Session view.
    pub(in crate::grid::workspace) fn open_editor_file(
        &mut self,
        path: PathBuf,
        now: f64,
    ) -> anyhow::Result<()> {
        self.editor.refresh_shared_documents();
        let path = path.canonicalize().unwrap_or(path);
        self.load_detached_path(&path)?;
        let view = shared_view(self.inactive_editors.values(), None, Some(&path))
            .or_else(|| detached_view(self.detached_buffers.values(), None, Some(&path)));
        self.editor.open_shared(path, view, now)
    }

    /// Create a view for an already open file at canonical `path`.
    pub(super) fn shared_file_view(&self, path: &Path) -> Option<Buffer> {
        shared_view(self.editors().map(|(_, editor)| editor), None, Some(path))
            .or_else(|| detached_view(self.detached_buffers.values(), None, Some(path)))
    }

    /// A plugin comparison joins the Session's existing document without creating an editor tab.
    pub(in crate::grid::workspace) fn comparison_document(
        &mut self,
        path: &Path,
    ) -> anyhow::Result<Document> {
        let path = path.canonicalize()?;
        self.refresh_shared_documents();
        let context = nanobug::view::ViewContext::Diff;
        if nanobug::document::is_preview_path(&path)
            && !nanobug::document::is_preview_path_for(&path, context)
        {
            // A preview placeholder has no editable text. Keep one live source in the usual
            // session save/recovery path without changing the read-only tab's identity.
            if let Some(source) = self
                .editors()
                .flat_map(|(_, editor)| editor.buffers())
                .chain(
                    self.detached_buffers
                        .values()
                        .filter(|b| b.loaded)
                        .map(|b| &b.view),
                )
                .find(|buffer| {
                    buffer.supports_shared_view() && buffer.vim.doc.path.as_ref() == Some(&path)
                })
            {
                return Ok(source.vim.doc.shared_view());
            }
            let source = Document::open_for_view(&path, context)?;
            let view = source.shared_view();
            self.detached_buffers.insert(
                source.buffer_number(),
                DetachedBuffer {
                    view: Buffer::with_view(nanobug::vim::Vim::new(source), context),
                    loaded: true,
                    initial_line: None,
                },
            );
            return Ok(view);
        }
        if let Some(view) = self.shared_file_view(&path) {
            return Ok(view.vim.doc.shared_view());
        }
        let number = self.list_unloaded_file(path.clone(), None);
        self.load_detached_buffer(number)?;
        self.shared_file_view(&path)
            .map(|view| view.vim.doc.shared_view())
            .ok_or_else(|| anyhow::anyhow!("共享文档不可用"))
    }

    /// Navigate in the active pane using the same Session's open file contents.
    pub(in crate::grid::workspace) fn jump_file(
        &mut self,
        path: &Path,
        require_file: bool,
        now: f64,
        resolve: impl FnOnce(&Document) -> Option<usize>,
    ) -> anyhow::Result<bool> {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        self.load_detached_path(&canonical)?;
        let peers = &self.inactive_editors;
        let detached = &self.detached_buffers;
        self.editor
            .jump_file(path, require_file, now, resolve, |opening, path| {
                shared_view(peers.values(), opening, path)
                    .or_else(|| detached_view(detached.values(), opening, path))
            })
    }

    /// Follow a file mark at `location` without leaving its originating editing pane.
    pub(in crate::grid::workspace) fn jump_file_mark(
        &mut self,
        name: char,
        file: (u64, Option<&Path>),
        location: (usize, usize),
        linewise: bool,
        now: f64,
    ) -> anyhow::Result<()> {
        let peers = &self.inactive_editors;
        let detached = &self.detached_buffers;
        self.editor
            .jump_file_mark(name, file, location, linewise, now, |opening, path| {
                shared_view(peers.values(), opening, path)
                    .or_else(|| detached_view(detached.values(), opening, path))
            })
    }

    /// Walk the active pane's history, reusing an open buffer even if its local label was closed.
    pub(in crate::grid::workspace) fn visit_editor_jump(
        &mut self,
        forward: bool,
        count: usize,
        now: f64,
    ) -> bool {
        let peers = &self.inactive_editors;
        let detached = &self.detached_buffers;
        self.editor
            .visit_jump(forward, count, now, |opening, path| {
                shared_view(peers.values(), opening, path)
                    .or_else(|| detached_view(detached.values(), opening, path))
            })
    }

    /// Materialize the latest shared edits in the panes before layout, rendering and close checks.
    pub(in crate::grid::workspace) fn refresh_shared_documents(&mut self) {
        self.editor.refresh_shared_documents();
        for entry in self
            .detached_buffers
            .values_mut()
            .filter(|entry| entry.loaded)
        {
            entry.view.vim.refresh_shared_document();
        }
        for editor in self.inactive_editors.values_mut() {
            editor.refresh_shared_documents();
        }
    }

    /// Share restored contents by canonical path while retaining each pane's saved position.
    pub(super) fn join_restored_buffers(&mut self) {
        let mut owners = HashMap::new();
        self.editor.join_restored_buffers(&mut owners);
        for editor in self.inactive_editors.values_mut() {
            editor.join_restored_buffers(&mut owners);
        }
    }
}

/// Resolve a detached loaded view without creating a label for it.
fn detached_view<'a>(
    entries: impl Iterator<Item = &'a DetachedBuffer>,
    opening: Option<u64>,
    path: Option<&Path>,
) -> Option<Buffer> {
    entries
        .filter(|entry| entry.loaded)
        .find(|entry| {
            let doc = &entry.view.vim.doc;
            opening == Some(doc.buffer_number())
                || path.is_some_and(|path| entry.view.matches_editor_path(path))
        })
        .map(|entry| entry.view.shared_view())
}

/// Resolve a retained view by `opening` or canonical `path` without changing window focus.
fn shared_view<'a>(
    editors: impl Iterator<Item = &'a EditorWindow>,
    opening: Option<u64>,
    path: Option<&Path>,
) -> Option<Buffer> {
    editors
        .flat_map(EditorWindow::buffers)
        .find(|buffer| {
            let doc = &buffer.vim.doc;
            buffer.supports_file_view()
                && (opening == Some(doc.opening)
                    || opening == Some(doc.buffer_number())
                    || path.is_some_and(|path| buffer.matches_editor_path(path)))
        })
        .map(Buffer::shared_view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug::vim::Action;

    #[test]
    fn opening_a_comparison_first_does_not_disable_the_editor_viewer() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("table.csv");
        std::fs::write(&path, "a,b\n1,2\n")?;
        nanobug::document::set_preview_extensions(["csv".to_string()].into_iter());
        let mut project = Project::new(directory.path().to_owned(), None);
        let mut source = project.comparison_document(&path)?;
        source.replace(0..1, "edited", true);
        project.open_editor_file(path.clone(), 0.)?;
        assert!(project.editor.is_file_surface());
        assert!(project.editor.vim().is_read_only());
        let reopened = project.comparison_document(&path)?;
        assert_eq!(reopened.buffer_number(), source.buffer_number());
        assert_eq!(reopened.text, "edited,b\n1,2\n");
        nanobug::document::set_preview_extensions(std::iter::empty());
        Ok(())
    }

    #[test]
    fn text_preview_and_comparison_keep_independent_views_of_the_same_file() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("table.csv");
        std::fs::write(&path, "a,b\n1,2\n")?;
        let path = path.canonicalize()?;
        nanobug::document::set_preview_extensions(["csv".to_string()].into_iter());
        let mut project = Project::new(directory.path().to_owned(), None);
        let number = project.list_unloaded_file(path.clone(), None);
        assert!(project.select_session_buffer(number, 0.));
        assert!(project.editor.is_file_surface());
        let mut first = project.comparison_document(&path)?;
        assert_eq!(first.text, "a,b\n1,2\n");
        assert!(!first.is_file_surface());
        first.replace(0..1, "new", true);
        let second = project.comparison_document(&path)?;
        assert_eq!(first.buffer_number(), second.buffer_number());
        assert_eq!(second.text, "new,b\n1,2\n");
        assert!(project.editor.is_file_surface());
        assert!(project.editor.vim().is_read_only());
        assert_eq!(std::fs::read_to_string(&path)?, "a,b\n1,2\n");
        nanobug::document::set_preview_extensions(std::iter::empty());
        Ok(())
    }

    /// Lazy file labels, detached buffers and pane reuse all retain image identity and Ex number.
    #[test]
    fn image_buffers_survive_listing_detaching_unloading_and_reopening() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("image.png");
        let bytes = b"\x89PNG\0\xffnot text";
        std::fs::write(&path, bytes)?;
        let path = path.canonicalize()?;
        let mut project = Project::new(directory.path().to_owned(), None);
        let initial = project.editor.buffer().id;
        let number = project.list_unloaded_file(path.clone(), None);
        assert!(project.select_session_buffer(number, 0.));
        assert!(project.editor.is_file_surface());
        assert!(project.editor.vim().is_read_only());
        assert_eq!(project.editor.vim().doc.buffer_number(), number);
        assert!(!project.editor.buffer().supports_shared_view());
        assert!(project.editor.buffer().supports_file_view());
        let view = project.shared_file_view(&path).expect("shared image file");
        assert!(view.vim.doc.is_file_surface());
        assert_eq!(view.vim.doc.buffer_number(), number);
        let active = project.editor.buffer().id;
        project.editor.select_buffer(initial, 0.);
        project.detach_active_label(active, 0.);
        assert!(project.select_session_buffer(number, 0.));
        assert!(project.editor.is_file_surface());
        assert!(project.unload_session_buffer(number, 0.));
        assert!(!project.session_buffer_loaded(number));
        assert!(project.select_session_buffer(number, 0.));
        assert!(project.editor.is_file_surface());
        assert!(project.editor.vim().is_read_only());
        assert_eq!(project.editor.vim().doc.buffer_number(), number);
        assert!(
            project
                .editor
                .save(project.editor.active_index(), None, false)
                .is_err()
        );
        assert_eq!(std::fs::read(path)?, bytes);
        Ok(())
    }

    /// Keep a listed file lazy, retain its hidden draft, and reopen it from disk after unloading.
    #[test]
    fn detached_buffers_preserve_numbers_and_keep_hidden_drafts() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("listed.txt");
        let mut project = Project::new(directory.path().to_owned(), None);
        let initial = project.editor.buffer().id;
        let number = project.list_unloaded_file(path.clone(), Some(2));
        assert!(!project.session_buffer_loaded(number));
        assert_eq!(project.editor.buffer().id, initial);
        assert_eq!(project.number_for_path(&path), Some(number));
        std::fs::write(&path, "first\nsecond\n")?;
        assert!(project.select_session_buffer(number, 0.));
        assert_eq!(project.editor.vim().doc.cursor, "first\n".len());
        let active = project.editor.buffer().id;
        project.editor.edit(|vim, _| {
            vim.doc.replace(0..5, "draft", true);
            Action::None
        });
        assert!(project.editor.select_buffer(initial, 0.));
        project.detach_active_label(active, 0.);
        assert!(project.detached_documents().any(|doc| doc.modified()));
        assert!(project.select_session_buffer(number, 0.));
        assert!(project.editor.vim().doc.text.starts_with("draft"));
        assert!(project.unload_session_buffer(number, 0.));
        assert!(!project.session_buffer_loaded(number));
        assert_eq!(project.editor.buffer().id, initial);
        std::fs::write(&path, "updated on disk\n")?;
        assert!(project.select_session_buffer(number, 0.));
        assert_eq!(project.editor.vim().doc.text, "updated on disk\n");
        assert_eq!(project.editor.vim().doc.buffer_number(), number);
        project.wipe_session_buffer(number, 0.);
        assert!(project.session_buffer(number).is_none());
        assert_eq!(std::fs::read_to_string(path)?, "updated on disk\n");
        Ok(())
    }
}
