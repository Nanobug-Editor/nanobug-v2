//! Character buttons use the measured slots for both the highlight and the hover target.
use super::{Panel, PanelData};
use crate::ui::theme::ACCENT;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, StatefulInteractiveElement, Styled,
    Window, div, px, rgba,
};
use nanobug::animation::transition::{Effect, Tween};
use std::time::Instant;

#[derive(Default)]
pub(super) struct ControlMotion {
    epoch: Option<Instant>,
    hovered: Option<usize>,
    weights: Vec<Tween>,
}

impl ControlMotion {
    pub(super) fn elements(
        &mut self,
        data: &PanelData,
        window: &Window,
        cx: &Context<Panel>,
    ) -> Vec<AnyElement> {
        let buttons = &data.frame.buttons;
        if buttons.is_empty() {
            *self = Self::default();
            return Vec::new();
        }
        let now = self
            .epoch
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f64();
        let metrics = data.metrics;
        let ink = data.style.foreground(ACCENT);
        let duration = if cx.reduce_motion() {
            0.
        } else {
            Effect::Control.duration(true)
        };
        self.weights.truncate(buttons.len());
        let mut moving = false;
        let views = buttons
            .iter()
            .enumerate()
            .map(|(index, (row, span, selected))| {
                let weight = if self.hovered == Some(index) {
                    0.12
                } else if *selected {
                    0.07
                } else {
                    0.
                };
                if index == self.weights.len() {
                    self.weights.push(Tween::settled(weight));
                }
                let t = &mut self.weights[index];
                t.retarget(weight, now, duration);
                moving |= t.active(now);
                div()
                    .id(("grid-button-tint", index))
                    .absolute()
                    .left(px(span.start as f32 * metrics.cw))
                    .top(px(*row as f32 * metrics.lh) + data.frame.title_offset(*row))
                    .w(px(span.len() as f32 * metrics.cw))
                    .h(px(metrics.lh))
                    .rounded_sm()
                    .bg(rgba((ink << 8) | (t.at(now) * 255.).round() as u32))
                    .on_hover(cx.listener(move |panel, &hovered: &bool, _, cx| {
                        let current = &mut panel.controls.hovered;
                        if hovered {
                            *current = Some(index);
                        } else if *current == Some(index) {
                            *current = None;
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        if moving {
            window.request_animation_frame();
        }
        views
    }
}
