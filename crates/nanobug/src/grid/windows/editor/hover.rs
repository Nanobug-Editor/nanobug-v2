//! Fit rendered Markdown documentation next to the editor caret.

mod navigation;
pub(in crate::grid) use navigation::{HoverMotion, HoverNavigation};

use crate::ui::components::grid_view::GridView;

use super::{
    EditorWindow,
    markdown::{MarkdownSnippet, PreviewLayout},
};
use crate::ui::components::grid_popover::GridPopover;
use crate::{
    grid::render::{
        Frame, LabelStyle, Metrics, OutlineStyle, PopupMask, Rect, corner_radius, outline_path,
    },
    ui::{
        text::TextSpacing,
        theme::{GridFont, MUTED, TEXT, ThemeComponent, style},
    },
};
use gpui::{
    AnyElement, App, Bounds, IntoElement, Pixels, Point, Styled, Window, canvas, fill, point, px,
    rgb, rgba, size,
};
use nanobug::vim::Mode;
use std::{cell::Cell, sync::Arc};

/// Reserve space for the outline and below the footer.
const EDGE_ROWS: f32 = 0.25;
/// Keep the first visible block clear of the outline even while scrolling.
const BODY_TOP_ROWS: f32 = 0.5;
/// Match the gap from the inset top border to the body.
const FOOTER_GAP_ROWS: f32 = BODY_TOP_ROWS - EDGE_ROWS * 0.5;
/// Limit the documentation body independently of the space for the footer and outline.
const MAX_CONTENT_ROWS: usize = 24;
/// Preferred popup width range in grid columns, including both edges.
const MIN_COLUMNS: usize = 60;
const MAX_COLUMNS: usize = 120;

fn body_columns(preferred: usize, available: usize) -> usize {
    preferred
        .clamp(MIN_COLUMNS - 2, MAX_COLUMNS - 2)
        .min(available.saturating_sub(2))
}

/// Short and scrolling legends share a stable geometry across reader focus changes.
pub(in crate::grid) struct HoverHints {
    pub short: Arc<str>,
    pub long: Arc<str>,
    pub read: Arc<str>,
}

/// One server reply with its retained Markdown layout and preferred popup width.
pub(in crate::grid) struct DefinitionHoverContent {
    pub hints: HoverHints,
    /// Parsed documentation and the layouts reused by the popup.
    markdown: MarkdownSnippet,
    /// Keep the initial measurement when the final layout needs a wider footer.
    preferred: Cell<Option<(WidthKey, usize, Pixels)>>,
}

/// Inputs to the grid's preferred-width measurement for the source Markdown.
#[derive(Clone, Copy, PartialEq)]
struct WidthKey {
    /// Available content columns.
    columns: usize,
    /// Logical width of a grid column.
    cell_width: f32,
    /// Logical size used to measure the bundled text faces.
    font_size: f32,
    font: GridFont,
    scale: f32,
}

impl DefinitionHoverContent {
    /// Render diagnostic messages as plain text, preserving literal markup and embedded newlines.
    pub(in crate::grid) fn plain(text: String, hints: HoverHints) -> Self {
        Self {
            markdown: MarkdownSnippet::plain(text),
            hints,
            preferred: Cell::new(None),
        }
    }

    /// Retain the server's `text` as Markdown and defer measuring it until layout.
    pub(in crate::grid) fn new(text: String, hints: HoverHints) -> Self {
        Self {
            markdown: MarkdownSnippet::definition(text),
            hints,
            preferred: Cell::new(None),
        }
    }

    /// Return the original server text for the native integration test.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn text(&self) -> &str {
        self.markdown.text()
    }

    /// Measure the natural body once so scrolling never alternates the Markdown layout cache
    /// between the initial width and the wider width required by the footer.
    fn preferred_size(
        &self,
        key: WidthKey,
        spacing: &TextSpacing,
        window: &Window,
        cx: &App,
    ) -> (usize, Pixels) {
        if let Some((_, columns, height)) =
            self.preferred.get().filter(|(cached, ..)| *cached == key)
        {
            return (columns, height);
        }
        let mut width = 0;
        for line in self.markdown.text().lines() {
            width = width.max(spacing.columns(line.trim_end())).min(key.columns);
            if width == key.columns {
                break;
            }
        }
        let columns = body_columns(width, key.columns + 2);
        let height = self
            .markdown
            .layout(
                px(columns as f32 * key.cell_width),
                key.font_size,
                window,
                cx,
                None,
            )
            .height();
        self.preferred.set(Some((key, columns, height)));
        (columns, height)
    }
}

