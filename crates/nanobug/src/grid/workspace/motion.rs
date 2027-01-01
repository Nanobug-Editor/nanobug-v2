//! Presentation only. Live elements retain input, outgoing pictures contain no handlers.
#[cfg(test)]
mod tests;
mod toasts;
use super::Workspace;
use crate::grid::render::{GridLayer, Panel, PopupMask};
use gpui::{
    AnyElement, App, Bounds, Div, Entity, IntoElement, ParentElement, Pixels, Styled, Window, div,
};
use nanobug::animation::transition::{Effect, Pose, Tween};
use std::rc::Rc;

pub(super) type Picture = Rc<dyn Fn() -> AnyElement>;

/// Leave cursor, IME and action routing owned by the new view from the very first frame.
pub(super) fn group(pose: Pose) -> Div {
    div()
        .absolute()
        .left_0()
        .top_0()
        .size_full()
        .opacity(pose.opacity)
}

#[derive(Default)]
pub(super) struct Overlay {
    alpha: Tween,
    effect: Option<Effect>,
    pose: Option<Pose>,
    pictures: Vec<Picture>,
    masks: Vec<PopupMask>,
}

impl Overlay {
    pub(super) fn update(
        &mut self,
        visible: bool,
        effect: Effect,
        now: f64,
        reduce: bool,
        window: &Window,
    ) {
        self.advance(visible, effect, now, reduce);
        if self.alpha.active(now) {
            window.request_animation_frame();
        }
    }

    fn advance(&mut self, visible: bool, effect: Effect, now: f64, reduce: bool) {
        // A shared slot can become empty before its owner knows which popup just closed.
        // Retain the entrance effect for its matching exit duration.
        if visible {
            self.effect = Some(effect);
        }
        let effect = self.effect.unwrap_or(effect);
        self.alpha.retarget(
            if visible { 1. } else { 0. },
            now,
            if reduce { 0. } else { effect.duration(visible) },
        );
        let alpha = self.alpha.at(now);
        self.pose = Some(effect.pose(alpha));
        if visible || alpha == 0. {
            self.pictures.clear();
            self.masks.clear();
        }
    }
    pub(super) fn pose(&self) -> Pose {
        self.pose.unwrap_or(Effect::Hint.pose(1.))
    }
    pub(super) fn remember(&mut self, picture: Picture) {
        self.pictures.push(picture);
    }
    pub(super) fn capture(&mut self, panel: &Entity<Panel>, bounds: Bounds<Pixels>, cx: &App) {
        self.remember(panel.read(cx).picture(bounds, None));
    }
    pub(super) fn layer(&mut self, layer: &GridLayer, cx: &App) {
        self.remember(layer.panel.read(cx).picture(layer.bounds, layer.clip));
    }
    pub(super) fn mask(&mut self, mask: PopupMask) -> PopupMask {
        self.masks.push(mask);
        mask.motion(self.pose())
    }
    fn closing(&self) -> bool {
        self.alpha.target() == 0. && !self.pictures.is_empty()
    }
    fn exit(&self) -> Option<AnyElement> {
        self.closing().then(|| {
            group(self.pose())
                .children(self.pictures.iter().map(|make| make()))
                .into_any_element()
        })
    }
}

#[derive(Default)]
pub(super) struct Motion {
    page: Option<Page>,
    entry: Tween,
    viewport: Option<(gpui::Size<Pixels>, f32, f32, f32)>,
    pub(super) dialog: Overlay,
    toasts: Vec<toasts::ToastMotion>,
    pub(super) menu: Overlay,
    pub(super) history: Overlay,
    pub(super) inline: Overlay,
    pub(super) hint: Overlay,
    pub(super) tooltip: Overlay,
    pub(super) native_menu: Overlay,
    pub(super) caption: [Tween; 6],
    pub(super) controls: Vec<(Tween, Tween)>,
}

#[derive(PartialEq)]
struct Page {
    project: Option<(u64, usize)>,
    plugin: Option<nanobug::plugins::session::Key>,
    native: Option<String>,
    settings: bool,
    manager: bool,
    picker: bool,
}

pub(super) fn control(t: &mut Tween, on: bool, now: f64, window: &Window, cx: &App) -> f32 {
    let duration = if cx.reduce_motion() {
        0.
    } else {
        Effect::Control.duration(on)
    };
    t.retarget(if on { 1. } else { 0. }, now, duration);
    if t.active(now) {
        window.request_animation_frame();
    }
    t.at(now)
}

impl Motion {
    fn overlays(&self) -> impl Iterator<Item = &Overlay> {
        self.toasts.iter().map(|toast| &toast.overlay).chain([
            &self.history,
            &self.native_menu,
            &self.dialog,
            &self.menu,
            &self.inline,
            &self.hint,
            &self.tooltip,
        ])
    }
    pub(super) fn exits(&self) -> Vec<AnyElement> {
        self.overlays().filter_map(Overlay::exit).collect()
    }
    pub(super) fn cuts(&self) -> Vec<PopupMask> {
        self.overlays()
            .filter(|o| o.closing())
            .flat_map(|o| o.masks.iter().map(move |m| m.motion(o.pose())))
            .collect()
    }
}

impl Workspace {
    /// Scope transitions to structural changes. Typing, plugin revisions, scrolling and focus
    /// changes within an existing split must never restart an entrance.
    pub(super) fn begin_motion(&mut self, window: &Window, cx: &App) -> Pose {
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let project = self.projects.active_project();
        let modal_manager = self.plugins.open && !self.docked_plugins();
        let manager = if modal_manager {
            self.motion.page.as_ref().is_some_and(|p| p.manager)
        } else {
            self.docked_plugins()
        };
        let page = Page {
            project: project.map(|p| (p.plugin_scope, p.active_page())),
            plugin: self.plugins.surface.key.clone(),
            // Titles and the layout inside a retained panel may change on every selection.
            native: self.native_overlay().map(|panel| panel.frame().id.clone()),
            settings: self.settings.is_some(),
            manager,
            picker: self.file_picker.is_some(),
        };
        let viewport = (
            window.viewport_size(),
            window.scale_factor(),
            self.metrics.cw,
            self.metrics.lh,
        );
        let motion = &mut self.motion;
        let resize = motion.viewport != Some(viewport);
        let immediate = resize || cx.reduce_motion();
        let changed = motion.page.as_ref() != Some(&page);
        if changed || resize {
            let entry = if immediate {
                1.
            } else if motion.entry.active(now) {
                motion.entry.at(now)
            } else {
                // The previous page has already unmounted. Avoid a blank first frame.
                0.25
            };
            *motion = Motion {
                page: Some(page),
                viewport: Some(viewport),
                entry: Tween::settled(entry),
                caption: motion.caption,
                controls: std::mem::take(&mut motion.controls),
                ..Default::default()
            };
        }
        let duration = if immediate {
            0.
        } else {
            Effect::Page.duration(true)
        };
        motion.entry.retarget(1., now, duration);
        if motion.entry.active(now) {
            window.request_animation_frame();
        }
        Effect::Page.pose(motion.entry.at(now))
    }
}
