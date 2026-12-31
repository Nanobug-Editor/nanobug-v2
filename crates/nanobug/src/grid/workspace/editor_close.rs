//! Resolve modified buffers before closing an editor pane, project or window.

mod receipt;
pub(super) use receipt::Receipt;
mod response;
mod snapshot;
use super::keymap::Hints;
use super::{
    Workspace, buffer_management::BufferRange, editor_splits::PaneId, layout::Focus,
    projects::WorkspaceTabs,
};
use crate::ui::components::grid_confirm::{ButtonAlign, ConfirmButton, GridConfirm};
use crate::{
    grid::{
        render::{Frame, MessageLevel, Rect},
        windows::editor::EditorWindow,
    },
    ui::{
        components::grid_shortcut::GridShortcut,
        text::TextSpacing,
        theme::{ACCENT, MUTED, TEXT},
    },
};
use gpui::{Context, MouseDownEvent, Window};
use nanobug::commands::{Cancellation, Source};
use nanobug::filesystem::display_path;
use nanobug::{
    document::Document,
    i18n,
    shortcuts::bindings::{Binding, Layer},
};
pub(super) use response::register_commands;
use serde_json::json;
use snapshot::Snapshot;
use std::{collections::VecDeque, path::PathBuf};

/// Width of the confirmation in grid columns, including the longest button row.
const COLUMNS: usize = 64;
/// Height through the border, filename and button row.
const ROWS: usize = 6;
/// Button order and translation keys used for drawing and keyboard matching.
const BUTTONS: [(Choice, &str); 5] = [
    (Choice::Save, "editor_close.yes"),
    (Choice::Discard, "editor_close.no"),
    (Choice::SaveAll, "editor_close.save_all"),
    (Choice::DiscardAll, "editor_close.discard_all"),
    (Choice::Cancel, "editor_close.cancel"),
];

/// The user's response for the current file or the remaining close request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Choice {
    /// Save this file before continuing.
    Save,
    /// Discard this file's edits once the request is ready to close.
    Discard,
    /// Save every remaining file, pausing for Save As or a write error.
    SaveAll,
    /// Discard the remaining files' edits and close.
    DiscardAll,
    /// Keep the editor open and drop any queued discards.
    Cancel,
}

pub(super) fn default_bindings(keys: &mut Vec<Binding>) {
    for (choice, label) in BUTTONS {
        keys.extend(super::keyboard::mnemonic_bindings(
            "editor_close",
            i18n::text(label),
            "close.respond",
            json!({"choice":choice}),
        ));
    }
    keys.push(
        Binding::new(Layer::Profile, "Escape", "close.respond")
            .unwrap()
            .modal("editor_close")
            .args(json!({"choice":Choice::Cancel})),
    );
}

/// Resolve captions for the active language, with bulk choices for `multiple` files.
fn buttons(multiple: bool, hints: &Hints) -> impl Iterator<Item = (Choice, GridShortcut<'static>)> {
    BUTTONS
        .into_iter()
        .filter(move |(choice, _)| {
            multiple || !matches!(choice, Choice::SaveAll | Choice::DiscardAll)
        })
        .map(move |(choice, label)| {
            (
                choice,
                GridShortcut::assigned(
                    i18n::text(label),
                    hints.primary_for("close.respond", &json!({"choice":choice})),
                )
                .button(),
            )
        })
}

/// Measure localized choices within `width` using `spacing`, including bulk actions for `multiple`.
fn button_slots(
    spacing: &TextSpacing,
    multiple: bool,
    width: usize,
    hints: &Hints,
) -> Vec<ConfirmButton<Choice>> {
    GridConfirm::new(buttons(multiple, hints)).slots(
        2..width.saturating_sub(2),
        ButtonAlign::Start,
        2,
        spacing,
    )
}

