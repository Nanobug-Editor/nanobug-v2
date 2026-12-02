//! Bind generic native plugin windows to Session revisions and workspace services.

use super::*;
use crate::grid::windows::plugin_surface::native::Effect;
use crate::grid::workspace::viewport::CursorSpace;
use gpui::{ClipboardItem, ScrollEvent};
use nanobug::animation::scroll::ScrollInput;

/// Scroll origin captured before a native pane processes an input or advances an animation frame.
struct NativeCursorScroll {
    /// The retained drawing layer also identifies the independent cursor coordinate space.
    panel: gpui::EntityId,
    /// Vertical scroll position in display rows.
    row: f32,
    /// Horizontal scroll position in visual grid columns.
    column: f32,
}

impl Workspace {
    /// Capture the focused native viewport without exposing its retained state to other windows.
    fn native_cursor_scroll(&self) -> Option<NativeCursorScroll> {
        if !self.plugins.surface.focused || self.plugins.open {
            return None;
        }
        let viewport = self.plugins.surface.native()?.cursor_viewport(self.metrics)?;
        Some(NativeCursorScroll {
            panel: viewport.panel.entity_id(),
            row: viewport.scroll?.position(),
            column: viewport.columns.map_or(0., |columns| columns.position()),
        })
    }

    /// Rebase the shared animation by the same viewport displacement that moved native text.
    fn follow_native_cursor_scroll(
        &self,
        previous: Option<NativeCursorScroll>,
        cx: &mut Context<Self>,
    ) {
        let Some(previous) = previous else {
            return;
        };
        if self.last_cursor_space != Some(CursorSpace::NativePlugin(previous.panel)) {
            return;
        }
        let Some(viewport) = self
            .plugins
            .surface
            .native()
            .and_then(|panel| panel.cursor_viewport(self.metrics))
        else {
            return;
        };
        let Some(rows) = viewport
            .scroll
            .filter(|_| viewport.panel.entity_id() == previous.panel)
        else {
            return;
        };
        self.follow_cursor_scroll(
            rows,
            rows.position() - previous.row,
            viewport
                .columns
                .map(|columns| (columns, columns.position() - previous.column)),
            cx,
        );
    }

