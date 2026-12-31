//! Window-owned buffer identity, native input state and view lifecycle.

use super::{Buffer, EditorWindow};
use crate::{grid::windows::terminal::Terminal, ui::ime::Composition};

impl EditorWindow {
    /// Change the input policy in every retained view without changing the active tab.
    pub(in crate::grid) fn set_vim_enabled(&mut self, enabled: bool) {
        if self.vim().is_plain() == enabled {
            self.composition.clear();
            if let Some(terminal) = self.terminal_mut() {
                terminal.clear_prefix();
            }
        }
        for buffer in &mut self.buffers {
            buffer.vim.set_vim_enabled(enabled, &mut self.register);
        }
    }

    /// Update this pane and its retained buffers after editing global settings.
    pub(in crate::grid) fn follow_vim_preferences(
        &mut self,
        next: &nanobug::vim::VimOptions,
        changes: &[(String, serde_json::Value)],
    ) {
        let mut defaults = self.register.window_options();
        defaults.follow_preferences(next, changes);
        self.register.set_window_options(defaults);
        for buffer in &mut self.buffers {
            buffer.vim.follow_preferences(next, changes);
        }
    }
    /// Use the current layout's Tabpage script variables for this editor.
    pub(in crate::grid) fn set_script_tab_scope(&mut self, scope: nanobug::vim::ScriptTabScope) {
        self.register.set_script_tab_scope(scope);
    }
    /// Remove window-local navigation references to a wiped buffer.
    pub(in crate::grid) fn forget_buffer_positions(
        &mut self,
        number: u64,
        path: Option<&std::path::Path>,
    ) {
        let openings = std::iter::once(number)
            .chain(self.buffers.iter().filter_map(|buffer| {
                (buffer.vim.doc.buffer_number() == number).then_some(buffer.vim.doc.opening)
            }))
            .collect::<Vec<_>>();
        self.jump_history.forget_buffer(&openings, path);
        if path.is_some_and(|path| self.alternate_path.as_deref() == Some(path)) {
            self.alternate_path = None;
        }
    }

    /// Share workspace input definitions `mappings` between this pane's buffers.
    pub(in crate::grid) fn set_input_mappings(&mut self, mappings: nanobug::vim::InputMappings) {
        if self.register.has_input_mappings(&mappings) {
            return;
        }
        self.register.set_input_mappings(mappings);
        for buffer in &mut self.buffers {
            self.register.initialize_buffer_options(&mut buffer.vim);
        }
    }

    /// Read the local display options for this pane.
    pub(in crate::grid) fn window_options(&self) -> nanobug::vim::WindowOptions {
        self.vim().view_options(&self.register)
    }

    /// Copy current display options from the window that was split.
    pub(in crate::grid) fn inherit_window_options(&mut self, source: &Self) {
        let mut defaults = source.register.window_options();
        let mut options = source.window_options();
        if self.vim().doc.buffer_number() != source.vim().doc.buffer_number() {
            defaults.scrollbind = false;
            options.scrollbind = false;
        }
        self.register.set_window_options(defaults);
        self.buffers[self.active].vim.set_view_options(options);
    }

    /// Query the active terminal buffer, when the current editor displays one.
    pub(in crate::grid) fn terminal(&self) -> Option<&Terminal> {
        self.buffer().terminal()
    }

    /// Route an operation to the currently displayed terminal.
    pub(in crate::grid) fn terminal_mut(&mut self) -> Option<&mut Terminal> {
        self.buffers[self.active].terminal.as_mut()
    }

    /// Whether the active file is an image preview rather than editable text.
    pub(in crate::grid) fn is_file_surface(&self) -> bool {
        self.buffer().vim.doc.is_file_surface()
    }

    /// Inspect the active image's retained resource and viewport.
    pub(in crate::grid) fn file_surface(&self) -> Option<&super::file_surface::FileSurface> {
        self.buffer().file_surface.as_ref()
    }

    /// Route preview operations to the active image without exposing the buffer collection.
    pub(in crate::grid) fn file_surface_mut(
        &mut self,
    ) -> Option<&mut super::file_surface::FileSurface> {
        self.buffers[self.active].file_surface.as_mut()
    }

    /// Point the ordinary Vim search prompt at the focused PTY's output.
    pub(in crate::grid) fn prepare_terminal_search(&mut self, line_only: bool) {
        let buffer = &mut self.buffers[self.active];
        if let Some(terminal) = &mut buffer.terminal {
            terminal.prepare_search(&mut buffer.vim, line_only);
        }
    }

    /// Inspect all buffers owned by this window.
    pub(in crate::grid) fn buffers(&self) -> &[Buffer] {
        &self.buffers
    }

