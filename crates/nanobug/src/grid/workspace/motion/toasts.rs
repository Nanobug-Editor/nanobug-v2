//! Keep an individual fade and exit picture for each notification.
use super::super::notifications::MAX_NOTICES;
use super::{Motion, Overlay};
use crate::grid::render::{GridLayer, Rect};
use gpui::{EntityId, Window};
use nanobug::animation::transition::Effect;

pub(super) struct ToastMotion {
    id: EntityId,
    pub(super) overlay: Overlay,
}

impl Motion {
    /// Only live notifications can receive clicks.
    pub(in crate::grid::workspace) fn toast_hit(
        &self,
        id: EntityId,
        position: gpui::Point<gpui::Pixels>,
    ) -> Option<bool> {
        for item in &self.toasts {
            if item.overlay.closing() {
                continue;
            }
            let mask = item.overlay.masks.first()?.motion(item.overlay.pose());
            if mask.bounds.contains(&position) {
                return Some(item.id == id);
            }
            if item.id == id {
                return Some(false);
            }
        }
        None
    }

    pub(in crate::grid::workspace) fn position_toasts(
        &mut self,
        layers: &[(GridLayer, Rect)],
        now: f64,
        reduced: bool,
        window: &Window,
    ) {
        let mut previous = std::mem::take(&mut self.toasts);
        for (layer, _) in layers.iter() {
            let id = layer.panel.entity_id();
            let mut item = previous
                .iter()
                .position(|m| m.id == id)
                .map(|i| previous.remove(i))
                .unwrap_or_else(|| ToastMotion {
                    id,
                    overlay: Overlay::default(),
                });
            item.overlay
                .update(true, Effect::Toast, now, reduced, window);
            self.toasts.push(item);
        }
        // An eviction must not leave a sixth image or obscure a new occupant of the same slot.
        for mut item in previous {
            if self.toasts.len() == MAX_NOTICES {
                break;
            }
            if item.overlay.masks.iter().any(|mask| {
                layers
                    .iter()
                    .any(|(layer, _)| !layer.bounds.intersect(&mask.bounds).is_empty())
            }) {
                continue;
            }
            item.overlay
                .update(false, Effect::Toast, now, reduced, window);
            if item.overlay.closing() {
                self.toasts.push(item);
            }
        }
    }

    pub(in crate::grid::workspace) fn toast_overlay(&mut self, index: usize) -> &mut Overlay {
        &mut self.toasts[index].overlay
    }
}
