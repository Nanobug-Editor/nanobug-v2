//! Retained row shaping, glyph painting, cursor text and backdrop stamping.

use super::{
    CellPaint, Frame, FrameRow, LabelStyle, Metrics, Rect, ThemeBackground, exposed_regions,
};
use crate::{
    ui::icons::IconCache,
    ui::{
        backdrop::BackdropRaster,
        text::{UNITS_PER_COLUMN, chinese_base},
        theme::{ACCENT, GRID_CHINESE_FONT, GRID_RULE_FONT_FAMILY, GridFont, Style, style},
    },
};
use gpui::{
    App, Bounds, ContentMask, Context, Font, FontId, FontStyle, FontWeight, Global, GlyphId,
    IntoElement, PathBuilder, Pixels, PlatformTextSystem, Point, Render, RenderGlyphParams,
    ShapedGlyph, ShapedLine, Size, Styled, TextAlign, TextRun, UnderlineStyle, Window,
    WindowTextSystem, canvas, fill, font, point, px, rgb, rgba,
};
use nanobug::animation::cursor::{Vec2, Wave};
use std::{cell::RefCell, collections::HashMap, ops::Range, rc::Rc, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

type GlyphBounds = HashMap<(FontId, GlyphId), Option<Bounds<f32>>>;

/// Native font metrics shared with shaping, with reusable design-unit glyph bounds.
struct TitleTextSystem {
    /// The same platform text system that owns the shaped font and glyph IDs.
    native: Arc<dyn PlatformTextSystem>,
    /// Successful or unavailable glyph bounds, independent of font size and DPI.
    bounds: RefCell<GlyphBounds>,
}

impl Global for TitleTextSystem {}

impl TitleTextSystem {
    /// Return the ink of shaped `run`, with panel-local x and baseline-relative y in pixels.
    /// Whitespace contributes no ink; an unavailable glyph leaves its title on the layout fallback.
    fn run_ink(&self, run: &Run) -> Option<Bounds<Pixels>> {
        let mut ink: Option<Bounds<Pixels>> = None;
        for shaped in &run.line.runs {
            let scale = f32::from(run.line.font_size)
                / self.native.font_metrics(shaped.font_id).units_per_em as f32;
            for glyph in &shaped.glyphs {
                let cluster = run.cluster(glyph.index);
                let start = run.clusters[cluster];
                let end = run
                    .clusters
                    .get(cluster + 1)
                    .copied()
                    .unwrap_or(run.line.text.len());
                if run.line.text[start..end].trim().is_empty() {
                    continue;
                }
                let bounds = *self
                    .bounds
                    .borrow_mut()
                    .entry((shaped.font_id, glyph.id))
                    .or_insert_with(|| {
                        self.native
                            .typographic_bounds(shaped.font_id, glyph.id)
                            .ok()
                    });
                let bounds = bounds?;
                if bounds.size.width <= 0. {
                    continue;
                }
                let position = run.position(glyph, cluster);
                let x = run.x + position.x;
                let left = x + px(bounds.origin.x * scale);
                let right = x + px((bounds.origin.x + bounds.size.width) * scale);
                // Font design coordinates point up; window coordinates point down.
                let top = position.y - px((bounds.origin.y + bounds.size.height) * scale);
                let bottom = position.y - px(bounds.origin.y * scale);
                let next = Bounds::from_corners(point(left, top), point(right, bottom));
                ink = Some(match ink {
                    Some(previous) => previous.union(&next),
                    None => next,
                });
            }
        }
        ink
    }
}

/// Font choice for one grid cell, also used to split shaping runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GridFace {
    /// Ordinary text and code, with native fallback for other scripts and symbols.
    Text,
    /// Han and East Asian punctuation.
    Chinese,
    /// Connected pane rules and other box-drawing glyphs.
    BoxDrawing,
}

impl GridFace {
    /// Select a face for the grapheme in `text` from its first code point.
    fn for_cell(text: &str) -> Self {
        match text.chars().next() {
            Some('\u{2500}'..='\u{257f}') => Self::BoxDrawing,
            Some(_) if chinese_base(text).is_some() => Self::Chinese,
            _ => Self::Text,
        }
    }

    /// Return the font descriptor for shaping cells in this run.
    fn font(self, grid: GridFont) -> Font {
        match self {
            Self::Text => grid.descriptor(),
            Self::Chinese => GRID_CHINESE_FONT.clone(),
            Self::BoxDrawing => font(GRID_RULE_FONT_FAMILY),
        }
    }
}

/// One prepared glyph run at a character-grid column.
#[derive(Clone)]
struct Run {
    /// First cell of this text run.
    column: usize,
    /// Visual start relative to the panel's left edge.
    x: Pixels,
    /// Reusable GPUI text layout.
    line: ShapedLine,
    /// Faint shadow preserves contrast without changing the reference's thin glyph shapes.
    shadow: ShapedLine,
    /// Display width of each cluster in logical pixels.
    advance: f32,
    /// Byte offsets of the prepared clusters.
    clusters: Vec<usize>,
    /// Horizontal translations from shaped cluster origins to measured positions.
    shifts: Vec<Pixels>,
    /// Base ink color resolved through the current theme.
    color: u32,
    /// Foreground and shadow opacity selected by the label.
    opacity: f32,
    /// Decorations kept independent of glyph layout for clipped and shifted text runs.
    decoration: Decoration,
    /// Label-only visual centering adjustment, shared by painting and backdrop sampling.
    baseline_shift: Pixels,
    /// Optional panel-local mask for a partially visible measured label.
    clip: Option<Range<Pixels>>,
}

/// The line style requested by a highlight group.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Underline {
    Single,
    Double,
    Dotted,
    Dashed,
    Curl,
}

/// Text effects drawn in the same retained position in normal and clipped paint paths.
#[derive(Clone, Copy, Default)]
struct Decoration {
    underline: Option<Underline>,
    strike: bool,
    overline: bool,
    special: Option<u32>,
}

impl Decoration {
    /// Resolve a cell's underline, strike and overline using this panel's theme.
    fn from_paint(paint: CellPaint, style: Style) -> Self {
        let attributes = paint.attributes;
        let underline = [
            (attributes.undercurl, Underline::Curl),
            (attributes.underdouble, Underline::Double),
            (attributes.underdotted, Underline::Dotted),
            (attributes.underdashed, Underline::Dashed),
            (attributes.underline, Underline::Single),
        ]
        .into_iter()
        .find_map(|(active, style)| active.then_some(style));
        Self {
            underline,
            strike: attributes.strikethrough,
            overline: attributes.overline,
            special: paint.special.map(|color| style.foreground(color)),
        }
    }
}

impl Run {
    /// Baseline offset from the top of a grid row with logical `height`.
    fn baseline(&self, height: f32) -> Pixels {
        (px(height) + self.line.ascent - self.line.descent) / 2. + self.baseline_shift
    }

    /// Cluster index for the glyph at UTF-8 `byte`.
    fn cluster(&self, byte: usize) -> usize {
        self.clusters
            .partition_point(|&start| start <= byte)
            .saturating_sub(1)
    }

    /// Apply the translation for `cluster` to this native `glyph`, retaining its shape.
    fn position(&self, glyph: &ShapedGlyph, cluster: usize) -> Point<Pixels> {
        let shift = self.shifts.get(cluster).copied().unwrap_or_default();
        glyph.position + point(shift, px(0.))
    }

    /// Check whether the entire measured cell of `cluster` at `origin` fits the source `clip`.
    fn cluster_fits(&self, clip: Option<&Range<Pixels>>, origin: Pixels, cluster: usize) -> bool {
        graphemes_fit(
            clip,
            origin + px(cluster as f32 * self.advance),
            self.advance,
        )
    }