    /// Enumerate this window's file labels in display order.
    pub(in crate::grid) fn visible_buffers(&self) -> std::slice::Iter<'_, Buffer> {
        self.buffers.iter()
    }

    /// Resolve a file label's stable buffer identity to this window's buffer index.
    pub(in crate::grid) fn buffer_index(&self, id: u64) -> Option<usize> {
        self.buffers.iter().position(|buffer| buffer.id == id)
    }

    /// Return the previous buffer in this editor, when it can still be selected.
    pub(in crate::grid) fn alternate_buffer_id(&self) -> Option<u64> {
        self.alternate
    }

    /// Return the alternate filename from a rename or the retained alternate label.
    pub(in crate::grid) fn alternate_path(&self) -> Option<&std::path::Path> {
        self.alternate_path.as_deref().or_else(|| {
            let id = self.alternate_buffer_id()?;
            self.buffers[self.buffer_index(id)?].vim.doc.path.as_deref()
        })
    }

    /// Remember a prior name without adding a visible buffer label.
    pub(in crate::grid) fn remember_alternate_path(&mut self, path: std::path::PathBuf) {
        let doc = &self.buffers[self.active].vim.doc;
        self.jump_history
            .update_path(doc.opening, doc.path.as_deref());
        if !nanobug::vim::ex_keeps_alternate() {
            self.alternate = None;
            self.alternate_path = Some(path);
        }
    }

    /// Select a file by its label, retaining the outgoing buffer's viewport.
    pub(in crate::grid) fn select_buffer(&mut self, id: u64, _now: f64) -> bool {
        let Some(index) = self.buffer_index(id).filter(|&index| index != self.active) else {
            return false;
        };
        self.cancel_pending();
        if !nanobug::vim::ex_keeps_alternate() {
            self.alternate = Some(self.buffer().id);
            self.alternate_path = None;
        }
        self.active = index;
        self.reset_buffer_input();
        true
    }

    /// Cancel pointer and native composition state when changing buffers or panes.
    pub(super) fn reset_buffer_input(&mut self) {
        self.composition.clear();
        self.dragging = None;
        for buffer in &mut self.buffers {
            if let Some(image) = &mut buffer.file_surface {
                image.release();
            }
        }
        self.reset_wheel();
    }

    /// Settle the current input sequence before leaving the editor or checking for unsaved changes.
    pub(in crate::grid) fn finish_buffer_input(&mut self) -> super::EditResult {
        self.reset_buffer_input();
        if let Some(terminal) = self.terminal_mut() {
            terminal.clear_prefix();
            terminal.enter_normal();
        }
        self.edit(|vim, register| {
            if vim.mode == nanobug::vim::Mode::Normal {
                vim.cancel_pending();
                nanobug::vim::Action::None
            } else {
                vim.key("Escape", register)
            }
        })
    }

    /// Index of the buffer currently presented by this window.
    pub(in crate::grid) fn active_index(&self) -> usize {
        self.active
    }

    /// Inspect the displayed buffer and its retained viewport.
    pub(in crate::grid) fn buffer(&self) -> &Buffer {
        &self.buffers[self.active]
    }

    /// Override the language profile for the selected buffer without touching its text.
    pub(in crate::grid) fn set_language_profile(&mut self, profile: Option<String>) {
        self.buffers[self.active].set_language_profile(profile);
    }

    /// Native input routes use this preedit without changing committed document text.
    pub(in crate::grid) fn composition(&self) -> &Composition {
        &self.composition
    }

    /// Native input routes replace or cancel the current preedit through this composition.
    pub(in crate::grid) fn composition_mut(&mut self) -> &mut Composition {
        &mut self.composition
    }

    /// Inspect the shared register to publish a completed yank to the native clipboard.
    pub(in crate::grid) fn register(&self) -> &nanobug::vim::Register {
        &self.register
    }

    pub(in crate::grid) fn record_macro_input(&mut self, input: nanobug::vim::MacroInput) {
        self.buffers[self.active]
            .vim
            .record_macro_input(input, &mut self.register);
    }

    pub(in crate::grid) fn record_macro_sequence(
        &mut self,
        inputs: impl IntoIterator<Item = nanobug::vim::MacroInput>,
    ) {
        self.buffers[self.active]
            .vim
            .record_macro_sequence(inputs, &mut self.register);
    }

    pub(in crate::grid) fn take_macro_frame(
        &mut self,
        name: Option<char>,
    ) -> Option<nanobug::vim::MacroFrame> {
        self.buffers[self.active]
            .vim
            .take_macro_frame(name, &mut self.register)
    }

    pub(in crate::grid) fn next_macro_input(
        &mut self,
        frame: &mut nanobug::vim::MacroFrame,
    ) -> Option<nanobug::vim::MacroInput> {
        frame.next_input(&mut self.buffers[self.active].vim)
    }

    /// Attach `marks` from this Session to each named buffer already retained in the pane.
    pub(in crate::grid) fn set_file_marks(&mut self, marks: nanobug::vim::FileMarks) {
        self.register.set_file_marks(marks);
        for buffer in self
            .buffers
            .iter()
            .filter(|buffer| buffer.supports_shared_view())
        {
            self.register.bind_file_marks(&buffer.vim.doc);
        }
    }

    /// Update the pane's numbered file marks from the workspace-wide history.
    pub(in crate::grid) fn set_numbered_marks(
        &mut self,
        marks: std::sync::Arc<[nanobug::app_data::numbered_marks::Mark]>,
    ) {
        self.register.set_numbered_marks(marks);
    }

    /// Discard incomplete key sequences while preserving the focused terminal's current mode.
    pub(in crate::grid) fn cancel_key_sequences(&mut self) {
        if let Some(terminal) = self.terminal_mut() {
            terminal.clear_prefix();
        }
        self.buffers[self.active].vim.cancel_pending();
    }

    /// Cancel an incomplete command before another window receives input.
    pub(in crate::grid) fn cancel_pending(&mut self) {
        self.cancel_key_sequences();
        if let Some(terminal) = self.terminal_mut() {
            terminal.enter_normal();
        }
    }

    /// Hand a standalone normal-mode count to the workspace window-command parser.
    pub(in crate::grid) fn take_window_count(&mut self) -> Option<Option<usize>> {
        self.buffers[self.active].vim.take_window_count()
    }

    pub(in crate::grid) fn resume_operator_count(
        &mut self,
        id: &str,
        count: nanobug::vim::OperatorCount,
    ) -> Option<&'static str> {
        self.buffers[self.active]
            .vim
            .resume_operator_count(id, count)
    }

    /// End a Visual selection for window navigation or an outside click, retaining it for gv.
    pub(in crate::grid) fn end_window_selection(&mut self) {
        self.buffers[self.active].vim.end_selection();
    }

    /// Stop text selection or image panning and report whether this window owned a drag.
    pub(in crate::grid) fn stop_drag(&mut self) -> bool {
        let text = self.dragging.take().is_some();
        let image = self
            .file_surface_mut()
            .is_some_and(super::file_surface::FileSurface::release);
        text || image
    }

    /// Whether text selection or image panning still owns this editor's pointer movement.
    pub(in crate::grid) fn is_dragging(&self) -> bool {
        self.dragging.is_some()
            || self
                .file_surface()
                .is_some_and(super::file_surface::FileSurface::dragging)
    }

    /// Discard fractional horizontal wheel movement when the window loses its input session.
    pub(in crate::grid) fn reset_wheel(&mut self) {
        self.horizontal_wheel = 0.;
    }

    /// Accumulate wheel movement measured in columns and return the completed steps.
    pub(in crate::grid) fn wheel_columns(&mut self, delta: f32) -> isize {
        self.horizontal_wheel += delta;
        let columns = self.horizontal_wheel.trunc() as isize;
        self.horizontal_wheel -= columns as f32;
        columns
    }

    /// Clear formatted feedback after the application changes locale.
    pub(in crate::grid) fn clear_messages(&mut self) {
        for buffer in &mut self.buffers {
            buffer.vim.clear_ex_message();
        }
    }

    /// Move to `offset` after a validated definition or diagnostic jump.
    pub(in crate::grid) fn jump_to(&mut self, offset: usize) {
        let buffer = &mut self.buffers[self.active];
        buffer.vim.jump_to(offset);
    }

    /// Navigate this window's buffers in `forward` order or select the `edge`.
    /// An explicit `count` on an edge command selects a one-based buffer index.
    pub(in crate::grid) fn navigate_buffers(
        &mut self,
        forward: bool,
        edge: bool,
        count: Option<usize>,
    ) -> bool {
        let len = self.visible_buffers().count();
        let index = if edge {
            let default = if forward { len } else { 1 };
            let index = count.unwrap_or(default).saturating_sub(1);
            if index >= len {
                return false;
            }
            index
        } else {
            let distance = count.unwrap_or(1) % len;
            (self.active + if forward { distance } else { len - distance }) % len
        };
        let id = self.visible_buffers().nth(index).unwrap().id;
        self.select_buffer(id, 0.);
        true
    }

    /// Toggle the nearest fold of the displayed buffer.
    pub(in crate::grid) fn toggle_fold(&mut self) -> bool {
        self.buffers[self.active].toggle_fold()
    }
}

#[cfg(test)]
impl EditorWindow {
    /// Arrange the active native-renderer fixture without exposing mutable buffers in the app.
    pub(in crate::grid) fn buffer_mut(&mut self) -> &mut Buffer {
        &mut self.buffers[self.active]
    }
    /// Arrange retained-buffer fixtures without permitting changes to collection length.
    pub(in crate::grid) fn test_buffers_mut(&mut self) -> &mut [Buffer] {
        &mut self.buffers
    }
}
