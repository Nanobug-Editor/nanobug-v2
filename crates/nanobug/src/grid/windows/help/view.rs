//! Shortcut layout and the visible help frame.

use super::{
    HelpKeys, HelpWindow,
    list::{HelpList, Scope},
};
use crate::ui::components::grid_dialog::GridDialog;
use crate::ui::components::grid_key_hints::GridKeyHints;
use crate::ui::components::grid_tab_bar::TitleTabs;
use crate::{
    grid::{
        render::{Frame, Metrics, PromptRow, Rect, SEARCH_ICON},
        windows::WindowFrame,
    },
    ui::{
        text::{LabelStyle, TextSpacing, UNITS_PER_COLUMN},
        theme::{ACCENT, GOLD, MUTED, SELECTION, TEXT, style},
    },
};

use gpui::{App, Bounds, Pixels, Styled, div, point, px, rgb, size};
use nanobug::{
    i18n,
    vim::{HighlightAttributes, HighlightStyle},
};
use std::ops::Range;

/// One grid row per horizontal border.
const BORDER_ROWS: usize = 2;
/// Lower the content to give the title space above the first full-height selection.
const CONTENT_OFFSET_Y: f32 = 4.;
/// First text column after the search icon.
const SEARCH_TEXT_COLUMN: usize = 2;

/// Independently retained parts of the shortcut popup.
pub(in crate::grid) struct HelpFrames {
    /// Fixed title and border.
    pub chrome: Frame,
    /// Clipped shortcut rows.
    pub body: Frame,
    /// Fixed shortcut hints with independent vertical alignment.
    pub footer: Frame,
    /// Search icon, query and buttons while the filter prompt is active.
    pub search: Option<Frame>,
}

impl HelpList {
    /// Thin rules follow the same fractional scroll offset as the text.
    pub(in crate::grid) fn rules(
        &self,
        body: Rect,
        metrics: Metrics,
        cx: &App,
    ) -> impl Fn() -> gpui::Div + use<> {
        let bounds = body.pixels(HelpWindow::content_metrics(metrics));
        let color = rgb(style(cx).foreground(TEXT)).opacity(0.12);
        let offsets = self.separators(body.h).collect::<Vec<_>>();
        move || {
            gpui::ParentElement::children(
                div().absolute().top_0().left_0().size_full(),
                offsets.iter().map(|&offset| {
                    div()
                        .absolute()
                        .left(bounds.origin.x + px(metrics.cw))
                        .top(bounds.origin.y + px((offset * metrics.lh).floor()))
                        .w(px(((body.w as f32 - 2.) * metrics.cw).max(0.)))
                        .h(px(1.))
                        .bg(color)
                }),
            )
        }
    }

    /// Fit the localized titles and separator into `slot` using their measured `spacing`.
    fn titles(&self, slot: Range<usize>, spacing: &TextSpacing) -> TitleTabs<3> {
        TitleTabs::new(
            slot,
            [
                if self.has_vim() {
                    i18n::text("help.vim_title")
                } else {
                    ""
                },
                self.window_title(),
                i18n::text("help.global_title"),
            ],
            false,
            spacing,
        )
    }

    /// Place each tab's click target in `area` using the same `metrics` and `spacing` as the title.
    /// Reserve the close button when `controls_hovered` is set.
    pub(in crate::grid) fn tab_targets(
        &self,
        area: Rect,
        metrics: Metrics,
        spacing: &TextSpacing,
        controls_hovered: bool,
    ) -> [(Scope, Bounds<Pixels>); 3] {
        let controls = if controls_hovered {
            area.corner_controls(false)
        } else {
            None
        };
        let titles = self.titles(area.border_title_columns(controls.as_ref()), spacing);
        [Scope::Vim, Scope::Window, Scope::Global].map(|scope| {
            let slot = titles.hit_columns(scope as usize);
            let bounds = Rect {
                x: area.x + slot.start,
                y: area.y,
                w: slot.len(),
                h: 1,
            }
            .pixels(metrics);
            (scope, bounds)
        })
    }
}

