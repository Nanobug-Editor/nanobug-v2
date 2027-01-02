//! Contextual key sequence hints on the shared workspace material.

mod candidate;
mod controls;
mod passive;
use super::{
    Workspace,
    keymap::Hints,
    layout::{FOOTER_ROWS, Focus, pane_border_offsets},
};
use crate::ui::components::grid_popup::GridPopup;
use crate::{
    grid::{
        render::{Frame, LabelStyle, Rect, key_hint_slots},
        windows::editor::EditorWindow,
    },
    ui::{
        icons::KeyIcon,
        theme::{ACCENT, MUTED, TEXT},
    },
};
use candidate::Candidate;
pub(super) use candidate::CandidatePress;
pub(super) use controls::{Controls, default_bindings, register_commands};
use gpui::{
    Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    StatefulInteractiveElement, StyleRefinement, Styled, Task, div, px,
};
use nanobug::{
    i18n,
    vim::{PendingMappingHint, SequenceHint},
};
pub(super) use passive::PassiveHint;
use std::{borrow::Cow, time::Duration};

/// Keep the hint at the same width when switching between short groups.
const HINT_COLUMNS: usize = 34;

/// Pause after an incomplete key sequence before displaying its continuations.
const SEQUENCE_HINT_DELAY: Duration = Duration::from_millis(150);

/// Localized group shared by custom key sequences in every Vim mode.
const MAPPING_GROUP: &str = "vim_mapping.group";

/// The pending prefix that owns a delayed popup.
#[derive(PartialEq, Eq)]
pub(super) enum HintPrefix {
    /// Current pane command and its group translation key.
    Pane(String, &'static str),
    Response(std::time::Instant),
}

/// Opening cycle for the continuation popup.
#[derive(Default)]
pub(super) enum HintDelay {
    /// No continuation is waiting to be displayed.
    #[default]
    Idle,
    /// Wait for the current prefix. Dropping the task cancels its timer callback.
    Waiting { prefix: HintPrefix, _task: Task<()> },
    /// Keep an open popup responsive as the user advances through groups.
    Visible,
}

/// A sequence in the shell or in the currently focused command surface.
enum ActiveHint<'a> {
    /// Human responses during a prompt or an async wait have no pointer controls.
    Response(PassiveHint),
    /// Dynamic commands resolved from the same pending keymap snapshot as dispatch.
    Shortcut(super::keymap::Hint),
    /// A command sequence in Explorer or a Vim editor.
    Pane(SequenceHint),
    /// The effective mappings still reachable from a pending Vim prefix.
    Mapping(PendingMappingHint),
    /// Spelling corrections in order of their selection keys.
    Spelling(&'a [String]),
}

impl<'a> ActiveHint<'a> {
    /// Read candidates and continuations using the focused editor's Vim state and mappings.
    fn for_editor(editor: &'a EditorWindow) -> Option<Self> {
        let vim = editor.vim();
        vim.spelling_suggestions()
            .map(Self::Spelling)
            .or_else(|| vim.pending_mapping_hint().map(Self::Mapping))
            .or_else(|| vim.sequence_hint().map(Self::Pane))
    }

    /// Return a prefix identity for continuations. A spelling result already needs a choice.
    fn delay_prefix(self) -> Option<HintPrefix> {
        match self {
            Self::Response(hint) => Some(HintPrefix::Response(hint.deadline)),
            Self::Shortcut(hint) => Some(HintPrefix::Pane(hint.prefix, "shortcut_feedback.group")),
            Self::Pane(hint) => Some(HintPrefix::Pane(hint.prefix, hint.group)),
            Self::Mapping(hint) => Some(HintPrefix::Pane(hint.prefix, MAPPING_GROUP)),
            Self::Spelling(_) => None,
        }
    }

    /// Count the rows without collecting the shell bindings for positioning.
    fn len(&self) -> usize {
        match self {
            Self::Response(hint) => hint.rows.len(),
            Self::Shortcut(hint) => hint.rows.len(),
            Self::Pane(hint) => hint.continuations.len(),
            Self::Mapping(hint) => {
                hint.continuations.len() + usize::from(hint.timeout_replacement.is_some())
            }
            Self::Spelling(suggestions) => suggestions.len(),
        }
    }