    /// Yield the native glyphs and their fonts for the retained grapheme at `cluster`.
    fn cluster_glyphs(&self, cluster: usize) -> impl Iterator<Item = (FontId, &ShapedGlyph)> {
        let start = self.clusters[cluster];
        let end = self
            .clusters
            .get(cluster + 1)
            .copied()
            .unwrap_or(self.line.text.len());
        self.line.runs.iter().flat_map(move |shaped| {
            shaped.glyphs.iter().filter_map(move |glyph| {
                (start..end)
                    .contains(&glyph.index)
                    .then_some((shaped.font_id, glyph))
            })
        })
    }

    /// Emit underline and strike segments at the same measured positions as the text.
    fn paint_decorations(
        &self,
        origin: Point<Pixels>,
        height: f32,
        clip: Option<&Range<Pixels>>,
        mut fill: impl FnMut(Bounds<Pixels>, u32),
    ) {
        let Decoration {
            underline,
            strike,
            overline,
            special,
        } = self.decoration;
        if underline.is_none() && !strike && !overline || self.opacity == 0. {
            return;
        }
        let total = self.clusters.len() as f32;
        let (first, end) = clip.map_or((0., total), |clip| {
            let first = (f32::from(clip.start - origin.x) / self.advance - 0.001).ceil();
            let end = (f32::from(clip.end - origin.x) / self.advance + 0.001).floor();
            (first.max(0.), end.min(total))
        });
        if first >= end {
            return;
        }
        let baseline = self.baseline(height);
        let mut ink = |start: f32, y: Pixels, width: f32, color: u32| {
            fill(
                Bounds {
                    origin: origin + point(px(start), y),
                    size: gpui::size(px(width), px(1.)),
                },
                (color << 8) | (self.opacity * 255.).round() as u32,
            );
        };
        let start = first * self.advance;
        let finish = end * self.advance;
        if strike {
            ink(
                start,
                baseline - self.line.ascent / 3.,
                finish - start,
                self.color,
            );
        }
        if overline {
            ink(
                start,
                (baseline - self.line.ascent).max(px(0.)),
                finish - start,
                self.color,
            );
        }
        let Some(underline) = underline else {
            return;
        };
        let color = special.unwrap_or(self.color);
        let y = (baseline + px(1.)).min(px(height - 2.));
        match underline {
            Underline::Single => ink(start, y, finish - start, color),
            Underline::Double => {
                ink(start, y - px(1.), finish - start, color);
                ink(start, y + px(1.), finish - start, color);
            }
            Underline::Dotted | Underline::Dashed | Underline::Curl => {
                let (period, width) = match underline {
                    Underline::Dotted => (3., 1.),
                    Underline::Dashed => (6., 4.),
                    _ => (2., 2.),
                };
                let mut at = (start / period).floor() * period;
                while at < finish {
                    let left = at.max(start);
                    let right = (at + width).min(finish);
                    if right > left {
                        let shift = if underline == Underline::Curl {
                            (at / period) % 2.
                        } else {
                            0.
                        };
                        ink(left, y + px(shift), right - left, color);
                    }
                    at += period;
                }
            }
        }
    }
}

/// All prepared drawing data for a row.
#[derive(Clone)]
struct PreparedRow {
    /// Background runs as visual start, width and RGBA color.
    backgrounds: Vec<(Pixels, Pixels, u32)>,
    /// Backgrounds of measured labels aligned with their possibly offset text.
    label_backgrounds: Vec<(Pixels, Pixels, u32)>,
    /// Foreground text runs grouped by color and grapheme width.
    runs: Vec<Run>,
    /// Independently positioned text runs painted above the fixed grid.
    label_runs: Vec<Run>,
    /// Whether optional visual centering has already been applied to these shaped labels.
    labels_centered: bool,
}

impl PreparedRow {
    /// Find the run and cluster of a grapheme at `column` that occupies `width` cells.
    fn cluster_at(&self, column: usize, width: usize) -> Option<(&Run, usize)> {
        let run = self.runs.iter().rfind(|run| run.column <= column)?;
        let cluster = (column - run.column) / width;
        (cluster < run.clusters.len()).then_some((run, cluster))
    }
}

/// The grid cell to recolor when the animated cursor head covers it.
#[derive(Clone, Copy, PartialEq)]
pub struct CursorCell {
    /// Row relative to the first retained row in the text panel.
    pub row: usize,
    /// Horizontal start in visual columns relative to the text panel.
    pub column: f32,
    /// Window position of the cell's top-left corner.
    pub origin: Point<Pixels>,
}

/// A cursor cell's shaped glyphs at their current window positions.
#[derive(Clone, PartialEq)]
pub struct CursorText {
    /// Font size used by the underlying prepared row.
    pub(in crate::grid) font_size: Pixels,
    /// Native fonts, glyph IDs and baseline positions for this character.
    pub(in crate::grid) glyphs: Vec<(FontId, GlyphId, Point<Pixels>)>,
}

impl CursorText {
    /// Paint the covered character in RGB `ink` with byte `alpha` in `window`.
    pub fn paint(&self, ink: u32, alpha: u32, window: &mut Window) {
        let color = rgba((ink << 8) | alpha).into();
        for &(font, glyph, origin) in &self.glyphs {
            let _ = window.paint_glyph(origin, font, glyph, self.font_size, color);
        }
    }
}

/// Retained projection; each render pins a copy of the references before prepaint starts.
#[derive(Clone)]
struct PanelData {
    /// Current derived cells.
    frame: Arc<Frame>,
    /// Font/grid metrics.
    metrics: Metrics,
    /// Editor style used when resolving cell roles and shaping the row.
    style: Style,
    /// None marks a changed row whose text must be shaped again.
    cache: Vec<Option<Arc<PreparedRow>>>,
    /// Current text waves, independent of row shaping.
    waves: Vec<Wave>,
    /// Pixel translation of workspace-anchored clips; content follows its element bounds.
    layout_translation: Point<Pixels>,
    /// Revision of retained content and geometry used by dialog backdrop snapshots.
    backdrop_revision: u64,
}

/// Independent cached GPUI view for chrome, file manager or editing area.
pub struct Panel {
    /// Retained character cells and text layouts.
    data: Rc<RefCell<PanelData>>,
    /// One acknowledged visual resource; business state remains in the owning window.
    publication: publication::Publication,
    selection: selection::SelectionMotion,
    controls: controls::ControlMotion,
}

mod controls;
mod publication;
mod selection;

impl Panel {
    /// Keep a paint-only snapshot for an exit, never the view's events or publication callbacks.
    pub(in crate::grid) fn picture(
        &self,
        bounds: Bounds<Pixels>,
        clip: Option<Bounds<Pixels>>,
    ) -> Rc<dyn Fn() -> gpui::AnyElement> {
        let snapshot = Rc::new(RefCell::new(self.data.borrow().clone()));
        Rc::new(move || {
            let data = snapshot.clone();
            canvas(
                |_, _, _| (),
                move |area, _, window, cx| {
                    let mut data = data.borrow_mut();
                    data.prepare(window, cx);
                    let mask = clip.map(|clip| ContentMask {
                        bounds: Bounds::new(clip.origin + (area.origin - bounds.origin), clip.size),
                    });
                    window.with_content_mask(mask, |window| data.paint(area, window, cx, &[]));
                },
            )
            .absolute()
            .left(bounds.left())
            .top(bounds.top())
            .w(bounds.size.width)
            .h(bounds.size.height)
            .into_any_element()
        })
    }

    /// Find the visible pane around a notification anchor in the current animated layout.
    pub(in crate::grid) fn pane_interior(
        &self,
        bounds: Bounds<Pixels>,
        anchor: Point<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        let data = self.data.borrow();
        data.panes(bounds)
            .rev()
            .find_map(|(grid, inside)| grid.contains(&anchor).then_some(inside))
    }