impl HelpKeys {
    /// Prioritize closing the popup if any browsing hint would be cut off.
    pub(super) fn footer(
        &self,
        filtering: bool,
        columns: usize,
        spacing: &TextSpacing,
    ) -> GridKeyHints {
        use std::slice::from_ref;

        let build = |items: &[(&'static str, &[Option<String>])]| {
            let mut row = GridKeyHints::new(columns).with_unbound(i18n::text("palette.unbound"));
            for &(action, keys) in items {
                row.push_keys(
                    i18n::text(action),
                    keys.iter().map(Option::as_deref),
                    spacing,
                );
            }
            row
        };
        if filtering {
            let [apply, cancel] = &self.buttons;
            return build(&[
                ("help.hint_apply", from_ref(apply)),
                ("help.hint_cancel", from_ref(cancel)),
                ("help.hint_delete", from_ref(&self.backspace)),
            ]);
        }
        let movement = ("help.hint_move", self.movement.as_slice());
        let filter = ("help.hint_filter", from_ref(&self.filter));
        let clear = ("help.hint_clear", from_ref(&self.clear));
        let tabs = ("help.hint_tabs", self.tabs.as_slice());
        let close = ("help.hint_close", from_ref(&self.close));
        let all = [movement, filter, clear, tabs, close];
        let full = build(&all);
        if full.len() == all.len() {
            full
        } else {
            build(&[close, filter, clear, movement])
        }
    }
}

impl HelpWindow {
    /// Center the popup in `cols` by `rows` at the same size in browsing and search.
    pub(in crate::grid) fn layout(&self, cols: usize, rows: usize) -> Rect {
        if !self.is_open() {
            return Rect::default();
        }
        let (width, height) = (98, 30);
        let w = cols.saturating_sub(4).min(width);
        let h = rows.saturating_sub(4).min(height + BORDER_ROWS);
        GridDialog::new(Rect {
            w: cols,
            h: rows,
            ..Rect::default()
        })
        .centered(w, h)
    }

    /// Shortcut viewport inside `area`; between the fixed filter and footer.
    pub(in crate::grid) fn body(&self, area: Rect) -> Rect {
        Rect {
            x: area.x + 1,
            y: area.y + 3,
            w: area.w.saturating_sub(2),
            h: area.h.saturating_sub(BORDER_ROWS + 3),
        }
    }

    /// Shift the origin in `metrics` for the popup contents, leaving its border on the grid.
    pub(in crate::grid) fn content_metrics(mut metrics: Metrics) -> Metrics {
        metrics.origin.y += px(CONTENT_OFFSET_Y);
        metrics
    }

    /// Match the definition popup's 1/8-row gap between footer and visible outline.
    /// The grid outline runs through the center of the last cell.
    pub(in crate::grid) fn footer_bounds(area: Rect, metrics: Metrics) -> Bounds<Pixels> {
        let grid = area.pixels(metrics);
        let bottom = grid.bottom() - px(metrics.lh * 0.5);
        Bounds::new(
            point(grid.left(), bottom - px(metrics.lh * 1.125)),
            size(grid.size.width, px(metrics.lh)),
        )
    }

    /// Place the single search row inside `area` in workspace grid cells.
    fn search_area(area: Rect) -> Rect {
        Rect {
            x: area.x + 2,
            y: area.y + 1,
            w: area.w.saturating_sub(4),
            h: 1,
        }
    }

    /// Place the search row within `area` centered between the title and list.
    pub(in crate::grid) fn search_bounds(area: Rect, metrics: Metrics) -> Bounds<Pixels> {
        let mut bounds = Self::search_area(area).pixels(Self::content_metrics(metrics));
        bounds.origin.y += px(metrics.lh * 0.5);
        bounds
    }

