//! Shared popup bounds and rounded outlines around detail popovers.

use super::{
    BORDER_LABEL_INSET, Frame, Metrics, OutlineStyle, PopupMask, Rect,
    outline::{cell_center_bounds, outline_path},
};
use crate::ui::theme::{MUTED, style};
use gpui::{AnyElement, App, Bounds, IntoElement, Pixels, Styled, Window, canvas, point, px, rgb};
use std::ops::Range;

impl Frame {
    /// Use the same outer outline as Panel::paint. A borderless list covers its full bounds.
    pub(super) fn popup_mask(
        &self,
        grid: Bounds<Pixels>,
        metrics: Metrics,
        measure: impl FnOnce(&super::outline::Outline) -> Option<Bounds<Pixels>>,
    ) -> PopupMask {
        let area = Rect {
            w: self.rows.first().map_or(0, |row| row.cells.len()),
            h: self.rows.len(),
            ..Rect::default()
        };
        let Some(outline) = self.outlines.iter().find(|o| o.area == area) else {
            return PopupMask::new(grid, metrics.cw).align_rows(metrics.origin.y, metrics.lh);
        };
        let line = outline.bounds(grid, metrics);
        let mut mask = outline.style.popup_mask(line, metrics);
        let bounds = mask.bounds;
        let stroke = (line.left() - bounds.left()) * 2.;
        let reserve = |mask: &mut PopupMask,
                       columns: &Range<usize>,
                       shift: Pixels,
                       top: Pixels,
                       bottom: Pixels| {
            if !columns.is_empty() && bottom > top {
                let x = |column| grid.left() + px(column as f32 * metrics.cw) + shift;
                mask.include(Bounds::from_corners(
                    point(x(columns.start) - stroke, top),
                    point(x(columns.end) + stroke, bottom),
                ));
            }
        };
        if let Some(ink) = measure(outline) {
            let origin = grid.origin + point(px(0.), self.title_offset(0));
            mask.include(Bounds::new(origin + ink.origin, ink.size));
        } else {
            let shift = metrics.spacing_px(outline.title_shift);
            reserve(&mut mask, &outline.title, shift, grid.top(), bounds.top());
        }
        for gap in &outline.top {
            reserve(&mut mask, gap, px(0.), grid.top(), bounds.top());
        }
        for gap in &outline.bottom {
            reserve(&mut mask, gap, px(0.), bounds.bottom(), grid.bottom());
        }
        // Menus and command history can place a key hint on the bottom stroke.
        if let Some(labels) = self.labels.last() {
            for label in labels {
                let x = grid.left() + metrics.spacing_px(label.x as isize);
                let end = x + metrics.spacing_px(label.width() as isize);
                if end > x {
                    mask.include(Bounds::from_corners(
                        point(x, bounds.bottom()),
                        point(end, grid.bottom()),
                    ));
                }
            }
        }
        mask.align_rows(metrics.origin.y, metrics.lh)
    }
}

/// Place a dashed outline along `area`'s edge cells using `metrics`.
/// `title` is the visible span in local columns, with a cell of padding added on each side.
pub(in crate::grid) fn dashed_outline_element(
    area: Rect,
    metrics: Metrics,
    title: Range<usize>,
) -> AnyElement {
    let bounds = cell_center_bounds(area.pixels(metrics), metrics);
    let title_gap = (!title.is_empty()).then(|| {
        let column = |local| metrics.at((area.x + local) as f32 - 0.5, 0.).x;
        column(BORDER_LABEL_INSET)..column(title.end + 2)
    });
    canvas(
        |_, _, _| (),
        move |_, _, window, cx| paint_dashed_outline(bounds, title_gap, window, cx),
    )
    .absolute()
    .left_0()
    .top_0()
    .size_full()
    .into_any_element()
}

/// Paint equal-length dashes around rounded `bounds` using the palette from `cx`.
/// `title_gap` optionally interrupts the top edge of the path drawn in `window`.
pub(crate) fn paint_dashed_outline(
    bounds: Bounds<Pixels>,
    title_gap: Option<Range<Pixels>>,
    window: &mut Window,
    cx: &App,
) {
    let gaps = title_gap.as_slice();
    if let Some(path) = outline_path(bounds, OutlineStyle::Dashed, 0., gaps, &[]) {
        window.paint_path(
            path.to_gpui(Default::default()),
            rgb(style(cx).foreground(MUTED)),
        );
    }
}
