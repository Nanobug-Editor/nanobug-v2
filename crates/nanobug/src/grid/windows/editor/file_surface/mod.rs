//! Retained, read-only file surfaces. The editor never interprets document bytes or guest state.
use nanobug::filesystem::display_path;
mod publication;
mod render;
mod worker;

use gpui::{App, Bounds, Pixels, RenderImage};
use nanobug::plugins::preview::SurfaceProvider;
use nanobug::view::ViewContext;
use nanobug_plugin_sdk::preview::{Event, MAX_EVENTS, Update};
pub(in crate::grid) use render::SurfaceScene;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
pub(in crate::grid) use worker::Lease;
use worker::{Presentation, Source};

impl super::EditorWindow {
    /// Reserve one dimmed shortcut row below a plugin-owned file viewport.
    pub(in crate::grid) fn surface_area(
        area: crate::grid::render::Rect,
    ) -> crate::grid::render::Rect {
        let mut body = Self::body(area);
        body.h = body.h.saturating_sub(1);
        body
    }
}

/// Each split owns an event queue, a presentation and opaque state. Only the source is shared.
pub(in crate::grid) struct FileSurface {
    source: Source,
    provider: Option<Arc<SurfaceProvider>>,
    input_id: Arc<str>,
    shortcuts: Option<(u64, nanobug::shortcuts::bindings::Context)>,
    pending: Option<async_channel::Receiver<Result<Presentation, String>>>,
    events: Vec<Event>,
    last: Option<Presentation>,
    /// Kept separately so a file refresh can discard pixels without losing pane-local state.
    state: String,
    requested: Option<([f32; 2], f32, &'static str)>,
    captured: bool,
    error: Arc<Mutex<Option<String>>>,
    error_reported: bool,
    publication: Arc<Mutex<publication::Publication>>,
}

impl FileSurface {
    /// Retain only an editor-selected path until the matching provider has authorized this opening.
    pub(in crate::grid) fn new(path: PathBuf) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            source: Source::file(path),
            provider: None,
            input_id: format!("preview:{}", NEXT.fetch_add(1, Ordering::Relaxed)).into(),
            shortcuts: None,
            pending: None,
            events: Vec::new(),
            last: None,
            state: String::new(),
            requested: None,
            captured: false,
            error: Default::default(),
            error_reported: false,
            publication: Default::default(),
        }
    }

    /// A panel snapshot has no filesystem access, even if its display name looks like a path.
    pub(in crate::grid) fn snapshot(bytes: Vec<u8>, extension: &str) -> Self {
        Self::shared_snapshot(Arc::new(bytes), extension)
    }

    /// Pin an immutable captured version, without copying a large file during UI publication.
    pub(in crate::grid) fn shared_snapshot(bytes: Arc<Vec<u8>>, extension: &str) -> Self {
        let mut view = Self::new(PathBuf::from("snapshot").with_extension(extension));
        view.source.snapshot = Some(bytes);
        view.source.context = ViewContext::Embedded;
        view
    }

    /// A context change invalidates both retained pixels and outstanding guest calls.
    pub(in crate::grid) fn set_context(&mut self, context: ViewContext) {
        if self.source.context != context {
            self.reset();
            self.source.context = context;
            self.provider = None;
        }
    }

    /// Bind a snapshot only to an enabled provider within the panel's project.
    pub(in crate::grid) fn bind_snapshot(
        &mut self,
        view: &nanobug::plugins::session::View,
        project: u64,
    ) {
        let provider = view
            .preview_providers
            .iter()
            .find(|(key, p)| {
                key.instance.project == project
                    && view.modules.get(*key) == Some(&nanobug::plugins::session::State::Ready)
                    && p.accepts_view(self.source.context, &self.source.path)
            })
            .map(|(_, p)| p.clone());
        self.configure(provider);
    }

    pub(in crate::grid) fn shared_view(&self) -> Self {
        let mut split = Self::new(self.source.path.clone());
        split.source = self.source.clone();
        split.provider = self.provider.clone();
        split.last = self.last.clone();
        split.state = self.state.clone();
        // The opaque state may still contain a gesture in the original view.
        split.events.push(Event::Release);
        split
    }

    /// Refresh file bytes without passing the old texture into a new source instance.
    pub(in crate::grid) fn invalidate(&mut self) {
        let state = std::mem::take(&mut self.state);
        self.reset();
        self.state = state;
        self.events.push(Event::Release);
    }

    /// Drop the receiver and opaque state so late results never cross provider generations.
    fn reset(&mut self) {
        let mut next = Self::new(self.source.path.clone());
        next.provider = self.provider.clone();
        next.source.snapshot = self.source.snapshot.clone();
        next.source.context = self.source.context;
        *self = next;
    }

    pub(in crate::grid) fn configure(&mut self, provider: Option<Arc<SurfaceProvider>>) {
        // set_context and source replacement drop the old binding, so unchanged providers
        // can reuse the negotiated result without rescanning manifests on every paint.
        if let (Some(a), Some(b)) = (&self.provider, &provider)
            && Arc::ptr_eq(a, b)
        {
            return;
        }
        if self.provider.is_some() {
            self.reset();
        }
        self.provider = provider.filter(|p| p.accepts_view(self.source.context, &self.source.path));
    }

    /// Consume one diagnostic per generation through the owning workspace's GridToast.
    pub(in crate::grid) fn take_error(&mut self) -> Option<String> {
        if self.error_reported {
            return None;
        }
        let error = self
            .error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .or_else(|| {
                self.publication
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take_error()
            })?;
        self.error_reported = true;
        Some(format!("{}: {error}", display_path(&self.source.path)))
    }

    /// Keep one request in flight, coalescing motion while preserving event order.
    pub(in crate::grid) fn prepare(
        &mut self,
        bounds: Bounds<Pixels>,
        now: f64,
        dpi: f32,
        cx: &mut App,
    ) -> SurfaceScene {
        if let Some(rx) = &self.pending
            && let Ok(result) = rx.try_recv()
        {
            self.pending = None;
            match result {
                Ok(mut scene) => {
                    self.state = std::mem::take(&mut scene.frame.state);
                    let changed = self.hint() != scene.frame.hint;
                    self.last = Some(scene);
                    if changed {
                        cx.refresh_windows();
                    }
                }
                Err(error) => {
                    *self.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
                    cx.refresh_windows();
                }
            }
        }
        let viewport = [f32::from(bounds.size.width), f32::from(bounds.size.height)];
        let locale = nanobug::i18n::locale().tag();
        let key = (viewport, dpi, locale);
        let failed = self
            .error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        let lease = self.source.lease();
        if let Some(provider) = &self.provider
            && !failed
            && self.pending.is_none()
            && !bounds.is_empty()
            && (self.requested != Some(key) || self.animating())
        {
            let update = Update {
                viewport,
                dpi,
                now,
                locale: locale.into(),
                extension: self
                    .source
                    .path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                embedded: self.source.snapshot.is_some(),
                events: std::mem::take(&mut self.events),
                state: self.state.clone(),
                retained: self.last.as_ref().map(|p| p.frame.texture),
                source_len: None,
            };
            self.requested = Some(key);
            let (tx, rx) = async_channel::bounded(1);
            self.pending = Some(rx);
            let source = self.source.clone();
            let provider = provider.clone();
            let retained = self.raster();
            let active = lease.clone();
            let job = cx.background_executor().spawn(async move {
                source
                    .draw(active, &provider, update, retained)
                    .map_err(|e| format!("{e:#}"))
            });
            cx.spawn(async move |cx| {
                if tx.try_send(job.await).is_ok() {
                    cx.update(|cx| cx.refresh_windows());
                }
            })
            .detach();
        }
        let mut scene = if let Some(last) = &self.last
            && !failed
        {
            SurfaceScene::ready(
                bounds,
                last.texture.clone(),
                last.frame.rect,
                last.frame.layer as usize,
                self.error.clone(),
            )
        } else {
            SurfaceScene::empty(bounds)
        };
        scene.bind(self.publication.clone());
        scene.lease = Some(lease);
        scene
    }

    pub(in crate::grid) fn hint(&self) -> &str {
        self.last
            .as_ref()
            .map_or("", |last| last.frame.hint.as_str())
    }
    pub(in crate::grid) fn matches_painted_bounds(&self, bounds: Bounds<Pixels>) -> bool {
        self.publication
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .matches_bounds(bounds)
    }

    fn queue(&mut self, event: Event) {
        if matches!(event, Event::Drag(_)) && matches!(self.events.last(), Some(Event::Drag(_))) {
            self.events.pop();
        }
        if self.events.len() == MAX_EVENTS {
            self.events.remove(0);
        }
        self.events.push(event);
    }
    pub(in crate::grid) fn command_provider(&self) -> Option<&Arc<SurfaceProvider>> {
        self.provider.as_ref().filter(|p| p.declares_commands())
    }

    pub(in crate::grid) fn input_id(&self) -> Arc<str> {
        self.input_id.clone()
    }

    pub(in crate::grid) fn needs_shortcuts(
        &self,
        generation: u64,
        context: &nanobug::shortcuts::bindings::Context,
    ) -> bool {
        self.shortcuts
            .as_ref()
            .is_none_or(|(g, c)| *g != generation || c != context)
    }

    pub(in crate::grid) fn set_shortcuts(
        &mut self,
        generation: u64,
        context: nanobug::shortcuts::bindings::Context,
        labels: std::collections::BTreeMap<String, Vec<String>>,
    ) {
        self.shortcuts = Some((generation, context));
        self.events
            .retain(|event| !matches!(event, Event::Shortcuts(_)));
        self.queue(Event::Shortcuts(labels));
    }

    pub(in crate::grid) fn command(&mut self, id: &str) -> bool {
        if self.command_provider().is_none()
            || self.events.len() >= MAX_EVENTS
            || self.error_reported
            || self
                .error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some()
        {
            return false;
        }
        self.queue(Event::Command(id.into()));
        true
    }

    pub(in crate::grid) fn legacy_key(&mut self, key: &str) {
        if key.len() <= 64
            && self
                .provider
                .as_ref()
                .is_some_and(|p| !p.declares_commands())
        {
            self.queue(Event::Key(key.into()));
        }
    }
    pub(in crate::grid) fn wheel(&mut self, delta: [f32; 2]) {
        if delta.iter().all(|v| v.is_finite()) {
            self.queue(Event::Wheel(delta));
        }
    }
    pub(in crate::grid) fn press(&mut self, p: [f32; 2]) {
        self.captured = true;
        self.queue(Event::Press(p));
    }
    pub(in crate::grid) fn drag(&mut self, p: [f32; 2]) {
        if self.captured {
            self.queue(Event::Drag(p));
        }
    }
    pub(in crate::grid) fn release(&mut self) -> bool {
        let captured = std::mem::take(&mut self.captured);
        if captured {
            self.queue(Event::Release);
        }
        captured
    }
    pub(in crate::grid) fn dragging(&self) -> bool {
        self.captured
    }
    pub(in crate::grid) fn animating(&self) -> bool {
        self.provider.is_some()
            && self.pending.is_none()
            && (!self.events.is_empty() || self.last.as_ref().is_some_and(|v| v.frame.next_frame))
            && self
                .error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_none()
    }
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn queued(&self) -> &[Event] {
        &self.events
    }
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn preview_state(&self) -> &str {
        &self.state
    }
    pub(in crate::grid) fn raster(&self) -> Option<Arc<RenderImage>> {
        self.last.as_ref().map(|p| p.texture.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_context_drops_gestures_state_and_late_answers_but_keeps_the_bytes() {
        let mut surface = FileSurface::snapshot(vec![1, 2, 3], "csv");
        let lease = surface.source.lease();
        let (tx, rx) = async_channel::bounded(1);
        surface.pending = Some(rx);
        surface.state = "old".into();
        surface.press([4., 5.]);
        surface.set_context(ViewContext::Diff);
        assert!(tx.is_closed());
        assert!(surface.state.is_empty() && surface.events.is_empty());
        assert!(!Arc::ptr_eq(&lease, &surface.source.lease()));
        assert_eq!(surface.source.snapshot.as_deref().unwrap(), &[1, 2, 3]);
        surface.state = "active".into();
        surface.set_context(ViewContext::Diff);
        assert_eq!(surface.state, "active");
        assert_eq!(surface.shared_view().source.context, ViewContext::Diff);
        surface.invalidate();
        assert_eq!(surface.source.context, ViewContext::Diff);
    }

    #[test]
    fn splits_drop_hidden_workers_and_never_transfer_state_across_providers() {
        let mut surface = FileSurface::new("test.sample".into());
        surface.state = "private".into();
        surface.press([4., 5.]);
        let mut split = surface.shared_view();
        let first = surface.source.lease();
        let second = split.source.lease();
        assert!(Arc::ptr_eq(&first, &second));
        let weak = Arc::downgrade(&first);
        drop(first);
        drop(second);
        assert!(weak.upgrade().is_none());
        assert!(!split.dragging());
        surface.invalidate();
        assert_eq!(surface.state, "private");
        assert!(!surface.dragging());
        split.reset();
        assert!(split.state.is_empty());
    }
}