    /// Keep the filter outline fixed while the body scrolls.
    pub(in crate::grid) fn filter_border(
        &self,
        area: Rect,
        metrics: Metrics,
        cx: &App,
    ) -> impl Fn() -> gpui::Div + use<> {
        let bar = Self::search_bounds(area, metrics);
        let focused = self.is_filtering();
        let color = style(cx).foreground(if focused { ACCENT } else { MUTED });
        move || {
            div()
                .absolute()
                .left(bar.origin.x - px(metrics.cw * 0.75))
                .top(bar.origin.y - px(metrics.lh * 0.22))
                .w(bar.size.width + px(metrics.cw * 1.5))
                .h(bar.size.height + px(metrics.lh * 0.44))
                .border_1()
                .rounded(px(5.))
                .border_color(rgb(color).opacity(if focused { 0.9 } else { 0.55 }))
        }
    }

    /// Return the Apply and Cancel hit boxes in `area`, using `metrics` and measured `spacing`.
    pub(in crate::grid) fn search_buttons(
        &self,
        area: Rect,
        metrics: Metrics,
        spacing: &TextSpacing,
    ) -> [Bounds<Pixels>; 2] {
        let bounds = Self::search_bounds(area, metrics);
        let slots = self.prompt_row(Self::search_area(area).w, spacing);
        slots.button_columns().map(|slot| {
            Bounds::new(
                bounds.origin + point(px(slot.start as f32 * metrics.cw), px(0.)),
                size(px(slot.len() as f32 * metrics.cw), bounds.size.height),
            )
        })
    }

    fn prompt_row(&self, width: usize, spacing: &TextSpacing) -> PromptRow {
        use crate::ui::components::{grid_button_row::GridButtonRow, grid_shortcut::GridShortcut};
        let [apply, cancel] = self.keys.buttons.clone();
        PromptRow::with_buttons(
            SEARCH_TEXT_COLUMN,
            width,
            spacing,
            GridButtonRow::new([
                (true, GridShortcut::assigned("✓", apply).button()),
                (false, GridShortcut::assigned("✕", cancel).button()),
            ]),
        )
    }

    /// Draw the shortcut list and fixed controls.
    pub(in crate::grid) fn frames(&self, context: WindowFrame<'_>) -> Option<HelpFrames> {
        let list = self.list.as_ref()?;
        let area = context.area;
        let body = self.body(area);
        let spacing = context.spacing;
        let rows = list_frame(list, body, spacing);
        let mut footer = Frame::new(area.w, 1);
        footer.hide_theme_background();
        let active = list.scope() as usize;
        let chrome = Frame::with_title(
            area,
            context.selected,
            context.controls_hovered,
            |frame, slot, color| {
                let start = slot.start;
                let titles = list.titles(slot, spacing);
                let mut end = None;
                for (index, text, part) in titles.visible() {
                    if let Some(previous) = end {
                        frame.styled_title_separator(
                            0,
                            previous..previous + titles.separator_columns(),
                            color,
                            spacing,
                            LabelStyle::Dimmed,
                        );
                    }
                    let style = if index == active {
                        LabelStyle::Text
                    } else {
                        LabelStyle::Dimmed
                    };
                    end = Some(frame.styled_label(0, part, text, color, spacing, style));
                }
                end.unwrap_or(start)
            },
        );
        if area.h >= 4 {
            let hints = self
                .keys
                .footer(list.is_filtering(), area.w.saturating_sub(4), spacing);
            footer.key_hints(0, 2, &hints, (TEXT, TEXT), spacing);
        }
        Some(HelpFrames {
            chrome,
            body: rows,
            footer,
            search: Some(self.search_frame(area, list, spacing)),
        })
    }

    /// Build the search row inside `area` for `list` using measured `spacing`.
    fn search_frame(&self, area: Rect, list: &HelpList, spacing: &TextSpacing) -> Frame {
        let bar = Self::search_area(area);
        let slots = self.prompt_row(bar.w, spacing);
        let mut frame = Frame::new(bar.w, 1);
        let query = self.filter_text(list, slots.input.len(), spacing);
        frame.icon(0, 0, SEARCH_ICON);
        if query.is_empty() {
            frame.label(
                0,
                slots.input.clone(),
                i18n::text("help.filter_placeholder"),
                MUTED,
                spacing,
            );
        } else {
            frame.label(0, slots.input.clone(), &query, TEXT, spacing);
        }
        if list.is_filtering() {
            slots.draw_buttons(&mut frame, 0, spacing);
        }
        frame
    }

