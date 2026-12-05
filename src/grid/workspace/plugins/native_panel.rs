//! Route built-in and plugin native windows through common rendering, input and scrolling.

use super::*;
use crate::grid::windows::native_panel::{Effect, NativePanel};
use crate::grid::workspace::viewport::CursorSpace;
use gpui::{ClipboardItem, InteractiveElement, ScrollEvent};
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::grid::workspace::native_test;
    use anyhow::{Context as _, Result, ensure};
    use gpui::AppContext;
    use nanobug::plugins::session;
    use nanobug_plugin_sdk::{GridSurface, Instance};
    use std::{collections::BTreeMap, sync::Arc};

    /// A transparent native panel replaces editor and Explorer pixels instead of tinting them.
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_panel_uses_window_material_without_underlying_editor_pixels() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        std::fs::create_dir(&project)?;
        let file = project.join("visible-underlay.txt");
        std::fs::write(&file, "UNDERLYING EDITOR MUST STAY HIDDEN\n".repeat(80))?;
        let options = session::Options::take(
            &mut vec![
                "--plugin-profile".into(),
                temp.path().join("profile").into_os_string(),
                "--no-plugins".into(),
            ],
            temp.path(),
        )?;
        native_test::run_async_visible(
            project,
            options,
            |workspace| workspace.plugins.options = None,
            async move |handle, app| {
                let _keep_project = temp;
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(gpui::size(gpui::px(920.), gpui::px(580.)))
                })?;
                // Win32 applies the client size on a later foreground message.
                app.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let area = app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<_> {
                        workspace.open(file, window, cx);
                        let project = workspace.projects.active().plugin_scope;
                        let key = session::Key {
                            namespace: "native-background-test".into(),
                            instance: Instance { project, module: "panel".into() },
                        };
                        let frame = serde_json::from_value(serde_json::json!({
                            "id":"background", "layout":{"type":"pane", "id":"empty"},
                            "panes":[{"id":"empty", "title":"Native panel", "content":{"type":"label", "text":""}}]
                        }))?;
                        let surface = session::Surface {
                            generation: 1,
                            revision: 1,
                            frame: Arc::new(GridSurface { panel: Some(frame), ..Default::default() }),
                            drawing: None,
                            draft: String::new(),
                        };
                        workspace.plugins.view = Arc::new(session::View {
                            surfaces: BTreeMap::from([(key.clone(), surface.clone())]),
                            ..Default::default()
                        });
                        workspace.plugins.active = Some(project);
                        workspace.plugins.surface.attach(key, &surface, true);
                        workspace.sync(window, cx);
                        let area = workspace.plugin_surface_area().context("native area")?;
                        let metrics = workspace.metrics;
                        let scale = window.scale_factor();
                        let device = |value: gpui::Pixels| (f32::from(value) * scale).round() as u32;
                        let content = Rect { x: area.x + 3, y: area.y + 3, w: area.w.saturating_sub(6), h: area.h.saturating_sub(6) }.pixels(metrics);
                        Ok((device(content.left()), device(content.top()), device(content.right()), device(content.bottom())))
                    })
                })??;
                let image = app.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })??;
                let (left, top, right, bottom) = area;
                ensure!(
                    left > 1 && top < bottom && right < image.width() && bottom < image.height(),
                    "native content bounds {left},{top}..{right},{bottom} exceed captured image {}x{}",
                    image.width(), image.height()
                );
                let material = image.get_pixel(1, (top + bottom) / 2);
                for y in top..bottom {
                    for x in left..right {
                        ensure!(
                            image.get_pixel(x, y) == material,
                            "native panel adds a background or leaks underlying content at {x},{y}"
                        );
                    }
                }
                Ok(())
            },
        )
    }
}

