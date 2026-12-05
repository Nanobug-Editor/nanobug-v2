//! Paint native pixels with the same clipping contract as editor text and Markdown.

use crate::ui::backdrop::BackdropRaster;
use crate::ui::theme::{Style, TEXT, ThemeComponent, style};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Corners, Div, IntoElement, ParentElement,
    Pixels, RenderGlyphParams, RenderImage, Styled, StyledText, TextAlign, TextLayout, Window,
    canvas, div, point, px, rgb, size,
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Mutex},
};

/// Retained image geometry for one frame, reusable across popup clipping strips.
#[derive(Clone)]
pub(in crate::grid) struct ImageScene {
    /// Visible image region, excluding editor borders and controls.
    bounds: Bounds<Pixels>,
    /// Decoded pixels and their unclipped destination rectangle with animation frame index.
    image: Option<(Arc<RenderImage>, Bounds<Pixels>, usize)>,
    /// Loading, disabled-provider or decode-error text.
    message: Option<String>,
    /// Native placeholder layout measured only when a modal needs its background pixels.
    message_layout: Option<MessageLayout>,
    /// Failure feedback shared with the owner to stop retrying an unsuccessful GPU upload.
    upload_error: Option<Arc<Mutex<Option<String>>>>,
    publication: Option<Arc<Mutex<super::publication::Publication>>>,
}

/// Native placeholder glyphs with the same theme and alignment as its normal text element.
#[derive(Clone)]
struct MessageLayout {
    /// Original GPUI glyphs, wrapping, line height, and centered bounds.
    text: TextLayout,
    /// Straight-alpha RGBA foreground from the editor component.
    color: u32,
    /// Inherited alignment inside each native text line.
    align: TextAlign,
}

impl ImageScene {
    pub(super) fn bind(&mut self, publication: Arc<Mutex<super::publication::Publication>>) { self.publication = Some(publication); }
    pub(super) fn bounds(&self) -> Bounds<Pixels> { self.bounds }
    pub(super) fn texture(&self) -> Option<Arc<RenderImage>> { self.image.as_ref().map(|(image, _, _)| image.clone()) }
    /// Build a placeholder with `message` centered inside `bounds`.
    pub(super) fn message(bounds: Bounds<Pixels>, message: String) -> Self {
        Self {
            bounds,
            image: None,
            message: Some(message),
            message_layout: None,
            upload_error: None,
            publication: None,
        }
    }

    /// Position `image` with source `dimensions`, zoom `scale`, signed center `pan`, and animation `frame`.
    pub(super) fn ready(
        bounds: Bounds<Pixels>,
        image: Arc<RenderImage>,
        dimensions: [u32; 2],
        scale: f32,
        pan: [f32; 2],
        frame: usize,
        upload_error: Arc<Mutex<Option<String>>>,
    ) -> Self {
        let dimensions = size(
            px(dimensions[0] as f32 * scale),
            px(dimensions[1] as f32 * scale),
        );
        let origin = bounds.origin
            + point(
                (bounds.size.width - dimensions.width) / 2. + px(pan[0]),
                (bounds.size.height - dimensions.height) / 2. + px(pan[1]),
            );
        Self {
            bounds,
            image: Some((image, Bounds::new(origin, dimensions), frame)),
            message: None,
            message_layout: None,
            upload_error: Some(upload_error),
            publication: None,
        }
    }

    /// Move this scene to animated pane `bounds`, preserving its local image offset.
    pub(in crate::grid) fn set_bounds(&mut self, bounds: Bounds<Pixels>) {
        if let Some((_, image, _)) = &mut self.image {
            image.origin += bounds.origin - self.bounds.origin
                + point(
                    (bounds.size.width - self.bounds.size.width) / 2.,
                    (bounds.size.height - self.bounds.size.height) / 2.,
                );
        }
        self.bounds = bounds;
        self.message_layout = None;
    }

    /// Measure the existing placeholder in `window` and `cx` before producing a modal backdrop.
    /// Its native text element supplies the actual font, wrapping, padding, and line height.
    pub(in crate::grid) fn prepare_backdrop(&mut self, window: &mut Window, cx: &mut App) {
        let Some(message) = &self.message else { return };
        let text = StyledText::new(message.clone());
        let layout = text.layout().clone();
        let theme = style(cx).for_component(ThemeComponent::Editor);
        let align = window.text_style().text_align;
        let mut element = div()
            .w(self.bounds.size.width)
            .h(self.bounds.size.height)
            .flex()
            .items_center()
            .justify_center()
            .child(message_element(text, theme))
            .into_any_element();
        element.prepaint_as_root(
            self.bounds.origin,
            self.bounds.size.map(AvailableSpace::Definite),
            window,
            cx,
        );
        self.message_layout = Some(MessageLayout {
            text: layout,
            color: (theme.foreground(TEXT) << 8) | 0xff,
            align,
        });
    }

    /// Identify the retained pixels, animation frame, geometry, and placeholder for backdrop caching.
    pub(in crate::grid) fn backdrop_revision(&self) -> u64 {
        let mut hash = DefaultHasher::new();
        self.message.hash(&mut hash);
        if let Some(message) = &self.message_layout {
            message.color.hash(&mut hash);
            match message.align {
                TextAlign::Left => 0_u8,
                TextAlign::Center => 1,
                TextAlign::Right => 2,
            }
            .hash(&mut hash);
            message.text.line_height().hash(&mut hash);
            for line in message.text.line_layouts() {
                line.font_size().hash(&mut hash);
                for run in line.runs() {
                    run.font_id.hash(&mut hash);
                }
            }
        }
        self.upload_failed().hash(&mut hash);
        let mut bounds = vec![self.bounds];
        if let Some((image, destination, frame)) = &self.image {
            image.id.hash(&mut hash);
            frame.hash(&mut hash);
            bounds.push(*destination);
        }
        for bounds in bounds {
            for value in [
                bounds.left(),
                bounds.top(),
                bounds.size.width,
                bounds.size.height,
            ] {
                f32::from(value).to_bits().hash(&mut hash);
            }
        }
        hash.finish()
    }