    pub(in crate::grid) fn fit_popup(
        &self,
        bounds: Bounds<Pixels>,
        clip: Option<Bounds<Pixels>>,
        mask: super::PopupMask,
    ) -> super::PopupMask {
        self.data
            .borrow()
            .panes(bounds)
            .fold(mask, |mask, (grid, inside)| {
                let visible = clip.map_or(grid, |clip| grid.intersect(&clip));
                if visible.is_empty() {
                    mask
                } else {
                    mask.fit_pane(visible, inside)
                }
            })
    }

    /// Match the visible outer border, keeping the allocation unchanged for layout and input.
    pub(crate) fn popup_mask(
        &self,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &App,
    ) -> super::PopupMask {
        let mut data = self.data.borrow_mut();
        let area = data.frame_area();
        if data
            .frame
            .outlines
            .iter()
            .any(|o| o.area == area && !o.title.is_empty())
        {
            let scoped = data.frame.theme_style(style(cx));
            data.set_style(scoped);
            // Resolve the heading before its first paint, including after a DPI or locale change.
            if data.frame.centered_label_ink {
                data.prepare(window, cx);
            } else {
                data.prepare_row(0, window.text_system());
            }
        }
        data.frame
            .popup_mask(bounds, data.metrics, |outline| {
                data.title_ink(outline, window, cx)
            })
            .with_feather(
                cx.try_global::<crate::ui::components::grid_dialog::FeatherSettings>()
                    .copied()
                    .unwrap_or_default()
                    .popup,
            )
    }

