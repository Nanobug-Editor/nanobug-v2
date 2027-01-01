//! Retained native pane navigation and Vim documents, independent from the workspace.

use crate::ui::components::grid_view::GridView;

use crate::ui::{
    components::grid_button_row::{BorrowedButtonRow, ButtonAlign},
    components::grid_shortcut::GridShortcut,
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
        theme::{GOLD, TEXT},
    },
};
use gpui::{App, AppContext, Entity, Keystroke, Pixels, Point};
#[cfg(test)]
use nanobug::vim::Mode;
use nanobug::{
    animation::scroll::ScrollInput,
    document::Document,
    view::{ViewContext, ViewPolicy},
    vim::InputMappings,
};
use nanobug_plugin_sdk::panel::MenuItem;
use nanobug_plugin_sdk::panel::{Axis, Content, Layout, Panel, Size};
use nanobug_plugin_sdk::panel::{KeyBinding, Pane};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

/// A title opts in only when the pane declares the marked key as its own focus action.
/// Keep ordinary titles (including file names containing '&') literal.
fn title_shortcut(pane: &Pane) -> Option<(GridShortcut<'_>, &KeyBinding)> {
    let action = pane.on_focus.as_ref()?;
    let shortcut = GridShortcut::localized(&pane.title);
    let binding = pane
        .bindings
        .iter()
        .find(|binding| &binding.action == action && shortcut.matches(&binding.key))?;
    Some((shortcut, binding))
}

/// Semantic effects sent through the workspace adapter and current Session revision checks.
pub(in crate::grid) enum Effect {
    Action {
        pane: String,
        action: String,
        argument: Value,
    },
    Draft(String),
    Save,
    Clipboard(String),
    /// Open a validated web URL only from an activated declared context-menu entry.
    OpenUrl(String),
    Close,
}

/// A native pane's host state survives guest content refreshes.
struct PaneState {
    selected: Option<String>,
    published_selection: Option<String>,
    wheel_selected: bool,
    /// Stable identity lookup avoids scanning every loaded row during input and animation.
    row_indices: HashMap<String, usize>,
    /// Immutable row version supplying the lookup and tree; selection-only replies reuse both.
    row_revision: Option<u64>,
    /// Last loaded tail already requested by pagination; appending rows permits another request.
    requested_tail: Option<(usize, String)>,
    /// Time of the last explicit pagination input; cancelled requests can be retried without polling.
    requested_at: f64,
    /// Shared tree geometry for non-tabular guest rows, rebuilt with their visible preorder.
    tree: Option<GridTree>,
    scroll: GridView,
    /// Visible prefix length for an expanded topology boundary; ordinary lists keep every row.
    fixed_rows: Option<usize>,
    /// Shared occupied lane count for an expanded row, its footer and the intervening details.
    fixed_graph_lanes: Option<usize>,
    /// Expanded history uses a bounded drawing projection; retained guest rows remain untouched.
    local_graph: Option<local_graph::Rows>,
    context: ViewContext,
    editor: Option<EditorWindow>,
    document: Option<(String, u64)>,
    bound_handle: Option<u64>,
    snapshot: Option<nanobug_plugin_sdk::panel::ComparisonSnapshot>,
    surface: Option<super::editor::file_surface::FileSurface>,
    layers: Option<EditorLayers<Entity<RenderPanel>>>,
    reveal_revision: Option<u64>,
    reveal_pending: bool,
}

/// One nested native border, retained separately from the interactive child panes.
struct FrameArea {
    /// Optional inline button pane painted directly on the top edge.
    toolbar: Option<String>,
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
            wheel_selected: false,
            row_indices: HashMap::new(),
            row_revision: None,
            requested_tail: None,
            requested_at: 0.,
            tree: None,
            scroll: GridView::default(),
            fixed_rows: None,
            fixed_graph_lanes: None,
            local_graph: None,
            context: ViewContext::Embedded,
            editor: None,
            document: None,
            bound_handle: None,
            snapshot: None,
            surface: None,
            layers: None,
            reveal_revision: None,
            reveal_pending: false,
        }
    }
}