/// Find the button at grid `(x, y)` in `area`, using the drawn `spacing` and `multiple` choices.
/// Ignore `click_count` above one so a double click cannot answer two files.
fn click_choice(
    area: Rect,
    (x, y): (usize, usize),
    click_count: usize,
    slots: &[ConfirmButton<Choice>],
) -> Option<Choice> {
    if click_count > 1 || area.h < 2 || !area.contains(x, y) || y != area.y + area.h - 2 {
        return None;
    }
    GridConfirm::hit(slots, x - area.x)
}

/// The scope of the user's close request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CloseTarget {
    /// Hide the last editor on the active page or the standalone editor.
    Editor,
    /// Remove the pane with this project-local identity from the active page.
    Split(usize),
    /// Remove the active page and all of its panes.
    Page,
    /// Remove all inactive tabpages in the current Session.
    OtherPages,
    /// Remove the active page's other panes and retain the focused editor.
    OtherSplits,
    /// Close the active editor's file label with this stable buffer identity.
    Buffer(u64),
    /// Remove all views of the stable buffer number from the current Session.
    SessionBuffer(u64),
    /// Close a file title in its owning editor, then close the pane when no titles remain.
    EditorTitle(PaneId, u64),
    /// Close the selected tab after removing its last file title from the saved session.
    LastEditorTitle(u64),
    /// Close a selection of file labels relative to this retained buffer identity.
    BufferRange(PaneId, u64, BufferRange),
    /// The selected tab, including start pages.
    Tab,
    /// Drain all project sessions and return to a single fresh start page.
    AllProjects,
    /// The native window and all its projects.
    Quit,
    /// Close every project and return the Ex command's process exit status.
    QuitWithCode(i32),
    /// Close every project and restart the executable when approved.
    Restart,
    /// Hand off a verified package only if this specific close is approved.
    Update,
}

impl CloseTarget {
    /// Whether closing the target is scoped to the selected workspace tab.
    pub(super) fn closes_selected_tab(self) -> bool {
        matches!(self, Self::Tab | Self::LastEditorTitle(_))
    }

    /// Whether closing the target ends a project lifetime and must drain plugins.
    pub(super) fn closes_project(self) -> bool {
        self.closes_selected_tab()
            || matches!(
                self,
                Self::AllProjects
                    | Self::Quit
                    | Self::QuitWithCode(_)
                    | Self::Restart
                    | Self::Update
            )
    }
}

/// Resolve the clicked title to a file, split, page, or project close.
pub(super) fn editor_title_close_target(
    projects: &WorkspaceTabs,
    pane: PaneId,
    id: u64,
) -> Option<CloseTarget> {
    let project = projects.active_project()?;
    if !project.splits().ids().contains(&pane) {
        return None;
    }
    let editor = project.editor_by_id(pane)?;
    editor.buffer_index(id)?;
    Some(
        if editor.buffers().len() > 1
            || project.split_count() > 1
            || project.manager.is_some() && project.hidden_pane != Some(Focus::Manager)
        {
            CloseTarget::EditorTitle(pane, id)
        } else if project.page_count() > 1 {
            CloseTarget::Page
        } else {
            CloseTarget::LastEditorTitle(id)
        },
    )
}

/// Identifies a modified buffer while the dialog holds tab, page and buffer order fixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingBuffer {
    /// Project tab that owns the buffer.
    tab: usize,
    /// Location of the buffer within the project.
    location: PendingLocation,
}

/// A pane's retained label or a buffer that exists only in the Session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingLocation {
    Pane(usize, usize),
    Detached(u64),
}

impl PendingBuffer {
    fn pane(tab: usize, pane: usize, index: usize) -> Self {
        Self {
            tab,
            location: PendingLocation::Pane(pane, index),
        }
    }

    #[cfg(test)]
    fn index(self) -> usize {
        let PendingLocation::Pane(_, index) = self.location else {
            panic!("expected a labelled buffer");
        };
        index
    }

