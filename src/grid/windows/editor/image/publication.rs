//! Image pixels stay in the bounded decoder; the scene pins them with displayed geometry.
use super::render::ImageScene;
use crate::ui::update::{HostPaint, HostView};
use gpui::{Bounds, Pixels, RenderImage};
use nanobug_ui_model::*;
use std::sync::Arc;

pub(super) struct Snapshot {
    stamp: u64,
    bounds: Bounds<Pixels>,
    _image: Option<Arc<RenderImage>>,
}

#[derive(Default)]
pub(super) struct Publication {
    view: HostView<Snapshot>,
    version: u64,
    image: Option<(gpui::ImageId, ResourceRef)>,
    error: Option<String>,
}

impl Publication {
    /// Geometry changes create a small frame resource; unchanged pixels retain their handle.
    pub fn frame(&mut self, scene: &ImageScene) -> Option<HostPaint<Snapshot>> {
        let stamp = scene.backdrop_revision();
        if self
            .view
            .accepted_ref()
            .is_none_or(|old| old.stamp != stamp)
        {
            self.version += 1;
            let texture = scene.texture();
            let resource = self
                .image
                .as_ref()
                .filter(|(id, _)| texture.as_ref().is_some_and(|image| image.id == *id))
                .map(|(_, reference)| reference.clone())
                .unwrap_or(ResourceRef {
                    id: "image-pixels".into(),
                    version: self.version,
                    kind: ResourceKind::Image,
                });
            let geometry = ResourceRef {
                id: "image-geometry".into(),
                version: self.version,
                kind: ResourceKind::Frame,
            };
            let root = NodeSpec::new("image", NodeKind::Image)
                .with_resource(ResourceSlot::Content, resource.clone())
                .with_resource(ResourceSlot::Presentation, geometry.clone());
            let identity = texture.as_ref().map(|image| image.id);
            // Pixels have their own decoder limit and are shared across split views. This registry
            // accounts for the handles instead of charging each view a duplicate bitmap.
            let result = self.view.publish(
                root,
                Arc::new(Snapshot {
                    stamp,
                    bounds: scene.bounds(),
                    _image: texture,
                }),
                vec![
                    PreparedResource {
                        reference: resource.clone(),
                        bytes: 16,
                    },
                    PreparedResource {
                        reference: geometry,
                        bytes: 64,
                    },
                ],
            );
            if let Err(error) = result {
                self.error = Some(error);
                return None;
            }
            self.image = identity.map(|id| (id, resource));
        }
        self.view.begin_frame()
    }

    pub fn matches_bounds(&self, bounds: Bounds<Pixels>) -> bool {
        // The animation compositor reconstructs width from edges; tolerate only subpixel roundoff.
        self.view
            .displayed()
            .is_some_and(|shown| same_geometry(shown.bounds, bounds))
    }

    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }
}

fn same_geometry(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    [
        (a.left(), b.left()),
        (a.top(), b.top()),
        (a.right(), b.right()),
        (a.bottom(), b.bottom()),
    ]
    .into_iter()
    .all(|(a, b)| f32::from(a - b).abs() < 1. / 1024.)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn image_hit_geometry_tolerates_roundoff_but_rejects_layout_changes() {
        use gpui::{point, px, size};
        let a = Bounds::new(point(px(620.6666), px(50.)), size(px(308.), px(533.)));
        let mut b = a;
        b.size.width = px(307.99997);
        assert!(same_geometry(a, b));
        b.origin.x += px(0.01);
        assert!(!same_geometry(a, b));
    }
}