    /// Inspect the document identity acknowledged by actual paint, never by preparation alone.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn presented_document(&self) -> Option<super::DocumentBinding> {
        self.publication
            .displayed()
            .and_then(|data| data.frame.document)
    }
    /// Read-only test observation; never requests a frame or a GPU readback.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn presented_terminal(&self) -> Option<((u64, u64), std::time::Instant)> {
        Some((
            self.publication.displayed()?.frame.terminal?,
            self.publication.painted_at()?,
        ))
    }
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn presented_at(&self) -> Option<std::time::Instant> {
        self.publication.painted_at()
    }
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn presented_times(
        &self,
    ) -> Option<(std::time::Instant, std::time::Instant)> {
        self.publication.presented_times()
    }
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn presented_contains(&self, text: &str) -> bool {
        self.publication.displayed().is_some_and(|data| {
            (0..data.frame.rows.len()).any(|row| data.frame.row_text(row).contains(text))
        })
    }
    pub(in crate::grid) fn glyphs(cx: &App) -> &dyn PlatformTextSystem {
        cx.global::<TitleTextSystem>().native.as_ref()
    }

    /// Share `glyphs` with title measurement through `cx`, retaining cached bounds for the same system.
    pub(in crate::grid) fn set_text_system(glyphs: Arc<dyn PlatformTextSystem>, cx: &mut App) {
        if cx
            .try_global::<TitleTextSystem>()
            .is_some_and(|system| Arc::ptr_eq(&system.native, &glyphs))
        {
            return;
        }
        cx.set_global(TitleTextSystem {
            native: glyphs,
            bounds: RefCell::default(),
        });
    }

    /// Inspect the text actually retained for each label on a row in native rendering tests.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn row_labels(&self, row: usize) -> Vec<String> {
        self.data.borrow().frame.labels[row]
            .iter()
            .map(|label| {
                label
                    .text
                    .cells
                    .iter()
                    .map(|cell| cell.text.as_str())
                    .collect()
            })
            .collect()
    }

    /// Inspect the retained name color independently of the semantic file status.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn first_label_ink(&self, row: usize) -> Option<(u32, bool)> {
        let data = self.data.borrow();
        let label = data.frame.labels.get(row)?.first()?;
        let paint = label.text.cells.first()?.paint;
        Some((
            paint.foreground,
            paint.dimmed || label.style == LabelStyle::Dimmed,
        ))
    }

    #[cfg(all(test, windows))]
    pub(in crate::grid) fn row_checkbox(
        &self,
        row: usize,
    ) -> Option<crate::ui::components::grid_checkbox::GridCheckbox> {
        self.data
            .borrow()
            .frame
            .checkboxes
            .iter()
            .find_map(|&(_, y, checkbox)| (y == row).then_some(checkbox))
    }

    /// Observe published text cells before another paint can conceal input-ordering regressions.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn row_text(&self, row: usize) -> String {
        self.data.borrow().frame.row_text(row)
    }

    /// Create an empty panel using shared `metrics`; the root paints the material once.
    pub fn new(metrics: Metrics) -> Self {
        Self {
            data: Rc::new(RefCell::new(PanelData {
                frame: Arc::new(Frame::new(0, 0)),
                metrics,
                style: Style::default(),
                cache: Vec::new(),
                waves: Vec::new(),
                layout_translation: Point::default(),
                backdrop_revision: 0,
            })),
            publication: publication::Publication::default(),
            selection: Default::default(),
            controls: Default::default(),
        }
    }

    /// Test the border title and its adjacent padding within the panel's grid area.
    pub(in crate::grid) fn title_at(
        &self,
        area: Rect,
        position: Point<Pixels>,
        metrics: Metrics,
    ) -> bool {
        let presented = self.publication.displayed();
        let current = self.data.borrow();
        let data = presented.as_deref().unwrap_or(&current);
        let columns = &data.frame.title_columns;
        let title = Rect {
            x: area.x + columns.start,
            y: area.y,
            w: columns.len(),
            h: 1,
        };
        area.w > 0
            && area.h > 0
            && !columns.is_empty()
            && title
                .pixels(metrics)
                .contains(&(position - point(px(0.), data.frame.title_offset(0))))
    }
    /// Set the `frame` and notify through `cx`, reshaping rows whose cells changed.
    pub fn set(&mut self, frame: Frame, cx: &mut Context<Self>) {
        let next_style = frame.theme_style(style(cx));
        let mut data = self.data.borrow_mut();
        let changed = data.set_frame(frame);
        if changed {
            self.selection.accept(&data.frame, cx.reduce_motion());
        }
        if data.set_style(next_style) || changed {
            self.publication.publish(&data);
            cx.notify();
        }
    }

    /// Repaint retained rows if their geometry, font or palette changed.
    pub fn set_appearance(&mut self, metrics: Metrics, cx: &mut Context<Self>) {
        let style = style(cx);
        let mut data = self.data.borrow_mut();
        let style = data.frame.theme_style(style);
        if data.set_appearance(metrics, style) {
            self.publication.publish(&data);
            cx.notify();
        }
    }

    /// Move workspace-anchored clips by `offset` without reshaping or translating glyphs twice.
    pub(in crate::grid) fn set_layout_translation(
        &mut self,
        offset: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let mut data = self.data.borrow_mut();
        if data.set_layout_translation(offset) {
            self.publication.publish(&data);
            cx.notify();
        }
    }

    /// Identify changes to this panel's retained backdrop content for snapshot caching.
    pub(in crate::grid) fn backdrop_revision(&self) -> u64 {
        self.data.borrow().backdrop_revision
    }

    pub(in crate::grid) fn metrics(&self) -> Metrics {
        self.data.borrow().metrics
    }

    /// Inspect the same whole-grapheme boundary used by native glyph painting.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn text_clip(&self, window: &Window) -> Option<Range<Pixels>> {
        self.data.borrow().horizontal_grapheme_clip(window)
    }

    /// Install sampled `waves` without invalidating the prepared rows.
    pub fn set_waves(&mut self, waves: Vec<Wave>, cx: &mut Context<Self>) {
        let mut data = self.data.borrow_mut();
        if data.waves != waves {
            data.waves = waves;
            self.publication.publish(&data);
            cx.notify();
        }
    }

    /// Stamp this panel at `bounds` into `raster` within its viewport `clip`.
    /// `window` supplies the text system and `cx` supplies the current window palette.
    pub(crate) fn stamp_backdrop(
        &self,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        raster: &mut BackdropRaster<'_>,
        window: &Window,
        cx: &App,
    ) {
        let mut data = self.data.borrow_mut();
        let scoped = data.frame.theme_style(style(cx));
        data.set_style(scoped);
        data.prepare(window, cx);
        let metrics = data.metrics;
        let clip = clip.intersect(&bounds);
        if clip.is_empty() {
            return;
        }
        let source_clip = data.horizontal_grapheme_clip(window);
        data.paint_theme_background(bounds, |area, color| {
            raster.fill(area.intersect(&clip), color)
        });
        for (area, color) in data.trailing_tints(bounds, source_clip.as_ref()) {
            raster.fill(area.intersect(&clip), color);
        }
        let clip = text_bounds(clip, source_clip.as_ref());
        // A divider can cross the strip at right angles. Keep just the border
        // cells (including their labels) intact up to the actual popup body.
        for (grid, inside) in data.panes(bounds) {
            let inset = point(px(metrics.cw * 0.5), px(metrics.lh * 0.5));
            let body = Bounds::from_corners(inside.origin + inset, inside.bottom_right() - inset);
            for edge in exposed_regions(clip.intersect(&grid), body) {
                if !edge.is_empty() {
                    raster.protect(edge);
                }
            }
        }
        for outline in &data.frame.outlines {
            let title_ink = data
                .title_ink(outline, window, cx)
                .map(|ink| ink.left()..ink.right());
            if let Some(path) = outline.path(
                bounds.origin,
                metrics,
                title_ink,
                data.outline_pixel_size(outline, bounds),
            ) {
                let color = (data.style.foreground(outline.color) << 8) | 0xff;
                raster.path(&path, clip, color);
            }
        }
        for (row, prepared) in data.cache.iter().enumerate() {
            let Some(prepared) = prepared else { continue };
            let y = bounds.origin.y + px(row as f32 * metrics.lh);
            if y + px(metrics.lh * 2.) < clip.top() || y - px(metrics.lh) > clip.bottom() {
                continue;
            }
            for &(x, width, color) in &prepared.backgrounds {
                let area = data
                    .frame
                    .tint_bounds(point(bounds.origin.x + x, y), width, metrics.lh);
                raster.fill(area.intersect(&clip), color);
            }
            let y = y + data.frame.title_offset(row);
            for &(x, width, color) in &prepared.label_backgrounds {
                let area = data
                    .frame
                    .tint_bounds(point(bounds.origin.x + x, y), width, metrics.lh);
                raster.fill(area.intersect(&clip), color);
            }
            for run in prepared.runs.iter().chain(&prepared.label_runs) {
                let clip =
                    super::clipping::horizontal_clip(bounds, run.clip.as_ref()).intersect(&clip);
                let origin = point(bounds.origin.x + run.x, y);
                let baseline = origin + point(px(0.), run.baseline(metrics.lh));
                run.paint_decorations(origin, metrics.lh, source_clip.as_ref(), |area, color| {
                    raster.fill(area.intersect(&clip), color);
                });
                for shaped in &run.line.runs {
                    for glyph in &shaped.glyphs {
                        let cluster = run.cluster(glyph.index);
                        if !run.cluster_fits(source_clip.as_ref(), baseline.x, cluster) {
                            continue;
                        }
                        raster.glyph(
                            baseline + run.position(glyph, cluster),
                            RenderGlyphParams {
                                font_id: shaped.font_id,
                                glyph_id: glyph.id,
                                font_size: run.line.font_size,
                                subpixel_variant: point(0, 0),
                                scale_factor: 1.,
                                is_emoji: glyph.is_emoji,
                                subpixel_rendering: false,
                                dilation: 0,
                            },
                            (run.color << 8) | (run.opacity * 255.).round() as u32,
                            clip,
                        );
                    }
                }
            }
        }
        for (path, area) in data.frame.hatch_paths(bounds.origin, metrics, clip) {
            raster.path(
                &path,
                area,
                (data.style.foreground(crate::ui::theme::TEXT) << 8) | super::hatch::OPACITY,
            );
        }
        for &chevron in &data.frame.chevrons {
            let area = data.frame.chevron_bounds(chevron, bounds.origin, metrics);
            raster.chevron(
                area,
                clip,
                chevron.points_left,
                data.style.tint(chevron.color),
            );
        }
        let scale = window.scale_factor();
        for guide in &data.frame.guides {
            raster.fill(
                guide.bounds(bounds.origin, metrics, scale).intersect(&clip),
                guide.color(data.style),
            );
        }
        for graph in &data.frame.graphs {
            if let Some(path) = graph.path(bounds.origin, metrics) {
                raster.path(
                    &path,
                    graph.clip(bounds.origin, metrics).intersect(&clip),
                    (data.style.foreground(graph.color) << 8) | 0xff,
                );
            }
        }
        for icon in &data.frame.icons {
            let origin = bounds.origin + point(px(0.), data.frame.title_offset(icon.row));
            raster.icon(
                icon.icon.clone(),
                icon.bounds(origin, metrics, scale),
                icon.clip_bounds(bounds, metrics).intersect(&clip),
            );
        }
        for (path, checkbox) in data.frame.checkbox_paths(bounds.origin, metrics) {
            raster.path(
                &path,
                clip,
                (data.style.foreground(checkbox.ink()) << 8) | checkbox.alpha(),
            );
        }
    }

    /// Measure the rightmost ink of the cell at `x` visual columns in `row`, using `window`
    /// and the same native glyph system as the painter.
    pub fn glyph_width(
        &self,
        row: usize,
        x: f32,
        window: &Window,
        glyphs: &dyn PlatformTextSystem,
    ) -> Option<f32> {
        let mut data = self.data.borrow_mut();
        let units = (x * UNITS_PER_COLUMN as f32).round() as isize;
        let column = data.frame.rows.get(row)?.column_at(units)?;
        data.glyph_width(row, column, window.text_system(), glyphs)
    }

    /// Resolve `cell` from the retained layout and text waves used to paint it in `window`.
    pub fn cursor_text(&self, cell: CursorCell, window: &Window) -> Option<CursorText> {
        let mut data = self.data.borrow_mut();
        let units = (cell.column * UNITS_PER_COLUMN as f32).round() as isize;
        let row = data.frame.rows.get(cell.row)?;
        let column = row.column_at(units)?;
        let text = &row.cells.get(column)?.text;
        if text.trim().is_empty() {
            return None;
        }
        let width = text.width().max(1);
        let metrics = data.metrics;
        let source_clip = data.horizontal_grapheme_clip(window);
        let cell_x = metrics.spacing_px(row.x(column));
        data.prepare_row(cell.row, window.text_system())?;
        let (run, cluster) = data.cache[cell.row].as_ref()?.cluster_at(column, width)?;
        let origin = cell.origin + point(run.x - cell_x, px(0.));
        let center = Vec2::new(
            f32::from(origin.x) + (cluster as f32 + 0.5) * run.advance,
            f32::from(origin.y) + metrics.lh * 0.5,
        );
        let (_, shift) = sample_waves(&data.waves, center);
        if !run.cluster_fits(source_clip.as_ref(), origin.x + shift.x, cluster) {
            return None;
        }
        let baseline = origin + point(px(0.), run.baseline(metrics.lh)) + shift;
        Some(CursorText {
            font_size: run.line.font_size,
            glyphs: run
                .cluster_glyphs(cluster)
                .map(|(font, glyph)| (font, glyph.id, baseline + run.position(glyph, cluster)))
                .collect(),
        })
    }
}

