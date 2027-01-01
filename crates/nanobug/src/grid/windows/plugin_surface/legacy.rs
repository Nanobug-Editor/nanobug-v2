//! Original Canvas/text declarations are immutable resources in the shared publication queue.

use crate::ui::update::{HostPaint, HostView};
use gpui::{Bounds, Pixels};
use nanobug::plugins::session::Surface;
use nanobug_ui_model::{
    NodeKind, NodeSpec, OwnerContext, PreparedResource, ResourceKind, ResourceRef, ResourceSlot,
};
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub(super) struct LegacyPublication {
    view: HostView<Surface>,
    /// Negotiated scenes already own their transaction; retain only the shared frame lease here.
    external: Option<Arc<Surface>>,
    serial: Cell<u64>,
    painted: Arc<Mutex<Option<PaintedSurface>>>,
}

/// Scene and geometry actually consumed by paint, retained together for event routing.
#[derive(Clone)]
pub(in crate::grid) struct PaintedSurface {
    pub surface: Arc<Surface>,
    pub bounds: Bounds<Pixels>,
    pub input: Option<Bounds<Pixels>>,
    serial: u64,
}

pub(in crate::grid) struct LegacyPaint {
    publication: Option<HostPaint<Surface>>,
    scene: PaintedSurface,
    painted: Arc<Mutex<Option<PaintedSurface>>>,
}

impl LegacyPaint {
    /// Geometry-only redraws also replace the hit snapshot; an older callback cannot roll it back.
    pub fn finish(&self) -> bool {
        let mut painted = self.painted.lock().expect("painted surface lock");
        if painted
            .as_ref()
            .is_none_or(|old| old.serial < self.scene.serial)
        {
            *painted = Some(self.scene.clone());
        }
        let changed = self
            .scene
            .surface
            .publication
            .as_ref()
            .is_some_and(|frame| {
                let changed = !frame.is_presented();
                frame.finish();
                changed
            });
        self.publication.as_ref().is_some_and(HostPaint::finish) || changed
    }
}

impl LegacyPublication {
    pub(super) fn accept(&mut self, surface: &Surface) -> Result<(), String> {
        if let Some(previous) = self.accepted() {
            if surface.generation < previous.generation
                || surface.generation == previous.generation && surface.revision < previous.revision
            {
                return Err("插件场景版本已过期，保留当前界面".into());
            }
            if (surface.generation, surface.revision) == (previous.generation, previous.revision) {
                return Ok(());
            }
        }
        // Resource decoding and Canvas validation belong to the Session worker. Never admit its
        // unprepared candidate, and never traverse/redecode image data on the UI thread.
        if surface.frame.panel.is_some()
            || surface.frame.canvas.is_some() != surface.drawing.is_some()
        {
            return Err("插件场景资源未准备完成，保留当前界面".into());
        }
        if surface.publication.is_some() {
            self.view = HostView::default();
            self.external = Some(Arc::new(surface.clone()));
            return Ok(());
        }
        self.external = None;
        let resource = ResourceRef {
            id: "legacy-frame".into(),
            version: surface.revision.max(1),
            kind: ResourceKind::Frame,
        };
        let root = NodeSpec::new("legacy-surface", NodeKind::Layout)
            .with_resource(ResourceSlot::Content, resource.clone());
        // The bounded Session resource owner already accounts for the drawing and its package assets.
        let prepared = vec![PreparedResource {
            reference: resource,
            bytes: 0,
        }];
        if self
            .view
            .accepted_ref()
            .is_some_and(|old| old.generation != surface.generation)
        {
            let mut replacement =
                HostView::with_owner(OwnerContext::new(1, surface.generation.max(1)));
            replacement.publish(root, Arc::new(surface.clone()), prepared)?;
            self.view = replacement;
        } else {
            self.view
                .publish(root, Arc::new(surface.clone()), prepared)?;
        }
        Ok(())
    }

    pub(super) fn accepted(&self) -> Option<&Surface> {
        self.external
            .as_deref()
            .or_else(|| self.view.accepted_ref())
    }
    pub(super) fn painted(&self) -> Option<PaintedSurface> {
        self.painted.lock().expect("painted surface lock").clone()
    }

