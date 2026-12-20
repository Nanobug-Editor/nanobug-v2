//! Shared dialog bounds and the two-column plugin browser.

use super::{ManagerView, ManagerWindow, Page, Prompt};
use crate::ui::components::grid_confirm::{ButtonAlign, ConfirmButton, GridConfirm};
use crate::ui::components::grid_dialog::GridDialog;
use crate::ui::components::grid_tab_bar::TitleTabs;
use crate::ui::components::{
    grid_key_hints::GridKeyHints,
    grid_text_field::{BorderedField, FieldContent, FieldLayout},
};
use crate::{
    grid::render::{Frame, PromptRow, Rect, SEARCH_ICON},
    ui::{
        text::{TextSpacing, UNITS_PER_COLUMN},
        theme::{ACCENT, GOLD, MUTED, SELECTION, TEXT},
    },
};
use nanobug::i18n;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Pane and text positions relative to the plugin browser.
pub(in crate::grid) struct ListLayout {
    /// Body with tabs in its top rule and a header for the package columns when space permits.
    pub(in crate::grid) list: Rect,
    pub(in crate::grid) detail: Rect,
    pub(in crate::grid) compact: bool,
    pub(in crate::grid) pinned: bool,
    /// List entries between the header and the bottom rule.
    pub(in crate::grid) entries: Rect,
    /// Fixed package title, actions and description above the right-hand tabs.
    pub(in crate::grid) summary: Rect,
    /// Persistent filter at the top of the list, also used for development paths.
    pub(in crate::grid) filter: BorderedField,
    /// Feedback row inside the list, or the header when the window is compact.
    feedback: Option<usize>,
    /// Name column after the command-mode caret.
    name: Range<usize>,
    /// Independently clipped version column.
    version: Range<usize>,
    /// Independently clipped status column.
    status: Range<usize>,
    /// Whether there is room for a header above the first selectable row.
    show_columns: bool,
}

impl ManagerWindow {
    /// Measure 80% of the whole client in cells before applying grid insets.
    /// The grid is centered horizontally, but its first row is offset by the shell.
    pub(in crate::grid) fn area(grid: Rect, cols: f32, rows: f32, grid_top: f32) -> Rect {
        let w = (cols * 0.8).round() as usize;
        let h = (rows * 0.8).round() as usize;
        let y = ((rows - h as f32) * 0.5 - grid_top).round() as usize;
        GridDialog::new(grid).centered_on_row(y, w, h)
    }
}

impl ListLayout {
    /// Keep the right-hand tabs stable across packages and detail pages.
    pub(in crate::grid) fn new(
        area: Rect,
        has_feedback: bool,
        spacing: &TextSpacing,
        prompt: Option<&Prompt>,
    ) -> Self {
        let version_width = spacing
            .columns(i18n::text("plugin_manager.column_version"))
            .clamp(6, 10);
        let status_width = spacing
            .columns(i18n::text("plugin_manager.status_installed"))
            .clamp(6, 11);
        let mut list = Rect { x: 0, y: 0, ..area };
        let compact = list.w < 66;
        let mut detail = list;
        if !compact {
            // Four edge cells, a short name and two gaps beside the localized columns.
            let minimum = (4 + 5 + 2 + version_width + status_width).max(24);
            list.w = (list.w / 5).max(minimum);
            detail.x += list.w + 1;
            detail.w -= list.w + 1;
        }
        // Reserve both borders and at least one body row.
        let available = detail.h.saturating_sub(3);
        let summary = Rect {
            h: if available >= 3 { available.min(5) } else { 0 },
            ..detail
        };
        detail.y += summary.h;
        detail.h -= summary.h;
        // Leave the pane borders and at least one result row outside the input.
        let filter = BorderedField::new(
            Rect {
                x: list.x + 1,
                y: list.y + 1,
                w: list.w.saturating_sub(2),
                h: list.h.saturating_sub(3),
            },
            (!matches!(prompt, Some(Prompt::Development))).then_some(SEARCH_ICON),
        );
        let spare = list.h.saturating_sub(3 + filter.bounds().h);
        let action_rows = spare.min(2);
        let pinned = action_rows > 0;
        let show_columns = spare >= 3;
        let header_rows = filter.bounds().h + usize::from(show_columns);
        let reserved = 2 + header_rows + action_rows;
        let feedback_rows = usize::from(has_feedback && list.h > reserved + 1);
        let entries = Rect {
            x: list.x + 1,
            y: list.y + 1 + header_rows,
            w: list.w.saturating_sub(2),
            h: list.h.saturating_sub(reserved + feedback_rows),
        };
        let left = entries.x + 1;
        let width = entries.w.saturating_sub(2);
        let right = left + width;
        let gap = 1 + usize::from(width >= 36);
        let status_start = right - (width / 4).clamp(status_width, 11).min(width * 2 / 5);
        let version_start =
            status_start - (width / 3).clamp(version_width + 1, 11).min(width * 2 / 5);
        let feedback = if feedback_rows > 0 {
            Some(entries.y + entries.h)
        } else {
            (has_feedback && show_columns).then_some(entries.y - 1)
        };
        Self {
            list,
            detail,
            compact,
            pinned,
            entries,
            summary,
            filter,
            feedback,
            name: left..version_start.saturating_sub(gap).max(left),
            version: version_start..status_start.saturating_sub(gap).max(version_start),
            status: status_start..right,
            show_columns,
        }
    }

