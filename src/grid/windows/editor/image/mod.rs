//! Native image-file viewer selected by an installed preview provider.

mod decode;
mod render;
mod svg;
mod transform;
mod publication;

use decode::Decoded;
use gpui::{App, Bounds, Pixels, RenderImage};
pub(in crate::grid) use render::ImageScene;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use transform::Transform;

impl super::EditorWindow {
    /// Image canvas inside `area`, with one bottom row reserved for shortcut hints.
    pub(in crate::grid) fn image_area(
        area: crate::grid::render::Rect,
    ) -> crate::grid::render::Rect {
        let mut body = Self::body(area);
        body.h = body.h.saturating_sub(1);
        body
    }
}

/// Shared decode state; splitting a file never decodes or copies its pixels twice.
enum Load {
    /// No provider has requested this file yet.
    Waiting,
    /// A background job owns the only decode request.
    Loading,
    /// Complete decoded resource or a user-visible error.
    Complete(Result<Arc<Decoded>, String>),
}

/// One file preview with shared pixels and pane-local controls.
pub(in crate::grid) struct ImagePreview {
    snapshot:Option<(Arc<Vec<u8>>,bool)>,
    /// The current file's authoritative path; plugins cannot substitute an arbitrary path.
    path: PathBuf,
    /// Shared asynchronous result, retained by all split views.
    load: Arc<Mutex<Load>>,
    /// Latch a native upload failure so redraws cannot repeatedly allocate failed atlas entries.
    upload_error: Arc<Mutex<Option<String>>>,
    /// Viewport transform owned exclusively by this pane.
    transform: Transform,
    /// Validated small-image policy supplied by the live plugin.
    minimum: Option<f32>,
    /// Animation clock origin, established on the first successful presentation.
    started: Option<f64>,
    /// Display-resolution SVG texture cache, private to this pane's zoom and screen DPI.
    svg: svg::SvgRaster,
    /// Exact texture returned by the last scene, used for native atlas retirement.
    presented: Option<Arc<RenderImage>>,
    /// Error delivery is passive and once per decode generation, separate from image contents.
    error_reported: bool,
    /// Scene identity is local to this pane and decode generation.
    publication: Arc<Mutex<publication::Publication>>,
}

impl ImagePreview {
    /// Native comparison snapshots share the standard bounded decoder and rendering controls.
    pub(in crate::grid) fn snapshot(bytes:Vec<u8>,svg:bool)->Self{
        let mut preview=Self::new(PathBuf::from("Git snapshot"));
        preview.snapshot=Some((Arc::new(bytes),svg));preview.minimum=Some(64.);preview
    }
    /// Retire the decode generation while retaining this pane's zoom, pan and provider policy.
    /// Late work holds a weak reference to the old generation and cannot publish into this one.
    pub(in crate::grid) fn invalidate(&mut self) {
        self.load = Arc::new(Mutex::new(Load::Waiting));
        self.upload_error = Arc::new(Mutex::new(None));
        self.started = None; self.svg = Default::default(); self.presented = None;
        self.error_reported = false;
        self.publication = Default::default();
    }

    /// Consume the current decode or upload failure for the owner's GridToast.
    pub(in crate::grid) fn take_error(&mut self) -> Option<String> {
        if self.error_reported { return None; }
        let error = match &*self.load.lock().unwrap_or_else(|error| error.into_inner()) {
            Load::Complete(Err(error)) => Some(error.clone()), _ => None,
        }.or_else(|| self.upload_error.lock().unwrap_or_else(|error| error.into_inner()).clone())
            .or_else(|| self.publication.lock().unwrap_or_else(|error|error.into_inner()).take_error());
        if error.is_some() { self.error_reported = true; }
        error.map(|error| format!("{}: {error}", self.path.display()))
    }

    /// Retain `path` without reading the file until a preview plugin authorizes decoding.
    pub(in crate::grid) fn new(path: PathBuf) -> Self {
        Self {
            snapshot:None,
            path,
            load: Arc::new(Mutex::new(Load::Waiting)),
            upload_error: Arc::new(Mutex::new(None)),
            transform: Transform::default(),
            minimum: None,
            started: None,
            svg: Default::default(),
            presented: None,
            error_reported: false,
            publication: Default::default(),
        }
    }

    /// Share only immutable decoded pixels with a new independently controlled pane.
    pub(in crate::grid) fn shared_view(&self) -> Self {
        Self {
            snapshot:self.snapshot.clone(),
            path: self.path.clone(),
            load: Arc::clone(&self.load),
            upload_error: Arc::clone(&self.upload_error),
            transform: self.transform.copy(0.),
            minimum: self.minimum,
            started: self.started,
            svg: Default::default(),
            presented: None,
            error_reported: false,
            publication: Default::default(),
        }
    }

    /// Adopt the live provider's validated `minimum`; absence disables rendering and interaction.
    pub(in crate::grid) fn configure(&mut self, minimum: Option<f32>) {
        self.minimum = minimum;
        if minimum.is_none() {
            self.transform.release();
        }
    }

    /// Schedule one background decode through `cx` and refresh windows when it completes.
    fn ensure_loaded(&self, cx: &mut App) {
        let mut state = self.load.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(*state, Load::Waiting) {
            return;
        }
        *state = Load::Loading;
        drop(state);
        let path = self.path.clone();
        let snapshot=self.snapshot.clone();
        let weak = Arc::downgrade(&self.load);
        let task = cx
            .background_executor()
            .spawn(async move { snapshot.map_or_else(||decode::decode(&path),|(bytes,svg)|decode::snapshot(&bytes,svg)).map(Arc::new) });
        cx.spawn(async move |cx| {
            let result = task.await;
            if let Some(state) = weak.upgrade() {
                *state.lock().unwrap_or_else(|e| e.into_inner()) = Load::Complete(result);
                cx.update(|cx| cx.refresh_windows());
            }
        })
        .detach();
    }