impl PanelData {
    /// Return the retained frame's full grid rectangle, independent of its animated pixel size.
    fn frame_area(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: self.frame.rows.first().map_or(0, |row| row.cells.len()),
            h: self.frame.rows.len(),
        }
    }

    /// Match animated border sizes and offsets used by the paint pass.
    fn panes(
        &self,
        bounds: Bounds<Pixels>,
    ) -> impl DoubleEndedIterator<Item = (Bounds<Pixels>, Bounds<Pixels>)> + '_ {
        let metrics = Metrics {
            origin: bounds.origin,
            ..self.metrics
        };
        self.frame.outlines.iter().map(move |outline| {
            let mut grid = outline.area.pixels(metrics);
            if let Some(size) = self.outline_pixel_size(outline, bounds) {
                grid.size = size;
            }
            (grid, outline.interior(grid, metrics))
        })
    }

    /// Fit only an `outline` covering the full frame to its current element `bounds`.
    fn outline_pixel_size(
        &self,
        outline: &super::outline::Outline,
        bounds: Bounds<Pixels>,
    ) -> Option<Size<Pixels>> {
        (outline.area == self.frame_area()).then_some(bounds.size)
    }

    /// Measure `outline`'s retained title at its own row and shifted column range.
    /// `window` and `cx` supply the same glyph metrics and icon rasters as painting.
    /// Return row-local ink only when every visible title item can be measured.
    fn title_ink(
        &self,
        outline: &super::outline::Outline,
        window: &Window,
        cx: &App,
    ) -> Option<Bounds<Pixels>> {
        if outline.title.is_empty() {
            return None;
        }
        let units = outline.title.start as isize * UNITS_PER_COLUMN as isize + outline.title_shift
            ..outline.title.end as isize * UNITS_PER_COLUMN as isize + outline.title_shift;
        let left = self.metrics.spacing_px(units.start);
        let right = self.metrics.spacing_px(units.end);
        let prepared = self.cache.get(outline.area.y)?.as_ref()?;
        let labels = self.frame.labels.get(outline.area.y)?;
        let mut parts = smallvec::SmallVec::<[Bounds<Pixels>; 3]>::new();
        let mut first_anchor = units.end;
        let mut last_edge = left;
        for label in labels {
            if !units.contains(&(label.x as isize))
                || !label
                    .text
                    .cells
                    .iter()
                    .any(|cell| !cell.text.trim().is_empty())
            {
                continue;
            }
            let text = cx.try_global::<TitleTextSystem>()?;
            let label_left = self.metrics.spacing_px(label.x as isize);
            let label_right = self.metrics.spacing_px((label.x + label.width()) as isize);
            first_anchor = first_anchor.min(label.x as isize);
            last_edge = last_edge.max(label_right);
            let mut label_ink: Option<Bounds<Pixels>> = None;
            for run in &prepared.label_runs {
                if run.x < label_left || run.x >= label_right || run.line.text.trim().is_empty() {
                    continue;
                }
                let mut bounds = text.run_ink(run)?;
                bounds.origin.y += run.baseline(self.metrics.lh);
                label_ink = Some(label_ink.map_or(bounds, |previous| previous.union(&bounds)));
            }
            parts.push(label_ink?);
        }
        for icon in &self.frame.icons {
            let anchor = icon.column as isize * UNITS_PER_COLUMN as isize + icon.offset_x;
            if icon.row != outline.area.y || !units.contains(&anchor) {
                continue;
            }
            let bounds = icon.bounds(point(px(0.), px(0.)), self.metrics, window.scale_factor());
            first_anchor = first_anchor.min(anchor);
            last_edge = last_edge.max(bounds.right());
            let visible =
                cx.try_global::<IconCache>()?
                    .ink_bounds(icon.icon.clone(), bounds, window, cx)?;
            parts.push(visible);
        }
        let union = parts.iter().copied().reduce(|a, b| a.union(&b))?;
        // The integer end may include less than one column of rounding; missing either
        // boundary item must not shrink a multi-tab title to its remaining middle labels.
        (first_anchor == units.start
            && last_edge > right - px(self.metrics.cw)
            && union.left() < right
            && union.right() > left)
            .then_some(union)
    }

    /// Invalidate the prepared rows when their resolved `style` changes.
    fn set_style(&mut self, style: Style) -> bool {
        self.set_appearance(self.metrics, style)
    }

    /// Refresh row layouts and backdrop snapshots when their font, palette or metrics change.
    fn set_appearance(&mut self, metrics: Metrics, style: Style) -> bool {
        if self.metrics == metrics && self.style == style {
            return false;
        }
        let reshape = self.metrics.cw != metrics.cw
            || self.metrics.lh != metrics.lh
            || self.metrics.font_size != metrics.font_size
            || self.style != style;
        self.metrics = metrics;
        self.style = style;
        // Translating the centered workspace changes clipping, not the glyph shapes.
        if reshape {
            self.cache.iter_mut().for_each(|row| *row = None);
        }
        self.backdrop_revision = self.backdrop_revision.saturating_add(1);
        true
    }

    /// Refresh backdrop clips without discarding text layouts when their translation changes.
    fn set_layout_translation(&mut self, offset: Point<Pixels>) -> bool {
        if self.layout_translation == offset {
            return false;
        }
        self.layout_translation = offset;
        self.backdrop_revision = self.backdrop_revision.saturating_add(1);
        true
    }

    /// Replace the derived `frame`, preserving prepared layouts for unchanged visible rows.
    /// Return whether the panel needs repainting.
    fn set_frame(&mut self, frame: Frame) -> bool {
        if *self.frame == frame {
            return false;
        }
        let shift = frame.first_row.abs_diff(self.frame.first_row);
        if shift > 0 && shift < self.cache.len() {
            if frame.first_row > self.frame.first_row {
                self.cache.rotate_left(shift);
            } else {
                self.cache.rotate_right(shift);
            }
        }
        self.cache.resize_with(frame.rows.len(), || None);
        for (i, row) in frame.rows.iter().enumerate() {
            // Rows wrapped by the rotation have no matching content index in the old viewport.
            let unchanged = (frame.first_row + i)
                .checked_sub(self.frame.first_row)
                .is_some_and(|index| {
                    self.frame.rows.get(index) == Some(row)
                        && self.frame.labels.get(index) == Some(&frame.labels[i])
                        && self.frame.centered_label_ink == frame.centered_label_ink
                });
            if !unchanged {
                self.cache[i] = None;
            }
        }
        self.frame = Arc::new(frame);
        self.backdrop_revision = self.backdrop_revision.saturating_add(1);
        true
    }

    /// Shape invalidated rows through `window`; `cx` supplies native ink bounds for label centering.
    fn prepare(&mut self, window: &Window, cx: &App) {
        for row in 0..self.frame.rows.len() {
            self.prepare_row(row, window.text_system());
        }
        if !self.frame.centered_label_ink {
            return;
        }
        let Some(text) = cx.try_global::<TitleTextSystem>() else {
            return;
        };
        for (labels, cached) in self.frame.labels.iter().zip(&mut self.cache) {
            let Some(prepared) = cached.as_mut().filter(|row| !row.labels_centered) else {
                continue;
            };
            let prepared = Arc::make_mut(prepared);
            for label in labels {
                let left = self.metrics.spacing_px(label.x as isize);
                let right = self.metrics.spacing_px((label.x + label.width()) as isize);
                let mut ink: Option<Range<Pixels>> = None;
                let mut measurable = true;
                for run in &prepared.label_runs {
                    if run.x < left || run.x >= right || run.line.text.trim().is_empty() {
                        continue;
                    }
                    let Some(bounds) = text.run_ink(run) else {
                        measurable = false;
                        break;
                    };
                    let baseline = run.baseline(self.metrics.lh);
                    // The native painter adds a one-pixel downward text shadow.
                    let next = baseline + bounds.top()..baseline + bounds.bottom() + px(1.);
                    ink = Some(match ink {
                        Some(previous) => {
                            previous.start.min(next.start)..previous.end.max(next.end)
                        }
                        None => next,
                    });
                }
                if measurable && let Some(ink) = ink {
                    let shift = (px(self.metrics.lh) - ink.start - ink.end) / 2.;
                    for run in &mut prepared.label_runs {
                        if run.x >= left && run.x < right {
                            run.baseline_shift += shift;
                        }
                    }
                }
            }
            prepared.labels_centered = true;
        }
    }

    /// Get the cached layout of `row`, preparing it with `text_system` on first use.
    fn prepare_row(&mut self, row: usize, text_system: &WindowTextSystem) -> Option<&PreparedRow> {
        let positioned = self.frame.rows.get(row)?;
        let cached = self.cache.get_mut(row)?;
        if cached.is_some() {
            return cached.as_deref();
        }
        let mut prepared = PreparedRow {
            backgrounds: Vec::new(),
            label_backgrounds: Vec::new(),
            runs: Vec::new(),
            label_runs: Vec::new(),
            labels_centered: false,
        };
        Self::row_backgrounds(
            positioned,
            0,
            self.metrics,
            self.style,
            &mut prepared.backgrounds,
        );
        Self::shape_runs(
            positioned,
            0,
            self.metrics,
            text_system,
            LabelStyle::Text,
            self.style,
            &mut prepared.runs,
        );
        for label in &self.frame.labels[row] {
            Self::row_backgrounds(
                &label.text,
                label.x as isize,
                self.metrics,
                self.style,
                &mut prepared.label_backgrounds,
            );
            let first_run = prepared.label_runs.len();
            Self::shape_runs(
                &label.text,
                label.x as isize,
                self.metrics,
                text_system,
                label.style,
                self.style,
                &mut prepared.label_runs,
            );
            for run in &mut prepared.label_runs[first_run..] {
                run.clip = label.clip.as_ref().map(|clip| {
                    self.metrics.spacing_px(clip.start as isize)
                        ..self.metrics.spacing_px(clip.end as isize)
                });
            }
        }
        *cached = Some(Arc::new(prepared));
        cached.as_deref()
    }

    /// Merge successive cells of the same background in grid or measured-label coordinates.
    fn row_backgrounds(
        row: &FrameRow,
        origin: isize,
        metrics: Metrics,
        style: Style,
        output: &mut Vec<(Pixels, Pixels, u32)>,
    ) {
        let key = |paint: CellPaint| {
            if paint.attributes.reverse || paint.attributes.standout {
                (paint.foreground, true)
            } else {
                (paint.background, false)
            }
        };
        let cells = &row.cells;
        let mut col = 0;
        while col < cells.len() {
            let start = col;
            let paint = cells[col].paint;
            let bg = key(paint);
            while col < cells.len() && key(cells[col].paint) == bg {
                col += 1;
            }
            let color = paint.colors(style).1;
            if color != 0 {
                let x = metrics.spacing_px(origin + row.x(start));
                let end = metrics.spacing_px(origin + row.x(col));
                output.push((x, end - x, color));
            }
        }
    }

    /// Shape `row` at `origin` spacing units using `metrics` and `text_system`, appending to `runs`.
    /// The label selects its font, opacity or decoration. The theme supplies the colors.
    fn shape_runs(
        row: &FrameRow,
        origin: isize,
        metrics: Metrics,
        text_system: &WindowTextSystem,
        label: LabelStyle,
        style: Style,
        runs: &mut Vec<Run>,
    ) {
        let cells = &row.cells;
        let mut col = 0;
        while col < cells.len() {
            if cells[col].text.is_empty() {
                col += 1;
                continue;
            }
            let start = col;
            let paint = cells[col].paint;
            let dimmed = paint.dimmed;
            let same_ink = |other: CellPaint| {
                paint.foreground == other.foreground
                    && paint.dimmed == other.dimmed
                    && paint.attributes == other.attributes
                    && paint.special == other.special
                    && (!(paint.attributes.reverse || paint.attributes.standout)
                        || paint.background == other.background)
            };
            let opacity = if paint.attributes.conceal {
                0.
            } else if dimmed || paint.attributes.dim || label == LabelStyle::Dimmed {
                0.5
            } else {
                1.
            };
            let width = cells[col].text.width().max(1);
            let units = row.x(col + width) - row.x(col);
            let face = GridFace::for_cell(&cells[col].text);
            let mut text = String::new();
            while col < cells.len()
                && same_ink(cells[col].paint)
                && !cells[col].text.is_empty()
                && cells[col].text.width().max(1) == width
                && row.x(col + width) - row.x(col) == units
                && GridFace::for_cell(&cells[col].text) == face
            {
                text.push_str(&cells[col].text);
                col += width;
            }
            let decoration = Decoration::from_paint(paint, style);
            if opacity == 0.
                || text.trim().is_empty()
                    && !decoration.strike
                    && !decoration.overline
                    && decoration.underline.is_none()
            {
                continue;
            }
            let color = paint.colors(style).0;
            let mut font = match label {
                LabelStyle::Symbol => font(if cfg!(windows) {
                    "Segoe UI Symbol"
                } else {
                    GRID_RULE_FONT_FAMILY
                }),
                _ => face.font(style.font),
            };
            if paint.attributes.bold {
                font.weight = FontWeight::BOLD;
            }
            if paint.attributes.italic {
                font.style = FontStyle::Italic;
            }
            let run = TextRun {
                len: text.len(),
                font,
                color: rgb(color).opacity(opacity).into(),
                underline: (label == LabelStyle::Key).then_some(UnderlineStyle {
                    thickness: px(1.),
                    color: None,
                    wavy: false,
                }),
                ..Default::default()
            };
            let clusters = text
                .grapheme_indices(true)
                .map(|(index, _)| index)
                .collect();
            let shared: gpui::SharedString = text.into();
            let shadow_run = TextRun {
                color: rgba(style.shadow()).opacity(opacity).into(),
                underline: None,
                ..run.clone()
            };
            let advance = metrics.spacing_px(units);
            let raised = label == LabelStyle::Superscript;
            let size = px(metrics.font_size * if raised { 0.78 } else { 1. });
            let shadow = text_system.shape_line(shared.clone(), size, &[shadow_run], Some(advance));
            let line = text_system.shape_line(shared, size, &[run], Some(advance));
            let mut run = Run {
                column: start,
                x: metrics.spacing_px(origin + row.x(start)),
                line,
                shadow,
                advance: f32::from(advance),
                clusters,
                shifts: Vec::new(),
                color,
                opacity,
                decoration,
                baseline_shift: px(if raised { -metrics.lh * 0.19 } else { 0. }),
                clip: None,
            };
            if units != (width * UNITS_PER_COLUMN) as isize {
                // Native shaping can leave small advance differences. Move each whole cluster
                // to its measured start and keep relative offsets of marks within the cluster.
                let mut shifts = vec![None; run.clusters.len()];
                for glyph in run.line.runs.iter().flat_map(|shaped| &shaped.glyphs) {
                    let cluster = run.cluster(glyph.index);
                    shifts[cluster].get_or_insert(advance * cluster as f32 - glyph.position.x);
                }
                run.shifts = shifts.into_iter().map(Option::unwrap_or_default).collect();
            }
            runs.push(run);
        }
    }

    /// Return the ink extent from the start of wide cell `(row, column)` in logical pixels.
    /// `text_system` supplies the painted layout and `glyphs` supplies its native bounds.
    fn glyph_width(
        &mut self,
        row: usize,
        column: usize,
        text_system: &WindowTextSystem,
        glyphs: &dyn PlatformTextSystem,
    ) -> Option<f32> {
        let text = &self.frame.rows.get(row)?.cells.get(column)?.text;
        let columns = text.width();
        if columns < 2 || text.trim().is_empty() {
            return None;
        }
        let layout = self.prepare_row(row, text_system)?;
        let (run, cluster) = layout.cluster_at(column, columns)?;
        let mut right = f32::NEG_INFINITY;
        for (font, glyph) in run.cluster_glyphs(cluster) {
            if glyph.is_emoji {
                return None;
            }
            let bounds = glyphs.typographic_bounds(font, glyph.id).ok()?;
            if bounds.size.width > 0. {
                let scale = f32::from(run.line.font_size) / text_system.units_per_em(font) as f32;
                right = right.max(
                    f32::from(run.position(glyph, cluster).x)
                        + (bounds.origin.x + bounds.size.width) * scale,
                );
            }
        }
        let width = right - cluster as f32 * run.advance;
        (width.is_finite() && width > 0.).then_some(width)
    }

    /// Place the grid `interior` inside `bounds`, retaining an outer chrome's four fixed insets.
    fn background_interior(&self, interior: Rect, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let mut interior = interior.pixels(Metrics {
            origin: bounds.origin,
            ..self.metrics
        });
        let frame_area = self.frame_area();
        if self
            .frame
            .outlines
            .iter()
            .any(|outline| outline.area == frame_area)
        {
            let retained = frame_area.pixels(self.metrics).size;
            interior.size.width =
                (interior.size.width + bounds.size.width - retained.width).max(px(0.));
            interior.size.height =
                (interior.size.height + bounds.size.height - retained.height).max(px(0.));
        }
        interior
    }

    /// Fill the scoped background in `bounds`, leaving child panels to draw their own material.
    /// `fill` receives the nonoverlapping rectangles and the resolved RGBA color.
    fn paint_theme_background(
        &self,
        bounds: Bounds<Pixels>,
        mut fill: impl FnMut(Bounds<Pixels>, u32),
    ) {
        let Some(color) = self.style.component_background() else {
            return;
        };
        match self.frame.theme_background {
            ThemeBackground::Hidden => {}
            ThemeBackground::Full => fill(bounds, color),
            ThemeBackground::Excluding(interior) => {
                let interior = self.background_interior(interior, bounds);
                for area in exposed_regions(bounds, interior) {
                    if !area.is_empty() {
                        fill(area, color);
                    }
                }
            }
        }
    }

    /// Translate the workspace source clip with its pane, then device-snap it in `window`.
    fn horizontal_grapheme_clip(&self, window: &Window) -> Option<Range<Pixels>> {
        let columns = self.frame.whole_grapheme_columns.as_ref()?;
        let snap = |column| {
            window
                .pixel_snap_point(self.metrics.at(column as f32, 0.) + self.layout_translation)
                .x
        };
        Some(snap(columns.start).max(px(0.))..snap(columns.end).min(window.viewport_size().width))
    }

    /// Position each tint at the right edge of `source_clip` and follow its row in `bounds`.
    fn trailing_tints(
        &self,
        bounds: Bounds<Pixels>,
        source_clip: Option<&Range<Pixels>>,
    ) -> impl Iterator<Item = (Bounds<Pixels>, u32)> + '_ {
        let start = source_clip.map(|clip| clip.end);
        self.frame
            .trailing_row_tints
            .iter()
            .filter_map(move |&(row, color)| {
                let y = bounds.top() + px(row as f32 * self.metrics.lh);
                let area = self.frame.tint_bounds(
                    point(start?, y),
                    px(self.metrics.cw * 0.5),
                    self.metrics.lh,
                );
                Some((area, self.style.tint(color)))
            })
    }

    /// Paint rows at `bounds` in `window` using `cx`.
    fn paint(
        &self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
        selection: &[(usize, f32)],
    ) {
        let source_clip = self.horizontal_grapheme_clip(window);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.paint_theme_background(bounds, |area, color| {
                window.paint_quad(fill(area, rgba(color)));
            });
            for (area, color) in self.trailing_tints(bounds, source_clip.as_ref()) {
                window.paint_quad(fill(area, rgba(color)));
            }
        });
        let clip = text_bounds(bounds, source_clip.as_ref());
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            for outline in &self.frame.outlines {
                let title_ink = self
                    .title_ink(outline, window, cx)
                    .map(|ink| ink.left()..ink.right());
                if let Some(path) = outline.path(
                    bounds.origin,
                    self.metrics,
                    title_ink,
                    self.outline_pixel_size(outline, bounds),
                ) {
                    window.paint_path(
                        path.to_gpui(Default::default()),
                        rgb(self.style.foreground(outline.color)),
                    );
                }
            }
            // Paint both ends before any glyphs, regardless of the direction of selection.
            let selection_color = self.style.tint(crate::ui::theme::SELECTION);
            if !selection.is_empty() {
                for row in self.cache.iter().flatten() {
                    for &(x, width, color) in &row.backgrounds {
                        if color != selection_color {
                            continue;
                        }
                        for &(index, opacity) in selection {
                            let alpha = ((color & 0xff) as f32 * opacity).round() as u32;
                            let top = bounds.origin.y + px(index as f32 * self.metrics.lh);
                            window.paint_quad(fill(
                                self.frame.tint_bounds(
                                    point(bounds.origin.x + x, top),
                                    width,
                                    self.metrics.lh,
                                ),
                                rgba((color & !0xff) | alpha),
                            ));
                        }
                    }
                }
            }
            for (i, row) in self.cache.iter().enumerate() {
                let Some(row) = row else { continue };
                let y = bounds.origin.y + px(i as f32 * self.metrics.lh);
                for &(x, width, color) in &row.backgrounds {
                    if !selection.is_empty() && color == selection_color {
                        continue;
                    }
                    window.paint_quad(fill(
                        self.frame.tint_bounds(
                            point(bounds.origin.x + x, y),
                            width,
                            self.metrics.lh,
                        ),
                        rgba(color),
                    ));
                }
                let y = y + self.frame.title_offset(i);
                for &(x, width, color) in &row.label_backgrounds {
                    window.paint_quad(fill(
                        self.frame.tint_bounds(
                            point(bounds.origin.x + x, y),
                            width,
                            self.metrics.lh,
                        ),
                        rgba(color),
                    ));
                }
                for run in row.runs.iter().chain(&row.label_runs) {
                    let mut paint_run = |window: &mut Window| {
                        let origin = point(bounds.origin.x + run.x, y);
                        run.paint_decorations(
                            origin,
                            self.metrics.lh,
                            source_clip.as_ref(),
                            |area, color| {
                                window.paint_quad(fill(area, rgba(color)));
                            },
                        );
                        let waves_here = self.waves.iter().any(|wave| {
                            (f32::from(y) + self.metrics.lh * 0.5 - wave.center.y).abs()
                                <= wave.front() + 7.
                        });
                        let run_fits = graphemes_fit(
                            source_clip.as_ref(),
                            origin.x,
                            run.clusters.len() as f32 * run.advance,
                        );
                        if waves_here || !run.shifts.is_empty() || !run_fits {
                            let waves = if waves_here {
                                self.waves.as_slice()
                            } else {
                                &[]
                            };
                            paint_glyph_run(
                                run,
                                origin,
                                self.metrics.lh,
                                waves,
                                self.style,
                                source_clip.as_ref(),
                                window,
                            );
                            return;
                        }
                        let origin = origin + point(px(0.), run.baseline_shift);
                        let _ = run.shadow.paint(
                            origin + point(px(0.), px(1.)),
                            px(self.metrics.lh),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                        let _ = run.line.paint(
                            origin,
                            px(self.metrics.lh),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    };
                    if run.clip.is_some() {
                        let bounds = super::clipping::horizontal_clip(bounds, run.clip.as_ref());
                        window.with_content_mask(Some(ContentMask { bounds }), paint_run);
                    } else {
                        paint_run(window);
                    }
                }
            }
            for (path, area) in self.frame.hatch_paths(bounds.origin, self.metrics, clip) {
                window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                    window.paint_path(
                        path.to_gpui(Default::default()),
                        rgba(
                            (self.style.foreground(crate::ui::theme::TEXT) << 8)
                                | super::hatch::OPACITY,
                        ),
                    );
                });
            }
            for &chevron in &self.frame.chevrons {
                let area = self
                    .frame
                    .chevron_bounds(chevron, bounds.origin, self.metrics);
                let (base, tip) = if chevron.points_left {
                    (area.right(), area.left())
                } else {
                    (area.left(), area.right())
                };
                let mut path = PathBuilder::fill();
                path.move_to(point(base, area.top()));
                path.line_to(point(tip, area.center().y));
                path.line_to(point(base, area.bottom()));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgba(self.style.tint(chevron.color)));
                }
            }
            let scale = window.scale_factor();
            for guide in &self.frame.guides {
                window.paint_quad(fill(
                    guide.bounds(bounds.origin, self.metrics, scale),
                    rgba(guide.color(self.style)),
                ));
            }
            for graph in &self.frame.graphs {
                if let Some(path) = graph.path(bounds.origin, self.metrics) {
                    let graph_clip = graph.clip(bounds.origin, self.metrics).intersect(&clip);
                    window.with_content_mask(Some(ContentMask { bounds: graph_clip }), |window| {
                        window.paint_path(
                            path.to_gpui(Default::default()),
                            rgb(self.style.foreground(graph.color)),
                        );
                    });
                }
            }
            for icon in &self.frame.icons {
                let origin = bounds.origin + point(px(0.), self.frame.title_offset(icon.row));
                let paint_icon = |window: &mut Window| {
                    cx.global::<IconCache>().paint(
                        icon.icon.clone(),
                        icon.bounds(origin, self.metrics, scale),
                        window,
                        cx,
                    );
                };
                if icon.clip.is_some() {
                    window.with_content_mask(
                        Some(ContentMask {
                            bounds: icon.clip_bounds(bounds, self.metrics),
                        }),
                        paint_icon,
                    );
                } else {
                    paint_icon(window);
                }
            }
            for (path, checkbox) in self.frame.checkbox_paths(bounds.origin, self.metrics) {
                window.paint_path(
                    path.to_gpui(Default::default()),
                    rgba((self.style.foreground(checkbox.ink()) << 8) | checkbox.alpha()),
                );
            }
        });
    }
}

