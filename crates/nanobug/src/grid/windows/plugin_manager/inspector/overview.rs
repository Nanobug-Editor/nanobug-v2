//! Read-only plugin documentation uses the same native Markdown as editor popups.
use super::ManagerView;
use crate::grid::{
    render::{Metrics, Rect},
    windows::editor::{MarkdownSnippet, PreviewLayout},
};
use gpui::{AnyElement, App, Bounds, Pixels, Window, px};
use std::{
    cell::{RefCell, RefMut},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct Overview(RefCell<Option<Document>>);

struct Document {
    source: Arc<str>,
    snippet: MarkdownSnippet,
    rows: usize,
}

impl Overview {
    fn document(&self, source: &Arc<str>) -> RefMut<'_, Document> {
        RefMut::map(self.0.borrow_mut(), |cache| {
            if cache
                .as_ref()
                .is_some_and(|doc| !Arc::ptr_eq(&doc.source, source))
            {
                *cache = None;
            }
            cache.get_or_insert_with(|| Document {
                source: source.clone(),
                snippet: MarkdownSnippet::new(source.to_string()),
                rows: 0,
            })
        })
    }

    pub(super) fn rows(&self, source: &Arc<str>) -> usize {
        self.0
            .borrow()
            .as_ref()
            .filter(|doc| Arc::ptr_eq(&doc.source, source))
            .map_or(0, |doc| doc.rows)
    }
}

/// Position the retained shapes inside the pane without changing its background.
pub(in crate::grid) struct OverviewLayer {
    layout: Arc<PreviewLayout>,
    bounds: Bounds<Pixels>,
    offset: Pixels,
}

impl OverviewLayer {
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn foreground_of(&self, needle: &str) -> Option<gpui::Hsla> {
        self.layout.foreground_of(needle)
    }

    pub(in crate::grid) fn stamp(
        &self,
        raster: &mut crate::ui::backdrop::BackdropRaster<'_>,
        cx: &App,
    ) {
        self.layout
            .stamp_backdrop(raster, self.bounds, self.offset, cx);
    }

    pub(in crate::grid) fn element(self) -> AnyElement {
        self.layout.snippet_element(self.bounds, self.offset)
    }
}

impl ManagerView<'_> {
    /// Only schedule syntax for visible documents with a language-tagged code block.
    pub(in crate::grid) fn readme_syntax_source(&self, area: Rect) -> Option<Arc<str>> {
        self.inspector_body(area)?;
        let source = &self.document(self.package()?)?.markdown;
        let doc = self.manager.inspector.overview.document(source);
        doc.snippet.has_language_fences().then(|| source.clone())
    }

    /// Measure before advancing the grid scroll axis and reuse the shaped layout for painting.
    /// Embedded Markdown displays image alternatives without reading files or remote resources.
    pub(in crate::grid) fn layout_overview(
        &self,
        area: Rect,
        metrics: Metrics,
        window: &Window,
        cx: &App,
    ) -> Option<OverviewLayer> {
        let body = self.inspector_body(area)?;
        let source = &self.document(self.package()?)?.markdown;
        let bounds = Rect {
            x: area.x + body.x,
            y: area.y + body.y,
            ..body
        }
        .pixels(metrics);
        let inspector = &self.manager.inspector;
        let mut doc = inspector.overview.document(source);
        let syntax = self
            .readme_syntax
            .filter(|(requested, _)| Arc::ptr_eq(requested, source))
            .map(|(_, syntax)| (syntax, self.mappings));
        let layout = doc
            .snippet
            .layout(bounds.size.width, metrics.font_size, window, cx, syntax);
        let limit = (layout.height() - bounds.size.height).max(px(0.));
        // Page keys move in grid rows. Clamp the last partial row to the exact pixel height.
        doc.rows = body.h + (f32::from(limit) / metrics.lh).ceil() as usize;
        let offset = px(inspector.scroll.y().position() * metrics.lh).min(limit);
        Some(OverviewLayer {
            layout,
            bounds,
            offset,
        })
    }
}
