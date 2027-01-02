//! Project activity selection and drag ordering shared by all project tabs.
mod commands;
pub(super) use commands::{default_bindings, register_commands};
use nanobug::commands::{Call, CommandResult, Execution, Failure, Source};
use serde_json::json;
mod shortcuts;
#[cfg(test)]
mod tests;
mod view;

use super::{Workspace, layout::Focus};
use crate::ui::components::grid_view::GridView;
use gpui::{Bounds, Context, MouseMoveEvent, Pixels, Point, ScrollEvent, Window, point, px, size};
use nanobug::{animation::scroll::ScrollInput, app_data::settings, i18n, plugins::session::Key};
use nanobug_plugin_sdk::ActivityIcon;
use std::path::PathBuf;

const SPLIT: &str = "|";
const ORDER: &str = "activity_order";
const DEFAULT_ORDER: [&str; 5] = ["files", "file_history", SPLIT, "plugins", "settings"];
const VERTICAL_INSET: f32 = 12.;
const PANE_GAP: f32 = 4.;

/// Keep the pane gap fixed and retain one third of the outer margin after rounding.
pub(super) fn pane_origin(width: Pixels, inset: Pixels) -> Pixels {
    if width == px(0.) {
        return inset;
    }
    let gap = px(PANE_GAP);
    width + gap + (inset - gap) / 3.
}

