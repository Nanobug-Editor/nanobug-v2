//! Page-local Markdown presentation and the active document's native preview cache.

use crate::ui::components::grid_view::GridView;

mod code;
mod parser;
mod render;
mod source;
pub(super) use source::BACKGROUND_BYTES;
mod preparation;
mod publication;
mod sync;
pub(in crate::grid) use render::{
    dependencies as markdown_dependencies, invalidate as invalidate_markdown_resource,
    take_error as take_markdown_resource_error,
};

use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

use gpui::{AnyElement, App, Bounds, Pixels, Point, Window, point, px};
use nanobug::{
    animation::scroll::ScrollInput,
    plugins::session::DocumentSyntax,
    vim::{HighlightStyle, InputMappings},
};

use super::EditorWindow;
use crate::{
    grid::render::{Metrics, Rect},
    ui::{
        backdrop::BackdropRaster,
        theme::{Style, style},
    },
};
pub(in crate::grid::windows) use render::PreviewLayout;
pub(super) use source::MarkdownSource;
use sync::ScrollMap;

pub(super) use nanobug::syntax::markdown::{MARKDOWN_OPTIONS, is_markdown};

/// Arrangement of the source and preview inside a Markdown file's editor pane.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub(in crate::grid) enum MarkdownViewMode {
    /// Show the normal source editor.
    Edit,
    /// Use the whole editor body for the rendered document.
    Preview,
    /// Keep the editable source on the left and the rendered document on the right.
    #[default]
    Split,
}

/// Displayed offsets where the current preview-led animation began.
#[derive(Clone, Copy)]
pub(super) struct PreviewScrollOrigin {
    /// Preview position in logical pixels.
    preview: f32,
    /// Editor position in visible rows.
    source: f32,
}

/// The active page's Markdown view as materialized on its selected buffer.
#[derive(Default)]
pub(super) struct MarkdownViewport {
    /// Mode restored when returning to this file on the page.
    pub(super) mode: MarkdownViewMode,
    /// Preview offset in logical pixels, animated by its own input or the source viewport.
    pub(super) scroll: GridView,
    /// Last scroll position at which the bottom of the preview is visible.
    maximum: usize,
    /// Fractional logical pixels carried between continuous wheel events.
    pub(super) wheel: f32,
    /// Source caret at the moment the preview took control of vertical scrolling.
    pub(super) preview_caret: Option<usize>,
    /// Paired starting offsets for the preview's current destination.
    pub(super) preview_scroll_origin: Option<PreviewScrollOrigin>,
    /// Reflow changed the correspondence of the preview's current offset to the source.
    pub(super) source_sync_pending: bool,
}

/// Give the source a usable gutter even in the narrowest split layout.
const MIN_SOURCE_COLUMNS: usize = 8;

/// Identifies shaped preview content, including metrics and foreground styles.
#[derive(Clone, PartialEq)]
struct LayoutKey {
    /// Opening identity and revised source text.
    document: (u64, u64),
    /// Source location used to resolve relative images.
    path: Option<PathBuf>,
    /// Width available for reflow.
    width: Pixels,
    /// Split preview uses the divider column and one Chinese glyph of horizontal inset.
    split: bool,
    /// Preview font size in logical pixels.
    font_size: f32,
    /// Native display scaling for the text shaper.
    scale: f32,
    /// Palette used for the shaped runs.
    style: Style,
    /// Resolved editor foreground also detects live palette file updates.
    foreground: u32,
    /// Last settled remote image state represented by this layout.
    image_revision: u64,
    /// Async lexical completion invalidates colors even when source bytes remain unchanged.
    syntax_generation: u64,
    /// Resolved source-editor styles invalidate preview colors after theme/Ex changes.
    syntax_styles: Arc<[Option<nanobug::vim::HighlightStyle>]>,
}

/// Retain parsed blocks across zoom, appearance and window-width changes.
#[derive(Default)]
pub(in crate::grid) struct MarkdownCache {
    /// Parsed source and the opening/revision that produced it.
    parsed: Option<((u64, u64), Arc<parser::Markdown>)>,
    /// Width-dependent text and background geometry.
    layout: Option<(LayoutKey, Arc<PreviewLayout>)>,
    pending: preparation::Preparation,
    /// Native glyphs for the visible page and a small scroll overscan only.
    viewport: render::Viewport,
    publication: Rc<RefCell<publication::Publication>>,
}