    /// Read the document for this queued buffer in `projects`.
    fn document(self, projects: &WorkspaceTabs) -> &Document {
        let project = projects.project(self.tab);
        match self.location {
            PendingLocation::Pane(pane, index) => {
                &project
                    .editor_by_id(pane)
                    .expect("pending editor is retained")
                    .buffers()[index]
                    .vim
                    .doc
            }
            PendingLocation::Detached(number) => {
                &project
                    .session_buffer(number)
                    .expect("pending buffer is retained")
                    .vim
                    .doc
            }
        }
    }
}

/// Pending close decisions while the popup owns input.
pub(super) struct EditorClose {
    /// Operation to complete when every file is resolved.
    target: CloseTarget,
    /// Modified buffers, with the active project and its displayed file first.
    pending: VecDeque<PendingBuffer>,
    /// Buffers to reset only once every remaining decision is resolved.
    discarded: Vec<PendingBuffer>,
    /// Last write or file-picker error for the current buffer.
    error: Option<String>,
    /// A native Save As picker owns input while choosing a filename.
    picking_path: bool,
    snapshot: Snapshot,
    waiting: Option<Cancellation>,
}

impl EditorClose {
    /// Collect the dirty buffers in `projects` covered by `target`, or let a clean request proceed.
    fn new(projects: &WorkspaceTabs, target: CloseTarget) -> Option<Self> {
        let active = projects
            .active_project()
            .map(|project| (projects.selected, project));
        let others = projects.indexed().filter(|(tab, _)| {
            matches!(
                target,
                CloseTarget::AllProjects
                    | CloseTarget::Quit
                    | CloseTarget::QuitWithCode(_)
                    | CloseTarget::Restart
                    | CloseTarget::Update
            ) && *tab != projects.selected
        });
        let mut pending = VecDeque::new();
        for (tab, project) in active.into_iter().chain(others) {
            let active_pane = project.active_editor_id();
            match target {
                CloseTarget::SessionBuffer(number) => {
                    for (pane, editor) in project.editors() {
                        if let Some(index) = editor.buffers().iter().position(|buffer| {
                            buffer.vim.doc.buffer_number() == number && buffer.vim.doc.modified()
                        }) {
                            pending.push_back(PendingBuffer::pane(tab, pane, index));
                            break;
                        }
                    }
                    pending.extend(
                        project
                            .detached_documents()
                            .filter(|doc| doc.buffer_number() == number && doc.modified())
                            .map(|doc| PendingBuffer {
                                tab,
                                location: PendingLocation::Detached(doc.buffer_number()),
                            }),
                    );
                }
                CloseTarget::Buffer(id)
                | CloseTarget::EditorTitle(_, id)
                | CloseTarget::LastEditorTitle(id) => {
                    let pane = if let CloseTarget::EditorTitle(pane, _) = target {
                        pane
                    } else {
                        active_pane
                    };
                    if let Some(editor) = project.editor_by_id(pane)
                        && let Some(index) = editor.buffer_index(id)
                        && editor.buffers()[index].vim.doc.modified()
                    {
                        pending.push_back(PendingBuffer::pane(tab, pane, index));
                    }
                }
                CloseTarget::BufferRange(pane, reference, range) => {
                    let editor = project.editor_by_id(pane)?;
                    pending.extend(range.indices(editor, reference).filter_map(|index| {
                        editor.buffers()[index]
                            .vim
                            .doc
                            .modified()
                            .then_some(PendingBuffer::pane(tab, pane, index))
                    }));
                }
                CloseTarget::Editor => queue_dirty(&mut pending, tab, active_pane, &project.editor),
                CloseTarget::Split(pane) => {
                    if let Some(editor) = project.editor_by_id(pane) {
                        queue_dirty(&mut pending, tab, pane, editor);
                    }
                }
                CloseTarget::Page | CloseTarget::OtherSplits => {
                    if target == CloseTarget::Page {
                        queue_dirty(&mut pending, tab, active_pane, &project.editor);
                    }
                    for (pane, editor) in
                        project.page_editors().filter(|(id, _)| *id != active_pane)
                    {
                        queue_dirty(&mut pending, tab, pane, editor);
                    }
                }
                CloseTarget::OtherPages => {
                    let retained = project.splits().ids();
                    for (pane, editor) in project.editors().filter(|(id, _)| !retained.contains(id))
                    {
                        queue_dirty(&mut pending, tab, pane, editor);
                    }
                }
                CloseTarget::Tab
                | CloseTarget::AllProjects
                | CloseTarget::Quit
                | CloseTarget::QuitWithCode(_)
                | CloseTarget::Restart
                | CloseTarget::Update => {
                    queue_dirty(&mut pending, tab, active_pane, &project.editor);
                    for (pane, editor) in project.editors().filter(|(id, _)| *id != active_pane) {
                        queue_dirty(&mut pending, tab, pane, editor);
                    }
                    pending.extend(
                        project
                            .detached_documents()
                            .filter(|doc| doc.modified())
                            .map(|doc| PendingBuffer {
                                tab,
                                location: PendingLocation::Detached(doc.buffer_number()),
                            }),
                    );
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        pending.retain(|item| {
            let project = projects.project(item.tab);
            let number = item.document(projects).buffer_number();
            let remaining = project.editors().any(|(pane, editor)| {
                let survives = match target {
                    CloseTarget::Split(closing) => pane != closing,
                    CloseTarget::Page => !project.splits().ids().contains(&pane),
                    CloseTarget::OtherSplits => {
                        pane == project.active_editor_id()
                            || !project.splits().ids().contains(&pane)
                    }
                    CloseTarget::OtherPages => project.splits().ids().contains(&pane),
                    CloseTarget::Buffer(_)
                    | CloseTarget::BufferRange(..)
                    | CloseTarget::EditorTitle(..) => {
                        !matches!(item.location, PendingLocation::Pane(own, _) if own == pane)
                    }
                    _ => false,
                };
                survives
                    && editor
                        .buffers()
                        .iter()
                        .any(|buffer| buffer.vim.doc.buffer_number() == number)
            });
            !remaining && seen.insert((item.tab, number))
        });
        (!pending.is_empty()).then(|| Self {
            target,
            pending,
            discarded: Vec::new(),
            error: None,
            picking_path: false,
            snapshot: Snapshot::capture(projects),
            waiting: None,
        })
    }

    /// Advance decisions only after the host has acknowledged the preceding write.
    fn step(
        &mut self,
        choice: Choice,
        path: Option<PathBuf>,
        saved: bool,
        projects: &mut WorkspaceTabs,
    ) -> Step {
        self.error = None;
        if saved {
            self.pending.pop_front();
        }
        match choice {
            Choice::Cancel => return Step::Done,
            Choice::Discard => self.discarded.extend(self.pending.drain(..1)),
            Choice::DiscardAll => self.discarded.extend(self.pending.drain(..)),
            Choice::Save | Choice::SaveAll if !saved || choice == Choice::SaveAll => {
                if let Some(&buffer) = self.pending.front() {
                    let document = buffer.document(projects);
                    if document.path.is_none() && path.is_none() {
                        self.picking_path = true;
                        return Step::Pending;
                    }
                    if choice == Choice::SaveAll
                        && let Some(filename) = &document.path
                        && self.pending.iter().skip(1).any(|other| {
                            let other = other.document(projects);
                            other.path.as_ref() == Some(filename) && other.text != document.text
                        })
                    {
                        self.error = Some(i18n::text("editor_close.duplicate_draft").into());
                        return Step::Pending;
                    }
                    return Step::Save(buffer, path);
                }
            }
            Choice::Save | Choice::SaveAll => {}
        }
        if !self.pending.is_empty() {
            return Step::Pending;
        }
        // File label closures remove drafts outright after confirmation.
        if !matches!(
            self.target,
            CloseTarget::Buffer(_)
                | CloseTarget::SessionBuffer(_)
                | CloseTarget::EditorTitle(..)
                | CloseTarget::LastEditorTitle(_)
                | CloseTarget::BufferRange(..)
        ) {
            for buffer in self.discarded.drain(..) {
                let project = projects.project_mut(buffer.tab);
                match buffer.location {
                    PendingLocation::Pane(pane, index) => project
                        .editor_by_id_mut(pane)
                        .expect("pending editor is retained")
                        .discard(index),
                    PendingLocation::Detached(number) => {
                        project
                            .detached_document_mut(number)
                            .expect("pending text is retained")
                            .discard_changes();
                    }
                }
            }
        }
        for project in projects.iter_mut() {
            project.refresh_shared_documents();
        }
        Step::Done
    }
}

enum Step {
    Done,
    Pending,
    Save(PendingBuffer, Option<PathBuf>),
}

/// Add modified buffers in the editor for `tab` and `pane` to `pending`, with its active file first.
fn queue_dirty(
    pending: &mut VecDeque<PendingBuffer>,
    tab: usize,
    pane: usize,
    editor: &EditorWindow,
) {
    let active = editor.active_index();
    let order =
        std::iter::once(active).chain((0..editor.buffers().len()).filter(|&index| index != active));
    pending.extend(order.filter_map(|index| {
        editor.buffers()[index]
            .vim
            .doc
            .modified()
            .then_some(PendingBuffer::pane(tab, pane, index))
    }));
}

impl Workspace {
    /// Resolve `target` by explicitly dropping changes in the closing buffers.
    pub(super) fn force_ex_close(
        &mut self,
        target: CloseTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.forced_editor_close = Some(target);
        self.request_close(target, window, cx);
    }

    /// Close the title identified by `pane` and `id`, prompting for its unsaved edits first.
    pub(super) fn close_editor_title(
        &mut self,
        pane: PaneId,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pointer_tab_command(
            pane,
            id,
            "buffer.close",
            serde_json::json!({"target":"title"}),
            window,
            cx,
        );
    }

    /// Remove a confirmed title and close an empty pane, retaining Explorer focus if selected.
    pub(super) fn finish_close_editor_title(
        &mut self,
        pane: PaneId,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let project = self.projects.active_mut();
        let active = project.active_editor_id();
        let explorer_focused = project.focus == Focus::Manager;
        let Some(editor) = project.editor_by_id_mut(pane) else {
            return;
        };
        let last = editor.buffers().len() == 1;
        project.remember_closed_tab(pane, id);
        if last && project.split_count() > 1 {
            // Retire the actual editor so undo can reattach its live view.
            self.finish_close_editor_split(pane, window, cx);
            if explorer_focused {
                self.projects.active_mut().focus_pane(Focus::Manager);
            }
            return;
        }
        if project
            .editor_by_id_mut(pane)
            .unwrap()
            .remove_buffer_tab(id, now)
        {
            if pane == active {
                self.last_cursor_space = None;
            }
            if last {
                self.hide_pane(Focus::Editor, window, cx);
            }
        }
    }

    /// Resolve dirty buffers before closing `target` in `window` through `cx`.
    pub(super) fn request_close(
        &mut self,
        target: CloseTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.close_current(target) {
            return;
        }
        self.finish_text_input(window, cx);
        if self.prepare_plugin_close(target, window, cx) {
            return;
        }
        if !self.begin_close(target) {
            self.finish_close(target, window, cx);
        }
    }

    /// Start confirmation for `target`, returning whether closure must wait.
    pub(super) fn begin_close(&mut self, target: CloseTarget) -> bool {
        for project in self.projects.iter_mut() {
            project.refresh_shared_documents();
        }
        let forced = self.forced_editor_close.take() == Some(target);
        let Some(close) = EditorClose::new(&self.projects, target) else {
            return false;
        };
        // A rapid close can occur before the periodic draft checkpoint is due.
        for buffer in &close.pending {
            buffer.document(&self.projects).checkpoint_history();
        }
        if forced {
            let mut close = close;
            close.step(Choice::DiscardAll, None, false, &mut self.projects);
            return false;
        }
        self.editor_close = Some(close);
        self.cancel_recent_removal();
        self.help.close();
        self.language_selection = None;
        self.pane_resize = None;
        self.hovered_controls = None;
        if let Some(project) = self.projects.active_project_mut() {
            project.editor.stop_drag();
            project.editor.composition_mut().clear();
        }
        true
    }

    /// Place the confirmation on the shared popup surface while it owns input.
    pub(super) fn editor_close_area(&self) -> Option<Rect> {
        self.editor_close
            .as_ref()
            .map(|_| self.corner_dialog(COLUMNS, ROWS))
    }

    /// Paint the current filename and marked captions through `cx`.
    pub(super) fn refresh_editor_close(&self, cx: &mut Context<Self>) {
        let (Some(close), Some(area)) = (&self.editor_close, self.editor_close_area()) else {
            return;
        };
        let Some(&buffer) = close.pending.front() else {
            return;
        };
        let Some((_, project)) = self.projects.indexed().find(|(tab, _)| *tab == buffer.tab) else {
            return;
        };
        let doc = match buffer.location {
            PendingLocation::Pane(pane, index) => project
                .editor_by_id(pane)
                .and_then(|e| e.buffers().get(index)),
            PendingLocation::Detached(number) => project.session_buffer(number),
        };
        let Some(doc) = doc.map(|b| &b.vim.doc) else {
            return;
        };
        let filename = doc.path.as_deref().map_or_else(
            || i18n::text("editor.untitled").into(),
            |path| display_path(path.strip_prefix(&project.root).unwrap_or(path)),
        );
        let spacing = &self.spacing;
        let slot = 2..area.w.saturating_sub(2);
        let mut frame = Frame::new(area.w, area.h);
        let title = i18n::text("editor_close.title");
        frame.border(title, true, false, spacing);
        let details_row = 1;
        if close.target.closes_project() {
            frame.label(
                details_row,
                slot.clone(),
                &spacing.ellipsize(&project.name(), slot.len()),
                MUTED,
                spacing,
            );
        }
        frame.label(
            details_row + 1,
            slot.clone(),
            &spacing.ellipsize(&filename, slot.len()),
            TEXT,
            spacing,
        );
        for button in button_slots(
            spacing,
            close.pending.len() > 1,
            area.w,
            &self.command_hints(),
        ) {
            let enabled =
                !close.picking_path && (close.waiting.is_none() || button.action == Choice::Cancel);
            frame.button(
                area.h.saturating_sub(2),
                &button,
                if enabled { ACCENT } else { MUTED },
                spacing,
            );
        }
        self.popup_panel
            .update(cx, |panel, cx| panel.set(frame, cx));
    }

    /// Handle `event` in `window` through `cx`, consuming clicks behind the dialog.
    pub(super) fn press_editor_close(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(close), Some(area)) = (&self.editor_close, self.editor_close_area()) else {
            return false;
        };
        let cell = self.metrics.cell(event.position);
        if let Some(choice) = click_choice(
            area,
            cell,
            event.click_count,
            &button_slots(
                &self.spacing,
                close.pending.len() > 1,
                area.w,
                &self.command_hints(),
            ),
        ) {
            self.choose_editor_close(choice, Source::Pointer, window, cx);
        }
        true
    }

    /// Keep edits and release a pending close, including any slow formatter.
    pub(super) fn cancel_editor_close(
        &mut self,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_editor_close(Choice::Cancel, source, window, cx);
    }
}

#[cfg(test)]
mod tests;