    /// Show the localized group, including the typed prefix for custom mappings.
    fn title(&self) -> Cow<'static, str> {
        let group = match self {
            Self::Response(hint) => return Cow::Owned(hint.title.clone()),
            Self::Shortcut(hint) => return Cow::Owned(hint.title.clone()),
            Self::Pane(hint) => hint.group,
            Self::Mapping(hint) => {
                return Cow::Owned(format!("{}[+{}]", hint.prefix, i18n::text(MAPPING_GROUP)));
            }
            Self::Spelling(_) => "vim_hint.spelling_group",
        };
        Cow::Owned(format!("+{}", i18n::text(group)))
    }

    /// Resolve captions for the rows, retaining candidate text verbatim.
    fn rows(&self) -> Vec<(&str, &str, bool)> {
        match self {
            Self::Response(hint) => hint
                .rows
                .iter()
                .map(|(label, name)| (label.as_str(), name.as_str(), false))
                .collect(),
            Self::Shortcut(hint) => hint
                .rows
                .iter()
                .map(|row| (row.label.as_str(), row.name.as_str(), row.is_group()))
                .collect(),
            Self::Pane(hint) => hint
                .continuations
                .iter()
                .map(|&(label, caption, group)| (label, i18n::text(caption), group))
                .collect(),
            Self::Mapping(hint) => hint
                .continuations
                .iter()
                .map(|row| (row.keys.as_str(), row.replacement.as_str(), false))
                .chain(
                    hint.timeout_replacement
                        .as_deref()
                        .map(|replacement| (i18n::text("vim_mapping.timeout"), replacement, false)),
                )
                .collect(),
            // Candidate labels depend on the focused editor's effective bindings.
            Self::Spelling(suggestions) => suggestions
                .iter()
                .map(|candidate| ("", candidate.as_str(), false))
                .collect(),
        }
    }
}

/// Grid bounds and the number of binding rows in each column.
struct HintLayout {
    /// Popup bounds within the workspace.
    area: Rect,
    /// Signed logical pixels aligning the popup's bottom stroke with the docked pane.
    bottom_offset: Pixels,
    /// Maximum number of bindings stacked above the footer.
    rows: usize,
    /// Number of bindings that fit on a page.
    page_size: usize,
}

/// The hint owns its continuations and cancellation, including its empty border.
pub(super) struct ShortcutRows {
    area: Rect,
    deadline: std::time::Instant,
    page: usize,
    owner: super::ui_updates::ShellStamp,
}

impl ShortcutRows {
    pub(super) fn retains_text(&self, ws: &Workspace, event: &gpui::MouseDownEvent) -> bool {
        let (x, y) = ws.metrics.cell(event.position);
        event.button == MouseButton::Left
            && self.area.contains(x, y)
            && self.page == ws.hint_page
            && ws.hint_deadline_is_current(Some(self.deadline))
            && !ws.passive_hint_owner()
            && ws.shell_action_is_current(&self.owner)
            && ws.pending_prefix_text_is_current()
    }
}

/// An action available in the hint's footer.
#[derive(Clone, Copy)]
enum HintControl {
    /// Dismiss the entire sequence.
    Close,
    /// Remove the last group key.
    Back,
}

/// Footer controls in display order, with their SVG and caption translation key.
const HINT_CONTROLS: [(HintControl, KeyIcon, &str); 2] = [
    (HintControl::Close, KeyIcon::ESC, "leader.close"),
    (HintControl::Back, KeyIcon::BACKSPACE, "leader.back"),
];