impl MarkdownCache {
    /// Observe preview ink through its retained native drawing in workspace acceptance tests.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn foreground_of(&self, needle: &str) -> Option<gpui::Hsla> {
        self.layout.as_ref()?.1.foreground_of(needle)
    }
    pub(in crate::grid) fn take_error(&self) -> Option<String> {
        self.publication.borrow_mut().take_error()
    }
    /// Release closed/hidden preview resources and invalidate any weak asynchronous recipient.
    pub(in crate::grid) fn clear(&mut self) {
        if self.parsed.is_some() || self.layout.is_some() {
            *self = Self::default();
        }
    }

    #[cfg(all(test, windows))]
    pub(in crate::grid) fn displayed_version(&self) -> Option<(u64, u64)> {
        self.publication.borrow().displayed_version()
    }

    #[cfg(all(test, windows))]
    pub(in crate::grid) fn displayed_bytes(&self) -> Option<usize> {
        self.publication.borrow().displayed_bytes()
    }
}

/// Parsed Markdown for an embedded documentation panel, with its latest native layout.
pub(in crate::grid) struct MarkdownSnippet {
    /// Heading presentation is fixed for the lifetime of this snippet and its cache.
    mode: render::LayoutMode,
    /// Original provider text available for panel sizing.
    text: String,
    /// Parsed document blocks reused when the panel resizes.
    parsed: parser::Markdown,
    /// Most recent layout and the metrics that produced it.
    layout: RefCell<Option<(SnippetLayoutKey, Arc<PreviewLayout>)>>,
}

/// Geometry and palette that affect a documentation panel's layout.
#[derive(PartialEq)]
struct SnippetLayoutKey {
    /// Available body width before wrapping.
    width: Pixels,
    /// Configured editor font size in logical pixels.
    font_size: f32,
    /// Native display scaling used by the text system.
    scale: f32,
    /// Effective editor font and palette.
    style: Style,
    /// Resolved foreground also detects changes from live theme files.
    foreground: u32,
    /// A new fenced-code result or a theme override changes already shaped runs.
    syntax_version: Option<(u64, u64)>,
    syntax_styles: Option<Arc<[Option<HighlightStyle>]>>,
}

impl MarkdownSnippet {
    /// Keep a plain message's line breaks and punctuation literal in the embedded popup layout.
    pub(in crate::grid) fn plain(text: String) -> Self {
        use parser::{AlignedText, Block, Inline, LocatedBlock};
        let mut inlines = Vec::new();
        for (row, line) in text.lines().enumerate() {
            if row > 0 {
                inlines.push(Inline::Break);
            }
            inlines.push(Inline::Text {
                content: line.to_owned(),
                style: Default::default(),
            });
        }
        Self {
            mode: render::LayoutMode::Standard,
            parsed: parser::Markdown {
                blocks: vec![LocatedBlock {
                    block: Block::Paragraph(AlignedText {
                        inlines,
                        alignment: Default::default(),
                    }),
                    source_row: Some(0),
                }],
                source_rows: text.lines().count(),
                image_urls: Vec::new(),
                code_blocks: Default::default(),
            },
            text,
            layout: RefCell::new(None),
        }
    }

    /// Parse the provider's Markdown `text` once and defer shaping until the panel is fitted.
    pub(in crate::grid) fn new(text: String) -> Self {
        Self {
            mode: render::LayoutMode::Standard,
            parsed: parser::parse(&text),
            text,
            layout: RefCell::new(None),
        }
    }

    /// Definitions use body-sized headings in the limited space beside the caret.
    pub(super) fn definition(text: String) -> Self {
        Self {
            mode: render::LayoutMode::Definition,
            ..Self::new(text)
        }
    }

    /// Inspect the original Markdown passed to this panel.
    pub(in crate::grid) fn text(&self) -> &str {
        &self.text
    }

    /// Reuse the parser's normalized fence metadata, including quoted and nested fences.
    pub(in crate::grid::windows) fn has_language_fences(&self) -> bool {
        self.parsed
            .code_blocks
            .values()
            .any(|block| block.language.is_some())
    }