    /// Create the scene inside logical `bounds` at `now`, rasterizing SVGs for screen `dpi` through `cx`.
    pub(in crate::grid) fn prepare(
        &mut self,
        bounds: Bounds<Pixels>,
        now: f64,
        dpi: f32,
        cx: &mut App,
    ) -> ImageScene {
        let mut scene = self.prepare_scene(bounds, now, dpi, cx);
        scene.bind(self.publication.clone());
        scene
    }

    /// Pointer capture uses only geometry already consumed by native painting.
    pub(in crate::grid) fn matches_painted_bounds(&self, bounds: Bounds<Pixels>) -> bool {
        self.publication.lock().unwrap_or_else(|error| error.into_inner()).matches_bounds(bounds)
    }

    fn prepare_scene(&mut self, bounds: Bounds<Pixels>, now: f64, dpi: f32, cx: &mut App) -> ImageScene {
        self.presented = None;
        let Some(minimum) = self.minimum else {
            return ImageScene::message(
                bounds,
                nanobug::i18n::text("image_preview.unavailable").into(),
            );
        };
        if self
            .upload_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
        {
            return ImageScene::message(bounds, String::new());
        }
        self.ensure_loaded(cx);
        let decoded = match &*self.load.lock().unwrap_or_else(|e| e.into_inner()) {
            Load::Complete(Ok(decoded)) => Arc::clone(decoded),
            Load::Complete(Err(_)) => {
                return ImageScene::message(bounds, String::new());
            }
            _ => {
                return ImageScene::message(
                    bounds,
                    if self.snapshot.is_some(){String::new()}else{nanobug::i18n::text("image_preview.loading").into()},
                );
            }
        };
        self.transform.layout(
            [decoded.width as f32, decoded.height as f32],
            [bounds.size.width.into(), bounds.size.height.into()],
            minimum,
            now,
        );
        let started = *self.started.get_or_insert(now);
        let duration = decoded
            .delays
            .iter()
            .map(|delay| delay.as_secs_f64())
            .sum::<f64>();
        let mut remaining = if duration > 0. {
            (now - started).max(0.) % duration
        } else {
            0.
        };
        let frame = decoded
            .delays
            .iter()
            .position(|delay| {
                let seconds = delay.as_secs_f64();
                if remaining < seconds {
                    true
                } else {
                    remaining -= seconds;
                    false
                }
            })
            .unwrap_or(0);
        let (scale, pan) = self.transform.geometry();
        let image = if let Some(tree) = &decoded.svg {
            match self.svg.prepare(
                tree,
                [decoded.width, decoded.height],
                scale.max(self.transform.target_scale()),
                dpi,
                cx,
            ) {
                Ok(Some(image)) => image,
                Ok(None) => {
                    return ImageScene::message(
                        bounds,
                        nanobug::i18n::text("image_preview.loading").into(),
                    );
                }
                Err(error) => {
                    *self.upload_error.lock().unwrap_or_else(|error| error.into_inner()) = Some(error);
                    return ImageScene::message(bounds, String::new());
                }
            }
        } else {
            Arc::clone(&decoded.image)
        };
        self.presented = Some(Arc::clone(&image));
        ImageScene::ready(
            bounds,
            image,
            [decoded.width, decoded.height],
            scale,
            pan,
            frame,
            Arc::clone(&self.upload_error),
        )
    }

    /// Dispatch an image `key` at `now` only while the provider is enabled.
    pub(in crate::grid) fn key(&mut self, key: &str, now: f64) -> bool {
        if self.minimum.is_none() {
            return false;
        }
        self.transform.key(key, now)
    }

    /// Zoom by wheel pixel `delta` at `now`, preserving the image's current center.
    pub(in crate::grid) fn wheel(&mut self, delta: f32, now: f64) {
        if self.minimum.is_some() && delta.is_finite() {
            self.transform
                .zoom_center((delta.clamp(-1000., 1000.) / 240.).exp(), now);
        }
    }

    /// Capture viewport-local `position` at `now` when image controls are available.
    pub(in crate::grid) fn press(&mut self, position: [f32; 2], now: f64) {
        if self.minimum.is_some() {
            self.transform.press(position, now);
        }
    }

    /// Move an existing drag to viewport-local `position` at `now`.
    pub(in crate::grid) fn drag(&mut self, position: [f32; 2], now: f64) -> bool {
        self.transform.drag(position, now)
    }

    /// End pointer capture, reporting whether this image owned it.
    pub(in crate::grid) fn release(&mut self) -> bool {
        self.transform.release()
    }

    /// Whether pointer movement still belongs to this image.
    pub(in crate::grid) fn dragging(&self) -> bool {
        self.transform.dragging()
    }

    /// Advance smooth transforms to `now` through the shared workspace frame loop.
    pub(in crate::grid) fn advance(&mut self, now: f64) {
        self.transform.advance(now);
    }

    /// Whether a visible enabled image needs transform or animation frame updates.
    pub(in crate::grid) fn animating(&self) -> bool {
        self.minimum.is_some()
            && self
                .upload_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_none()
            && (self.transform.active()
                || matches!(&*self.load.lock().unwrap_or_else(|e| e.into_inner()), Load::Complete(Ok(image)) if image.delays.len() > 1))
    }

    /// The decoded raster for native atlas lifecycle accounting, when enabled and ready.
    pub(in crate::grid) fn raster(&self) -> Option<Arc<RenderImage>> {
        if self.minimum.is_none()
            || self
                .upload_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some()
        {
            return None;
        }
        self.presented.clone()
    }
}