/// Restrict ordinary row content to the text viewport, keeping any trailing tint separate.
fn text_bounds(bounds: Bounds<Pixels>, source_clip: Option<&Range<Pixels>>) -> Bounds<Pixels> {
    source_clip.map_or(bounds, |clip| {
        bounds.intersect(&Bounds::from_corners(
            point(clip.start, bounds.top()),
            point(clip.end.max(clip.start), bounds.bottom()),
        ))
    })
}

/// Whether the span of `width` logical pixels at `x` fits inside an optional horizontal `clip`.
fn graphemes_fit(clip: Option<&Range<Pixels>>, x: Pixels, width: f32) -> bool {
    // Fixed-point advances are converted separately from the snapped panel origin.
    let tolerance = px(0.001);
    clip.is_none_or(|clip| x + tolerance >= clip.start && x + px(width) <= clip.end + tolerance)
}

/// Return the accumulated tint and bounded glyph displacement of `waves` at `center`.
pub(in crate::grid) fn sample_waves(waves: &[Wave], center: Vec2) -> (f32, Point<Pixels>) {
    let (light, shift) = waves
        .iter()
        .fold((0., Vec2::default()), |(light, shift), wave| {
            let (value, offset) = wave.sample(center);
            (
                light + value,
                Vec2::new(shift.x + offset.x, shift.y + offset.y),
            )
        });
    (
        light,
        point(px(shift.x.clamp(-12., 12.)), px(shift.y.clamp(-12., 12.))),
    )
}