    /// Shape at the available body `width` and editor `font_size` for `window` and `cx`.
    pub(in crate::grid::windows) fn layout(
        &self,
        width: Pixels,
        font_size: f32,
        window: &Window,
        cx: &App,
        syntax: Option<(&Arc<DocumentSyntax>, &InputMappings)>,
    ) -> Arc<PreviewLayout> {
        let theme = style(cx).for_component(crate::ui::theme::ThemeComponent::Editor);
        let key = SnippetLayoutKey {
            width,
            font_size,
            scale: window.scale_factor(),
            style: theme,
            foreground: theme.foreground(crate::ui::theme::TEXT),
            syntax_version: syntax.map(|(doc, _)| doc.version),
            syntax_styles: syntax.map(|(_, mappings)| mappings.syntax_styles()),
        };
        let mut cached = self.layout.borrow_mut();
        if let Some((_, layout)) = cached.as_ref().filter(|(old, _)| *old == key) {
            return layout.clone();
        }
        let layout = Arc::new(PreviewLayout::snippet(
            &self.parsed,
            self.mode,
            width,
            font_size,
            theme,
            window,
            code::CodeSyntax {
                document: syntax.map(|(doc, _)| doc.clone()),
                styles: key.syntax_styles.clone().unwrap_or_default(),
            },
        ));
        *cached = Some((key, layout.clone()));
        layout
    }
}

/// Visible preview positioned in the workspace and ready to paint through an overlay clip.
pub(in crate::grid) struct MarkdownPreview {
    /// Identity actually represented by the layout, which may lag an in-flight edit.
    document: (u64, u64),
    publication: Rc<RefCell<publication::Publication>>,
    /// Displayed viewport before intersecting it with any popup cutouts.
    bounds: Bounds<Pixels>,
    /// Current animated offset in logical pixels.
    offset: Pixels,
    /// Shaped content shared by all clipped pieces of the viewport.
    layout: Arc<PreviewLayout>,
    /// Full navigation geometry remains separate from the bounded paint resource.
    navigation: Arc<PreviewLayout>,
}

impl MarkdownPreview {
    /// Stamp retained preview content into `raster`, using `cx` for the current editor background.
    pub(in crate::grid) fn stamp_backdrop(&self, raster: &mut BackdropRaster<'_>, cx: &App) {
        self.layout
            .stamp_backdrop(raster, self.bounds, self.offset, cx);
    }

    /// Return the displayed viewport in workspace-local logical pixels.
    pub(in crate::grid) fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    /// Move or resize the displayed viewport to `bounds` without reshaping content
    /// or changing its scroll offset; painting and link hit testing share these pixels.
    pub(in crate::grid) fn set_bounds(&mut self, bounds: Bounds<Pixels>) {
        self.bounds = bounds;
    }

    /// Paint the preview inside the optional workspace overlay clip.
    pub(in crate::grid) fn element(&self, clip: Option<Bounds<Pixels>>) -> Option<AnyElement> {
        let clip = clip.map_or(self.bounds, |clip| self.bounds.intersect(&clip));
        if clip.is_empty() {
            return None;
        }
        let frame = self.publication.borrow_mut().frame(self).ok()?;
        Some(self.layout.element(
            self.bounds,
            clip,
            self.offset,
            Some(Box::new(move || {
                if let Some(frame) = &frame {
                    frame.finish();
                }
            })),
        ))
    }

    /// Return a parsed link destination under the workspace pointer `position`.
    pub(in crate::grid) fn link_at(&self, position: Point<Pixels>) -> Option<&str> {
        if !self.bounds.contains(&position) || !self.publication.borrow().is_displayed(self) {
            return None;
        }
        self.layout
            .link_at(position - self.bounds.origin + point(px(0.), self.offset))
    }

    pub(in crate::grid) fn document_version(&self) -> (u64, u64) {
        self.document
    }

    /// Resolve a URL `fragment` to the preview scroll offset in logical pixels.
    pub(in crate::grid) fn anchor_top(&self, fragment: &str) -> Option<usize> {
        self.navigation.anchor_top(fragment)
    }
}

impl EditorWindow {
    /// Accept background Markdown analysis through the same editor source publication path.
    pub(in crate::grid) fn prepare_markdown_source(&mut self, cx: &mut App) -> bool {
        self.buffers[self.active].prepare_markdown_source(cx)
    }

    /// Comparison panes own the full source viewport, even for editable Markdown files.
    pub(in crate::grid) fn markdown_view_mode(&self) -> Option<MarkdownViewMode> {
        if self.vim().is_read_only()
            || !self
                .view_policy()
                .allows(nanobug::view::ViewCapability::Split)
        {
            return None;
        }
        is_markdown(self.vim().doc.path.as_deref()?).then_some(self.buffer().markdown.mode)
    }