    /// The fixed action row is shared by browsing and editing.
    pub(in crate::grid) fn action_area(&self) -> Rect {
        Rect {
            x: self.list.x + 2,
            y: self.list.y + self.list.h.saturating_sub(2),
            w: self.list.w.saturating_sub(4),
            h: usize::from(self.pinned),
        }
    }

    pub(in crate::grid) fn prompt_actions(&self, spacing: &TextSpacing) -> PromptRow {
        let area = self.action_area();
        PromptRow::new(area.x, area.x + area.w, spacing)
    }

    /// Measure visible source titles and their adjacent click targets using `spacing`.
    pub(in crate::grid) fn tabs(
        &self,
        manager: &ManagerWindow,
        spacing: &TextSpacing,
    ) -> TitleTabs<2> {
        let local = self.list.border_title_columns(None);
        let columns = self.list.x + local.start..self.list.x + local.end;
        let labels = Page::ALL.map(|page| {
            if !manager.list_tab_open(page) {
                ""
            } else {
                i18n::text(match page {
                    Page::Installed => "plugin_manager.installed",
                    Page::Marketplace => "plugin_manager.marketplace",
                })
            }
        });
        TitleTabs::numbered(columns, labels, local.len() < 21, spacing, 1)
    }
}

impl ManagerView<'_> {
    /// Lay out the plugin list within `area` with room for any visible feedback.
    pub(in crate::grid) fn plugin_list_layout(&self, area: Rect) -> ListLayout {
        // The installation review is a modal and keeps its own navigation hints.
        let mut panes = area;
        if self.reading_review() {
            panes.h = panes.h.saturating_sub(1);
        }
        ListLayout::new(
            panes,
            !self.plugin_list_feedback().is_empty(),
            self.spacing,
            self.manager.prompt.as_ref().map(|input| &input.kind),
        )
    }

    /// Return the current manager message, with local input feedback taking priority.
    fn plugin_list_feedback(&self) -> &str {
        self.manager
            .feedback
            .as_deref()
            .unwrap_or(&self.data.view.message)
    }

    /// Use the split layout for the plugin browser's top-level pages.
    pub(in crate::grid) fn uses_plugin_list_layout(&self) -> bool {
        let manager = &self.manager;
        manager.commands.is_none()
            && (manager.detail.is_none() || manager.detail_page.browser_tab().is_some())
            && !manager.help
            && manager.confirm_remove.is_none()
            && (self.data.view.review.is_none() || self.reading_review())
            && self.presentation.rows.is_none()
            && !self.data.view.waiting_for_operations
            && manager
                .prompt
                .as_ref()
                .is_none_or(|input| matches!(input.kind, Prompt::Search | Prompt::Development))
    }

    /// Use the same clipped preedit and selection for the filter field and its native caret.
    pub(in crate::grid) fn plugin_list_prompt(&self, field: &BorderedField) -> FieldLayout<'_> {
        let input = self.manager.prompt.as_ref().expect("active list prompt");
        field.layout(&input.field, &input.value, self.composition, self.spacing)
    }

    /// Draw the package list, filter and inspector on `frame` using `layout`.
    pub(in crate::grid) fn draw_plugin_list(
        &self,
        frame: &mut Frame,
        layout: &ListLayout,
    ) -> Frame {
        let manager = &self.manager;
        let spacing = self.spacing;
        let tabs = layout.tabs(manager, spacing);
        let focused = manager.detail.is_some() || self.reading_review();
        let show_list = !layout.compact || !focused;
        if show_list {
            frame.section_border(
                layout.list,
                if focused || manager.prompt.is_some() {
                    MUTED
                } else {
                    ACCENT
                },
                |frame, columns| {
                    self.draw_tabs(frame, layout.list.y, tabs, manager.page as usize)
                        .unwrap_or(columns.start)
                },
            );

            self.draw_filter(frame, layout);
            let header = layout.entries.y - 1;
            let left = layout.name.start;
            let right = layout.status.end;
            if let Some(y) = layout.feedback {
                let slot = if y == header {
                    left + spacing.columns(i18n::text("plugin_manager.column_name")) + 2
                        ..layout.name.end
                } else {
                    left..right
                };
                let message = spacing.ellipsize(self.plugin_list_feedback(), slot.len());
                frame.label(y, slot, &message, GOLD, spacing);
            }

            if layout.show_columns {
                for (columns, key) in [
                    (layout.name.clone(), "plugin_manager.column_name"),
                    (layout.version.clone(), "plugin_manager.column_version"),
                    (layout.status.clone(), "plugin_manager.column_status"),
                ] {
                    frame.label(header, columns, i18n::text(key), MUTED, spacing);
                }
            }
        }
        let left = layout.name.start;
        let right = layout.status.end;
        let rows = self.source_rows();
        let selected = rows.selected(manager.source_selection());
        if show_list && layout.pinned {
            self.draw_list_actions(frame, layout, &rows);
        }
        self.draw_inspector(frame, layout);
        let visible = self.plugin_list(layout.entries.h, rows.len()).range();
        let first = visible.start;
        let mut body = Frame::viewport(layout.entries.w, layout.entries.h + 1, first);
        body.hide_theme_background();
        let local = |columns: &Range<usize>| {
            columns.start.saturating_sub(layout.entries.x)
                ..columns.end.saturating_sub(layout.entries.x)
        };
        for (offset, index) in visible.enumerate() {
            let row = &rows[index];
            let y = offset;
            let color = if first + offset == selected {
                body.tint(y, 0, layout.entries.w, SELECTION);
                ACCENT
            } else {
                TEXT
            };
            let name_end = if let Some(package) = &row.package {
                let version = spacing.ellipsize(&package.version, layout.version.len());
                body.label(y, local(&layout.version), &version, color, spacing);
                let status = format!(
                    "{}{}",
                    package.status,
                    if package.update_available { " ↑" } else { "" }
                );
                body.label(y, local(&layout.status), &status, color, spacing);
                layout.name.end
            } else {
                right
            };
            let name = spacing.ellipsize(&row.label, name_end.saturating_sub(left));
            body.label(y, local(&(left..name_end)), &name, color, spacing);
        }
        if rows.is_empty() && layout.entries.h > 0 {
            body.label(
                0,
                local(&(left..right)),
                i18n::text("plugin_manager.empty"),
                MUTED,
                spacing,
            );
        }

        if self.reading_review() {
            self.draw_plugin_hints(frame, layout.list.h, layout.detail.x + layout.detail.w);
        }
        body
    }

    /// Show the applied query until the user starts editing a draft.
    fn draw_filter(&self, frame: &mut Frame, layout: &ListLayout) {
        let placeholder = if matches!(
            self.manager.prompt.as_ref().map(|input| &input.kind),
            Some(Prompt::Development)
        ) {
            "plugin_manager.build_output_path"
        } else {
            "plugin_manager.filter"
        };
        let content = if self.manager.prompt.is_some() {
            FieldContent::Editing(self.plugin_list_prompt(&layout.filter))
        } else {
            FieldContent::Value(&self.manager.search)
        };
        frame.bordered_text_field(
            &layout.filter,
            content,
            i18n::text(placeholder),
            self.spacing,
        );
    }

    /// The workspace owns the status line. Keep the browser's current bindings here.
    pub(in crate::grid) fn draw_plugin_hints(&self, frame: &mut Frame, y: usize, width: usize) {
        let mut hints = GridKeyHints::new(width.saturating_sub(2));
        let mut push = |action, key| hints.push(i18n::text(action), key, self.spacing);
        if self.reading_review() {
            push("picker.hint_move", "j/k");
            push("picker.hint_back", "q/Esc");
        } else if self.manager.prompt.is_some() {
            push("picker.hint_apply", "Enter");
            push("picker.hint_cancel", "Esc");
        } else {
            let back = if self.manager.search.is_empty() {
                "q/Esc"
            } else {
                push("picker.hint_clear_filter", "Esc");
                "q"
            };
            for (action, key) in [
                ("plugin_manager.filter", "/"),
                ("picker.hint_move", "j/k"),
                ("plugin_manager.switch_pane", "Tab"),
                ("plugin_manager.hint_tabs", "1-6"),
                ("plugin_manager.confirm_hint", "Enter"),
                ("picker.hint_back", back),
                ("picker.hint_help", "?"),
            ] {
                if !push(action, key) {
                    break;
                }
            }
        }
        frame.key_hints(y, 1, &hints, (TEXT, TEXT), self.spacing);
    }
}