    /// Stamp the displayed image or prepared placeholder into `raster` with its existing geometry.
    pub(in crate::grid) fn stamp_backdrop(&self, raster: &mut BackdropRaster<'_>) {
        if !self.upload_failed()
            && let Some((image, bounds, frame)) = &self.image
        {
            raster.image(image, *frame, *bounds, self.bounds);
        }
        if let Some(message) = &self.message_layout {
            message.stamp(raster, self.bounds);
        }
    }

    /// Whether native image painting has already suppressed the retained image after upload failure.
    fn upload_failed(&self) -> bool {
        self.upload_error
            .as_ref()
            .is_some_and(|state| state.lock().unwrap_or_else(|e| e.into_inner()).is_some())
    }

    /// Build a clipped element for an optional popup `region`.
    pub(in crate::grid) fn element(
        &self,
        region: Option<Bounds<Pixels>>,
        cx: &gpui::App,
    ) -> Option<AnyElement> {
        let viewport = self.bounds;
        let clip = region.map_or(viewport, |region| viewport.intersect(&region));
        if clip.is_empty() {
            return None;
        }
        let image = self.image.clone();
        let message = self.message.clone();
        let theme = style(cx).for_component(ThemeComponent::Editor);
        let upload_error = self.upload_error.clone();
        let paint = self.publication.as_ref().and_then(|publication| publication.lock().unwrap_or_else(|error| error.into_inner()).frame(self));
        let drawing = canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    if let Some((image, bounds, frame)) = &image {
                        if let Some(state) = &upload_error
                            && state.lock().unwrap_or_else(|e| e.into_inner()).is_some()
                        {
                            return;
                        }
                        if let Err(error) = window.paint_image(
                            clip,
                            *bounds,
                            Corners::default(),
                            Arc::clone(image),
                            *frame,
                            false,
                        ) && let Some(state) = &upload_error
                        {
                            *state.lock().unwrap_or_else(|e| e.into_inner()) =
                                Some(format!("{error:#}"));
                            cx.refresh_windows();
                        }
                    }
                });
                if let Some(paint) = &paint { paint.finish(); }
            },
        )
        .absolute()
        .left_0()
        .top_0()
        .size_full();
        // The outer clip is independent of the image rectangle, including for very small panes.
        Some(
            div()
                .absolute()
                .left(clip.left())
                .top(clip.top())
                .w(clip.size.width)
                .h(clip.size.height)
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .left(viewport.left() - clip.left())
                        .top(viewport.top() - clip.top())
                        .w(viewport.size.width)
                        .h(viewport.size.height)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(drawing)
                        .children(message.map(|message| message_element(message, theme))),
                )
                .into_any_element(),
        )
    }
}

/// Apply the current native placeholder's width, padding, size, and `theme` to `text`.
fn message_element(text: impl IntoElement, theme: Style) -> Div {
    div()
        .max_w_full()
        .px_2()
        .text_size(px(14.))
        .text_color(rgb(theme.foreground(TEXT)))
        .font_family(theme.font.descriptor().family)
        .child(text)
}

impl MessageLayout {
    /// Stamp measured native glyphs into `raster`, restricted to the image viewport `clip`.
    fn stamp(&self, raster: &mut BackdropRaster<'_>, clip: Bounds<Pixels>) {
        let bounds = self.text.bounds();
        let line_height = self.text.line_height();
        let mut origin = bounds.origin;
        for line in self.text.line_layouts() {
            let layout = &line.unwrapped_layout;
            let baseline = (line_height - layout.ascent - layout.descent) / 2. + layout.ascent;
            let wraps = line.wrap_boundaries();
            let wrap_x = |index: usize| {
                let wrap = &wraps[index];
                layout.runs[wrap.run_ix].glyphs[wrap.glyph_ix].position.x
            };
            let mut row = 0;
            for (run_index, run) in layout.runs.iter().enumerate() {
                for (glyph_index, glyph) in run.glyphs.iter().enumerate() {
                    if wraps.get(row).is_some_and(|wrap| {
                        wrap.run_ix == run_index && wrap.glyph_ix == glyph_index
                    }) {
                        row += 1;
                    }
                    let left = if row == 0 { px(0.) } else { wrap_x(row - 1) };
                    let right = if row == wraps.len() {
                        layout.width
                    } else {
                        wrap_x(row)
                    };
                    let space = bounds.size.width - (right - left);
                    let align = match self.align {
                        TextAlign::Left => px(0.),
                        TextAlign::Center => space / 2.,
                        TextAlign::Right => space,
                    };
                    raster.glyph(
                        origin
                            + point(
                                glyph.position.x - left + align,
                                line_height * row as f32 + baseline + glyph.position.y,
                            ),
                        RenderGlyphParams {
                            font_id: run.font_id,
                            glyph_id: glyph.id,
                            font_size: layout.font_size,
                            subpixel_variant: point(0, 0),
                            scale_factor: 1.,
                            is_emoji: glyph.is_emoji,
                            subpixel_rendering: false,
                            dilation: 0,
                        },
                        self.color,
                        clip,
                    );
                }
            }
            origin.y += line.size(line_height).height;
        }
    }
}