    /// Switch a Markdown file's arrangement, ending transient editor input.
    pub(in crate::grid) fn set_markdown_view_mode(&mut self, mode: MarkdownViewMode) -> bool {
        let Some(previous) = self.markdown_view_mode().filter(|&current| current != mode) else {
            return false;
        };
        self.end_window_selection();
        self.cancel_pending();
        self.composition.clear();
        self.stop_drag();
        let buffer = &mut self.buffers[self.active];
        buffer.markdown.mode = mode;
        buffer.markdown.preview_caret = (previous == MarkdownViewMode::Preview
            && mode == MarkdownViewMode::Split)
            .then_some(buffer.vim.doc.cursor);
        buffer.markdown.source_sync_pending = false;
        buffer.markdown.preview_scroll_origin = None;
        true
    }

    /// The editable body inside `area`, shortened when the preview has its own column.
    pub(super) fn source_body(&self, area: Rect) -> Rect {
        let body = Self::body(area);
        let w = match self.markdown_view_mode() {
            Some(MarkdownViewMode::Preview) => 0,
            Some(MarkdownViewMode::Split) if body.w >= 3 => {
                (body.w / 2).max(MIN_SOURCE_COLUMNS).min(body.w - 2)
            }
            _ => body.w,
        };
        Rect {
            w,
            h: if w == 0 { 0 } else { body.h },
            ..body
        }
    }

    /// The rendered column inside `area`, with a one-cell divider in split mode.
    pub(in crate::grid) fn markdown_preview_area(&self, area: Rect) -> Option<Rect> {
        let body = Self::body(area);
        let preview = match self.markdown_view_mode()? {
            MarkdownViewMode::Edit => return None,
            MarkdownViewMode::Preview => body,
            MarkdownViewMode::Split => {
                let start = self.source_body(area).w + 1;
                Rect {
                    x: body.x + start,
                    w: body.w.saturating_sub(start),
                    ..body
                }
            }
        };
        (preview.w > 0 && preview.h > 0).then_some(preview)
    }

