//! Adapt the shared UI components to character-cell frames.

mod form_row;

use super::{Frame, LabelStyle, OutlineStyle};
use crate::ui::components::grid_key_hints::GridKeyHints;
use crate::ui::{
    components::grid_text_field::{BorderedField, FieldContent, FieldLayout},
    text::UNITS_PER_COLUMN,
    theme::{ACCENT, MUTED, SELECTION, TEXT},
};
use crate::ui::{
    components::{
        grid_confirm::ConfirmLayout,
        grid_file_row::{FileRowLabel, GridFileRow},
        grid_toast::GridToast,
        grid_tree::TreeRow,
    },
    grid_geometry::Rect,
    text::TextSpacing,
    theme::GOLD,
};
use std::{borrow::Cow, ops::Range};

impl Frame {
    /// Place a Canvas `checkbox` at `(column, row)` in its reserved two-column slot.
    pub(in crate::grid) fn checkbox(
        &mut self,
        column: usize,
        row: usize,
        checkbox: crate::ui::components::grid_checkbox::GridCheckbox,
    ) {
        if self.rows.get(row).is_some_and(|line| {
            column.saturating_add(crate::ui::components::grid_checkbox::GridCheckbox::COLUMNS)
                <= line.cells.len()
        }) {
            self.checkboxes.push((column, row, checkbox));
        }
    }