/// A fitted definition detail panel and its window-local cutout.
#[derive(Clone)]
pub(in crate::grid) struct DefinitionHoverPopup {
    /// Overall bounds for painting and clipping editor text behind the panel.
    bounds: Bounds<Pixels>,
    /// Measured Markdown shared with the reply cache.
    layout: Arc<PreviewLayout>,
    /// Window-local body that clips Markdown before it reaches the footer.
    body: Bounds<Pixels>,
    /// Maximum physical offset expressed in editor rows, including a partial last row.
    scroll_limit: f32,
    /// Animated visual offset and logical destination in editor rows.
    position: f32,
    target: usize,
    /// Width of the frame in grid columns, including its side rules.
    columns: usize,
    /// Keyboard hint selected according to whether the content overflows.
    hint: Arc<str>,
    reader_hint: Arc<str>,
}

impl EditorWindow {
    /// Fit `details` at the current `scroll` position next to the Normal-mode caret in `area`.
    /// Measure using `metrics`, `spacing` and the native text system from `window` and `cx`.
    pub(in crate::grid) fn definition_hover_popup(
        &self,
        area: Rect,
        metrics: Metrics,
        spacing: &TextSpacing,
        (details, scroll): (&DefinitionHoverContent, &GridView),
        window: &Window,
        cx: &App,
    ) -> Option<DefinitionHoverPopup> {
        let (x, y, _, _, visible) = self.body_caret(area, spacing);
        if self.vim().mode != Mode::Normal || !visible {
            return None;
        }
        let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
        let body = self.text_area(area).pixels(metrics).intersect(&viewport);
        let caret = metrics.at(x, y);
        let row_height = px(metrics.lh);
        let popover = GridPopover::at_caret(body, caret, row_height)?;
        let chrome_height = row_height * (BODY_TOP_ROWS + FOOTER_GAP_ROWS + 1. + EDGE_ROWS);
        let content_rows = (((popover.available_height() - f32::from(chrome_height)) / metrics.lh)
            as usize)
            .min(MAX_CONTENT_ROWS);
        let available = (f32::from(body.size.width) / metrics.cw).floor() as usize;
        let text_limit = available.min(MAX_COLUMNS).saturating_sub(2);
        if content_rows == 0 || text_limit < 4 {
            return None;
        }

        let (text_columns, initial_height) = details.preferred_size(
            WidthKey {
                columns: text_limit,
                cell_width: metrics.cw,
                font_size: metrics.font_size,
                font: style(cx).for_component(ThemeComponent::Editor).font,
                scale: window.scale_factor(),
            },
            spacing,
            window,
            cx,
        );
        let max_height = row_height * content_rows as f32;
        let hint_for = |height: Pixels| {
            if height > max_height {
                &details.hints.long
            } else {
                &details.hints.short
            }
        };
        let digits = (initial_height / row_height).ceil().to_string().len();
        let footer_columns = spacing.columns(hint_for(initial_height)) + 3 * digits + 9;
        let content_columns = text_columns.max(footer_columns).min(text_limit);
        // The body and footer share one inner width. Reflow can remove the need to scroll.
        let body_width = px(content_columns as f32 * metrics.cw);
        let layout = details
            .markdown
            .layout(body_width, metrics.font_size, window, cx, None);
        if layout.height() <= px(0.) {
            return None;
        }
        let body_height = layout.height().min(max_height);
        let scroll_limit = f32::from(layout.height() - body_height) / metrics.lh;
        let last_first_row = scroll_limit.ceil() as usize;
        let hint = hint_for(layout.height());
        let columns = content_columns + 2;
        let width = px(columns as f32 * metrics.cw);
        let bounds = popover.pixel_bounds(body, caret.x, size(width, body_height + chrome_height));
        Some(DefinitionHoverPopup {
            bounds,
            layout,
            body: Bounds::new(
                bounds.origin + point(px(metrics.cw), row_height * BODY_TOP_ROWS),
                size(body_width, body_height),
            ),
            scroll_limit,
            position: scroll.y().position().min(last_first_row as f32),
            target: scroll.y().target().min(last_first_row),
            columns,
            hint: hint.clone(),
            reader_hint: details.hints.read.clone(),
        })
    }
}