    /// Locate the filter caret in grid coordinates using `area`, `spacing` and pixel `metrics`.
    pub(in crate::grid) fn filter_caret(
        &self,
        area: Rect,
        spacing: &TextSpacing,
        metrics: Metrics,
    ) -> Option<(f32, f32)> {
        let list = self.list.as_ref().filter(|list| list.is_filtering())?;
        let bar = Self::search_area(area);
        let query = self.prompt_row(bar.w, spacing).input;
        let text = self.filter_text(list, query.len(), spacing);
        let units = spacing.cells(&text).last().map_or(0, |cell| cell.end);
        let column = query.start as f32 + units as f32 / UNITS_PER_COLUMN as f32;
        let y =
            f32::from(Self::search_bounds(area, metrics).origin.y - metrics.origin.y) / metrics.lh;
        Some((bar.x as f32 + column, y))
    }

    /// Keep `list`'s query and preedit within `columns` using `spacing`, with room for the caret.
    fn filter_text(&self, list: &HelpList, columns: usize, spacing: &TextSpacing) -> String {
        let text = format!("{}{}", list.query, self.composition.text);
        let width = spacing.cells(&text).last().map_or(0, |cell| cell.end);
        let available = columns.saturating_sub(1) * UNITS_PER_COLUMN;
        if width <= available {
            return text;
        }
        let tail_width = available.saturating_sub(UNITS_PER_COLUMN);
        let skip = width.saturating_sub(tail_width);
        let start = spacing
            .cells(&text)
            .find(|cell| cell.start >= skip)
            .map_or(text.len(), |cell| cell.byte);
        format!("…{}", &text[start..])
    }
}

/// Draw the retained rows of `list` inside `body` with measured `spacing`.
fn list_frame(list: &HelpList, body: Rect, spacing: &TextSpacing) -> Frame {
    let first = list.scroll.y().first_cell();
    let mut rows = Frame::viewport(body.w, body.h + 1, first);
    if list.len() == 0 {
        rows.label(
            0,
            1..body.w.saturating_sub(1),
            i18n::text("help.no_matches"),
            MUTED,
            spacing,
        );
    }
    for (row, (key, description)) in list.lines.iter().skip(first).take(body.h + 1).enumerate() {
        let Some(entry) = list.binding_at(first + row) else {
            continue;
        };
        let (keys, detail) = &list.rows[entry];
        let selected = list.selected_lines().contains(&(first + row));
        if selected {
            rows.tint(row, 0, body.w, SELECTION);
        }
        rows.highlighted_label(
            row,
            1..list.split.saturating_sub(1),
            &keys[key.clone()],
            if selected { ACCENT } else { GOLD },
            spacing,
            |byte| separator_style(keys, key.start + byte),
        );
        rows.label(
            row,
            list.split..body.w.saturating_sub(1),
            &detail[description.clone()],
            if selected { ACCENT } else { TEXT },
            spacing,
        );
    }
    rows
}

/// Check the original label so a wrapped separator still has both surrounding spaces.
fn separator_style(keys: &str, byte: usize) -> Option<HighlightStyle> {
    (keys.as_bytes().get(byte.checked_sub(1)?..byte + 2) == Some(b" / ")).then_some(
        HighlightStyle {
            foreground: Some(0xffffff),
            attributes: HighlightAttributes {
                dim: true,
                ..Default::default()
            },
            ..Default::default()
        },
    )
}

#[test]
fn dim_only_separators_in_shortcut_labels() {
    for key in ["/", "Ctrl+/", "/ / ?", "h / j / k / l", "← / →"] {
        let marked: Vec<_> = key
            .match_indices('/')
            .filter_map(|(byte, _)| {
                let style = separator_style(key, byte)?;
                assert_eq!(style.foreground, Some(0xffffff));
                assert!(style.attributes.dim);
                Some(byte)
            })
            .collect();
        assert_eq!(
            marked,
            key.match_indices(" / ")
                .map(|(i, _)| i + 1)
                .collect::<Vec<_>>()
        );
    }
}
