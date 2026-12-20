//! Paint native pixels with the same clipping contract as editor text and Markdown.

use crate::ui::backdrop::BackdropRaster;
use gpui::{
    AnyElement, Bounds, ContentMask, Corners, IntoElement, ParentElement, Pixels, RenderImage,
    Styled, canvas, div, point, px, size,
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::{Arc, Mutex},
};

/// Retained image geometry for one frame, reusable across popup clipping strips.
#[derive(Clone)]
pub(in crate::grid) struct SurfaceScene {
    /// Keep the import-free worker alive while this pane is visible.
    pub(in crate::grid) lease: Option<super::Lease>,
    /// Visible image region, excluding editor borders and controls.
    bounds: Bounds<Pixels>,
    /// Decoded pixels and their unclipped destination rectangle with animation frame index.
    image: Option<(Arc<RenderImage>, Bounds<Pixels>, usize)>,
    /// Failure feedback shared with the owner to stop retrying an unsuccessful GPU upload.
    upload_error: Option<Arc<Mutex<Option<String>>>>,
    publication: Option<Arc<Mutex<super::publication::Publication>>>,
}

impl SurfaceScene {
    pub(super) fn bind(&mut self, publication: Arc<Mutex<super::publication::Publication>>) {
        self.publication = Some(publication);
    }
    pub(in crate::grid) fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }
    pub(in crate::grid) fn texture(&self) -> Option<Arc<RenderImage>> {
        self.image.as_ref().map(|(image, _, _)| image.clone())
    }
    /// Publish pane geometry even when the worker has not produced a texture yet.
    pub(super) fn empty(bounds: Bounds<Pixels>) -> Self {
        Self {
            bounds,
            image: None,
            upload_error: None,
            publication: None,
            lease: None,
        }
    }

    /// Composite the guest-specified rectangle in local logical coordinates.
    pub(super) fn ready(
        bounds: Bounds<Pixels>,
        image: Arc<RenderImage>,
        rect: [f32; 4],
        frame: usize,
        upload_error: Arc<Mutex<Option<String>>>,
    ) -> Self {
        let [x, y, w, h] = rect;
        let dimensions = size(px(w), px(h));
        let origin = bounds.origin + point(px(x), px(y));
        Self {
            bounds,
            image: Some((image, Bounds::new(origin, dimensions), frame)),
            upload_error: Some(upload_error),
            publication: None,
            lease: None,
        }
    }

    /// Move this scene to animated pane `bounds`, preserving its local image offset.
    pub(in crate::grid) fn set_bounds(&mut self, bounds: Bounds<Pixels>) {
        if let Some((_, image, _)) = &mut self.image {
            image.origin += bounds.origin - self.bounds.origin;
        }
        self.bounds = bounds;
    }

    /// Cache exactly the guest texture, geometry and layer visible behind a dialog.
    pub(in crate::grid) fn backdrop_revision(&self) -> u64 {
        let mut hash = DefaultHasher::new();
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

    /// Stamp the displayed texture into `raster` with its existing geometry.
    pub(in crate::grid) fn stamp_backdrop(&self, raster: &mut BackdropRaster<'_>) {
        if !self.upload_failed()
            && let Some((image, bounds, frame)) = &self.image
        {
            raster.image(image, *frame, *bounds, self.bounds);
        }
    }

    /// Whether native image painting has already suppressed the retained image after upload failure.
    fn upload_failed(&self) -> bool {
        self.upload_error
            .as_ref()
            .is_some_and(|state| state.lock().unwrap_or_else(|e| e.into_inner()).is_some())
    }

    /// Build a clipped element for an optional popup `region`.
    pub(in crate::grid) fn element(&self, region: Option<Bounds<Pixels>>) -> Option<AnyElement> {
        let viewport = self.bounds;
        let clip = region.map_or(viewport, |region| viewport.intersect(&region));
        if clip.is_empty() {
            return None;
        }
        let image = self.image.clone();
        let upload_error = self.upload_error.clone();
        let paint = self.publication.as_ref().and_then(|publication| {
            publication
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .frame(self)
        });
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
                if let Some(paint) = &paint {
                    paint.finish();
                }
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
                        .child(drawing),
                )
                .into_any_element(),
        )
    }
}
