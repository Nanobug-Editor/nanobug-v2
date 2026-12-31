//! Keep the full navigation index while materializing native glyphs only around the viewport.
use super::*;
use gpui::SharedString;
use std::sync::Weak;

/// Compact, immutable drawing instructions after the background measurement pass.
pub(super) struct TextPlan {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) last_bottom: Pixels,
    text: SharedString,
    styles: Vec<TextRun>,
    font_size: Pixels,
    line_height: Pixels,
    align: TextAlign,
    links: Vec<(Range<usize>, String)>,
    /// UTF-8 starts of the measured visual rows, including the first row.
    rows: Vec<usize>,
}

impl TextPlan {
    /// Inspect retained paint instructions without forcing offscreen native glyph allocation.
    #[cfg(all(test, windows))]
    pub(super) fn foreground_of(&self, needle: &str) -> Option<Hsla> {
        text_foreground(&self.text, &self.styles, needle)
    }
    /// Release the expensive native glyph arrays after preserving exact wrapping and geometry.
    pub(super) fn from_line(line: TextLine, font_size: Pixels) -> Self {
        let mut rows = vec![0];
        rows.extend(
            line.line
                .wrap_boundaries()
                .iter()
                .map(|boundary| line.line.runs()[boundary.run_ix].glyphs[boundary.glyph_ix].index),
        );
        Self {
            bounds: line.bounds,
            last_bottom: line.last_bottom,
            text: line.line.text,
            styles: line.styles,
            font_size,
            line_height: line.line_height,
            align: line.align,
            links: line.links,
            rows,
        }
    }

    /// Recreate only the visible visual rows, including inside a very long wrapped paragraph.
    fn visible(&self, top: Pixels, bottom: Pixels, system: &WindowTextSystem) -> Option<TextLine> {
        let first = (((top - self.bounds.top()).max(px(0.)) / self.line_height).floor() as usize)
            .min(self.rows.len().saturating_sub(1));
        let end = (((bottom - self.bounds.top()).max(px(0.)) / self.line_height).ceil() as usize)
            .min(self.rows.len())
            .max(first + 1);
        let bytes = self.rows[first]..self.rows.get(end).copied().unwrap_or(self.text.len());
        let text: SharedString = if bytes == (0..self.text.len()) {
            self.text.clone()
        } else {
            self.text[bytes.clone()].to_owned().into()
        };
        let mut at = 0;
        let styles: Vec<_> = self
            .styles
            .iter()
            .filter_map(|style| {
                let start = at;
                at += style.len;
                let len = at.min(bytes.end).saturating_sub(start.max(bytes.start));
                (len > 0).then(|| TextRun {
                    len,
                    ..style.clone()
                })
            })
            .collect();
        let line = system
            .shape_text(
                text,
                self.font_size,
                &styles,
                Some(self.bounds.size.width.max(px(1.))),
                None,
            )
            .ok()?
            .pop()?;
        let y = self.bounds.top() + self.line_height * first as f32;
        let bounds = Bounds::new(
            point(self.bounds.left(), y),
            size(
                self.bounds.size.width,
                self.line_height * (end - first) as f32,
            ),
        );
        let links = self
            .links
            .iter()
            .filter_map(|(range, url)| {
                let start = range.start.max(bytes.start);
                let end = range.end.min(bytes.end);
                (start < end).then(|| ((start - bytes.start)..(end - bytes.start), url.clone()))
            })
            .collect();
        Some(TextLine {
            bounds,
            last_bottom: bounds.bottom(),
            line,
            styles,
            line_height: self.line_height,
            align: self.align,
            links,
        })
    }
}

/// One page plus overscan; fractional scrolling reuses the same immutable native shapes.
#[derive(Default)]
pub(in crate::grid::windows::editor::markdown) struct Viewport {
    source: Weak<PreviewLayout>,
    covered: Option<Range<Pixels>>,
    frame: Option<Arc<PreviewLayout>>,
}

impl Viewport {
    pub(in crate::grid::windows::editor::markdown) fn frame(
        &mut self,
        layout: &Arc<PreviewLayout>,
        offset: Pixels,
        height: Pixels,
        window: &Window,
    ) -> Arc<PreviewLayout> {
        if layout.deferred.is_empty() {
            return layout.clone();
        }
        let same = self
            .source
            .upgrade()
            .is_some_and(|old| Arc::ptr_eq(&old, layout));
        if same
            && self
                .covered
                .as_ref()
                .is_some_and(|range| range.start <= offset && range.end >= offset + height)
            && let Some(frame) = &self.frame
        {
            return frame.clone();
        }
        let top = (offset - height).max(px(0.));
        let bottom = offset + height * 2.;
        // This shaper is page-local, so its cache cannot retain glyphs from past pages.
        let system = WindowTextSystem::new(Arc::clone(window.text_system()));
        let first = layout
            .deferred
            .partition_point(|line| line.last_bottom <= top);
        let mut text: Vec<_> = layout.deferred[first..]
            .iter()
            .take_while(|line| line.bounds.top() < bottom)
            .filter(|line| line.bounds.bottom() > top)
            .filter_map(|line| line.visible(top, bottom, &system))
            .collect();
        text.sort_by_key(|line| line.bounds.top());
        let mut last_bottom = px(0.);
        for line in &mut text {
            last_bottom = last_bottom.max(line.bounds.bottom());
            line.last_bottom = last_bottom;
        }
        let visible = |bounds: &Bounds<Pixels>| bounds.top() < bottom && bounds.bottom() > top;
        let mut frame = PreviewLayout {
            deferred: Vec::new(),
            decorations: layout
                .decorations
                .iter()
                .filter(|item| visible(&item.bounds))
                .cloned()
                .collect(),
            text,
            images: layout
                .images
                .iter()
                .filter(|item| visible(&item.bounds))
                .cloned()
                .collect(),
            image_links: layout
                .image_links
                .iter()
                .filter(|(bounds, _)| visible(bounds))
                .cloned()
                .collect(),
            anchors: Anchors::default(),
            scroll_points: Vec::new(),
            height: layout.height,
            bytes: 0,
        };
        frame.bytes = frame.measure_bytes();
        let frame = Arc::new(frame);
        self.source = Arc::downgrade(layout);
        self.covered = Some(top..bottom);
        self.frame = Some(frame.clone());
        frame
    }
}