impl PaneState {
    /// Resolve local selection inside the currently navigable prefix in constant expected time.
    fn selected_index<'a>(
        &self,
        rows: impl Into<nanobug_plugin_sdk::panel::RowSlice<'a>>,
    ) -> Option<usize> {
        let rows = rows.into();
        self.selected
            .as_ref()
            .and_then(|id| self.row_indices.get(id))
            .copied()
            .filter(|index| *index < rows.len())
    }

    /// Restrict `rows` to the visible prefix pinned by the current expanded layout.
    fn visible_rows<'a>(
        &self,
        rows: &'a nanobug_plugin_sdk::panel::Rows,
    ) -> nanobug_plugin_sdk::panel::RowSlice<'a> {
        rows.slice(..self.fixed_rows.unwrap_or(rows.len()).min(rows.len()))
    }
}

/// Native panel data and local selection, owned by the surface window.
pub(in crate::grid) struct NativePanel {
    /// Optional per-row semantic foregrounds for built-in table columns.
    column_ink: std::sync::Arc<HashMap<String, ColumnInk>>,
    frame: Panel,
    generation: u64,
    panes: BTreeMap<String, PaneState>,
    /// Shared comparison folds survive lightweight guest publications and source refreshes.
    fold_groups: BTreeMap<String, folding::FoldGroup>,
    /// User folding intent survives loading frames, short files and locally revealed regions.
    folded_groups: BTreeSet<String>,
    /// Explicitly expanded groups override the default folded view, including across cold starts.
    expanded_groups: BTreeSet<String>,
    /// Structural comparison changes that require publishing retained layers before the next paint.
    comparison_view_revision: u64,
    /// Host-owned column widths and the current split geometry, independent of guest updates.
    columns: resize::Columns,
    focus: String,
    /// Latest local browse intent wins over delayed guest focus acknowledgements.
    local_focus: Option<String>,
    /// First pointer row survives one layout-changing reply, never a keyboard or wheel action.
    list_press: Option<click::ListPress>,
    /// A requested focus token is consumed only once its pane is actually published.
    applied_focus_revision: Option<u64>,
    areas: BTreeMap<String, Rect>,
    /// Temporary host-selected text windows; the original declaration remains intact.
    fullscreen_panes: Option<Vec<String>>,
    /// Text pane owners mapped to their separately focusable interior button footers.
    footers: BTreeMap<String, String>,
    /// Leaves that use their entire allocation without an additional pane border.
    inline: BTreeSet<String>,
    /// Containers in preorder, painted before their children.
    frames: Vec<FrameArea>,
    /// Reusable chrome layers keyed by the current container's preorder slot.
    frame_layers: Vec<Entity<RenderPanel>>,
    /// Noninteractive graph continuations alongside expanded row details.
    graph_bridges: Vec<expanded::Bridge>,
    /// Retained rendering layers for the current expanded graph continuations.
    graph_bridge_layers: Vec<Entity<RenderPanel>>,
    /// Expanded graph projections survive layout/animation frames until their visible rows change.
    local_graph_cache: BTreeMap<String, local_graph::Cache>,
    /// Transient Explorer-style full filename drawn above the neighboring panes.
    tree_name_preview: Option<Entity<RenderPanel>>,
    menu_selected: usize,
    assigned_keys: BTreeMap<String, Option<String>>,
    menu_dismissed: bool,
    menu_panel: Option<Entity<RenderPanel>>,
    menu_text_panel: Option<Entity<RenderPanel>>,
    menu_scroll: GridView,
    /// New cascading-menu instances retain local navigation through unrelated guest publications.
    context_menu: Option<crate::ui::components::grid_menu::GridMenu>,
    context_definition: Option<nanobug_plugin_sdk::panel::ContextMenu>,
    context_legacy: bool,
    context_sequence: u64,
    selections: BTreeMap<String, selection::Selection>,
    context_dismissed: Option<u64>,
    context_hover: Option<gpui::Task<()>>,
    /// Last guest warning already consumed by the workspace's passive notification service.
    noticed: Option<u64>,
    /// Host validation failures waiting for the same passive warning service.
    error: Option<String>,
    /// A failed real-file request keeps its closing frame visible until the next explicit reply.
    open_error: bool,
    /// Difference navigation prefix is local to the native pane.
    /// One acknowledgement after a guest replacement is accepted or rejected against native text.
    pending_effects: Vec<Effect>,
    hunks: BTreeMap<String, hunks::Group>,
    comparisons: projection_worker::Worker,
    hunk_hits: Vec<hunks::Strip>,
    hunk_panels: Vec<Entity<RenderPanel>>,
    /// Save operations freeze their source text before asynchronous guest acknowledgement.
    locked_panes: BTreeSet<String>,
}

