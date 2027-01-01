//! Native pointer actions belong to the source and geometry that actually finished painting.
use super::SurfaceWindow;
use crate::grid::render::{GridLayer, Metrics, Panel, Rect};
use gpui::{App, Entity};
use nanobug::plugins::session::Key;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone)]
struct Snapshot {
    serial: u64,
    key: Key,
    source: (u64, u64),
    area: Rect,
    metrics: Metrics,
    geometry: super::native::HitGeometry,
    layers: Vec<(Entity<Panel>, u64)>,
    #[cfg(test)]
    painted_at: Option<std::time::Instant>,
}
impl Snapshot {
    fn current_layers(&self, cx: &App) -> bool {
        self.layers
            .iter()
            .all(|(panel, revision)| panel.read(cx).backdrop_revision() == *revision)
    }
}

#[derive(Default)]
pub(super) struct NativeHits {
    serial: u64,
    shown: Rc<RefCell<Option<Snapshot>>>,
}

pub(in crate::grid) struct NativeHitPaint {
    snapshot: Snapshot,
    shown: Rc<RefCell<Option<Snapshot>>>,
}
impl NativeHitPaint {
    pub fn finish(&self, cx: &App) {
        if !self.snapshot.current_layers(cx) {
            return;
        }
        let mut shown = self.shown.borrow_mut();
        if shown
            .as_ref()
            .is_none_or(|old| old.serial < self.snapshot.serial)
        {
            #[cfg(test)]
            let painted_at = shown
                .as_ref()
                .filter(|old| old.key == self.snapshot.key && old.source == self.snapshot.source)
                .and_then(|old| old.painted_at)
                .unwrap_or_else(std::time::Instant::now);
            *shown = Some(self.snapshot.clone());
            #[cfg(test)]
            {
                shown.as_mut().unwrap().painted_at = Some(painted_at);
            }
        }
    }
}

impl SurfaceWindow {
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn native_hit_diagnostic(
        &self,
        area: Rect,
        metrics: Metrics,
        cx: &App,
    ) -> String {
        let shown = self.native_hits.shown.borrow();
        let Some(shown) = shown.as_ref() else {
            return "no painted native hit snapshot".into();
        };
        format!(
            "key={} source={:?}/{:?} geometry={} area={} metrics={} layers={} focus={:?}",
            self.key.as_ref() == Some(&shown.key),
            self.accepted_sources.get(&shown.key),
            shown.source,
            self.native()
                .is_some_and(|panel| panel.hit_geometry() == shown.geometry),
            shown.area == area,
            shown.metrics == metrics,
            shown.current_layers(cx),
            self.native().map(|panel| panel.focus())
        )
    }

    #[cfg(all(test, windows))]
    pub(in crate::grid) fn native_presented_at(&self) -> Option<std::time::Instant> {
        self.native_hits
            .shown
            .borrow()
            .as_ref()
            .filter(|shown| self.accepted_sources.get(&shown.key) == Some(&shown.source))?
            .painted_at
    }
    /// Capture before child paint and install after it, including local scroll/resize cache versions.
    pub(in crate::grid) fn begin_native_hit_frame(
        &mut self,
        area: Rect,
        metrics: Metrics,
        layers: &[GridLayer],
        cx: &App,
    ) -> Option<NativeHitPaint> {
        let key = self.key.clone()?;
        let source = *self.accepted_sources.get(&key)?;
        let geometry = self.native()?.hit_geometry();
        self.native_hits.serial = self
            .native_hits
            .serial
            .checked_add(1)
            .expect("native hit serial exhausted");
        Some(NativeHitPaint {
            snapshot: Snapshot {
                serial: self.native_hits.serial,
                key,
                source,
                area,
                metrics,
                geometry,
                #[cfg(test)]
                painted_at: None,
                layers: layers
                    .iter()
                    .map(|layer| {
                        (
                            layer.panel.clone(),
                            layer.panel.read(cx).backdrop_revision(),
                        )
                    })
                    .collect(),
            },
            shown: self.native_hits.shown.clone(),
        })
    }

    /// Consume clicks on an old picture; do not relabel them with the newly accepted action version.
    pub(in crate::grid) fn native_hits_current(
        &self,
        area: Rect,
        metrics: Metrics,
        cx: &App,
    ) -> bool {
        self.native_hits
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|shown| {
                self.key.as_ref() == Some(&shown.key)
                    && self.accepted_sources.get(&shown.key) == Some(&shown.source)
                    && self
                        .native()
                        .is_some_and(|panel| panel.hit_geometry() == shown.geometry)
                    && shown.area == area
                    && shown.metrics == metrics
                    && shown.current_layers(cx)
            })
    }
}