    pub(super) fn begin_frame(
        &self,
        bounds: Bounds<Pixels>,
        input: Option<Bounds<Pixels>>,
    ) -> Option<LegacyPaint> {
        let surface = self.external.clone().or_else(|| self.view.accepted())?;
        let serial = self
            .serial
            .get()
            .checked_add(1)
            .expect("surface paint serial exhausted");
        self.serial.set(serial);
        Some(LegacyPaint {
            publication: self.view.begin_frame(),
            scene: PaintedSurface {
                surface,
                bounds,
                input,
                serial,
            },
            painted: self.painted.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};
    use nanobug_plugin_sdk::GridSurface;

    fn surface(generation: u64, revision: u64) -> Surface {
        Surface {
            publication: None,
            generation,
            revision,
            drawing: None,
            draft: String::new(),
            frame: Arc::new(GridSurface {
                lines: vec![revision.to_string()],
                ..Default::default()
            }),
        }
    }
    fn bounds(x: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(0.)), size(px(100.), px(80.)))
    }

    #[test]
    fn negotiated_scene_has_one_publication_and_acknowledges_only_paint() {
        use nanobug_ui_model::*;
        let owner = OwnerContext::new(8, 1);
        let mut runtime = UiRuntime::default();
        let handle = runtime.open(owner, 1).unwrap();
        runtime
            .submit(
                owner,
                UiTransaction::snapshot(1, handle, 1, NodeSpec::new("scene", NodeKind::Label)),
            )
            .unwrap();
        runtime.accept_pending();
        let runtime = Arc::new(Mutex::new(runtime));
        let frame = PublishedFrame::capture(&runtime).unwrap();
        let mut source = surface(1, 1);
        source.publication = Some(frame.clone());
        let mut adapter = LegacyPublication::default();
        adapter.accept(&source).unwrap();
        assert!(
            adapter.view.accepted_ref().is_none(),
            "negotiated scenes must not enter the legacy update queue"
        );
        assert!(!frame.is_presented());
        adapter.begin_frame(bounds(0.), None).unwrap().finish();
        assert!(frame.is_presented());
    }

    #[test]
    fn hit_scene_advances_only_on_paint_and_replacement_keeps_old_resources_alive() {
        let mut adapter = LegacyPublication::default();
        adapter.accept(&surface(1, 1)).unwrap();
        let weak = Arc::downgrade(&adapter.accepted().unwrap().frame);
        let first = adapter.begin_frame(bounds(10.), None).unwrap();
        assert!(adapter.painted().is_none());
        first.finish();
        adapter.accept(&surface(1, 2)).unwrap();
        assert_eq!(adapter.painted().unwrap().surface.revision, 1);
        let next = adapter.begin_frame(bounds(20.), None).unwrap();
        next.finish();
        first.finish();
        let painted = adapter.painted().unwrap();
        assert_eq!(painted.surface.revision, 2);
        assert_eq!(painted.bounds, bounds(20.));
        assert!(weak.upgrade().is_some());
        drop(first);
        assert!(
            weak.upgrade().is_none(),
            "no discarded frame/transaction retains asset payloads"
        );
        adapter.accept(&surface(2, 1)).unwrap();
        assert!(adapter.accept(&surface(1, 3)).is_err());
        assert_eq!(adapter.accepted().unwrap().generation, 2);
    }

    #[test]
    fn repeated_hidden_updates_coalesce_without_retaining_each_scene() {
        let mut adapter = LegacyPublication::default();
        let mut old = Vec::new();
        for revision in 1..400 {
            adapter.accept(&surface(1, revision)).unwrap();
            old.push(Arc::downgrade(&adapter.accepted().unwrap().frame));
        }
        assert_eq!(
            old.iter().filter(|frame| frame.upgrade().is_some()).count(),
            1
        );
        adapter.begin_frame(bounds(0.), None).unwrap().finish();
        drop(adapter);
        assert!(old.iter().all(|frame| frame.upgrade().is_none()));
    }
}
