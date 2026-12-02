//! Retained native pane navigation and Vim documents, independent from the workspace.

use crate::ui::{
    components::grid_button_row::{BorrowedButtonRow, ButtonAlign},
    mnemonic::BorrowedMnemonic,
    theme::{MUTED, style},
};
use crate::{
    grid::{
        render::{Frame, GridLayer, LabelStyle, Metrics, Panel as RenderPanel, Rect},
        windows::{
            WindowFrame,
            editor::{EditorLayers, EditorWindow},
        },
    },
    ui::{
        components::{grid_list::GridList, grid_tree::GridTree},
        keys::normal_character,
        text::TextSpacing,
        theme::{CURRENT, GOLD, TEXT},
    },
};
use gpui::{App, AppContext, Entity, Keystroke, Pixels, Point};
use nanobug::{
    animation::scroll::{GridScroll, ScrollInput},
    document::Document,
    vim::{InputMappings, Mode},
};
use nanobug_plugin_sdk::panel::MenuItem;
use nanobug_plugin_sdk::panel::{Axis, Content, Layout, Panel, Size};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// Semantic effects sent through the workspace adapter and current Session revision checks.
pub(in crate::grid) enum Effect {
    Action {
        pane: String,
        action: String,
        argument: Value,
    },
    Draft(String),
    Clipboard(String),
    Close,
}

/// A native pane's host state survives guest content refreshes.
struct PaneState {
    selected: Option<String>,
    published_selection: Option<String>,
    /// Explorer geometry rebuilt with the guest's visible file-row preorder.
    file_tree: Option<GridTree>,
    scroll: GridScroll,
    editor: Option<EditorWindow>,
    document: Option<(String, u64)>,
    layers: Option<EditorLayers<Entity<RenderPanel>>>,
    reveal_revision: Option<u64>,
    reveal_pending: bool,
}

/// One nested native border, retained separately from the interactive child panes.
struct FrameArea {
    /// Title from the corresponding declarative frame.
    title: String,
    /// Complete border allocation in workspace grid cells.
    area: Rect,
}

impl Default for PaneState {
    fn default() -> Self {
        Self {
            selected: None,
            published_selection: None,
            file_tree: None,
            scroll: GridScroll::default(),
            editor: None,
            document: None,
            layers: None,
            reveal_revision: None,
            reveal_pending: false,
        }
    }
}

/// Native panel data and local selection, owned by the surface window.
pub(in crate::grid) struct NativePanel {
    frame: Panel,
    generation: u64,
    panes: BTreeMap<String, PaneState>,
    focus: String,
    /// A requested focus token is consumed only once its pane is actually published.
    applied_focus_revision: Option<u64>,
    areas: BTreeMap<String, Rect>,
    /// Text pane owners mapped to their separately focusable interior button footers.
    footers: BTreeMap<String, String>,
    /// Leaves that use their entire allocation without an additional pane border.
    inline: BTreeSet<String>,
    /// Containers in preorder, painted before their children.
    frames: Vec<FrameArea>,
    /// Reusable chrome layers keyed by the current container's preorder slot.
    frame_layers: Vec<Entity<RenderPanel>>,
    menu_selected: usize,
    menu_dismissed: bool,
    menu_panel: Option<Entity<RenderPanel>>,
    menu_text_panel: Option<Entity<RenderPanel>>,
    menu_scroll: GridScroll,
    /// Last guest request consumed without mutating the original project's layout.
    opened_file: Option<u64>,
    /// Host validation failures stay visible in this panel's footer.
    error: Option<String>,
    /// A failed real-file request keeps its closing frame visible until the next explicit reply.
    open_error: bool,
    /// Difference navigation prefix is local to the native pane.
    difference_prefix: Option<char>,
    /// One acknowledgement after a guest replacement is accepted or rejected against native text.
    pending_effects: Vec<Effect>,
    /// Save operations freeze their source text before asynchronous guest acknowledgement.
    locked_panes: BTreeSet<String>,
}

mod cursor;
mod file_tree;
mod input;
mod layout;
mod syntax;
pub(in crate::grid) use syntax::NativeSyntaxStamp;
#[cfg(test)]
mod tests;
mod view;
mod viewport;
use view::buttons;
impl NativePanel {
    /// Attach a new live guest generation; subsequent frames preserve local navigation.
    pub(in crate::grid) fn new(frame: &Panel, generation: u64, draft: &str) -> Self {
        let mut state = Self {
            frame: frame.clone(),
            generation,
            panes: BTreeMap::new(),
            focus: String::new(),
            applied_focus_revision: None,
            areas: BTreeMap::new(),
            footers: BTreeMap::new(),
            inline: BTreeSet::new(),
            frames: Vec::new(),
            frame_layers: Vec::new(),
            menu_selected: 0,
            menu_dismissed: false,
            menu_panel: None,
            menu_text_panel: None,
            menu_scroll: GridScroll::default(),
            opened_file: None,
            error: None,
            open_error: false,
            difference_prefix: None,
            pending_effects: Vec::new(),
            locked_panes: BTreeSet::new(),
        };
        state.sync(frame, generation, draft);
        state
    }