    /// Prepare the active file at the visible preview width and clamp its saved offset.
    pub(in crate::grid) fn markdown_preview(
        &mut self,
        cache: &mut MarkdownCache,
        area: Rect,
        metrics: Metrics,
        now: f64,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<MarkdownPreview> {
        let bounds = self.markdown_preview_area(area)?.pixels(metrics);
        let split = self.markdown_view_mode() == Some(MarkdownViewMode::Split);
        let preview_leads = self.source_follows_markdown_preview(area);
        let source = self.text_area(area);
        let buffer = &mut self.buffers[self.active];
        let doc = &buffer.vim.doc;
        let appearance = style(cx);
        let key = LayoutKey {
            document: (doc.opening, doc.revision),
            path: doc.path.clone(),
            width: bounds.size.width,
            split,
            font_size: metrics.font_size,
            scale: window.scale_factor(),
            style: appearance,
            foreground: appearance
                .for_component(crate::ui::theme::ThemeComponent::Editor)
                .foreground(crate::ui::theme::TEXT),
            image_revision: render::image_revision(doc.path.as_deref(), cx),
            syntax_generation: buffer.syntax_generation,
            syntax_styles: self.register.input_mappings().syntax_styles(),
        };
        let reflow = cache.layout.as_ref().is_none_or(|(old, _)| *old != key);
        if reflow {
            if cache
                .parsed
                .as_ref()
                .is_none_or(|(old, _)| *old != key.document)
            {
                cache.parsed = if doc.text.len() >= source::BACKGROUND_BYTES {
                    buffer
                        .markdown_source
                        .preview(key.document)
                        .map(|parsed| (key.document, parsed))
                } else {
                    Some((key.document, Arc::new(parser::parse(&doc.text))))
                };
            }
            if let Some((_, blocks)) = &cache.parsed {
                let syntax = code::CodeSyntax {
                    document: buffer.syntax_layers[0]
                        .as_ref()
                        .filter(|data| {
                            data.version == key.document && Some(&data.path) == doc.path.as_ref()
                        })
                        .cloned(),
                    styles: key.syntax_styles.clone(),
                };
                let prepared = if doc.text.len() >= source::BACKGROUND_BYTES {
                    cache
                        .pending
                        .prepare(key.clone(), blocks.clone(), syntax, window, cx)
                } else {
                    Some(PreviewLayout::new(blocks, &key, syntax, window, cx))
                };
                if let Some(layout) = prepared {
                    cache.layout = Some((key, Arc::new(layout)));
                }
            }
        }
        let (displayed_key, layout) = cache.layout.as_ref()?;
        if displayed_key.document.0 != doc.opening {
            return None;
        }
        let maximum = f32::from(layout.height() - bounds.size.height).ceil() as usize;
        let preview_top = (split && !preview_leads)
            .then(|| {
                ScrollMap::new(
                    layout.scroll_points(),
                    buffer.cached_visual_rows(source.w),
                    source.h,
                    maximum,
                )
                .map(|map| map.preview_top(buffer.scroll.y().position()))
            })
            .flatten();
        let view = &mut buffer.markdown;
        let resized = view.maximum != maximum;
        view.source_sync_pending |= preview_leads && (reflow || resized);
        view.maximum = maximum;
        if let Some(preview_top) = preview_top {
            view.scroll
                .y_mut()
                .follow(preview_top, maximum, buffer.scroll.is_active(), now);
        } else if resized || view.scroll.y().target() > maximum {
            let target = view.scroll.y().target();
            view.scroll.y_mut().request(target, maximum, now);
        }
        let offset = px(view.scroll.y().position());
        let frame = cache
            .viewport
            .frame(layout, offset, bounds.size.height, window);
        Some(MarkdownPreview {
            document: displayed_key.document,
            publication: cache.publication.clone(),
            bounds,
            offset,
            layout: frame,
            navigation: layout.clone(),
        })
    }

    /// Scroll the active preview using logical pixels after its layout has been prepared.
    pub(in crate::grid) fn track_markdown_preview(&mut self, input: ScrollInput, now: f64) {
        if !self
            .view_policy()
            .allows(nanobug::view::ViewCapability::CustomScroll)
        {
            return;
        }
        let buffer = &mut self.buffers[self.active];
        let view = &mut buffer.markdown;
        let target = match input {
            ScrollInput::Wheel(pixels) => view.scroll.y().target().saturating_add_signed(pixels),
            ScrollInput::Position(top)
            | ScrollInput::PositionWithTail(top)
            | ScrollInput::Follow(top) => top,
            ScrollInput::Advance | ScrollInput::Reveal => view.scroll.y().target(),
        };
        let target = target.min(view.maximum);
        if view.mode == MarkdownViewMode::Split && target != view.scroll.y().target() {
            view.preview_caret = Some(buffer.vim.doc.cursor);
            view.preview_scroll_origin = Some(PreviewScrollOrigin {
                preview: view.scroll.y().position(),
                source: buffer.scroll.y().position(),
            });
        }
        view.scroll.y_mut().request(target, view.maximum, now);
    }

    /// Whether the visible split is following direct preview input with an unmoved source caret.
    pub(super) fn source_follows_markdown_preview(&self, area: Rect) -> bool {
        self.markdown_view_mode() == Some(MarkdownViewMode::Split)
            && self.markdown_preview_area(area).is_some()
            && self.buffer().markdown.preview_caret == Some(self.vim().doc.cursor)
    }

    /// Let source text input or navigation reclaim vertical scrolling.
    pub(in crate::grid) fn markdown_source_takes_scroll(&mut self) {
        let view = &mut self.buffers[self.active].markdown;
        view.preview_caret = None;
        view.preview_scroll_origin = None;
        view.source_sync_pending = false;
    }

    /// Advance the preview in the shared frame loop and report any source viewport movement.
    pub(in crate::grid) fn advance_markdown_preview(
        &mut self,
        cache: &MarkdownCache,
        area: Rect,
        now: f64,
    ) -> (bool, f32) {
        let follows = self.source_follows_markdown_preview(area);
        let preview_only = self.markdown_view_mode() == Some(MarkdownViewMode::Preview);
        if !follows && !preview_only || self.markdown_preview_area(area).is_none() {
            return (false, 0.);
        }
        let source = self.text_area(area);
        let buffer = &mut self.buffers[self.active];
        let view = &mut buffer.markdown;
        let preview_before = view.scroll.y().position();
        let moving = view.scroll.y_mut().advance(now);
        if !follows {
            return (false, 0.);
        }
        let Some((key, layout)) = &cache.layout else {
            return (false, 0.);
        };
        let doc = &buffer.vim.doc;
        if key.document != (doc.opening, doc.revision) {
            return (false, 0.);
        }
        let reflow = std::mem::take(&mut view.source_sync_pending);
        let first = buffer.scroll.y().first_cell();
        let before = buffer.scroll.y().position();
        let origin =
            view.preview_scroll_origin
                .filter(|_| !reflow)
                .unwrap_or(PreviewScrollOrigin {
                    preview: preview_before,
                    source: before,
                });
        let (current, target, preview_maximum) = (
            view.scroll.y().position(),
            view.scroll.y().target() as f32,
            view.maximum,
        );
        let Some(map) = ScrollMap::new(
            layout.scroll_points(),
            buffer.cached_visual_rows(source.w),
            source.h,
            preview_maximum,
        ) else {
            return (false, 0.);
        };
        let (position, maximum) = map.follow_preview(origin, current, target);
        buffer.markdown.preview_scroll_origin = moving.then_some(origin);
        buffer.scroll.y_mut().follow(position, maximum, moving, now);
        (
            first != buffer.scroll.y().first_cell(),
            buffer.scroll.y().position() - before,
        )
    }

    #[cfg(all(test, windows))]
    /// Read the preview offset after the latest scroll frame in native regression tests.
    pub(in crate::grid) fn markdown_preview_scroll_position(&self) -> Option<f32> {
        match self.markdown_view_mode()? {
            MarkdownViewMode::Split | MarkdownViewMode::Preview => {
                Some(self.buffer().markdown.scroll.y().position())
            }
            MarkdownViewMode::Edit => None,
        }
    }

    /// Track wheel delta over the preview separately from the source editor.
    pub(in crate::grid) fn markdown_wheel_pixels(&mut self, delta: f32) -> isize {
        let wheel = &mut self.buffers[self.active].markdown.wheel;
        *wheel += delta;
        let pixels = wheel.trunc() as isize;
        *wheel -= pixels as f32;
        pixels
    }

    /// Whether the visible preview needs additional animation frames.
    pub(in crate::grid) fn markdown_scroll_active(&self, area: Rect) -> bool {
        let view = &self.buffer().markdown;
        self.markdown_preview_area(area).is_some()
            && (self.markdown_view_mode() == Some(MarkdownViewMode::Preview)
                || self.source_follows_markdown_preview(area))
            && (view.scroll.is_active() || view.source_sync_pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug::document::Document;

    /// Keep source geometry and Markdown mode independent across Tabpages sharing a buffer.
    #[test]
    fn markdown_layout_belongs_to_the_page_view() {
        let area = Rect {
            x: 4,
            y: 3,
            w: 50,
            h: 20,
        };
        let mut doc = Document::new("# Title");
        doc.path = Some("README.MD".into());
        let read_only = EditorWindow::read_only(doc.saved_version());
        let full_source = read_only.text_area(area);
        assert!(read_only.markdown_preview_area(area).is_none());
        let mut editor = EditorWindow::new(doc);
        assert_eq!(editor.markdown_view_mode(), Some(MarkdownViewMode::Split));
        let source = editor.text_area(area);
        let preview = editor.markdown_preview_area(area).unwrap();
        assert_eq!((source.y, source.h), (preview.y, preview.h));
        assert_eq!(source.x + source.w + 2, preview.x);
        assert_eq!(preview.x + preview.w, area.x + area.w - 1);
        let narrow = Rect { w: 12, ..area };
        assert_eq!(editor.text_area(narrow).w, 2);
        assert!(editor.set_markdown_view_mode(MarkdownViewMode::Edit));
        let other = EditorWindow::new(editor.vim().doc.fork());
        assert_eq!(other.markdown_view_mode(), Some(MarkdownViewMode::Split));
        assert_eq!(editor.markdown_view_mode(), Some(MarkdownViewMode::Edit));
        assert!(editor.text_area(area) == full_source);
        assert!(editor.set_markdown_view_mode(MarkdownViewMode::Preview));
        assert_eq!(editor.text_area(area).h, 0);
        assert!(editor.markdown_preview_area(area) == Some(EditorWindow::body(area)));
        assert_eq!(other.markdown_view_mode(), Some(MarkdownViewMode::Split));
        assert_eq!(other.vim().doc.text, "# Title");
    }
}