/// One host table cell with byte ranges in its untruncated text.
#[derive(Default)]
pub(in crate::grid) struct ColumnInk {
    pub column: usize,
    pub spans: Vec<(
        std::ops::Range<usize>,
        nanobug_plugin_sdk::panel::FileStatus,
    )>,
}

mod click;
mod context_menu;
pub(in crate::grid) use context_menu::MenuStep;
mod controls;
pub(in crate::grid) use controls::{Control, ControlKind};
mod checkbox;
mod cursor;
mod expanded;
mod file_tree;
mod folding;
mod fullscreen;
mod graph;
mod input;
mod navigation;
mod selection;
pub(in crate::grid) use navigation::ListStep;
mod hit_geometry;
pub(in crate::grid) use hit_geometry::HitGeometry;
mod binding;
mod hunks;
mod layout;
mod list_tree;
mod local_graph;
mod pagination;
mod projection;
mod retained;
pub(in crate::grid) use hunks::Hunk;
mod projection_worker;
mod resize;
mod session;
pub(in crate::grid) use session::NativePanelSnapshot;
mod syntax;
pub(in crate::grid) use syntax::NativeSyntaxStamp;
#[cfg(test)]
mod click_tests;
#[cfg(test)]
mod comparison_tests;
#[cfg(test)]
mod large_fixture_tests;
#[cfg(test)]
mod navigation_tests;
#[cfg(test)]
mod pagination_tests;
#[cfg(test)]
mod tests;
mod view;
mod viewport;
use view::buttons;
impl NativePanel {
    pub(in crate::grid) fn set_column_ink(
        &mut self,
        ink: std::sync::Arc<HashMap<String, ColumnInk>>,
    ) {
        self.column_ink = ink;
    }

    /// Attach a new live guest generation; subsequent frames preserve local navigation.
    pub(in crate::grid) fn new(frame: &Panel, generation: u64, draft: &str) -> Self {
        let mut state = Self {
            frame: frame.clone(),
            column_ink: Default::default(),
            generation,
            panes: BTreeMap::new(),
            fold_groups: BTreeMap::new(),
            folded_groups: BTreeSet::new(),
            expanded_groups: BTreeSet::new(),
            comparison_view_revision: 0,
            columns: resize::Columns::default(),
            focus: String::new(),
            local_focus: None,
            list_press: None,
            applied_focus_revision: None,
            areas: BTreeMap::new(),
            fullscreen_panes: None,
            footers: BTreeMap::new(),
            inline: BTreeSet::new(),
            frames: Vec::new(),
            frame_layers: Vec::new(),
            graph_bridges: Vec::new(),
            graph_bridge_layers: Vec::new(),
            local_graph_cache: BTreeMap::new(),
            tree_name_preview: None,
            menu_selected: 0,
            assigned_keys: BTreeMap::new(),
            menu_dismissed: false,
            menu_panel: None,
            menu_text_panel: None,
            menu_scroll: GridView::default(),
            context_menu: None,
            context_definition: None,
            context_legacy: false,
            context_sequence: 0,
            selections: BTreeMap::new(),
            context_dismissed: None,
            context_hover: None,
            noticed: None,
            error: None,
            open_error: false,
            pending_effects: Vec::new(),
            hunks: BTreeMap::new(),
            hunk_hits: Vec::new(),
            hunk_panels: Vec::new(),
            comparisons: Default::default(),
            locked_panes: BTreeSet::new(),
        };
        state.sync(frame, generation, draft);
        state
    }