/// First item row in a secondary dialog, below its scope, tabs, and feedback.
pub(in crate::grid) const LIST_START: usize = 4;
/// Columns reserved for Enter and Esc in secondary dialogs.
pub(in crate::grid) const SEARCH_BUTTONS: usize = 23;

/// Place secondary dialog entries below the tabs and above the two-line description.
pub(in crate::grid) fn secondary_list_entries(area: Rect) -> Rect {
    Rect {
        x: 2,
        y: LIST_START,
        w: area.w.saturating_sub(4),
        h: area.h.saturating_sub(LIST_START + 5),
    }
}

/// Position the two description rows inside the lower part of a secondary dialog's `area`.
pub(in crate::grid) fn secondary_description(area: Rect) -> Rect {
    Rect {
        x: 1,
        y: area.h.saturating_sub(5),
        w: area.w.saturating_sub(2),
        h: 4,
    }
}

/// Locate the Enter and Esc buttons from the prompt's reserved left edge.
pub(in crate::grid) fn prompt_buttons(
    left: usize,
    spacing: &TextSpacing,
) -> Vec<ConfirmButton<bool>> {
    GridConfirm::enter_escape().slots(left..left + 18, ButtonAlign::Start, 2, spacing)
}

/// Resolve local `column` in the row measured from `left` with `spacing`. True cancels.
pub(in crate::grid) fn prompt_button_at(
    left: usize,
    column: usize,
    spacing: &TextSpacing,
) -> Option<bool> {
    GridConfirm::hit(&prompt_buttons(left, spacing), column).map(|accept| !accept)
}

pub(in crate::grid) fn tail(text: &str, columns: usize) -> String {
    let mut width = 0;
    let mut start = text.len();
    for (index, grapheme) in text.grapheme_indices(true).rev() {
        width += unicode_width::UnicodeWidthStr::width(grapheme).max(1);
        if width > columns {
            break;
        }
        start = index;
    }
    text[start..].to_owned()
}

/// Wrap the `text` to two rows using native glyph advances. Truncate the second with an ellipsis.
pub(in crate::grid) fn wrap_description(
    text: &str,
    columns: usize,
    spacing: &TextSpacing,
) -> Vec<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = spacing
        .fitting_cells(&text, columns * UNITS_PER_COLUMN)
        .last()
        .map_or(0, |cell| cell.byte + cell.text.len());
    if end == 0 || end == text.len() {
        return vec![spacing.ellipsize(&text, columns).into_owned()];
    }
    let split = if text[end..].starts_with(' ') {
        end
    } else {
        text[..end]
            .rfind(' ')
            .filter(|index| *index > end / 2)
            .unwrap_or(end)
    };
    vec![
        text[..split].to_owned(),
        spacing
            .ellipsize(text[split..].trim_start(), columns)
            .into_owned(),
    ]
}