impl DefinitionHoverPopup {
    /// Page by the actual clipped viewport, even near the editor's top or bottom.
    pub(in crate::grid) fn page_rows(&self, line_height: f32) -> usize {
        ((f32::from(self.body.size.height) / line_height).round() as usize).max(1)
    }

    /// Move the destination by `rows`, clamped to the first and last available view.
    pub(in crate::grid) fn scrolled_first_row(&self, rows: isize) -> usize {
        self.target
            .saturating_add_signed(rows)
            .min(self.last_first_row())
    }

    /// Return the destination row requested by the page keys.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn scroll_target(&self) -> usize {
        self.target
    }

    /// Return the animated position in rows for native verification.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn scroll_position(&self) -> f64 {
        f64::from(self.position)
    }

    /// Return the last offset that still fills the viewport.
    pub(in crate::grid) fn last_first_row(&self) -> usize {
        self.scroll_limit.ceil() as usize
    }

    /// Return the window-local cutout shared by the detail panel and the underlying editor text.
    pub(in crate::grid) fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    /// The hover has shorter border rows than a standard grid popup.
    pub(in crate::grid) fn mask(&self, metrics: Metrics) -> PopupMask {
        OutlineStyle::Solid
            .popup_mask(self.outline(metrics), metrics)
            .align_rows(metrics.origin.y, metrics.lh)
    }

    fn outline(&self, metrics: Metrics) -> Bounds<Pixels> {
        let inset = point(px(metrics.cw * 0.5), px(metrics.lh * EDGE_ROWS * 0.5));
        Bounds::from_corners(
            self.bounds.origin + inset,
            self.bounds.bottom_right() - inset,
        )
    }

    /// Paint the fixed popup material and rounded border using the editor's `metrics` and theme.
    pub(in crate::grid) fn chrome_element(&self, metrics: Metrics) -> AnyElement {
        let panel = self.bounds;
        let line = self.outline(metrics);
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let theme = style(cx).for_component(ThemeComponent::Editor);
                let outline = Bounds::new(bounds.origin + (line.origin - panel.origin), line.size);
                if let Some(background) = theme.component_background() {
                    let mut quad = fill(outline, rgba(background));
                    quad.corner_radii = corner_radius(outline, OutlineStyle::Solid).into();
                    window.paint_quad(quad);
                }
                if let Some(path) =
                    outline_path(outline, OutlineStyle::Solid, metrics.font_size, &[], &[])
                {
                    window.paint_path(
                        path.to_gpui(Default::default()),
                        rgb(theme.foreground(MUTED)),
                    );
                }
            },
        )
        .absolute()
        .left(panel.left())
        .top(panel.top())
        .w(panel.size.width)
        .h(panel.size.height)
        .into_any_element()
    }

    /// Return the window-local hint row immediately above the bottom padding, using `row_height`.
    pub(in crate::grid) fn footer_bounds(&self, row_height: f32) -> Bounds<Pixels> {
        Bounds::new(
            point(
                self.bounds.left(),
                self.bounds.bottom() - px(row_height * (1. + EDGE_ROWS)),
            ),
            size(self.bounds.size.width, px(row_height)),
        )
    }

    /// Build the fixed hint row with grid `spacing`; the chrome owns the shared background.
    pub(in crate::grid) fn footer_frame(
        &self,
        spacing: &TextSpacing,
        row_height: f32,
        nav: Option<&HoverNavigation>,
    ) -> Frame {
        let mut frame = Frame::new(self.columns, 1);
        frame.set_theme_component(ThemeComponent::Editor);
        frame.hide_theme_background();
        if let Some(search) = nav.and_then(|nav| nav.search.as_ref()) {
            frame.label(0, 1..2, "/", TEXT, spacing);
            frame.text_field(
                0,
                2..self.columns - 1,
                &search.layout(self.columns, spacing),
                spacing,
            );
            return frame;
        }
        let progress = reading_progress(
            rendered_scroll_rows(self.position, self.scroll_limit),
            self.body.size.height / px(row_height),
            self.layout.height() / px(row_height),
        );
        let mut end = self.columns - 1;
        let width = spacing.columns(&progress);
        if end >= width + 6 {
            frame.styled_label(
                0,
                end - width..end,
                &progress,
                TEXT,
                spacing,
                LabelStyle::Dimmed,
            );
            end -= width + 1;
        }
        let hint = if nav.is_some() {
            &self.reader_hint
        } else {
            &self.hint
        };
        let hint = spacing.ellipsize(hint, end - 1);
        frame.styled_label(0, 1..end, &hint, TEXT, spacing, LabelStyle::Dimmed);
        frame
    }

    /// Return the visible window-local Markdown body, above the footer.
    pub(in crate::grid) fn body_bounds(&self) -> Bounds<Pixels> {
        self.body
    }

    /// Convert the animated row position to pixels using the editor's `row_height`.
    pub(in crate::grid) fn body_offset(&self, row_height: f32) -> Pixels {
        px(rendered_scroll_rows(self.position, self.scroll_limit) * row_height)
    }

    /// Use the same fractional final row as the text when rebasing the shared cursor.
    pub(in crate::grid) fn scroll_delta(&self, next: f32) -> f32 {
        rendered_scroll_rows(next, self.scroll_limit)
            - rendered_scroll_rows(self.position, self.scroll_limit)
    }

    /// Paint the retained Markdown body through its own clip using the editor's `row_height`.
    pub(in crate::grid) fn body_element(&self, row_height: f32) -> AnyElement {
        self.layout
            .snippet_element(self.body, self.body_offset(row_height))
    }

    /// Resolve a visible Markdown link at window-local `position` using the editor's `row_height`.
    pub(in crate::grid) fn link_at(
        &self,
        position: Point<Pixels>,
        row_height: f32,
    ) -> Option<&str> {
        if !self.body.contains(&position) {
            return None;
        }
        self.layout
            .link_at(position - self.body.origin + point(px(0.), self.body_offset(row_height)))
    }
}

