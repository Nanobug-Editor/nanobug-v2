//! Keep paths and cursor positions only. Discarding a draft must never restore its text.
use super::{Project, TabTarget};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub(in crate::grid::workspace) struct ClosedTab {
    pub(super) path: PathBuf,
    pub(super) cursor: usize,
    pub(super) pinned: bool,
}

impl Project {
    pub(in crate::grid::workspace) fn remember_closed_tab(&mut self, pane: usize, id: u64) {
        let Some(editor) = self.editor_by_id(pane) else {
            return;
        };
        let Some(index) = editor.buffer_index(id) else {
            return;
        };
        let buffer = &editor.buffers()[index];
        let Some(path) = buffer
            .vim
            .doc
            .path
            .clone()
            .filter(|_| buffer.supports_file_view())
        else {
            return;
        };
        let tab = ClosedTab {
            path,
            cursor: buffer.vim.doc.cursor,
            pinned: buffer.pinned(),
        };
        self.closed_tabs.retain(|entry| entry.path != tab.path);
        if self.closed_tabs.len() >= 50 {
            self.closed_tabs.pop_front();
        }
        self.closed_tabs.push_back(tab);
    }

    /// Transfer the live view, including its cursor and undo history. A matching destination
    /// keeps its own cursor and already shares the same document with the source.
    #[cfg(test)]
    pub(super) fn move_tab_to(&mut self, target: TabTarget, destination: usize, now: f64) -> bool {
        self.transfer_tab(target, destination, now, &mut None)
    }
    pub(in crate::grid::workspace) fn transfer_tab(
        &mut self,
        target: TabTarget,
        destination: usize,
        now: f64,
        duplicate: &mut Option<Box<super::Buffer>>,
    ) -> bool {
        let Some(index) = self.tab_index(target) else {
            return false;
        };
        if destination == target.pane || !self.splits().ids().contains(&destination) {
            return false;
        }
        let source = self.editor_by_id(target.pane).unwrap();
        let buffer = &source.buffers()[index];
        let last = source.buffers().len() == 1;
        let pinned = buffer.pinned();
        let number = buffer.vim.doc.buffer_number();
        let Some(other) = self.editor_by_id(destination) else {
            return false;
        };
        let existing = other
            .buffers()
            .iter()
            .find(|item| item.vim.doc.buffer_number() == number)
            .map(|b| b.id);
        let view = self
            .editor_by_id_mut(target.pane)
            .unwrap()
            .take_buffer(index);
        if last {
            self.focus_editor_by_id(target.pane, now);
            self.close_split();
        }
        self.focus_editor_by_id(destination, now);
        let id = if let Some(id) = existing {
            *duplicate = Some(Box::new(view));
            id
        } else {
            let id = view.id;
            self.editor.retain_buffer_view(view);
            id
        };
        if pinned {
            self.editor.set_tab_pinned(id, true);
        }
        self.editor.select_buffer(id, now);
        self.editor.reset_header_browse();
        true
    }
}