/// Resolve the active locale's captions for the leader footer.
fn hint_captions() -> [(KeyIcon, &'static str); 2] {
    HINT_CONTROLS.map(|(_, icon, caption)| (icon, i18n::text(caption)))
}

impl Workspace {
    fn passive_hint_owner(&self) -> bool {
        self.command_prompt.is_some()
            || self.plugins.protects_input()
            || self.keymap.interrupt.is_some() && self.editor_sleep.is_none()
    }

    pub(super) fn sequence_hint_panel(&self) -> &gpui::Entity<crate::grid::render::Panel> {
        if self.passive_hint_owner() {
            &self.response_hint_panel
        } else {
            &self.popup_panel
        }
    }

    /// Passive response hints use the normal delay and drawing, never the sequence toolbar.
    fn display_sequence_hint(&self) -> Option<ActiveHint<'_>> {
        if self.command_prompt.is_some() || self.plugins.protects_input() {
            self.response_hint().map(ActiveHint::Response)
        } else if self.passive_hint_owner() {
            self.interrupt_hint().map(ActiveHint::Response)
        } else {
            self.active_sequence_hint()
        }
    }

    /// Read pending keys from the shell or the pane that currently owns keyboard input.
    fn active_sequence_hint(&self) -> Option<ActiveHint<'_>> {
        if self.passive_hint_owner() {
            return None;
        }
        if let Some(hint) = self.registered_hint() {
            return Some(ActiveHint::Shortcut(hint));
        }
        if self.help.is_open() || self.plugins.owns_input() || self.builtin_native_open() {
            return None;
        }
        if let Some(history) = &self.command_window {
            let mut hint = ActiveHint::for_editor(&history.editor)?;
            if let ActiveHint::Pane(pane) = &mut hint
                && pane.group == "vim_hint.record_group"
            {
                // The scratch editor can record macros, but cannot open nested histories.
                pane.continuations.retain(|(_, caption, _)| {
                    !matches!(
                        *caption,
                        "vim_hint.command_window" | "vim_hint.search_window"
                    )
                });
            }
            return Some(hint);
        }
        if self.small_modal_open() {
            return None;
        }
        if let Some(session) = &self.file_picker {
            if session.state.busy {
                return None;
            }
            return ActiveHint::for_editor(session.focused_editor()?);
        }
        let project = self.projects.active_project()?;
        match project.focus {
            Focus::Editor
                if self.keymap.vim_enabled
                    && super::vim_commands::awaits_suffix(
                        project.editor.vim().command_position(),
                    ) =>
            {
                self.vim_grammar_hint().map(ActiveHint::Shortcut)
            }
            Focus::Editor => ActiveHint::for_editor(&project.editor),
            Focus::Manager => None,
        }
    }

    /// Start or cancel the opening timer as prefixes change through `cx`.
    pub(super) fn sync_sequence_hint_delay(&mut self, cx: &mut Context<Self>) {
        let Some(prefix) = self
            .display_sequence_hint()
            .and_then(ActiveHint::delay_prefix)
        else {
            self.hint_delay = HintDelay::Idle;
            return;
        };
        match &self.hint_delay {
            HintDelay::Visible => return,
            HintDelay::Waiting {
                prefix: pending, ..
            } if *pending == prefix => return,
            _ => {}
        }
        let deadline = std::time::Instant::now() + SEQUENCE_HINT_DELAY;
        let timer = super::deadline::timeout(cx.background_executor(), deadline);
        let task = cx.spawn(async move |view, cx| {
            timer.await;
            let _ = view.update(cx, |workspace, cx| {
                let HintDelay::Waiting { prefix, .. } = &workspace.hint_delay else {
                    return;
                };
                let current = workspace
                    .display_sequence_hint()
                    .and_then(ActiveHint::delay_prefix);
                if current.as_ref() == Some(prefix) {
                    workspace.hint_delay = HintDelay::Visible;
                    workspace.draw_sequence_hint(cx);
                    cx.notify();
                } else {
                    workspace.sync_sequence_hint_delay(cx);
                }
            });
        });
        self.hint_delay = HintDelay::Waiting {
            prefix,
            _task: task,
        };
    }

    /// Read the popup only after its delay, or immediately for spelling candidates.
    fn visible_sequence_hint(&self) -> Option<ActiveHint<'_>> {
        let hint = self.display_sequence_hint()?;
        if !matches!(self.hint_delay, HintDelay::Visible)
            && !matches!(hint, ActiveHint::Spelling(_))
        {
            return None;
        }
        let viewport = self.sequence_hint_viewport();
        let (width, height) = if matches!(hint, ActiveHint::Response(_)) {
            (16, 3)
        } else {
            (4, 5)
        };
        (viewport.w >= width && viewport.h >= height).then_some(hint)
    }

    /// Synchronize the opening delay and refresh the visible popup through `cx`.
    pub(super) fn refresh_sequence_hint(&mut self, cx: &mut Context<Self>) {
        self.sync_sequence_hint_delay(cx);
        self.draw_sequence_hint(cx);
    }

    fn spelling_choice_command(&self) -> &'static str {
        if self.command_window.is_some() {
            "command_history.spell"
        } else {
            "vim.spell.choose"
        }
    }

    /// Replace only the action rows. The last q row still describes literal register names.
    fn effective_hint_keys(&self, hint: &ActiveHint<'_>) -> Vec<String> {
        match hint {
            ActiveHint::Spelling(words) => {
                let routes = self.command_hints();
                let command = self.spelling_choice_command();
                (1..=words.len())
                    .map(|index| {
                        routes
                            .primary_for(command, &serde_json::json!({"index":index}))
                            .unwrap_or_default()
                    })
                    .collect()
            }
            ActiveHint::Pane(pane)
                if pane.group == "vim_hint.record_group"
                    && self.command_window.is_none()
                    && self.file_picker.is_none() =>
            {
                let routes = self.command_hints();
                let keys = |prompts: &[&str]| {
                    let labels = prompts
                        .iter()
                        .flat_map(|prompt| {
                            routes.keys(
                                "command_history.open",
                                &serde_json::json!({"prompt":prompt}),
                            )
                        })
                        .collect::<Vec<_>>();
                    if labels.is_empty() {
                        "—".to_owned()
                    } else {
                        labels.join(" ")
                    }
                };
                vec![keys(&[":"]), keys(&["/", "?"])]
            }
            _ => Vec::new(),
        }
    }

    /// Rebuild the retained cells of the visible hint through `cx`.
    fn draw_sequence_hint(&self, cx: &mut Context<Self>) {
        let Some(hint) = self.visible_sequence_hint() else {
            return;
        };
        let layout = self.sequence_hint_layout(&hint);
        let keys = self.effective_hint_keys(&hint);
        let mut bindings = hint.rows();
        for (row, key) in bindings.iter_mut().zip(&keys) {
            row.0 = key;
        }
        let pages = bindings.len().div_ceil(layout.page_size).max(1);
        let page = self.hint_page.min(pages - 1);
        let rows =
            &bindings[page * layout.page_size..((page + 1) * layout.page_size).min(bindings.len())];
        let Rect {
            w: columns,
            h: height,
            ..
        } = layout.area;
        let response = matches!(hint, ActiveHint::Response(_));
        let mut title = hint.title();
        if response && pages > 1 {
            title
                .to_mut()
                .push_str(&format!("   … +{}", bindings.len() - rows.len()));
        }
        let mut frame = Frame::titled(layout.area, &title, &self.spacing);
        frame.offset_pane_borders(px(0.), layout.bottom_offset);
        let custom_mapping =
            response || matches!(hint, ActiveHint::Mapping(_) | ActiveHint::Shortcut(_));
        let column_width = columns / rows.len().div_ceil(layout.rows).max(1);
        for (column, bindings) in rows.chunks(layout.rows).enumerate() {
            let left = column * column_width;
            // Keep every key visible even when the display has room for only abbreviated captions.
            let padding = if column_width < 14 { 1 } else { 2 };
            let label_width = bindings
                .iter()
                .map(|(label, ..)| self.spacing.columns(label))
                .max()
                .unwrap_or(1)
                .min(column_width.saturating_sub(10));
            let end = left + column_width.saturating_sub(padding);
            for (index, &(label, description, group)) in bindings.iter().enumerate() {
                let row = index + 1;
                let label = if custom_mapping {
                    self.spacing.ellipsize(label, label_width)
                } else if self.spacing.columns(label) > label_width {
                    Cow::Owned(label.replace(' ', ""))
                } else {
                    Cow::Borrowed(label)
                };
                let label_end =
                    frame.label(row, left + padding..end, &label, ACCENT, &self.spacing);
                let arrow = (left + 3 + label_width).max(label_end + 1);
                let arrow_end = frame.label(row, arrow..end, "→", MUTED, &self.spacing);
                let mut start = arrow_end + 1;
                let color = if group {
                    start = frame.label(row, start..end, "+", ACCENT, &self.spacing);
                    ACCENT
                } else {
                    TEXT
                };
                let caption = self
                    .spacing
                    .ellipsize(description, end.saturating_sub(start));
                frame.label(row, start..end, &caption, color, &self.spacing);
            }
        }
        if !response {
            let hints = self.control_hints();
            self.hint_control_slots(&hints, columns, Some((&mut frame, height - 2)));
            if pages > 1 {
                // The row between the bindings and Cancel is reserved for the page count.
                // Sharing the control row would clip PgDn and the current page on narrow panes.
                let page = format!("{}/{}", page + 1, pages);
                let keys = ["sequence.page_up", "sequence.page_down"]
                    .into_iter()
                    .filter_map(|id| hints.primary(id))
                    .collect::<Vec<_>>()
                    .join("/");
                let label = i18n::text("sequence_controls.page");
                let status = [format!("{label}: {keys} {page}"), format!("{keys} {page}")]
                    .into_iter()
                    .find(|text| {
                        !keys.is_empty() && self.spacing.columns(text) <= columns.saturating_sub(2)
                    })
                    .unwrap_or(page);
                frame.styled_label(
                    height.saturating_sub(3),
                    1..columns.saturating_sub(1),
                    &status,
                    TEXT,
                    &self.spacing,
                    LabelStyle::Dimmed,
                );
            }
        }
        self.sequence_hint_panel()
            .update(cx, |panel, cx| panel.set(frame, cx));
    }

    /// Exclude the top tab row and any footer or open command history from the hint's viewport.
    fn sequence_hint_viewport(&self) -> Rect {
        let bottom = self
            .layout
            .visible_rows
            .min(self.layout.rows.saturating_sub(FOOTER_ROWS));
        let bottom = self
            .command_window_area()
            .map_or(bottom, |history| history.y.min(bottom));
        let viewport = Rect {
            x: 0,
            y: 1,
            w: self.layout.visible_cols,
            h: bottom.saturating_sub(1),
        };
        if let Some(dialog) = self.command_prompt_area() {
            let y = dialog.y + dialog.h;
            let below = bottom.saturating_sub(y);
            let above = dialog.y.saturating_sub(viewport.y);
            return if below >= above {
                Rect {
                    y,
                    h: below,
                    ..viewport
                }
            } else {
                Rect {
                    h: above,
                    ..viewport
                }
            };
        }
        if self.plugins.protects_input() {
            let dialog = self.plugin_manager_area();
            let view = self.plugin_manager_view();
            let entries = view.entries_area(dialog);
            let occupied = if self.accepts_native_text() {
                0
            } else {
                view.plugin_row_count(dialog)
            };
            return Rect {
                x: dialog.x + entries.x,
                y: dialog.y + entries.y + occupied,
                w: entries.w,
                h: entries.h.saturating_sub(occupied),
            };
        }
        viewport
    }

    /// Set the Leader's lower-right anchor from the visible docked panes within `viewport`.
    /// Return the available grid and the bottom stroke offset in logical pixels.
    fn leader_hint_viewport(&self, viewport: Rect) -> (Rect, Pixels) {
        if self.file_picker.is_some() {
            return (viewport, px(0.));
        }
        let panes = self.workspace_pane_areas();
        let Some((pane, visible)) = panes
            .iter()
            .map(|&pane| (pane, self.layout.visible_region(pane)))
            .filter(|(_, visible)| visible.w > 1 && visible.h > 1)
            .max_by_key(|(_, visible)| (visible.y + visible.h, visible.x + visible.w))
        else {
            return (viewport, px(0.));
        };
        let right = (visible.x + visible.w).min(viewport.x + viewport.w);
        let bottom = (visible.y + visible.h).min(viewport.y + viewport.h);
        let anchored = Rect {
            w: right.saturating_sub(viewport.x),
            h: bottom.saturating_sub(viewport.y),
            ..viewport
        };
        if anchored.w < 4 || anchored.h < 5 {
            return (viewport, px(0.));
        }
        let bottom_offset = if bottom == pane.y + pane.h {
            pane_border_offsets(pane, &panes, self.metrics).1
        } else {
            px(0.)
        };
        (anchored, bottom_offset)
    }

    /// Return the shared lower-right hint viewport and its bottom border's pixel offset.
    pub(super) fn corner_hint_viewport(&self) -> (Rect, Pixels) {
        self.leader_hint_viewport(self.sequence_hint_viewport())
    }

    /// Position `hint` with its right edge anchored and wrap longer lists.
    fn sequence_hint_layout(&self, hint: &ActiveHint<'_>) -> HintLayout {
        let viewport = self.sequence_hint_viewport();
        let response = matches!(hint, ActiveHint::Response(_));
        let (viewport, bottom_offset) = if !response && self.leader_controls() {
            self.corner_hint_viewport()
        } else {
            (viewport, px(0.))
        };
        let chrome = if response { 2 } else { 4 };
        let available = viewport.h.saturating_sub(chrome).max(1);
        let mut rows = hint.len().max(1);
        let mut columns = HINT_COLUMNS;
        let page_size;
        if response || matches!(hint, ActiveHint::Mapping(_) | ActiveHint::Shortcut(_)) {
            let (key_width, command_width) = hint.rows().into_iter().fold(
                (0, 0),
                |(key_width, command_width), (key, command, _)| {
                    (
                        key_width.max(self.spacing.columns(key)),
                        command_width.max(self.spacing.columns(command)),
                    )
                },
            );
            // A passive hint has no paging controls. Use the free width beside the question.
            let width = (key_width + command_width + 8).max(16);
            let column_count = if response {
                rows.div_ceil(available).min((viewport.w / width).max(1))
            } else {
                1
            };
            rows = rows.div_ceil(column_count).min(available);
            page_size = rows * column_count;
            columns = columns
                .max(width * column_count)
                .max(self.spacing.columns(&hint.title()) + 5);
        } else {
            // Balance the bindings when the viewport cannot fit a single column.
            let max_columns = (viewport.w / 12).max(1);
            let column_count = rows.div_ceil(available).min(max_columns);
            rows = rows.div_ceil(column_count).min(available);
            page_size = rows * column_count;
            columns = if column_count > 1 {
                40 * column_count
            } else if rows > 8 {
                46
            } else {
                HINT_COLUMNS
            };
        }
        // Leave a blank row between the bindings and the footer.
        let height = rows + chrome;
        HintLayout {
            area: GridPopup::new(viewport).bottom_right(columns, height),
            bottom_offset,
            rows,
            page_size,
        }
    }

    /// Page a hint by `delta` when its list cannot fit in the current grid.
    pub(super) fn page_sequence_hint(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let Some(hint) = self.visible_sequence_hint() else {
            return false;
        };
        let layout = self.sequence_hint_layout(&hint);
        let pages = hint.len().div_ceil(layout.page_size);
        if pages <= 1 {
            return false;
        }
        let next = self.hint_page.saturating_add_signed(delta).min(pages - 1);
        if next != self.hint_page {
            self.keymap.invalidate_hint_press();
            self.hint_page = next;
        }
        self.draw_sequence_hint(cx);
        cx.notify();
        true
    }

    /// Return the active hint's placed grid bounds for painting and hit testing.
    pub(super) fn sequence_hint_area(&self) -> Option<Rect> {
        let hint = self.visible_sequence_hint()?;
        Some(self.sequence_hint_layout(&hint).area)
    }

    fn has_active_prefix(&self) -> bool {
        self.keymap.resolver.prefix().is_some() && !self.passive_hint_owner()
    }

    /// Cancel the incomplete sequence and remove its hint through `cx`.
    pub(super) fn dismiss_sequence_hint(&mut self, cx: &mut Context<Self>) {
        self.keymap.pressed_hint = None;
        self.hint_page = 0;
        self.hint_delay = HintDelay::Idle;
        self.keymap.hint_controls = Controls::default();
        // An operator can own a shortcut even when all its motion aliases are hidden.
        // A standalone count, on the other hand, survives dismissing that shortcut.
        let pending_motion = self.has_active_prefix()
            && super::keymap::editor_awaits_suffix(&self.shortcut_context());
        self.cancel_registered_prefix(cx);
        if pending_motion || self.active_sequence_hint().is_some() {
            if self.command_window.is_some() {
                self.cancel_command_window_sequence();
            } else if let Some(session) = &mut self.file_picker {
                if let Some(editor) = session.focused_editor_mut() {
                    editor.cancel_pending();
                }
            } else {
                self.cancel_pending_pane_input();
            }
            cx.notify();
        } else if self
            .projects
            .active_project()
            .is_none_or(|project| project.focus == Focus::Manager)
            && !self.modal_open()
        {
            // A recent-project or Explorer count has no hint of its own once the prefix is gone.
            self.cancel_pending_pane_input();
        }
    }

    /// Keep the original pictograms for default keys. For custom assignments paint and hit-test
    /// the same measured caption, retaining the clickable action when no key is assigned.
    fn hint_control_slots(
        &self,
        hints: &Hints<'_>,
        columns: usize,
        mut paint: Option<(&mut Frame, usize)>,
    ) -> Vec<(HintControl, std::ops::Range<usize>)> {
        let close = hints.primary("sequence.cancel");
        let back = hints.primary("sequence.back");
        let leader = self.leader_controls();
        if close.as_deref() == Some("Escape") && (!leader || back.as_deref() == Some("Backspace")) {
            if leader {
                if let Some((frame, row)) = paint {
                    frame.icon_key_hints(row, self.metrics.cw, &self.spacing, hint_captions());
                }
                let slots =
                    key_hint_slots(columns, self.metrics.cw, &self.spacing, hint_captions());
                return HINT_CONTROLS
                    .map(|(control, _, _)| control)
                    .into_iter()
                    .zip(slots)
                    .collect();
            }
            if let Some((frame, row)) = paint {
                frame.icon_key_hints(row, self.metrics.cw, &self.spacing, cancel_hint());
            }
            let [slot] = key_hint_slots(columns, self.metrics.cw, &self.spacing, cancel_hint());
            return vec![(HintControl::Close, slot)];
        }
        let mut items = vec![(
            HintControl::Close,
            if leader {
                "leader.close"
            } else {
                "vim_hint.cancel"
            },
            close,
        )];
        if leader {
            items.push((HintControl::Back, "leader.back", back));
        }
        let width = columns.saturating_sub(2) / items.len();
        items
            .into_iter()
            .enumerate()
            .map(|(index, (action, label, key))| {
                let label = i18n::text(label);
                let text = key.map_or_else(|| label.to_owned(), |key| format!("{label}: {key}"));
                let text = self.spacing.ellipsize(&text, width.saturating_sub(1));
                let count = self.spacing.columns(&text);
                let start = 1 + index * width + width.saturating_sub(count) / 2;
                let slot = start..start + count;
                if let Some((frame, row)) = &mut paint {
                    frame.styled_label(
                        *row,
                        slot.clone(),
                        &text,
                        TEXT,
                        &self.spacing,
                        LabelStyle::Dimmed,
                    );
                }
                (action, slot)
            })
            .collect()
    }

    /// Paint the hint in `area`, attaching footer hit targets through `cx`.
    pub(super) fn sequence_hint_element(
        &self,
        area: Rect,
        cx: &Context<Self>,
    ) -> (impl IntoElement, Option<ShortcutRows>) {
        let bounds = area.pixels(self.metrics);
        let scope = self.shell_stamp();
        let generation = self.keymap.hint_generation;
        let mut hint = div()
            .id(("sequence-hint", generation))
            .absolute()
            .left(bounds.origin.x)
            .top(bounds.origin.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .child(
                self.sequence_hint_panel()
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            );
        if self.passive_hint_owner() {
            return (
                hint.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_scroll(|_, _, cx| cx.stop_propagation()),
                None,
            );
        }
        hint = hint.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |workspace, _, window, cx| {
                if workspace.keymap.hint_generation == generation {
                    workspace.cancel_hint_from_pointer(window, cx);
                }
                cx.stop_propagation();
            }),
        );
        let mut shortcut_rows = None;
        if let Some(current @ ActiveHint::Shortcut(_)) = self.visible_sequence_hint() {
            let layout = self.sequence_hint_layout(&current);
            let ActiveHint::Shortcut(candidates) = current else {
                unreachable!()
            };
            let pages = candidates.rows.len().div_ceil(layout.page_size).max(1);
            let start = self.hint_page.min(pages - 1) * layout.page_size;
            let rows = Rect {
                x: area.x + 1,
                y: area.y + 1,
                w: area.w.saturating_sub(2),
                h: (candidates.rows.len() - start).min(layout.page_size),
            };
            if let Some(deadline) = candidates.deadline
                && self.pending_text_opening().is_some()
            {
                shortcut_rows = Some(ShortcutRows {
                    area,
                    deadline,
                    page: self.hint_page,
                    owner: scope,
                });
            }
            for (index, entry) in candidates
                .rows
                .into_iter()
                .skip(start)
                .take(rows.h)
                .enumerate()
            {
                hint = hint.child(
                    self.candidate_element(
                        scope,
                        start + index,
                        Candidate::Shortcut(candidates.deadline, entry),
                        cx,
                    )
                    .left(px(self.metrics.cw))
                    .top(px((index + 1) as f32 * self.metrics.lh))
                    .w(px(rows.w as f32 * self.metrics.cw))
                    .h(px(self.metrics.lh)),
                );
            }
        }
        if let Some(ActiveHint::Spelling(suggestions)) = self.visible_sequence_hint()
            && let Some(target) = self.spelling_target()
        {
            let layout = self.sequence_hint_layout(&ActiveHint::Spelling(suggestions));
            let pages = suggestions.len().div_ceil(layout.page_size).max(1);
            let start = self.hint_page.min(pages - 1) * layout.page_size;
            let count = (suggestions.len() - start).min(layout.page_size);
            let rows = layout.rows;
            let column_width = area.w / count.div_ceil(rows).max(1);
            for index in 0..count {
                let col = index / rows * column_width;
                let row = index % rows + 1;
                hint = hint.child(
                    self.candidate_element(scope, start + index, Candidate::Spelling(target), cx)
                        .left(px((col + 1) as f32 * self.metrics.cw))
                        .top(px(row as f32 * self.metrics.lh))
                        .w(px(column_width.saturating_sub(2) as f32 * self.metrics.cw))
                        .h(px(self.metrics.lh)),
                );
            }
        }
        let deadline = self.keymap.resolver.deadline();
        for (control, slot) in self.hint_control_slots(&self.control_hints(), area.w, None) {
            let slot = slot.start..slot.end.min(area.w);
            if slot.is_empty() {
                continue;
            }
            hint = hint.child(
                div()
                    .id(("sequence-hint-control", slot.start))
                    .absolute()
                    .left(px(slot.start as f32 * self.metrics.cw))
                    .top(px((area.h - 2) as f32 * self.metrics.lh))
                    .w(px(slot.len() as f32 * self.metrics.cw))
                    .h(px(self.metrics.lh))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |workspace, _, window, cx| {
                        if workspace.keymap.hint_generation != generation
                            || !workspace.shell_action_is_current(&scope)
                            || !workspace.sync_hint_target(deadline, window, cx)
                        {
                            cx.stop_propagation();
                            return;
                        }
                        workspace.apply_hint_control(control, window, cx);
                        workspace.sync_text_input(window, cx);
                        cx.stop_propagation();
                    })),
            );
        }
        (hint, shortcut_rows)
    }

    pub(super) fn middle_hint_title(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.button == MouseButton::Middle
            && event.click_count == 1
            && let Some(area) = self.sequence_hint_area()
            && self
                .sequence_hint_panel()
                .read(cx)
                .title_at(area, event.position, self.metrics)
        {
            self.cancel_hint_from_pointer(window, cx);
            return true;
        }
        false
    }

    fn cancel_hint_from_pointer(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if !self.passive_hint_owner() {
            self.apply_hint_control(HintControl::Close, window, cx);
            self.sync_text_input(window, cx);
        }
    }
}

/// Resolve the pane hint's single Escape caption in the active locale.
fn cancel_hint() -> [(KeyIcon, &'static str); 1] {
    [(KeyIcon::ESC, i18n::text("vim_hint.cancel"))]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vim and spelling titles show the current localized group name.
    #[test]
    fn hint_title_describes_the_current_group() {
        let vim = ActiveHint::Pane(SequenceHint {
            prefix: "Ctrl+w 2 g".into(),
            group: "vim_window.tabs",
            continuations: Vec::new(),
        });
        assert_eq!(vim.title(), format!("+{}", i18n::text("vim_window.tabs")));
        assert_eq!(
            ActiveHint::Spelling(&[]).title(),
            format!("+{}", i18n::text("vim_hint.spelling_group"))
        );
    }
}

#[cfg(all(test, windows))]
mod native_tests;