impl Workspace {
    /// Borrow the active native panel with its independent `spacing`, metrics, mappings and clock.
    /// `apply` receives shared host services without cloning their retained caches.
    fn with_native_overlay<R>(
        &mut self,
        apply: impl FnOnce(&mut NativePanel, &crate::ui::text::TextSpacing, Metrics, &nanobug::vim::InputMappings, f64) -> R,
    ) -> Option<R> {
        let panel = if let Some(conflict) = &mut self.file_changes.conflict {
            &mut conflict.window.panel
        } else if let Some(history) = &mut self.file_history.window {
            &mut history.panel
        } else if !self.plugins.open {
            self.plugins.surface.native_mut()?
        } else {
            return None;
        };
        Some(apply(panel, &self.spacing, self.metrics, &self.input_mappings,
            self.scroll_epoch.elapsed().as_secs_f64()))
    }

    /// Capture the focused native viewport without exposing its retained state to other windows.
    fn native_cursor_scroll(&self) -> Option<NativeCursorScroll> {
        if !self.native_overlay_focused() || self.plugins.open {
            return None;
        }
        let viewport = self.native_overlay()?.cursor_viewport(self.metrics)?;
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
        let Some(viewport) = self.native_overlay()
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

    /// Layout built-in history first; only explicitly invoked plugin panels may otherwise attach.
    pub(in crate::grid::workspace) fn sync_native_plugin_panel(&mut self) {
        if self.builtin_native_open() {
            if let Some(area) = self.plugin_surface_area()
                && let Some(panel) = self.native_overlay_mut()
            {
                panel.layout(area);
            }
            return;
        }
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
                && !self.native_overlay()
                    .is_some_and(|panel| panel.pending_open_file())
            {
                self.close_plugin_surface();
            }
        }
        if let Some(area) = self.plugin_surface_area()
            && let Some(panel) = self.native_overlay_mut()
        {
            panel.layout(area);
        }
        let effects = self.native_overlay_mut()
            .map(|panel| panel.take_effects())
            .unwrap_or_default();
        self.native_plugin_effects(effects);
        if let Some(key) = self.plugins.surface.key.clone()
            && let Some(message) = self.native_overlay_mut().and_then(|panel| panel.take_notice())
        {
            self.warn_native_panel(key, message);
        }
    }

