//! Preserve full glyph and icon geometry while exposing only a horizontal slice.

use super::*;

impl Frame {
    /// Draw `text` in `color` at signed text-unit `origin` on row `y`, masked to `clip`.
    /// `spacing` retains grapheme boundaries; the mask may cut through a glyph without reshaping it.
    pub(in crate::grid) fn clipped_label(
        &mut self,
        y: usize,
        origin: isize,
        clip: Range<usize>,
        text: &str,
        color: u32,
        spacing: &TextSpacing,
    ) {
        self.clipped_painted_label(
            y,
            origin,
            clip,
            text,
            CellPaint::new(color, 0, false),
            spacing,
        );
    }

    pub(in crate::grid) fn clipped_painted_label(
        &mut self,
        y: usize,
        origin: isize,
        clip: Range<usize>,
        text: &str,
        paint: CellPaint,
        spacing: &TextSpacing,
    ) {
        let Some(row) = self.rows.get(y) else { return };
        let clip = clip.start..clip.end.min(row.cells.len() * UNITS_PER_COLUMN);
        if clip.is_empty() {
            return;
        }
        let mut text_row = FrameRow {
            cells: Vec::new(),
            positions: Vec::new(),
        };
        let mut column = 0;
        for cell in spacing.cells(text.split(['\r', '\n']).next().unwrap_or_default()) {
            if origin + cell.start as isize >= clip.end as isize {
                break;
            }
            if origin + cell.end as isize <= clip.start as isize {
                continue;
            }
            column = text_row.place(column, cell, 0, paint);
        }
        if column == 0 {
            return;
        }
        for position in &mut text_row.positions {
            *position += origin - clip.start as isize;
        }
        text_row.omit_grid_positions();
        self.labels[y].push(Label {
            x: clip.start,
            text: text_row,
            style: LabelStyle::Text,
            clip: Some(clip),
        });
    }

    /// Place `icon` at signed text-unit `origin` on `row`, showing only its intersection with `clip`.
    pub(in crate::grid) fn clipped_icon(
        &mut self,
        row: usize,
        origin: isize,
        clip: Range<usize>,
        icon: Icon,
    ) {
        if clip.is_empty() {
            return;
        }
        let column = clip.start / UNITS_PER_COLUMN;
        self.icons.push(RowIcon {
            column,
            offset_x: origin - (column * UNITS_PER_COLUMN) as isize,
            row,
            icon,
            placement: IconPlacement::Default,
            clip: Some(clip),
        });
    }
}

/// Intersect `bounds` with a panel-relative horizontal `clip` in logical pixels.
pub(super) fn horizontal_clip(
    bounds: Bounds<Pixels>,
    clip: Option<&Range<Pixels>>,
) -> Bounds<Pixels> {
    clip.map_or(bounds, |clip| {
        bounds.intersect(&Bounds::from_corners(
            point(bounds.left() + clip.start, bounds.top()),
            point(bounds.left() + clip.end, bounds.bottom()),
        ))
    })
}

impl RowIcon {
    /// Convert the retained text-unit mask into a viewport intersection using `metrics`.
    pub(super) fn clip_bounds(&self, bounds: Bounds<Pixels>, metrics: Metrics) -> Bounds<Pixels> {
        let clip = self.clip.as_ref().map(|clip| {
            metrics.spacing_px(clip.start as isize)..metrics.spacing_px(clip.end as isize)
        });
        horizontal_clip(bounds, clip.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{FontId, NoopTextSystem};
    use std::sync::Arc;

    /// Keep suffixes, prefixes and partial edge glyphs at their original positions under one mask.
    #[test]
    fn clipped_labels_keep_edge_glyphs_and_share_the_icon_mask() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let u = UNITS_PER_COLUMN;
        let mut frame = Frame::new(32, 3);
        let clip = 4 * u + u / 2..9 * u;
        frame.clipped_label(0, 2 * u as isize, clip.clone(), "abcdefghi", TEXT, &spacing);
        let label = &frame.labels[0][0];
        let text: String = label
            .text
            .cells
            .iter()
            .map(|cell| cell.text.as_str())
            .collect();
        assert_eq!(text, "cdefg");
        assert_eq!(label.text.x(0), -(u as isize / 2));
        assert_eq!(label.clip, Some(clip.clone()));
        let icon =
            crate::ui::file_icons::EntryIcon::for_path(std::path::Path::new("a.rs"), false, false);
        frame.clipped_icon(0, 4 * u as isize, clip.clone(), icon.image());
        let metrics = Metrics {
            cw: 10.,
            lh: 20.,
            font_size: 16.,
            origin: point(px(0.), px(0.)),
        };
        let bounds = Bounds::new(point(px(100.), px(40.)), size(px(320.), px(60.)));
        let mask = frame.icons[0].clip_bounds(bounds, metrics);
        assert_eq!(mask.left(), px(145.));
        assert_eq!(mask.right(), px(190.));
        // Unicode clusters remain intact even when only part of their ink is visible.
        frame.clipped_label(1, 0, u / 2..2 * u, "e\u{301}文x", TEXT, &spacing);
        let label = &frame.labels[1][0];
        let text: String = label
            .text
            .cells
            .iter()
            .map(|cell| cell.text.as_str())
            .collect();
        assert_eq!(text, "e\u{301}文");
    }
}