/// Anchor to the actual grid edge, including the remainder of whole-column rounding.
fn button_bounds(area: Bounds<Pixels>, width: Pixels) -> Bounds<Pixels> {
    // Keep one full button reachable when the window is very short.
    let inset = px(VERTICAL_INSET).min(((area.size.height - width) / 2.).max(px(0.)));
    Bounds::new(
        point(area.left() - width - px(PANE_GAP), area.top() + inset),
        size(width, area.size.height - inset * 2.),
    )
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Action {
    Files,
    History,
    Plugins,
    Settings,
    Command(Key, String, ActivityIcon),
}

impl Action {
    fn id(&self) -> String {
        match self {
            Self::Files => "files".into(),
            Self::History => "file_history".into(),
            Self::Plugins => "plugins".into(),
            Self::Settings => "settings".into(),
            Self::Command(key, id, _) => format!("{}/{id}", key.namespace),
        }
    }
}

pub(super) struct Button {
    pub(super) action: Action,
    pub(super) title: String,
    pub(super) enabled: bool,
}

struct Press {
    scope: u64,
    order: Vec<String>,
    start: Point<Pixels>,
    action: Action,
    dragging: bool,
    position: Point<Pixels>,
}

#[derive(Default)]
pub(super) struct ActivityBar {
    plugin_keys: Vec<commands::Shortcut>,
    path: Option<PathBuf>,
    // Retain positions even when the active project lacks a particular plugin.
    order: Vec<String>,
    press: Option<Press>,
    alt_held: bool,
    pub(super) tooltip_title: String,
    pub(super) tooltip: Option<(gpui::EntityId, Bounds<Pixels>)>,
    scroll: GridView,
    wheel: f32,
}

impl ActivityBar {
    pub(super) fn new(portable: bool) -> Self {
        let path = portable.then(|| settings::path().ok()).flatten();
        Self::from_path(path)
    }

    fn from_path(path: Option<PathBuf>) -> Self {
        let mut order = path
            .as_deref()
            .and_then(|path| {
                settings::read_ui(path, |ui| {
                    ui.get(ORDER)?
                        .as_array()?
                        .iter()
                        .map(|v| v.as_str().map(str::to_owned))
                        .collect::<Option<Vec<_>>>()
                })
                .ok()
                .flatten()
                .flatten()
            })
            .filter(|ids| {
                ["files", "plugins", SPLIT, "settings"]
                    .iter()
                    .all(|id| ids.iter().any(|s| s == id))
                    && ids.iter().collect::<std::collections::HashSet<_>>().len() == ids.len()
            })
            .unwrap_or_else(|| DEFAULT_ORDER.map(String::from).into());
        // Upgrade saved orders without moving any of the user's existing buttons.
        if !order.iter().any(|id| id == "file_history")
            && let Some(files) = order.iter().position(|id| id == "files")
        {
            order.insert(files + 1, "file_history".into());
        }
        Self {
            path,
            order,
            ..Self::default()
        }
    }

    pub(super) fn scrolling(&self) -> bool {
        self.scroll.is_active()
    }

    fn rank(&self, id: &str) -> usize {
        self.order
            .iter()
            .position(|s| s == id)
            .unwrap_or(self.order.len())
    }

    fn arrange(&mut self, buttons: &mut [Button]) -> usize {
        for button in buttons.iter() {
            let id = button.action.id();
            if !self.order.contains(&id) {
                self.order.insert(self.rank(SPLIT), id);
            }
        }
        buttons.sort_by_cached_key(|b| self.rank(&b.action.id()));
        buttons.partition_point(|b| self.rank(&b.action.id()) < self.rank(SPLIT))
    }

    fn place(&mut self, id: String, before: Option<&str>) -> CommandResult<()> {
        if before == Some(&id) {
            return Ok(());
        }
        let mut next = self.order.clone();
        next.retain(|s| s != &id);
        let index = before
            .and_then(|next_id| next.iter().position(|v| v == next_id))
            .unwrap_or(next.len());
        next.insert(index, id);
        self.commit_order(next)
    }

    fn commit_order(&mut self, next: Vec<String>) -> CommandResult<()> {
        if self.order == next {
            return Ok(());
        }
        if let Some(path) = &self.path {
            let values = next
                .iter()
                .map(String::as_str)
                .collect::<toml_edit::Array>();
            settings::save_ui_value(path, ORDER, values.into())
                .map_err(|_| Failure::failed("activity_order_write_failed"))?;
        }
        self.order = next;
        Ok(())
    }

    /// Keep the slots of plugins discovered after this gesture. Hidden entries
    /// are retained by identifier, including across disable and reinstall.
    pub(super) fn replay_order(
        &mut self,
        expected: &[String],
        destination: &[String],
    ) -> CommandResult<()> {
        let mut next = self.order.clone();
        let mut slots = next.iter_mut().filter(|id| expected.contains(id));
        for (old, new) in expected.iter().zip(destination) {
            let item = slots
                .next()
                .filter(|item| *item == old)
                .ok_or_else(|| Failure::unavailable("stale_layout"))?;
            item.clone_from(new);
        }
        self.commit_order(next)
    }
}

struct Layout {
    bounds: Bounds<Pixels>,
    step: Pixels,
    offset: f32,
    buttons: Vec<Button>,
    split: usize,
    capacity: usize,
}

impl Layout {
    fn top(&self, index: usize) -> Pixels {
        let gap = if index < self.split {
            0
        } else {
            self.capacity.saturating_sub(self.buttons.len())
        };
        self.step * ((index + gap) as f32 - self.offset)
    }

    fn hit(&self, position: Point<Pixels>) -> Option<&Button> {
        if !self.bounds.contains(&position) {
            return None;
        }
        let y = position.y - self.bounds.top();
        self.buttons
            .iter()
            .enumerate()
            .find(|(i, _)| {
                let top = self.top(*i);
                y >= top && y < top + self.step
            })
            .map(|(_, b)| b)
    }

    // The free space is split between appending to the top and prepending to the bottom.
    fn insertion(&self, position: Point<Pixels>) -> Option<(Option<String>, Pixels)> {
        if !self.bounds.contains(&position) {
            return None;
        }
        let y = position.y - self.bounds.top();
        let upper_end = self.step * (self.split as f32 - self.offset);
        let lower_start = self.top(self.split);
        let upper = y < (upper_end + lower_start) / 2.;
        let range = if upper {
            0..self.split
        } else {
            self.split..self.buttons.len()
        };
        for i in range {
            if y < self.top(i) + self.step / 2. {
                return Some((Some(self.buttons[i].action.id()), self.top(i)));
            }
        }
        Some(if upper {
            (Some(SPLIT.to_owned()), upper_end)
        } else {
            (None, self.top(self.buttons.len()))
        })
    }
}

impl Workspace {
    pub(super) fn activity_width(&self) -> f32 {
        if self.projects.manager_available()
            && !self.screen_fullscreen()
            && self.fullscreen_editor().is_none()
        {
            (self.metrics.font_size * 2.5).clamp(36., 56.)
        } else {
            0.
        }
    }

    pub(super) fn activity_bounds(&self) -> Option<Bounds<Pixels>> {
        let width = self.activity_width();
        let area = self
            .layout
            .visible_region(self.layout.pane_area())
            .pixels(self.metrics);
        (width > 0. && area.size.height > px(0.)).then(|| button_bounds(area, px(width)))
    }

    fn activity_buttons(&self) -> Vec<Button> {
        let mut buttons = vec![
            Button {
                action: Action::Files,
                title: i18n::text("manager.title").into(),
                enabled: true,
            },
            Button {
                action: Action::History,
                title: i18n::text("file_history.title").into(),
                enabled: true,
            },
            Button {
                action: Action::Plugins,
                title: i18n::text("plugin_manager.title").into(),
                enabled: self.plugins.session.is_some(),
            },
            Button {
                action: Action::Settings,
                title: i18n::text("settings.title").into(),
                enabled: true,
            },
        ];
        self.append_plugin_activities(&mut buttons);
        buttons
    }

    fn activity_layout(&mut self, input: ScrollInput) -> Option<Layout> {
        let bounds = self.activity_bounds()?;
        let mut buttons = self.activity_buttons();
        let split = self.activity.arrange(&mut buttons);
        let capacity = ((bounds.size.height / bounds.size.width).floor() as usize).max(1);
        let step = bounds.size.height / capacity as f32;
        self.activity.scroll.y_mut().track_rows(
            input,
            None,
            capacity,
            buttons.len(),
            self.scroll_epoch.elapsed().as_secs_f64(),
        );
        Some(Layout {
            bounds,
            step,
            capacity,
            buttons,
            split,
            offset: self.activity.scroll.y().position(),
        })
    }

    pub(super) fn advance_activity(&mut self, input: ScrollInput) {
        if self.activity.scrolling() {
            self.activity_layout(input);
        }
    }

    pub(super) fn activity_wheel(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_switch_activity()
            || !self
                .activity_bounds()
                .is_some_and(|b| b.contains(&event.position))
        {
            return false;
        }
        self.activity.wheel -=
            f32::from(event.delta.pixel_delta(px(self.metrics.lh)).y) / self.metrics.lh;
        let rows = self.activity.wheel.trunc() as isize;
        self.activity.wheel -= rows as f32;
        if rows != 0 {
            self.run_user_command(
                "activity.scroll",
                json!({"rows":rows}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
        }
        true
    }

    pub(super) fn activity_down(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.activity.press = None;
        if !self
            .activity_bounds()
            .is_some_and(|b| b.contains(&position))
        {
            return false;
        }
        if self.can_switch_activity()
            && let Some(layout) = self.activity_layout(ScrollInput::Advance)
            && let Some(button) = layout.hit(position)
        {
            self.activity.press = Some(Press {
                scope: self.projects.active().plugin_scope,
                order: self.activity.order.clone(),
                start: position,
                action: button.action.clone(),
                dragging: false,
                position,
            });
            cx.notify();
        }
        true
    }

    pub(super) fn activity_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let Some(press) = &mut self.activity.press else {
            return false;
        };
        if !event.dragging() {
            self.activity.press = None;
        } else {
            press.position = event.position;
            press.dragging |= (press.start - event.position).magnitude() > 4.;
        }
        cx.notify();
        true
    }

    pub(super) fn activity_up(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(press) = self.activity.press.take() else {
            return false;
        };
        cx.notify();
        if !self.can_switch_activity() {
            return true;
        }
        let Some(layout) = self.activity_layout(ScrollInput::Advance) else {
            return true;
        };
        if press.scope != self.projects.active().plugin_scope || press.order != self.activity.order
        {
            return true;
        }
        if press.dragging || (press.start - position).magnitude() > 4. {
            if layout.buttons.iter().any(|b| b.action == press.action)
                && let Some((before, _)) = layout.insertion(position)
            {
                let mut args = json!({"id":press.action.id()});
                if let Some(before) = before {
                    args["before"] = before.into();
                }
                self.run_user_command(
                    "activity.move",
                    args,
                    Call::user(Source::Pointer),
                    window,
                    cx,
                );
            }
        } else if layout
            .hit(position)
            .is_some_and(|b| b.enabled && b.action == press.action)
        {
            self.click_activity(press.action, window, cx);
        }
        true
    }

    fn activate_activity(
        &mut self,
        action: Action,
        request: &nanobug::commands::Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        let call = request.call.clone();
        let done = || Execution::success(serde_json::Value::Null);
        if self.file_history.window.is_some() {
            if matches!(action, Action::History) {
                return done();
            }
            self.file_history.close();
        }
        if self.settings.is_some() {
            if matches!(action, Action::Settings) {
                return done();
            }
            if !self.leave_settings(window, cx) {
                return Execution::failure(Failure::cancelled());
            }
        }
        // A plugin command may toggle its panel. Re-selecting the visible activity must
        // preserve the panel and its input state without invoking the command again.
        if let Action::Command(key, id, _) = &action
            && self.plugin_activity_selected(key, id)
            && !self.plugin_activity_pending(key, id)
        {
            return done();
        }
        if self.docked_plugins() && !matches!(action, Action::Plugins) {
            self.finish_plugin_prompt(true, window, cx);
            self.plugins.composition.clear();
            self.plugins.open = false;
        }
        self.cancel_pending_pane_input();
        self.dismiss_sequence_hint(cx);
        self.finish_terminal_normal(window, cx);
        match action {
            Action::History => self.execute_command(
                "history.open",
                json!({"source":"explorer"}),
                call,
                window,
                cx,
            ),
            Action::Plugins if self.plugins.open => done(),
            Action::Plugins => self.execute_command(
                "plugins.open_manager",
                json!({}),
                call.with_target(Default::default()),
                window,
                cx,
            ),
            Action::Files => self.execute_command("explorer.focus", json!({}), call, window, cx),
            Action::Settings => self.execute_command(
                "settings.open",
                json!({}),
                call.with_target(Default::default()),
                window,
                cx,
            ),
            Action::Command(key, id, _) => {
                let result = self.open_plugin_activity(key, id, request, window, cx);
                self.plugin_refresh(window, cx);
                result
            }
        }
    }
}