/// Paint native glyphs of `run` at `origin` in `window` using its row `height` and theme `style`.
/// Apply any active `waves` and keep whole graphemes inside the horizontal source `clip`.
fn paint_glyph_run(
    run: &Run,
    origin: Point<Pixels>,
    height: f32,
    waves: &[Wave],
    style: Style,
    clip: Option<&Range<Pixels>>,
    window: &mut Window,
) {
    let layout = &run.line;
    let baseline = run.baseline(height);
    for shaped in &layout.runs {
        for glyph in &shaped.glyphs {
            let cluster = run.cluster(glyph.index);
            let center = Vec2::new(
                f32::from(origin.x) + (cluster as f32 + 0.5) * run.advance,
                f32::from(origin.y) + height * 0.5,
            );
            let (light, shift) = sample_waves(waves, center);
            if !run.cluster_fits(clip, origin.x + shift.x, cluster) {
                continue;
            }
            let at = origin + run.position(glyph, cluster) + point(px(0.), baseline) + shift;
            if glyph.is_emoji {
                let _ = window.paint_emoji(at, shaped.font_id, glyph.id, layout.font_size);
            } else {
                let color = rgb(run.color).opacity(run.opacity).blend(rgba(
                    (style.foreground(ACCENT) << 8) | (light.clamp(0., 1.) * 205.) as u32,
                ));
                let _ = window.paint_glyph(
                    at + point(px(0.), px(1.)),
                    shaped.font_id,
                    glyph.id,
                    layout.font_size,
                    rgba(style.shadow()).opacity(run.opacity).into(),
                );
                let _ = window.paint_glyph(
                    at,
                    shaped.font_id,
                    glyph.id,
                    layout.font_size,
                    color.into(),
                );
            }
        }
    }
}

