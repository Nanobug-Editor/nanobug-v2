//! Editing window state: retained buffers, modal input and transient native composition.

mod buffer;
mod command_window;
mod commands;
mod completion;
mod diagnostics;
mod directory;
mod ex_matches;
pub(in crate::grid) mod file_surface;
mod header;
mod hover;
mod input;
mod jumplist;
mod line_annotations;
mod line_metrics;
mod markdown;
mod native_presentation;
mod pointer;
pub(in crate::grid) use pointer::PointerHit;
mod presentation;
mod project_session;
mod result_list;
mod session;
mod signs;
mod transactions;
mod undo_file;
mod view;
mod viewport;
mod wrap;
pub(in crate::grid) use transactions::{EditReceipt, HistoryChange, TextChange, TextTarget};

pub(in crate::grid) use buffer::{Buffer, TEXT_OVERSCAN};
pub(in crate::grid) use command_window::CommandWindow;
pub(in crate::grid) use completion::CompletionMenu;
pub(in crate::grid) use directory::DirectorySlot;
pub(in crate::grid) use header::HeaderTarget;
pub(in crate::grid) use hover::{
    DefinitionHoverContent, DefinitionHoverPopup, HoverHints, HoverMotion, HoverNavigation,
};
pub(in crate::grid) use input::EditResult;
pub(in crate::grid) use markdown::{MarkdownCache, MarkdownPreview, MarkdownViewMode};
pub(in crate::grid::windows) use markdown::{MarkdownSnippet, PreviewLayout};
pub(in crate::grid) use markdown::{
    invalidate_markdown_resource, markdown_dependencies, take_markdown_resource_error,
};
pub(in crate::grid) use project_session::EditorSnapshot;
pub(in crate::grid) use result_list::ResultList;
pub(in crate::grid) use view::EditorLayers;

use crate::ui::ime::Composition;
use gpui::{Pixels, Point};
use nanobug::{
    document::Document,
    view::{ViewCapability, ViewContext, ViewPolicy},
    vim::{JumpHistory, Register, Vim},
};

/// One editor pane owns its buffers, input state and viewports.
pub(in crate::grid) struct EditorWindow {
    /// Generated result rows are retained independently of the document's modal input state.
    result_rows: crate::ui::update::ListPublication<String>,
    /// Buffers shown in order in this window's file labels.
    buffers: Vec<Buffer>,
    /// Buffer displayed in this window.
    active: usize,
    /// Visible title endpoints retained independently for this pane's buffer strip.
    header_viewport: std::cell::Cell<Option<header::HeaderViewport>>,
    /// Fractional wheel notches owned only by this pane's title strip.
    header_wheel: f32,
    /// Smooth title placement, independent of the document viewport.
    header_motion: std::cell::RefCell<header::HeaderMotion>,
    tab_close_buttons: std::cell::Cell<bool>,
    /// Stable ID of the last buffer displayed before the current one.
    alternate: Option<u64>,
    /// Previous name retained by :file without adding a visible buffer label.
    alternate_path: Option<std::path::PathBuf>,
    /// Effective Ex directory override owned by this editing pane.
    directory: DirectorySlot,
    /// Text registers and recorded macros shared across the window's buffers.
    register: Register,
    /// Cursor positions visited in this pane, shared by its retained buffers.
    jump_history: JumpHistory,
    /// Whether the shared workspace diagnostic display is enabled for this pane.
    diagnostic_marks: bool,
    /// Native preedit text, committed to the document only once.
    composition: Composition,
    /// Selection anchor and original pointer position for drag-jitter rejection.
    dragging: Option<(usize, Point<Pixels>)>,
    /// Fractional horizontal wheel steps.
    horizontal_wheel: f32,
    /// 原生插件提供的行对齐、行号槽和差异标记，独立于可编辑文档。
    native_presentation: Option<native_presentation::NativePresentation>,
    /// Shared immutable source-row labels; revision checks happen before layout and drawing.
    line_annotations: Option<nanobug_plugin_sdk::panel::DocumentAnnotations>,
    /// Alignment/folding versions do not change document text or its undo revision.
    projection_generation: u64,
    /// Native prose fields can restrict Normal mode without changing insertion or other editors.
    normal_navigation: bool,
    /// Installation history and optional fixed project scope; absent scope follows file parents.
    file_history: Option<(
        std::sync::Arc<nanobug::file_history::HistoryStore>,
        Option<std::path::PathBuf>,
    )>,
    /// Initial revisions awaiting the workspace's background history writer.
    history_baselines: Vec<nanobug::document::HistoryBaseline>,
}