    /// Attach only an explicitly invoked native panel; background publications cannot steal focus.
    pub(in crate::grid::workspace) fn sync_native_plugin_panel(&mut self) {
        self.plugins.surface.retain_native(|key| {
            self.plugins
                .view
                .surfaces
                .get(key)
                .is_some_and(|surface| surface.frame.panel.is_some())
        });
        if let Some((key, previous)) = self.plugins.pending_native_open.clone()
            && Some(key.instance.project) == self.plugins.active
            && let Some(surface) = self.plugins.view.surfaces.get(&key)
            && surface.revision != previous
            && surface
                .frame
                .panel
                .as_ref()
                .is_some_and(|panel| !panel.closed)
        {
            self.plugins.surface.attach(key, surface, true);
            self.plugins.open = false;
            self.plugins.pending_native_open = None;
        }
        if let Some(key) = self.plugins.surface.key.clone()
            && let Some(surface) = self.plugins.view.surfaces.get(&key)
        {
            self.plugins.surface.sync_native(surface);
            if surface
                .frame
                .panel
                .as_ref()
                .is_some_and(|panel| panel.closed)
                && !self
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.pending_open_file())
            {
                self.close_plugin_surface();
            }
        }
        if let Some(area) = self.plugin_surface_area()
            && let Some(panel) = self.plugins.surface.native_mut()
        {
            panel.layout(area);
        }
        let effects = self
            .plugins
            .surface
            .native_mut()
            .map(|panel| panel.take_effects())
            .unwrap_or_default();
        self.native_plugin_effects(effects);
    }

    /// Send semantic pane operations through the current published ownership and revision.
    fn native_plugin_effects(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Action {
                    pane,
                    action,
                    argument,
                } => {
                    if let Some(panel) = self.plugins.surface.native_mut() {
                        panel.lock_action(&action);
                    }
                    let Some(key) = self.plugins.surface.key.clone() else {
                        continue;
                    };
                    let Some(surface) = self.plugins.view.surfaces.get(&key) else {
                        continue;
                    };
                    let Some(panel) = &surface.frame.panel else {
                        continue;
                    };
                    self.plugins.send(Action::PanelAction {
                        key,
                        generation: surface.generation,
                        surface_revision: surface.revision,
                        panel_id: panel.id.clone(),
                        panel_revision: panel.revision,
                        pane,
                        action,
                        argument,
                    });
                }
                Effect::Draft(text) => {
                    self.plugins.surface.draft = text;
                    self.plugins.request_draft();
                }
                Effect::Clipboard(_) => {}
                Effect::Close => self.close_plugin_surface(),
            }
        }
    }

    /// Route command keys to native panes before the legacy one-line surface input.
    pub(in crate::grid::workspace) fn native_plugin_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.plugins.open || self.plugins.surface.native().is_none() {
            return false;
        }
        if event.keystroke.key == "f4" && event.keystroke.modifiers.alt {
            return false;
        }
        self.sync_native_plugin_panel();
        let scroll = self.native_cursor_scroll();
        let key = &event.keystroke;
        if key.key == "f6" {
            let composing = self
                .plugins
                .surface
                .native()
                .and_then(|panel| panel.editor())
                .is_some_and(|editor| !editor.composition().is_empty());
            if !event.is_held && !composing {
                self.cycle_cursor_effect(key.modifiers.shift, window, cx);
            }
            return true;
        }
        let clipboard = (key.modifiers.control || key.modifiers.platform)
            && key.key == "v"
            && self.plugins.surface.native().is_some_and(|panel| {
                panel.accepts_text()
                    && (key.modifiers.platform
                        || key.modifiers.shift
                        || panel
                            .editor()
                            .is_some_and(|editor| !editor.vim().mode.is_insert()))
            });
        if clipboard {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                let effects = self.plugins.surface.native_mut().unwrap().paste(&text);
                self.native_plugin_effects(effects);
                self.advance_native_plugin(ScrollInput::Reveal, ScrollInput::Reveal, cx);
            }
            self.plugin_refresh(window, cx);
            self.refresh_footer(cx);
            return true;
        }
        let root = self.projects.active().root.clone();
        let effects = self
            .plugins
            .surface
            .native_mut()
            .map(|panel| {
                panel.key(
                    &event.keystroke,
                    &self.spacing,
                    &root,
                    self.scroll_epoch.elapsed().as_secs_f64(),
                )
            })
            .unwrap_or_default();
        for effect in &effects {
            if let Effect::Clipboard(text) = effect {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            }
        }
        self.native_plugin_effects(effects);
        self.follow_native_cursor_scroll(scroll, cx);
        self.cursor
            .update(cx, |cursor, cx| cursor.activity(window, cx));
        self.plugin_refresh(window, cx);
        self.refresh_footer(cx);
        true
    }

    /// Commit confirmed system-IME text into the focused Vim editor and durable draft store.
    pub(in crate::grid::workspace) fn native_plugin_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.plugins.open || self.plugins.surface.native().is_none() {
            return false;
        }
        let effects = self.plugins.surface.native_mut().unwrap().text(text);
        self.native_plugin_effects(effects);
        self.advance_native_plugin(ScrollInput::Reveal, ScrollInput::Reveal, cx);
        self.plugin_refresh(window, cx);
        self.refresh_footer(cx);
        true
    }

    /// Clicks use native component hit geometry, sharing activation callbacks with Enter.
    pub(in crate::grid::workspace) fn native_plugin_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.plugins.open || self.plugins.surface.native().is_none() {
            return false;
        }
        let Some(area) = self.plugin_surface_area() else {
            return false;
        };
        let (x, y) = self.metrics.cell(event.position);
        if !area.contains(x, y) {
            return false;
        }
        // Native clicks bypass the legacy field handler, so reclaim both input ownership layers here.
        self.plugins.surface.focused = true;
        window.focus(&self.focus_handle, cx);
        let scroll = self.native_cursor_scroll();
        let panel = self.plugins.surface.native_mut().unwrap();
        panel.layout(area);
        let effects = panel.press(
            event.position,
            self.metrics,
            &self.spacing,
            self.scroll_epoch.elapsed().as_secs_f64(),
        );
        self.native_plugin_effects(effects);
        self.follow_native_cursor_scroll(scroll, cx);
        self.cursor
            .update(cx, |cursor, cx| cursor.activity(window, cx));
        self.plugin_refresh(window, cx);
        true
    }

    /// Smooth scroll input belongs exclusively to the native panel while it covers the workspace.
    pub(in crate::grid::workspace) fn native_plugin_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.plugins.open || self.plugins.surface.native().is_none() {
            return false;
        }
        let Some(area) = self.plugin_surface_area() else {
            return false;
        };
        let (x, y) = self.metrics.cell(event.position);
        if !area.contains(x, y) {
            return false;
        }
        let pixels = event.delta.pixel_delta(gpui::px(self.metrics.cw));
        let horizontal = event.modifiers.shift || pixels.x != gpui::px(0.);
        let (rows, columns) = if horizontal {
            let delta = f32::from(if pixels.x != gpui::px(0.) {
                pixels.x
            } else {
                pixels.y
            });
            let delta = self.plugins.surface.native_mut().map_or(0, |panel| {
                panel.wheel_columns_at(event.position, self.metrics, delta)
            });
            (
                ScrollInput::Advance,
                ScrollInput::Wheel(delta.saturating_neg()),
            )
        } else {
            (
                ScrollInput::Wheel(self.take_wheel_rows(event).saturating_neg()),
                ScrollInput::Advance,
            )
        };
        let scroll = self.native_cursor_scroll();
        if let Some(panel) = self.plugins.surface.native_mut() {
            panel.scroll_at(
                event.position,
                self.metrics,
                &self.spacing,
                rows,
                columns,
                self.scroll_epoch.elapsed().as_secs_f64(),
            );
        }
        self.follow_native_cursor_scroll(scroll, cx);
        self.plugin_refresh(window, cx);
        true
    }

    /// Advance only panel-owned animations; the covered ordinary editor remains stationary.
    pub(in crate::grid::workspace) fn advance_native_plugin(
        &mut self,
        rows: ScrollInput,
        columns: ScrollInput,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(area) = self.plugin_surface_area() else {
            return false;
        };
        let scroll = self.native_cursor_scroll();
        let Some(panel) = self.plugins.surface.native_mut() else {
            return false;
        };
        panel.layout(area);
        panel.advance(
            &self.spacing,
            rows,
            columns,
            self.scroll_epoch.elapsed().as_secs_f64(),
        );
        self.follow_native_cursor_scroll(scroll, cx);
        true
    }

    /// Preserve native Vim drag selection inside the plugin's independently clipped editor.
    pub(in crate::grid::workspace) fn drag_native_plugin(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !event.dragging() || self.plugins.open {
            return false;
        }
        let changed = self
            .plugins
            .surface
            .native_mut()
            .is_some_and(|panel| panel.drag(event.position, self.metrics, &self.spacing));
        if changed {
            self.advance_native_plugin(ScrollInput::Reveal, ScrollInput::Reveal, cx);
            self.plugin_refresh(window, cx);
        }
        changed
    }

    /// Draw native components using their existing editor/list layers and theme material.
    pub(in crate::grid::workspace) fn native_plugin_element(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.sync_native_plugin_panel();
        if let Some(path) = self
            .plugins
            .surface
            .native_mut()
            .and_then(|panel| panel.take_open_file())
        {
            let allowed = self.plugins.surface.key.as_ref().is_some_and(|key| {
                self.plugins.view.installed.iter().any(|record| {
                    record.release.manifest.identity().namespace() == key.namespace
                        && record.grants.contains(&Permission::ReadProject)
                })
            });
            let path = if allowed {
                nanobug::plugins::project_path(&self.projects.active().root, &path)
            } else {
                Err(anyhow::anyhow!("Plugin has no project read permission"))
            };
            match path {
                Ok(path) if path.is_file() => {
                    self.close_plugin_surface();
                    self.open(path, window, cx);
                    self.refresh_footer(cx);
                    return None;
                }
                Ok(_) => self
                    .plugins
                    .surface
                    .native_mut()?
                    .set_error("文件不存在，无法打开当前工作区文件".into()),
                Err(error) => self
                    .plugins
                    .surface
                    .native_mut()?
                    .set_error(error.to_string()),
            }
            self.refresh_footer(cx);
        }
        let area = self.plugin_surface_area()?;
        let mut clip = area.pixels(self.metrics);
        clip.size.height = (self.footer_bounds().top() - clip.top()).max(gpui::px(0.));
        let scroll = self.native_cursor_scroll();
        let panel = self.plugins.surface.native_mut()?;
        panel.layout(area);
        panel.advance(
            &self.spacing,
            ScrollInput::Advance,
            ScrollInput::Advance,
            self.scroll_epoch.elapsed().as_secs_f64(),
        );
        let layers = panel.layers(self.metrics, &self.spacing, &self.input_mappings, cx);
        self.follow_native_cursor_scroll(scroll, cx);
        // New native layers must exist before the cursor selects its drawing/effect owner.
        self.update_cursor(window, cx);
        let bounds = clip;
        self.schedule_scroll(window, cx);
        Some(
            div()
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .child(
                    div()
                        .absolute()
                        .left(bounds.origin.x)
                        .top(bounds.origin.y)
                        .w(bounds.size.width)
                        .h(bounds.size.height)
                        .bg(rgba(style(cx).panel())),
                )
                .children(layers.into_iter().filter_map(|mut layer| {
                    layer.clip = Some(layer.clip.unwrap_or(layer.bounds).intersect(&clip));
                    super::super::view::layer_element(layer, window)
                }))
                .into_any_element(),
        )
    }
}