impl Render for Panel {
    /// Draw this panel with a single retained canvas and cached row layouts.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selection = self.selection.sample(window, cx);
        let mut data = self.data.borrow_mut();
        let scoped = data.frame.theme_style(style(cx));
        data.set_style(scoped);
        let accepted = self.publication.publish(&data);
        let frame = self.publication.begin_frame();
        drop(data);
        let retained = self.data.clone();
        let controls = self.controls.elements(&accepted, window, cx);
        let content = canvas(
            move |_, window, cx| {
                let mut snapshot = (*accepted).clone();
                {
                    let latest = retained.borrow();
                    if snapshot.backdrop_revision == latest.backdrop_revision {
                        snapshot.cache.clone_from(&latest.cache);
                    }
                }
                snapshot.prepare(window, cx);
                // A later update may already own the cache. Never install old shaping over it.
                let mut latest = retained.borrow_mut();
                if snapshot.backdrop_revision == latest.backdrop_revision {
                    latest.cache.clone_from(&snapshot.cache);
                }
                snapshot
            },
            move |bounds, snapshot, window, cx| {
                snapshot.paint(bounds, window, cx, &selection);
                if let Some(frame) = &frame {
                    frame.finish();
                }
            },
        )
        .size_full();
        if controls.is_empty() {
            content.into_any_element()
        } else {
            use gpui::ParentElement;
            gpui::div()
                .relative()
                .size_full()
                .child(content)
                .children(controls)
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests;