    /// Reconcile guest revisions without replacing an editable draft on ordinary refresh.
    pub(in crate::grid) fn sync(&mut self, frame: &Panel, generation: u64, draft: &str) {
        if !self.panes.is_empty()
            && self.generation == generation
            && self.frame.id == frame.id
            && self.frame.revision == frame.revision
        {
            return;
        }
        if self.generation != generation || self.frame.id != frame.id {
            *self = Self::new(frame, generation, draft);
            return;
        }
        if self.frame.revision != frame.revision {
            if self.open_error {
                self.open_error = false;
                self.error = None;
            }
            if frame.menu.is_some() && (self.frame.menu.is_none() || self.menu_dismissed) {
                self.menu_selected = 0;
                self.menu_scroll = GridScroll::default();
            }
            self.menu_dismissed = false;
        }
        self.locked_panes = frame.locked_panes.iter().cloned().collect();
        if self.applied_focus_revision != Some(frame.focus_revision)
            && let Some(id) = frame
                .focus
                .as_ref()
                .filter(|id| frame.panes.iter().any(|pane| &pane.id == *id))
        {
            self.focus.clone_from(id);
            self.applied_focus_revision = Some(frame.focus_revision);
        } else if self.focus.is_empty() {
            self.focus = frame.panes[0].id.clone();
        }
        for pane in &frame.panes {
            let state = self.panes.entry(pane.id.clone()).or_default();
            match &pane.content {
                Content::List { rows, selected, .. } => {
                    state.file_tree = file_tree::tree(rows);
                    if state.published_selection != *selected
                        || state
                            .selected
                            .as_ref()
                            .is_none_or(|id| !rows.iter().any(|row| row.id == *id))
                    {
                        state.selected = selected
                            .clone()
                            .or_else(|| rows.first().map(|row| row.id.clone()));
                        state.reveal_pending = true;
                    }
                    state.published_selection = selected.clone();
                }
                Content::Text { document } => {
                    let identity = (document.id.clone(), document.revision);
                    let replacement = state.editor.is_none()
                        || state.document.as_ref().is_none_or(|(id, revision)| {
                            id != &document.id
                                || document.read_only && *revision != document.revision
                        });
                    if replacement {
                        let text = if document.draft {
                            draft
                        } else {
                            &document.text
                        };
                        let doc = Document::new(text);
                        state.editor = Some(if document.read_only {
                            EditorWindow::read_only(doc)
                        } else {
                            EditorWindow::new(doc)
                        });
                    } else if document.draft
                        && state
                            .document
                            .as_ref()
                            .is_some_and(|(_, old)| *old != document.revision)
                        && state
                            .editor
                            .as_ref()
                            .is_some_and(|editor| editor.vim().doc.text != draft)
                    {
                        // A deliberate guest revision acknowledges a successful commit's cleared draft.
                        state.editor = Some(EditorWindow::new(Document::new(draft)));
                    } else if !document.draft
                        && !document.read_only
                        && state
                            .document
                            .as_ref()
                            .is_some_and(|(_, old)| *old != document.revision)
                    {
                        if let Some(editor) = &mut state.editor {
                            if document.expected_revision == Some(editor.vim().doc.revision) {
                                let text = document.text.clone();
                                editor.edit(|vim, _| {
                                    vim.doc.replace(0..vim.doc.text.len(), &text, true);
                                    nanobug::vim::Action::None
                                });
                            } else if editor.vim().doc.text != document.text {
                                self.error =
                                    Some("文本已更新，未覆盖新的手动修改；请刷新后重试".into());
                            }
                            if let Some(action) = &document.on_change {
                                self.pending_effects.push(Effect::Action {
                                    pane: pane.id.clone(), action: action.clone(),
                                    argument: json!({"pane":pane.id,"focus":self.focus,"document_id":document.id,"document_revision":editor.vim().doc.revision,"text":editor.vim().doc.text}),
                                });
                            }
                        }
                    }
                    state.document = Some(identity);
                    if let Some(editor) = &mut state.editor {
                        editor.set_native_presentation(document.presentation.clone());
                    }
                    if let Some(line) = document
                        .reveal_line
                        .filter(|_| state.reveal_revision != Some(document.reveal_revision))
                    {
                        if let Some(editor) = &mut state.editor {
                            let offset = editor
                                .vim()
                                .doc
                                .starts
                                .get(line)
                                .copied()
                                .unwrap_or(editor.vim().doc.text.len());
                            editor.jump_to(offset);
                            state.reveal_pending = true;
                        }
                    }
                    state.reveal_revision = Some(document.reveal_revision);
                }
                Content::Label { .. } | Content::Buttons { .. } => {}
            }
        }
        self.reconcile_syntax_paths(frame);
        self.frame = frame.clone();
    }