/// Count visible grid rows, including partial rows, and track the lower edge of the viewport.
fn reading_progress(offset: f32, visible: f32, total: f32) -> String {
    let bottom = (offset + visible).min(total);
    let first = offset.floor() as usize + 1;
    let last = bottom.ceil() as usize;
    let percent = if total - bottom < 0.0001 {
        100
    } else {
        (bottom * 100. / total).floor() as usize
    };
    format!("{first}-{last}/{}  {percent}%", total.ceil() as usize)
}

/// Preserve whole-row steps and use the last animation step to reach a partial final row smoothly.
fn rendered_scroll_rows(position: f32, limit: f32) -> f32 {
    let row = position.floor().min(limit);
    row + position.fract() * (limit - row).min(1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definition_details_progress_tracks_the_visible_rows() {
        assert_eq!(reading_progress(0., 24., 48.), "1-24/48  50%");
        assert_eq!(reading_progress(12., 24., 48.), "13-36/48  75%");
        assert_eq!(reading_progress(24.5, 24., 48.5), "25-49/49  100%");
        assert_eq!(reading_progress(0., 3.5, 3.5), "1-4/4  100%");
    }

    #[test]
    fn definition_width_includes_edges_and_fits_narrow_editors() {
        assert_eq!(body_columns(21, 150) + 2, 60);
        assert_eq!(body_columns(80, 150) + 2, 82);
        assert_eq!(body_columns(180, 150) + 2, 120);
        assert_eq!(body_columns(21, 43) + 2, 43);
    }

    /// Keep the documentation popup within the editor and free of the caret.
    #[test]
    fn definition_details_flip_and_limit_content_without_covering_the_caret() {
        let body = Bounds::new(point(px(9.), px(20.)), size(px(270.), px(160.)));
        let caret = point(px(204.), px(160.));
        let panel = GridPopover::at_caret(body, caret, px(20.))
            .unwrap()
            .pixel_bounds(body, caret.x, size(px(180.), px(130.)));
        assert_eq!(panel.bottom(), caret.y);
        assert_eq!(panel.right(), body.right());
        assert!(panel.left() >= body.left() && panel.top() >= body.top());

        let caret = point(px(50.), px(25.));
        let panel = GridPopover::at_caret(body, caret, px(20.))
            .unwrap()
            .pixel_bounds(body, caret.x, size(px(120.), px(45.)));
        assert_eq!(panel.top(), px(45.));
        assert_eq!(panel.left(), caret.x);
    }

    /// The last row of scroll animation reaches the content edge without exposing blank space.
    #[test]
    fn definition_details_reach_the_last_partial_row() {
        assert_eq!(rendered_scroll_rows(4., 9.5), 4.);
        assert_eq!(rendered_scroll_rows(8.5, 9.5), 8.5);
        assert_eq!(rendered_scroll_rows(9.5, 9.5), 9.25);
        assert_eq!(rendered_scroll_rows(10., 9.5), 9.5);
    }
}