    /// Reconcile guest revisions without replacing an editable draft on ordinary refresh.
    pub(in crate::grid) fn sync(&mut self, frame: &Panel, generation: u64, draft: &str) {
        if frame.list_snapshots.values().any(|snapshot| {
            snapshot.retain_rows
                || snapshot.append_from.is_some()
                || !snapshot.collapsed.is_empty()
                || !snapshot.row_states.is_empty()
        }) {
            self.set_error("列表内容引用尚未解析，请重新打开面板".into());
            if self.panes.is_empty() {
                self.frame.closed = true;
                self.frame.panes.clear();
                self.frame.list_snapshots.clear();
            }
            return;
        }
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
        let retained: BTreeSet<_> = frame
            .panes
            .iter()
            .filter(|pane| {
                matches!(&pane.content, Content::Text { document } if document.retain_content)
            })
            .map(|pane| pane.id.clone())
            .collect();
        let resolved = match self.resolve_retained(frame) {
            Ok(frame) => frame,
            Err(error) => {
                self.set_error(error);
                return;
            }
        };
        let frame = resolved.as_ref();
        self.sync_context_menu(frame);
        if frame.closed || frame.menu.is_some() {
            self.list_press = None;
        }
        if self.frame.revision != frame.revision {
            if self.open_error {
                self.open_error = false;
                self.error = None;
            }
            if frame.menu.is_some() && (self.frame.menu.is_none() || self.menu_dismissed) {
                self.menu_selected = 0;
                self.menu_scroll = GridView::default();
            }
            self.menu_dismissed = false;
        }
        self.locked_panes = frame.locked_panes.iter().cloned().collect();
        self.local_focus = self
            .local_focus
            .take()
            .filter(|id| frame.panes.iter().any(|pane| &pane.id == id));
        if let Some(id) = &self.local_focus {
            self.focus.clone_from(id);
            self.applied_focus_revision = Some(frame.focus_revision);
        } else if self.applied_focus_revision != Some(frame.focus_revision)
            && let Some(id) = frame
                .focus
                .as_ref()
                .filter(|id| frame.panes.iter().any(|pane| &pane.id == *id))
        {
            self.focus.clone_from(id);
            self.applied_focus_revision = Some(frame.focus_revision);
        } else if self.focus.is_empty()
            && let Some(first) = frame.panes.first()
        {
            self.focus.clone_from(&first.id);
        }
        let mut stale_presentations = BTreeSet::new();
        let mut comparison_groups = BTreeSet::new();
        // Resolve roles once per published frame, before any document or worker reply arrives.
        let mut group_sizes = HashMap::<&str, usize>::new();
        for pane in &frame.panes {
            if let Content::Text { document } = &pane.content
                && let Some(group) = document.presentation.scroll_group.as_deref()
            {
                *group_sizes.entry(group).or_default() += 1;
            }
        }
        let new_notice = frame.notice.as_ref().is_some_and(|notice| {
            self.frame
                .notice
                .as_ref()
                .is_none_or(|previous| previous.id != notice.id)
        });
        for pane in &frame.panes {
            let new_pane = !self.panes.contains_key(&pane.id);
            let state = self.panes.entry(pane.id.clone()).or_default();
            match &pane.content {
                Content::List {
                    rows,
                    header,
                    selected,
                    ..
                } => {
                    let revision = frame
                        .list_snapshots
                        .get(&pane.id)
                        .map(|snapshot| snapshot.revision);
                    if revision.is_none()
                        || state.row_revision != revision
                        || state.row_indices.len() != rows.len()
                    {
                        if revision.is_some() && state.row_revision != revision {
                            state.requested_tail = None;
                        }
                        // Resolved checkbox overlays have no immutable row revision, but their
                        // navigation geometry is unchanged. Keep indexes and tree allocations.
                        let appended =
                            frame
                                .row_appends
                                .get(&pane.id)
                                .is_some_and(|(base, count)| {
                                    !new_pane
                                        && !header.is_empty()
                                        && state.row_revision == Some(*base)
                                        && state.row_indices.len() == *count
                                        && rows.len() >= *count
                                });
                        let same_geometry = !appended
                            && self
                                .frame
                                .panes
                                .iter()
                                .find(|previous| previous.id == pane.id)
                                .is_some_and(|previous| {
                                    matches!(&previous.content,
                                Content::List { rows: previous, header: previous_header, .. }
                                    if previous_header.is_empty() == header.is_empty()
                                        && list_tree::same_geometry(previous, rows))
                                });
                        if appended {
                            let prefix = state.row_indices.len();
                            state.row_indices.extend(
                                rows.iter()
                                    .enumerate()
                                    .skip(prefix)
                                    .map(|(index, row)| (row.id.clone(), index)),
                            );
                        } else if new_pane
                            || state.row_indices.len() != rows.len()
                            || !same_geometry
                        {
                            state.row_indices = rows
                                .iter()
                                .enumerate()
                                .map(|(index, row)| (row.id.clone(), index))
                                .collect();
                            state.tree = header.is_empty().then(|| list_tree::tree(rows)).flatten();
                        }
                        state.row_revision = revision;
                    }
                    // A failed guest request reports a new notice; the next explicit input may retry.
                    if new_notice || frame.closed {
                        state.requested_tail = None;
                    }
                    if state.published_selection != *selected
                        || state
                            .selected
                            .as_ref()
                            .is_none_or(|id| !state.row_indices.contains_key(id))
                    {
                        state.selected = selected
                            .clone()
                            .or_else(|| rows.first().map(|row| row.id.clone()));
                        state.reveal_pending = true;
                    }
                    state.published_selection = selected.clone();
                }
                Content::Text { document } => {
                    let presentation = &document.presentation;
                    let group_size = presentation
                        .scroll_group
                        .as_deref()
                        .and_then(|group| group_sizes.get(group))
                        .copied()
                        .unwrap_or(0);
                    let context = ViewPolicy::for_panel(document, group_size).0;
                    let context_changed = state.context != context;
                    state.context = context;
                    if document.presentation.host_compare
                        && let Some(group) = &document.presentation.scroll_group
                    {
                        comparison_groups.insert(group.clone());
                    }
                    let identity = (document.id.clone(), document.revision);
                    let mut rejected = false;
                    let replacement = (state.editor.is_none()
                        && state.surface.is_none()
                        && state.snapshot.is_none())
                        || state.bound_handle != document.binding
                        || state.snapshot.is_some() && state.snapshot != document.snapshot
                        || state.document.as_ref().is_none_or(|(id, revision)| {
                            id != &document.id
                                || document.read_only && *revision != document.revision
                        });
                    if replacement {
                        state.surface = document.image.as_ref().map(|image| {
                            super::editor::file_surface::FileSurface::snapshot(
                                image.bytes.clone(),
                                &image.format,
                            )
                        });
                        let text = if document.draft {
                            draft
                        } else {
                            &document.text
                        };
                        let doc = Document::new(text);
                        state.bound_handle = None;
                        state.snapshot = None;
                        state.editor = Some(EditorWindow::for_view(
                            doc,
                            document.read_only || document.binding.is_some(),
                            context,
                        ));
                        if document.image.is_some() {
                            state.editor = None;
                        }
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
                        state.editor =
                            Some(EditorWindow::for_view(Document::new(draft), false, context));
                    } else if document.binding.is_none()
                        && !document.draft
                        && !document.read_only
                        && state
                            .document
                            .as_ref()
                            .is_some_and(|(_, old)| *old != document.revision)
                        && let Some(editor) = &mut state.editor
                    {
                        if document.expected_revision == Some(editor.vim().doc.revision) {
                            let text = document.text.clone();
                            editor.edit(|vim, _| {
                                vim.doc.replace(0..vim.doc.text.len(), &text, true);
                                nanobug::vim::Action::None
                            });
                        } else if editor.vim().doc.text != document.text {
                            rejected = true;
                            self.error =
                                Some("文本已更新，未覆盖新的手动修改；请刷新后重试".into());
                        }
                        if let Some(action) = &document.on_change {
                            self.pending_effects.push(Effect::Action {
                                pane: pane.id.clone(),
                                action: action.clone(),
                                argument: json!({
                                    "pane": pane.id,
                                    "focus": self.focus,
                                    "document_id": document.id,
                                    "document_revision": editor.vim().doc.revision,
                                    "text": editor.vim().doc.text
                                }),
                            });
                        }
                    }
                    if !rejected {
                        state.document = Some(identity);
                    }
                    if let Some(surface) = &mut state.surface {
                        surface.set_context(context);
                    }
                    if let Some(editor) = &mut state.editor {
                        editor.set_view_context(context);
                        editor.set_normal_navigation(matches!(
                            document.normal_mode,
                            nanobug_plugin_sdk::panel::NormalMode::Navigation
                        ));
                    }
                    let presentation_matches = document.snapshot.is_none()
                        && state.editor.as_ref().is_some_and(|editor| {
                            retained.contains(&pane.id) || editor.vim().doc.text == document.text
                        });
                    if !presentation_matches {
                        stale_presentations.insert(pane.id.clone());
                        if let Some(group) = &document.presentation.scroll_group {
                            comparison_groups.insert(group.clone());
                        }
                    }
                    if presentation_matches
                        && (context_changed || !retained.contains(&pane.id))
                        && let Some(editor) = &mut state.editor
                    {
                        editor.set_native_presentation(document.presentation.clone());
                    }
                    let source_attached = presentation_matches
                        || document
                            .snapshot
                            .is_some_and(|snapshot| state.snapshot == Some(snapshot));
                    if source_attached
                        && let Some(annotations) = &document.presentation.annotations
                        && let Some(editor) = &mut state.editor
                    {
                        editor.set_line_annotations((!annotations.is_empty()).then(|| {
                            nanobug_plugin_sdk::panel::DocumentAnnotations {
                                opening: editor.vim().doc.opening,
                                revision: editor.vim().doc.revision,
                                rows: annotations.clone(),
                            }
                        }));
                    }
                    if let Some(line) = document.reveal_line.filter(|_| {
                        source_attached && state.reveal_revision != Some(document.reveal_revision)
                    }) && let Some(editor) = &mut state.editor
                    {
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
                    if source_attached {
                        state.reveal_revision = Some(document.reveal_revision);
                    }
                }
                Content::Label { .. } | Content::Buttons { .. } => {}
            }
        }
        self.reconcile_syntax_paths(frame);
        let mut accepted = self.accept_resolved(resolved);
        for pane in &mut accepted.panes {
            if stale_presentations.contains(&pane.id)
                && let Content::Text { document } = &mut pane.content
                && let Some(Content::Text { document: previous }) = self
                    .frame
                    .panes
                    .iter()
                    .find(|previous| previous.id == pane.id)
                    .map(|previous| &previous.content)
            {
                let annotations = document.presentation.annotations.clone();
                document.presentation = previous.presentation.clone();
                if annotations.is_some() {
                    document.presentation.annotations = annotations;
                }
            }
        }
        self.frame = accepted;
        self.reconcile_selections();
        for group in comparison_groups {
            self.realign_comparison_group(&group);
        }
        self.refresh_comparison_folding();
    }

    /// Published identity for revision-checked callbacks.
    pub(in crate::grid) fn frame(&self) -> &Panel {
        &self.frame
    }
    /// The editable draft belongs to the host, and survives replacement of its plugin process.
    pub(in crate::grid) fn draft_text(&self) -> Option<&str> {
        self.frame.panes.iter().find_map(|pane| {
            matches!(&pane.content, Content::Text { document } if document.draft)
                .then(|| {
                    self.panes
                        .get(&pane.id)?
                        .editor
                        .as_ref()
                        .map(|editor| editor.vim().doc.text.as_str())
                })
                .flatten()
        })
    }
    /// Drain replacement acknowledgements once through the ordinary revision-checked action path.
    pub(in crate::grid) fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.pending_effects)
    }
    /// Keep the footer dedicated to the guest's contextual keyboard shortcuts.
    pub(in crate::grid) fn hints(&self) -> &str {
        &self.frame().hints
    }
    /// Consume a new warning once per live generation, prioritizing local validation failures.
    pub(in crate::grid) fn take_notice(&mut self) -> Option<String> {
        let guest = self
            .frame
            .notice
            .as_ref()
            .filter(|notice| self.noticed != Some(notice.id));
        if let Some(notice) = guest {
            self.noticed = Some(notice.id);
        }
        self.error
            .take()
            .or_else(|| guest.map(|notice| notice.message.clone()))
    }
    /// Preserve a visible explanation after a host-owned operation fails.
    pub(in crate::grid) fn queue_notice(&mut self, message: String) {
        self.error = Some(message);
    }
    /// Preserve a visible explanation after a host-owned operation fails.
    pub(in crate::grid) fn set_error(&mut self, error: String) {
        self.error = Some(error);
        self.open_error = true;
    }
    /// A failed request keeps a closing frame visible for the next explicit input.
    pub(in crate::grid) fn has_open_error(&self) -> bool {
        self.open_error
    }
    /// Focused Vim document, if this pane contains one and no local menu owns input.
    pub(in crate::grid) fn editor(&self) -> Option<&EditorWindow> {
        if self.menu_open() {
            None
        } else {
            self.panes.get(&self.focus)?.editor.as_ref()
        }
    }
    /// Keep all pane editors on the project policy even after a local focus change.
    pub(in crate::grid) fn set_vim_enabled(&mut self, enabled: bool) {
        for state in self.panes.values_mut() {
            if let Some(editor) = &mut state.editor
                && editor.vim().is_plain() == enabled
            {
                editor.set_vim_enabled(enabled);
            }
        }
    }

    pub(in crate::grid) fn unlocked_editor(&self) -> Option<&EditorWindow> {
        if self.locked_panes.contains(&self.focus) || self.context_open() {
            return None;
        }
        self.editor()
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

    /// Explicit activation may enter another pane; selection/focus reports retain newer local intent.
    pub(in crate::grid) fn prepare_action(&mut self, pane: &str, action: &str) {
        if !self.frame.navigation_action(pane, action) {
            self.local_focus = None;
        }
        self.lock_action(action);
    }
    /// Current local popup state, independent from asynchronous guest menu dismissal.
    pub(in crate::grid) fn menu_open(&self) -> bool {
        if self.context_definition.is_some() {
            self.context_open()
        } else {
            self.frame.menu.is_some() && !self.menu_dismissed
        }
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
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn list_navigation(
        &self,
        id: &str,
    ) -> Option<(Option<String>, f32, usize)> {
        let state = self.panes.get(id)?;
        Some((
            state.selected.clone(),
            state.scroll.y().position(),
            state.scroll.y().target(),
        ))
    }

    /// Actual nested border allocations in layout preorder for native integration checks.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn frame_areas(&self) -> Vec<(String, Rect)> {
        self.frames
            .iter()
            .map(|frame| (frame.title.clone(), frame.area))
            .collect()
    }
}