    /// Build paths for only the visible controls using the same cell bounds in both renderers.
    pub(super) fn checkbox_paths(
        &self,
        origin: gpui::Point<gpui::Pixels>,
        metrics: super::Metrics,
    ) -> impl Iterator<
        Item = (
            crate::ui::path::Path,
            crate::ui::components::grid_checkbox::GridCheckbox,
        ),
    > + '_ {
        self.checkboxes
            .iter()
            .filter_map(move |&(column, row, checkbox)| {
                let area = gpui::Bounds::new(
                    origin
                        + gpui::point(
                            gpui::px(column as f32 * metrics.cw),
                            gpui::px(row as f32 * metrics.lh),
                        ),
                    gpui::size(
                        gpui::px(
                            metrics.cw
                                * crate::ui::components::grid_checkbox::GridCheckbox::COLUMNS
                                    as f32,
                        ),
                        gpui::px(metrics.lh),
                    ),
                );
                checkbox
                    .path(area, metrics.font_size)
                    .map(|path| (path, checkbox))
            })
    }

    /// Draw complete hints with the footer's label and separator inks at half opacity.
    pub(in crate::grid) fn key_hints(
        &mut self,
        y: usize,
        left: usize,
        hints: &GridKeyHints,
        inks: (u32, u32),
        spacing: &TextSpacing,
    ) {
        let Some(row) = self.rows.get(y) else { return };
        let available = row.cells.len().saturating_sub(left);
        let mut x = left.saturating_mul(UNITS_PER_COLUMN);
        let end = row.cells.len() * UNITS_PER_COLUMN;
        for (i, label) in hints.visible(available).enumerate() {
            if i > 0 {
                x = self.styled_label_units(
                    y,
                    x..end,
                    (GridKeyHints::SEPARATOR, LabelStyle::Dimmed),
                    inks.1,
                    spacing,
                    false,
                );
            }
            x = self.styled_label_units(
                y,
                x..end,
                (label, LabelStyle::Dimmed),
                inks.0,
                spacing,
                false,
            );
        }
    }

    /// Paint the visible draft and selection using the layout shared with the native caret.
    pub(in crate::grid) fn text_field(
        &mut self,
        y: usize,
        slot: Range<usize>,
        field: &FieldLayout<'_>,
        spacing: &TextSpacing,
    ) {
        if !field.selection.is_empty() {
            self.tint(
                y,
                slot.start + field.selection.start / UNITS_PER_COLUMN,
                (slot.start + field.selection.end.div_ceil(UNITS_PER_COLUMN)).min(slot.end),
                SELECTION,
            );
        }
        self.label(y, slot, field.text(), TEXT, spacing);
    }

    /// Paint a single-line field without taking ownership of focus or the editing state.
    pub(in crate::grid) fn bordered_text_field(
        &mut self,
        field: &BorderedField,
        content: FieldContent<'_>,
        placeholder: &str,
        spacing: &TextSpacing,
    ) {
        let text = field.text_area();
        if text.h == 0 || text.w == 0 {
            return;
        }
        let focused = matches!(content, FieldContent::Editing(_));
        let border = if focused { ACCENT } else { MUTED };
        self.outline(field.bounds(), border, OutlineStyle::Solid, []);
        if let Some((column, icon)) = field.leading_icon() {
            self.icon(column, text.y, icon.clone());
        }
        let columns = text.x..text.x + text.w;
        match content {
            FieldContent::Editing(layout) if !layout.text().is_empty() => {
                self.text_field(text.y, columns, &layout, spacing);
            }
            FieldContent::Value(value) if !value.is_empty() => {
                let value = spacing.ellipsize(value, text.w);
                self.label(text.y, columns, &value, ACCENT, spacing);
            }
            _ => {
                self.label(text.y, columns, placeholder, MUTED, spacing);
            }
        }
    }

    /// Draw a file row. When its name fits better in an allowed overflow layer, return that
    /// name to the owner and leave the label slot clear for the overlay.
    pub(in crate::grid) fn file_row<'a>(
        &mut self,
        y: usize,
        row: &'a GridFileRow<'_>,
        spacing: &TextSpacing,
        overflow_width: Option<usize>,
    ) -> Option<Cow<'a, str>> {
        if let Some(tint) = row.state.tint() {
            self.tint(y, row.columns.start, row.columns.end, tint);
        }
        if let Some(column) = row.mark.filter(|col| row.columns.contains(col)) {
            self.text(column, y, "●", GOLD, 1);
        }
        let icon = row.icon_column();
        if row.columns.contains(&icon) {
            self.inset_icon(icon, y, row.icon.clone(), row.content_inset);
        }
        match row.label(spacing, overflow_width) {
            FileRowLabel::Inline(name) => {
                let (ink, dim) = row.ink();
                let style = if dim {
                    LabelStyle::Dimmed
                } else {
                    LabelStyle::Text
                };
                self.inset_label(
                    y,
                    row.name_columns.clone(),
                    row.content_inset,
                    (&name, style),
                    ink,
                    spacing,
                );
                None
            }
            FileRowLabel::Overflow(name) => Some(name),
        }
    }

    /// Draw `row`'s connectors on frame row `y`, then call the custom `content` painter in
    /// `columns`. The slot owns its icons, text and state; return its result `R` unchanged.
    pub(in crate::grid) fn tree_row<R>(
        &mut self,
        y: usize,
        row: &TreeRow<'_>,
        columns: Range<usize>,
        content: impl FnOnce(&mut Self, Range<usize>) -> R,
    ) -> R {
        row.guides(columns.start, |column, continues, arm| {
            self.tree_guide(column, y, continues, arm)
        });
        content(self, columns)
    }

    /// Paint `toast` using the measured `spacing`, returning its placed frame within `viewport`.
    /// `available` limits the width of the message column.
    pub(in crate::grid) fn toast(
        toast: &GridToast,
        viewport: Rect,
        available: usize,
        spacing: &TextSpacing,
    ) -> (Rect, Self) {
        let (area, lines) = toast.layout(viewport, available, spacing);
        let mut frame = Self::new(area.w, area.h);
        frame.message_border(toast.level, spacing);
        let ink = toast.level.colors().1;
        for (row, line) in lines.iter().take(area.h.saturating_sub(2)).enumerate() {
            frame.label(row + 1, 2..area.w.saturating_sub(2), line, ink, spacing);
        }
        (area, frame)
    }

    /// Draw enabled actions with a common `ink`, using the rows and columns measured in
    /// `layout` with this frame's `spacing`.
    pub(in crate::grid) fn confirm_buttons<A: Copy>(
        &mut self,
        layout: &ConfirmLayout<A>,
        ink: u32,
        spacing: &TextSpacing,
    ) {
        for button in layout.buttons() {
            self.button(button.row, button, ink, spacing);
        }
    }

    /// Draw the visible part of a measured `button` at `row` using `ink` and `spacing`.
    pub(in crate::grid) fn button<A>(
        &mut self,
        row: usize,
        button: &crate::ui::components::grid_button_row::BorrowedButtonSlot<'_, A>,
        ink: u32,
        spacing: &TextSpacing,
    ) {
        self.button_enabled(row, button, ink, spacing, true);
    }

    /// Disabled buttons retain their access key style at half opacity.
    pub(in crate::grid) fn button_enabled<A>(
        &mut self,
        row: usize,
        button: &crate::ui::components::grid_button_row::BorrowedButtonSlot<'_, A>,
        ink: u32,
        spacing: &TextSpacing,
        enabled: bool,
    ) {
        if enabled && row < self.rows.len() && !button.columns.is_empty() {
            self.buttons
                .push((row, button.columns.clone(), ink == crate::ui::theme::ACCENT));
        }
        button
            .caption
            .draw_enabled(self, row, button.columns.clone(), ink, spacing, enabled);
    }

    /// Allocate a fixed frame at `area`, measuring its plain `title` with `spacing`.
    pub(crate) fn titled(area: Rect, title: &str, spacing: &TextSpacing) -> Self {
        Self::with_title(area, true, false, |frame, slot, ink| {
            frame.label(0, slot, title, ink, spacing)
        })
    }

    /// Create a frame at `area` with `active` focus ink and an optional `close_control`.
    /// `title` paints available title columns and returns the occupied right edge.
    pub(in crate::grid) fn with_title(
        area: Rect,
        active: bool,
        close_control: bool,
        title: impl FnOnce(&mut Self, Range<usize>, u32) -> usize,
    ) -> Self {
        let mut frame = Self::new(area.w, area.h);
        frame.border_with_title(active, close_control, false, title);
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{components::grid_file_row::FileRowState, theme::CURRENT};
    use gpui::{FontId, NoopTextSystem};
    use std::{path::Path, sync::Arc};

    /// A previously measured footer can outlive a resize. Never draw a dangling separator.
    #[test]
    fn key_hints_keep_only_whole_dimmed_items_when_the_frame_shrinks() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let hints = GridKeyHints::fit(80, [("移动", "j/k"), ("Run", "F8 F9")], &spacing);
        let first = spacing.columns("移动: j/k");
        let both = spacing.columns("移动: j/k | Run: F8 F9");
        for width in 0..=both {
            let mut frame = Frame::new(2 + width, 1);
            frame.key_hints(0, 2, &hints, (TEXT, MUTED), &spacing);
            assert_eq!(
                frame.labels[0].len(),
                if width < first {
                    0
                } else if width < both {
                    1
                } else {
                    3
                },
                "width {width}"
            );
            if width >= first {
                assert_eq!(frame.label_ink("移动: j/k"), Some((TEXT, true)));
            }
            if width == both {
                assert_eq!(frame.label_ink(" | "), Some((MUTED, true)));
                assert_eq!(frame.label_ink("Run: F8 F9"), Some((TEXT, true)));
            }
        }
    }

    #[test]
    fn bordered_text_field_uses_the_same_text_slot_and_highlights_only_when_editing() {
        use crate::ui::{components::grid_text_field::GridTextField, ime::Composition};
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let area = Rect {
            x: 2,
            y: 1,
            w: 12,
            h: 3,
        };
        let field = BorderedField::new(area, None);
        let input = GridTextField::default();
        let composition = Composition::default();
        let draft = field.layout(&input, "long text 123456789", &composition, &spacing);
        assert!(draft.caret_columns() < field.text_area().w as f32);
        for (content, border) in [
            (FieldContent::Value(""), MUTED),
            (FieldContent::Value("Rust"), MUTED),
            (FieldContent::Editing(draft), ACCENT),
        ] {
            let mut frame = Frame::new(18, 5);
            frame.bordered_text_field(&field, content, "Filter", &spacing);
            assert_eq!(frame.outlines.len(), 1);
            assert_eq!(frame.outlines[0].area, area);
            assert_eq!(frame.outlines[0].color, border);
            assert_eq!(frame.outlines[0].style, OutlineStyle::Solid);
            let text = &frame.labels[2][0];
            assert_eq!(text.x, 3 * UNITS_PER_COLUMN);
            assert!(text.width() <= 10 * UNITS_PER_COLUMN);
        }
    }

    /// A rebound answer and an unbound answer share their painted, hover and click ranges.
    #[test]
    fn confirmation_rows_preserve_unbound_pointer_targets_and_gaps() {
        use crate::ui::components::{
            grid_confirm::{ConfirmRow, GridConfirm},
            grid_shortcut::GridShortcut,
        };
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let area = Rect {
            x: 9,
            y: 3,
            w: 56,
            h: 6,
        };
        let choices = GridConfirm::new([
            (true, GridShortcut::assigned_label("&Yes", Some("F8 F9"))),
            (false, GridShortcut::assigned_label("&No", None)),
        ]);
        let layout = choices.layout(area, ConfirmRow::bottom(2).centered(), &spacing);
        let mut frame = Frame::new(area.w, area.h);
        frame.confirm_buttons(&layout, TEXT, &spacing);
        assert_eq!(frame.buttons.len(), 2);
        assert!(frame.label_ink("F8 F9").is_some());
        for y in 0..area.h {
            for x in 0..area.w {
                let action = frame
                    .buttons
                    .iter()
                    .position(|(row, columns, _)| *row == y && columns.contains(&x))
                    .map(|index| index == 0);
                assert_eq!(layout.hit((area.x + x, area.y + y)), action);
            }
        }
        assert_eq!(frame.buttons[0].0, 3);
        assert_eq!(frame.buttons[1].0, 3);
    }

    /// Dimming preserves the locale's decoration, ink and precise span placement.
    #[test]
    fn disabled_buttons_dim_all_spans_without_losing_mnemonics() {
        use crate::ui::components::{
            grid_button_row::{BorrowedButtonRow, ButtonAlign},
            grid_shortcut::GridShortcut,
        };
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        for (text, expected) in [
            ("&Commit", LabelStyle::Key),
            ("提交(&C)", LabelStyle::Superscript),
        ] {
            let buttons = BorrowedButtonRow::new([(0, GridShortcut::localized_button(text))]);
            let slot = &buttons.slots(0..40, ButtonAlign::Start, 1, &spacing)[0];
            for enabled in [false, true] {
                let mut frame = Frame::new(40, 1);
                frame.button_enabled(0, slot, TEXT, &spacing, enabled);
                assert_eq!(frame.buttons.len(), usize::from(enabled));
                let labels = &frame.labels[0];
                let key = labels.iter().find(|label| label.style == expected).unwrap();
                assert_eq!(key.text.cells[0].paint.foreground, GOLD);
                assert!(
                    labels
                        .windows(2)
                        .all(|pair| { pair[1].x == pair[0].x + pair[0].width() })
                );
                assert!(
                    frame.labels[0]
                        .iter()
                        .flat_map(|label| &label.text.cells)
                        .all(|cell| cell.paint.dimmed == !enabled)
                );
            }
        }
    }

    /// Narrow slots prioritize the key and never paint over an adjacent action.
    #[test]
    fn clipped_buttons_keep_one_access_key_inside_their_hit_target() {
        use crate::ui::components::{
            grid_button_row::{BorrowedButtonRow, ButtonAlign},
            grid_shortcut::GridShortcut,
        };
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 6.4);
        for (caption, style) in [
            ("Restore &Defaults", LabelStyle::Key),
            ("恢复默认值(&D)", LabelStyle::Superscript),
        ] {
            let row = BorrowedButtonRow::new([(true, GridShortcut::localized_button(caption))]);
            for width in 0..=22 {
                let slot = &row.slots(2..2 + width, ButtonAlign::Start, 1, &spacing)[0];
                let mut frame = Frame::new(30, 1);
                frame.button(0, slot, TEXT, &spacing);
                let labels = &frame.labels[0];
                assert_eq!(
                    labels.iter().filter(|l| l.style == style).count(),
                    usize::from(width > 0)
                );
                assert!(labels.iter().all(|label| {
                    label.x >= slot.columns.start * UNITS_PER_COLUMN
                        && label.x + label.width() <= slot.columns.end * UNITS_PER_COLUMN
                }));
            }
        }
    }

    /// Text-only slots draw no implicit file content, and connectors never enter the slot.
    #[test]
    fn tree_slots_accept_custom_content_and_leave_root_rows_unconnected() {
        use crate::ui::components::grid_tree::GridTree;

        let tree = GridTree::from_preorder([(10, 0), (20, 1), (30, 0)]);
        let mut frame = Frame::new(12, 3);
        let mut slots = Vec::new();
        for (y, row) in tree.visible_rows(0, 3) {
            let columns = row.content_columns(12, 4);
            let id = frame.tree_row(y, &row, columns, |frame, slot| {
                slots.push(slot.clone());
                frame.text(slot.start, y, "[x]", TEXT, slot.len());
                row.id()
            });
            assert_eq!(id, [10, 20, 30][y]);
        }
        assert_eq!(slots, [1..12, 3..12, 1..12]);
        assert!(frame.icons.is_empty());
        assert!(frame.labels.iter().all(Vec::is_empty));
        assert_eq!(frame.rows[0].cells[1].text, "[");
        assert_eq!(frame.rows[1].cells[3].text, "[");
        assert_eq!(frame.rows[2].cells[1].text, "[");
        assert_eq!(frame.guides.len(), 2);
        assert!(frame.guides.iter().all(|guide| {
            guide.from.1 >= 2 && guide.to.1 < 4 && guide.to.0 <= slots[1].start * 2
        }));

        let mut narrow = Frame::new(0, 1);
        let (_, row) = tree.visible_rows(1, 1).next().unwrap();
        let slot = narrow.tree_row(0, &row, row.content_columns(0, 4), |_, slot| slot);
        assert!(slot.is_empty() && narrow.guides.is_empty());
    }

    /// Marks, tints and elided names stay within one picker column; an overflow paints the name only once.
    #[test]
    fn file_row_preserves_matched_names_gutters_and_overflow() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 6.4);
        let mut row = GridFileRow::new(Path::new("a\u{301}文XYZ"), false, false, 5..13);
        row.state = FileRowState::InactiveSelection;
        row.matched = true;
        row.mark = Some(6);
        let mut frame = Frame::new(16, 3);
        assert!(frame.file_row(0, &row, &spacing, None).is_none());
        assert_eq!(frame.icons[0].column, 7);
        assert_eq!(frame.rows[0].cells[6].text, "●");
        assert_eq!(frame.cell_paint_at(0, 5).background, CURRENT);
        assert_eq!(frame.cell_paint_at(0, 13).background, 0);
        let cells = &frame.labels[0][0].text.cells;
        assert_eq!(
            cells
                .iter()
                .map(|cell| cell.text.as_str())
                .collect::<String>(),
            "a\u{301}文…"
        );
        assert_eq!(cells[0].paint.foreground, GOLD);
        assert_eq!(
            frame.file_row(1, &row, &spacing, Some(10)).as_deref(),
            Some("a\u{301}文XYZ")
        );
        assert!(frame.labels[1].is_empty());

        let mut narrow = GridFileRow::new(Path::new("src"), true, true, 10..11);
        narrow.mark = Some(11);
        frame.file_row(2, &narrow, &spacing, None);
        assert_eq!(frame.icons.len(), 2);
        assert!(frame.labels[2].is_empty());
        assert_eq!(frame.rows[2].cells[11].text, " ");
    }

    /// Fractional leading space moves both icon and name without writing into the status column.
    #[test]
    fn file_row_half_column_inset_keeps_elision_inside_the_name_slot() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let mut row = GridFileRow::new(Path::new("a\u{301}文-very-long.rs"), false, false, 0..16);
        row.name_columns = 5..13;
        row.content_inset = UNITS_PER_COLUMN / 2;
        let mut frame = Frame::new(16, 1);
        frame.file_row(0, &row, &spacing, None);
        frame.label(0, 14..16, "M", TEXT, &spacing);
        assert_eq!(frame.icons[0].column, 3);
        assert_eq!(frame.icons[0].offset_x, (UNITS_PER_COLUMN / 2) as isize);
        let name = &frame.labels[0][0];
        assert_eq!(name.x, 5 * UNITS_PER_COLUMN + UNITS_PER_COLUMN / 2);
        assert!(name.x + name.width() <= 13 * UNITS_PER_COLUMN);
        let text = name
            .text
            .cells
            .iter()
            .map(|cell| cell.text.as_str())
            .collect::<String>();
        assert!(text.starts_with("a\u{301}文") && text.ends_with('…'));
        assert_eq!(frame.labels[0][1].x, 14 * UNITS_PER_COLUMN);
    }
}