impl EditorWindow {
    /// Create a window around `doc`, initially showing one buffer in Normal mode.
    pub(in crate::grid) fn new(doc: Document) -> Self {
        Self::with_buffer(Buffer::new(doc))
    }

    /// Display `doc` with the normal editor's read-only Vim operations.
    pub(in crate::grid) fn read_only(doc: Document) -> Self {
        Self::for_view(doc, true, ViewContext::Preview)
    }

    /// Resolve the host-selected viewport before a buffer installs any automatic layout.
    pub(in crate::grid) fn for_view(doc: Document, read_only: bool, context: ViewContext) -> Self {
        let vim = if read_only {
            Vim::read_only(doc)
        } else {
            Vim::new(doc)
        };
        Self::with_buffer(Buffer::with_view(vim, context))
    }

    pub(in crate::grid) fn view_policy(&self) -> ViewPolicy {
        let policy = self.buffer().policy;
        if !policy.is_comparison() && self.has_comparison_view() {
            ViewPolicy(ViewContext::Diff)
        } else {
            policy
        }
    }

    /// A retained pane may change roles without replacing its draft, caret or undo tree.
    pub(in crate::grid) fn set_view_context(&mut self, context: ViewContext) {
        let policy = ViewPolicy(context);
        if self.buffer().policy != policy {
            self.set_preview_syntax(None);
            self.native_presentation = None;
            self.projection_generation += 1;
            self.buffers[self.active].change_policy(policy);
        }
    }

    /// Display an Ex listing with the styles of its retained messages.
    pub(in crate::grid) fn message_output(output: nanobug::vim::ExMessageOutput) -> Self {
        Self::with_buffer(Buffer::message_output(output))
    }

    /// Display `doc` as a read-only Vim Help buffer in its own editor pane.
    pub(in crate::grid) fn help(doc: Document) -> Self {
        Self::with_buffer(Buffer::with_vim(Vim::help(doc)))
    }

    /// Display a retained buffer, including its edits, undo state and viewport.
    pub(in crate::grid) fn with_buffer(mut buffer: Buffer) -> Self {
        let jump_history = JumpHistory::default();
        buffer.vim.set_jump_history(jump_history.clone());
        let result_text = buffer.list_owner().map(|_| buffer.vim.doc.text.clone());
        let mut editor = Self {
            result_rows: Default::default(),
            buffers: vec![buffer],
            active: 0,
            header_viewport: Default::default(),
            header_wheel: 0.,
            header_motion: Default::default(),
            tab_close_buttons: std::cell::Cell::new(true),
            alternate: None,
            alternate_path: None,
            directory: DirectorySlot::default(),
            register: Register::default(),
            jump_history,
            diagnostic_marks: true,
            composition: Composition::default(),
            dragging: None,
            horizontal_wheel: 0.,
            native_presentation: None,
            line_annotations: None,
            projection_generation: 0,
            normal_navigation: false,
            file_history: None,
            history_baselines: Vec::new(),
        };
        if let Some(text) = result_text {
            editor.update_result_rows(&text, None);
        }
        editor
    }

    /// Return the modal model of the displayed buffer.
    pub(in crate::grid) fn vim(&self) -> &Vim {
        &self.buffers[self.active].vim
    }

    /// Show or hide diagnostic decorations while keeping the provider data available to navigation.
    pub(in crate::grid) fn set_diagnostic_marks(&mut self, enabled: bool) -> bool {
        std::mem::replace(&mut self.diagnostic_marks, enabled) != enabled
    }

    /// Inspect this window's Ex directory override.
    pub(in crate::grid) fn directory(&self) -> &DirectorySlot {
        &self.directory
    }

    /// Update this window's Ex directory without moving the project or active buffer.
    pub(in crate::grid) fn directory_mut(&mut self) -> &mut DirectorySlot {
        &mut self.directory
    }

    /// Attach `buffer` to this pane's jump history and Session file marks before retention.
    fn push_buffer(&mut self, mut buffer: Buffer) {
        if buffer.supports_shared_view()
            && let Some((store, scope)) = &self.file_history
        {
            self.history_baselines.extend(
                buffer
                    .vim
                    .doc
                    .attach_history_deferred(store.clone(), scope.clone()),
            );
        }
        buffer.vim.set_jump_history(self.jump_history.clone());
        self.register.initialize_buffer_options(&mut buffer.vim);
        if buffer.supports_shared_view() {
            self.register.bind_file_marks(&buffer.vim.doc);
        }
        self.buffers.push(buffer);
    }
}

#[cfg(test)]
mod tests;