    /// Queue built-in history operations or send plugin actions through their published revisions.
    fn native_plugin_effects(&mut self, effects: Vec<Effect>) {
        if let Some(conflict) = &mut self.file_changes.conflict {
            conflict.window.pending.extend(effects);
            return;
        }
        if let Some(history) = &mut self.file_history.window {
            history.pending.extend(effects);
            return;
        }
        for effect in effects {
            match effect {
                Effect::Action {
                    pane,
                    action,
                    argument,
                } => {
                    if let Some(panel) = self.native_overlay_mut() {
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
        if self.plugins.open || self.native_overlay().is_none() {
            return false;
        }
        if event.keystroke.key == "f4" && event.keystroke.modifiers.alt {
            return false;
        }
        self.sync_native_plugin_panel();
        if self.file_history.window.as_mut().is_some_and(|history| history.prompt_key(&event.keystroke)) {
            self.plugin_refresh(window, cx);
            self.refresh_footer(cx);
            return true;
        }
        let scroll = self.native_cursor_scroll();
        let key = &event.keystroke;
        if key.key == "f6" {
            let composing = self.native_overlay()
                .and_then(|panel| panel.editor())
                .is_some_and(|editor| !editor.composition().is_empty());
            if !event.is_held && !composing {
                self.cycle_cursor_effect(key.modifiers.shift, window, cx);
            }
            return true;
        }
        let clipboard = (key.modifiers.control || key.modifiers.platform)
            && key.key == "v"
            && self.native_overlay().is_some_and(|panel| {
                panel.accepts_text()
                    && (key.modifiers.platform
                        || key.modifiers.shift
                        || panel
                            .editor()
                            .is_some_and(|editor| !editor.vim().mode.is_insert()))
            });
        if clipboard {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                let effects = self.native_overlay_mut().unwrap().paste(&text);
                self.native_plugin_effects(effects);
                self.advance_native_plugin(ScrollInput::Reveal, ScrollInput::Reveal, cx);
            }
            self.plugin_refresh(window, cx);
            self.refresh_footer(cx);
            return true;
        }
        let root = self.projects.active().root.clone();
        let effects = self.with_native_overlay(|panel, spacing, _, _, now| {
                panel.key(
                    &event.keystroke,
                    spacing,
                    &root,
                    now,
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
        if self.plugins.open || self.native_overlay().is_none() {
            return false;
        }
        let effects = self.native_overlay_mut().unwrap().text(text);
        self.native_plugin_effects(effects);
        self.advance_native_plugin(ScrollInput::Reveal, ScrollInput::Reveal, cx);
        self.plugin_refresh(window, cx);
        self.refresh_footer(cx);
        true
    }

    /// Forward native click counts so lists can distinguish selection from double-click activation.
    pub(in crate::grid::workspace) fn native_plugin_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.plugins.open || self.native_overlay().is_none() {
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
        if !self.builtin_native_open() {
            self.plugins.surface.focused = true;
        }
        window.focus(&self.focus_handle, cx);
        let scroll = self.native_cursor_scroll();
        let effects = self.with_native_overlay(|panel, spacing, metrics, _, now| {
            panel.layout(area);
            panel.press(event.position, event.click_count, metrics, spacing, now)
        }).unwrap_or_default();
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
        if self.plugins.open || self.native_overlay().is_none() {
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
            let delta = self.with_native_overlay(|panel, _, metrics, _, _| {
                panel.wheel_columns_at(event.position, metrics, delta)
            }).unwrap_or(0);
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
        let effects = self.with_native_overlay(|panel, spacing, metrics, _, now| {
            panel.scroll_at(
                event.position,
                metrics,
                spacing,
                rows,
                columns,
                now,
            )
        }).unwrap_or_default();
        self.native_plugin_effects(effects);
        self.follow_native_cursor_scroll(scroll, cx);
        self.cursor
            .update(cx, |cursor, cx| cursor.activity(window, cx));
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
        let Some(()) = self.with_native_overlay(|panel, spacing, _, _, now| {
            panel.layout(area);
            panel.advance(spacing, rows, columns, now);
        }) else {
            return false;
        };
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
        let changed = self.with_native_overlay(|panel, spacing, metrics, _, _| {
            panel.drag(event.position, metrics, spacing)
        }).unwrap_or(false);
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
        self.sync_native_preview_syntax(window, cx);
        if !self.builtin_native_open() && let Some(path) = self.native_overlay_mut()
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
                Ok(_) => self.native_overlay_mut()?
                    .set_error("文件不存在，无法打开当前工作区文件".into()),
                Err(error) => self.native_overlay_mut()?
                    .set_error(error.to_string()),
            }
            self.refresh_footer(cx);
        }
        let area = self.plugin_surface_area()?;
        let mut clip = area.pixels(self.metrics);
        clip.size.height = (self.footer_bounds().top() - clip.top()).max(gpui::px(0.));
        let scroll = self.native_cursor_scroll();
        let layers = self.with_native_overlay(|panel, spacing, metrics, mappings, now| {
            panel.layout(area);
            panel.advance(spacing, ScrollInput::Advance, ScrollInput::Advance, now);
            panel.layers(metrics, spacing, mappings, cx)
        })?;
        self.follow_native_cursor_scroll(scroll, cx);
        // New native layers must exist before the cursor selects its drawing/effect owner.
        self.update_cursor(window, cx);
        self.schedule_scroll(window, cx);
        Some(
            div()
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .children(layers.into_iter().enumerate().filter_map(|(index, mut layer)| {
                    layer.clip = Some(layer.clip.unwrap_or(layer.bounds).intersect(&clip));
                    // Filename previews split neighboring retained layers into independently cached strips.
                    super::super::view::layer_element(layer, window).map(|element| {
                        div()
                            .id(("native-panel-layer", index))
                            .absolute()
                            .left_0()
                            .top_0()
                            .size_full()
                            .child(element)
                    })
                }))
                .into_any_element(),
        )
    }
}