    /// Published identity for revision-checked callbacks.
    pub(in crate::grid) fn frame(&self) -> &Panel {
        &self.frame
    }
    /// Drain replacement acknowledgements once through the ordinary revision-checked action path.
    pub(in crate::grid) fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.pending_effects)
    }
    /// Footer text gives local validation failures priority over the guest's ordinary hints.
    pub(in crate::grid) fn hints(&self) -> &str {
        self.error.as_deref().unwrap_or(&self.frame().hints)
    }
    /// Preserve a visible explanation after a host-owned operation fails.
    pub(in crate::grid) fn set_error(&mut self, error: String) {
        self.error = Some(error);
        self.open_error = true;
    }
    /// Consume a request once per live native panel generation.
    pub(in crate::grid) fn take_open_file(&mut self) -> Option<String> {
        let request = self.frame.open_file.as_ref()?;
        if self.opened_file == Some(request.id) {
            return None;
        }
        self.opened_file = Some(request.id);
        Some(request.path.clone())
    }
    /// Keep a closing publication attached until its accompanying file request is handled.
    pub(in crate::grid) fn pending_open_file(&self) -> bool {
        self.open_error
            || self
                .frame
                .open_file
                .as_ref()
                .is_some_and(|request| self.opened_file != Some(request.id))
    }
    /// Focused Vim document, if this pane contains one and no local menu owns input.
    pub(in crate::grid) fn editor(&self) -> Option<&EditorWindow> {
        if self.menu_open() {
            None
        } else {
            self.panes.get(&self.focus)?.editor.as_ref()
        }
    }
    /// Mutable focused native text for IME composition and confirmed input.
    pub(in crate::grid) fn editor_mut(&mut self) -> Option<&mut EditorWindow> {
        if self.menu_open() {
            None
        } else {
            self.panes.get_mut(&self.focus)?.editor.as_mut()
        }
    }
    /// Native text entry follows the actual Vim mode.
    pub(in crate::grid) fn accepts_text(&self) -> bool {
        !self.locked_panes.contains(&self.focus)
            && self
                .editor()
                .is_some_and(|editor| editor.vim().accepts_text())
    }
    /// Lock before sending a write action, closing the gap before the pending guest frame arrives.
    pub(in crate::grid) fn lock_action(&mut self, action: &str) {
        if let Some(panes) = self.frame.action_locks.get(action) {
            self.locked_panes.extend(panes.iter().cloned());
            for id in panes {
                if let Some(editor) = self.panes.get_mut(id).and_then(|pane| pane.editor.as_mut()) {
                    editor.composition_mut().clear();
                }
            }
        }
    }
    /// Current local popup state, independent from asynchronous guest menu dismissal.
    fn menu_open(&self) -> bool {
        self.frame.menu.is_some() && !self.menu_dismissed
    }
    /// Focus identity exposed to the adapter for selection restoration and diagnostics.
    pub(in crate::grid) fn focus(&self) -> &str {
        &self.focus
    }

    /// Last published native allocation, shared with pointer and editor geometry consumers.
    pub(in crate::grid) fn pane_area(&self, id: &str) -> Option<Rect> {
        self.areas.get(id).copied()
    }

    /// Published list navigation for native regressions, including off-screen retained lists.
    #[cfg(test)]
    pub(in crate::grid) fn list_navigation(
        &self,
        id: &str,
    ) -> Option<(Option<String>, f32, usize)> {
        let state = self.panes.get(id)?;
        Some((
            state.selected.clone(),
            state.scroll.position(),
            state.scroll.target(),
        ))
    }

    /// Actual nested border allocations in layout preorder for native integration checks.
    #[cfg(test)]
    pub(in crate::grid) fn frame_areas(&self) -> Vec<(String, Rect)> {
        self.frames
            .iter()
            .map(|frame| (frame.title.clone(), frame.area))
            .collect()
    }
}
