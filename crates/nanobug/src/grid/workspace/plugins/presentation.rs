//! Workspace adapter for presentation.

use super::*;
use crate::grid::windows::plugin_surface::native_field::NativeField;
use crate::grid::{render::GridLayer, workspace::view::layer_element};
use crate::ui::backdrop::BackdropRaster;
use gpui::{App, Bounds, Pixels};
use nanobug::plugins::session::Surface;
use nanobug::vim::Mode;
use std::rc::Rc;

/// Retained plugin layers remain visible while a dialog owns the keyboard and pointer.
pub(in crate::grid::workspace) struct PluginSurfaceBackdrop {
    surface: Surface,
    bounds: Bounds<Pixels>,
    panel: Entity<Panel>,
    field: Option<Rc<NativeField>>,
}

impl PluginSurfaceBackdrop {
    /// Paint the unmodified exterior without reactivating the guest input or its caret.
    pub(in crate::grid::workspace) fn element(&self, cx: &App) -> AnyElement {
        let input = self.field.as_ref().map(|field| field.clip);
        div()
            .absolute()
            .left(self.bounds.left())
            .top(self.bounds.top())
            .w(self.bounds.size.width)
            .h(self.bounds.size.height)
            .overflow_hidden()
            .bg(rgba(style(cx).panel()))
            .children(
                canvas::element(&self.surface, input, None)
                    .map(|canvas| canvas.absolute().left_0().top_0().size_full()),
            )
            .children(self.field.as_ref().map(|field| {
                super::native_field::element(field.clone(), self.bounds.origin, None, style(cx))
            }))
            .child(
                self.panel.clone().cached(
                    gpui::StyleRefinement::default()
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full(),
                ),
            )
            .into_any_element()
    }

    /// Replay the existing embedded scene, followed by its host input and grid chrome.
    pub(in crate::grid::workspace) fn stamp(
        &self,
        raster: &mut BackdropRaster<'_>,
        window: &Window,
        cx: &App,
    ) {
        raster.fill(self.bounds, style(cx).panel());
        canvas::stamp_backdrop(&self.surface, self.bounds, raster, window, cx);
        if let Some(field) = &self.field {
            field.stamp_backdrop(raster, style(cx));
        }
        self.panel
            .read(cx)
            .stamp_backdrop(self.bounds, self.bounds, raster, window, cx);
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::grid::workspace) struct ManagerRecipient {
    project: Option<u64>,
    opening: u64,
    package: Option<String>,
}

impl Workspace {
    /// Settings, browser entries and their replies belong to the original project and package.
    pub(in crate::grid::workspace) fn plugin_manager_recipient(&self) -> Option<ManagerRecipient> {
        let ui = &self.plugins;
        if !ui.open || ui.close_draft.is_some() || ui.outline.is_some() || ui.language.is_some() {
            return None;
        }
        Some(ManagerRecipient {
            project: self.projects.active_project().map(|p| p.plugin_scope),
            opening: ui.manager_opening,
            package: ui.manager.selected_namespace(&ui.row_context(None)),
        })
    }

    pub(in crate::grid::workspace) fn plugin_list_frame(
        &self,
    ) -> Option<crate::ui::update::HostPaint<crate::ui::update::ListFrame<rows::Row>>> {
        (self.plugins.open && self.plugin_manager_view().uses_plugin_list_layout())
            .then(|| self.plugins.manager.begin_list_frame())
            .flatten()
    }
    pub(in crate::grid::workspace) fn plugin_controls_frame(
        &self,
    ) -> Option<crate::ui::update::HostPaint<crate::grid::windows::plugin_manager::Cleanup>> {
        self.plugins
            .open
            .then(|| self.plugins.manager.begin_controls_frame())
            .flatten()
    }
    /// Only legacy grid and canvas surfaces have an opaque embedded panel.
    pub(in crate::grid::workspace) fn plugin_surface_backdrop(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<PluginSurfaceBackdrop> {
        if self.plugins.open || self.native_overlay().is_some() {
            return None;
        }
        let area = self.plugin_scene_area()?;
        let surface = self.displayed_plugin_surface()?.clone();
        let field = self.plugins.surface.build_layout(
            area,
            self.metrics,
            &surface,
            &self.plugins.composition,
            self.appearance,
            window,
        );
        let frame = self.plugins.surface.frame(
            area,
            &self.plugins.composition,
            self.metrics,
            &self.spacing,
            field.is_some(),
        );
        let panel = cx.new(|cx| {
            let mut panel = Panel::new(self.metrics);
            panel.set(frame, cx);
            panel
        });
        Some(PluginSurfaceBackdrop {
            surface,
            bounds: area.pixels(self.metrics),
            panel,
            field,
        })
    }

    /// The plugin manager and grid surface share one retained panel.
    pub(in crate::grid::workspace) fn plugin_panel(&self) -> &Entity<Panel> {
        &self.plugins.panel
    }

    /// Clip the base editor under document results so they can use the existing window material.
    pub(in crate::grid::workspace) fn document_results_area(&self) -> Option<Rect> {
        (self.plugins.open && (self.plugins.language.is_some() || self.plugins.outline.is_some()))
            .then(|| self.plugin_manager_area())
    }

    /// Ordinary package browsing occupies the pane grid. Keep operation dialogs modal.
    pub(in crate::grid::workspace) fn docked_plugins(&self) -> bool {
        let ui = &self.plugins;
        ui.open
            && !ui.has_operation_rows()
            && !ui.manager.showing_commands()
            && !ui.manager.help
            && ui.manager.confirm_remove.is_none()
            && ui.view.review.is_none()
            && !ui.view.waiting_for_operations
            && ui
                .manager
                .prompt
                .as_ref()
                .is_none_or(|input| matches!(input.kind, Prompt::Search | Prompt::Development))
    }

    pub(in crate::grid::workspace) fn can_switch_activity(&self) -> bool {
        !self.small_modal_open()
            && !self.help.is_open()
            && self.file_picker.is_none()
            && self.file_changes.conflict.is_none()
            && self
                .file_history
                .window
                .as_ref()
                .is_none_or(|history| history.can_leave())
            && (!self.plugins.open || self.docked_plugins() && !self.plugins.view.installing)
    }

    /// Return the area of the modal plugin popup for shared outline clipping.
    pub(in crate::grid::workspace) fn plugin_popup_area(&self) -> Option<Rect> {
        (self.plugins.open
            && !self.docked_plugins()
            && self.plugins.language.is_none()
            && self.plugins.outline.is_none())
        .then(|| self.plugin_manager_area())
    }

    /// Painting, hit testing, scrolling and the caret share the same allocation.
    pub(in crate::grid::workspace) fn plugin_manager_area(&self) -> Rect {
        if self.docked_plugins() {
            return self.layout.visible_region(self.layout.pane_area());
        }
        let size = self.layout.viewport_size;
        ManagerWindow::area(
            Rect {
                w: self.layout.visible_cols,
                h: self.layout.visible_rows,
                ..Rect::default()
            },
            f32::from(size.width) / self.metrics.cw,
            f32::from(size.height) / self.metrics.lh,
            f32::from(self.metrics.origin.y) / self.metrics.lh,
        )
    }

    /// Return the retained plugin panel, its grid bounds and the caret clip for the active input.
    pub(in crate::grid::workspace) fn plugin_cursor_panel(
        &self,
    ) -> Option<(Entity<Panel>, Rect, Option<gpui::Bounds<gpui::Pixels>>)> {
        if !self.plugins.open
            && let Some(native) = self.native_overlay()
        {
            if native
                .editor()
                .is_some_and(|editor| matches!(editor.vim().mode, Mode::Command | Mode::Search))
            {
                let bounds = self.footer_bounds();
                let row = (f32::from(bounds.top() - self.metrics.origin.y) / self.metrics.lh)
                    .floor()
                    .max(0.) as usize;
                return Some((
                    self.footer_panel.clone(),
                    Rect {
                        x: 0,
                        y: row,
                        w: self.layout.visible_cols,
                        h: 1,
                    },
                    Some(bounds),
                ));
            }
            let viewport = native.cursor_viewport(self.metrics)?;
            return Some((viewport.panel.clone(), viewport.area, Some(viewport.clip)));
        }
        let area = if self.plugins.open {
            self.plugin_manager_area()
        } else {
            self.plugin_surface_area()?
        };
        let field = if self.plugins.manager_accepts_text()
            && self.plugin_manager_view().uses_plugin_list_layout()
        {
            let filter = self
                .plugin_manager_view()
                .plugin_list_layout(area)
                .filter
                .text_area();
            Some(
                Rect {
                    x: area.x + filter.x,
                    y: area.y + filter.y,
                    ..filter
                }
                .pixels(self.metrics),
            )
        } else if self.plugins.surface.focused && !self.plugins.open {
            self.plugin_input_bounds(area)
        } else {
            None
        };
        Some((self.plugins.panel.clone(), area, field))
    }

    /// Resolve the focused plugin caret in grid cells with its width, insert mode and visibility.
    pub(in crate::grid::workspace) fn plugin_caret(&self) -> Option<(f32, f32, f32, bool, bool)> {
        if !self.plugins.open
            && let Some(panel) = self.native_overlay()
        {
            if !self.native_overlay_focused() {
                return Some((0., 0., 1., false, false));
            }
            if let Some(editor) = panel
                .editor()
                .filter(|editor| matches!(editor.vim().mode, Mode::Command | Mode::Search))
            {
                let units = self
                    .spacing
                    .fitting_cells(
                        &editor.command_caret_text(),
                        self.layout.footer_cols.saturating_sub(2) * UNITS_PER_COLUMN,
                    )
                    .last()
                    .map_or(0, |cell| cell.end);
                let (x, y) =
                    self.footer_caret_position(1. + units as f32 / UNITS_PER_COLUMN as f32);
                return Some((x, y, 1., true, true));
            }
            return panel
                .caret(&self.spacing, self.metrics)
                .or(Some((0., 0., 1., false, false)));
        }
        if self.plugins.surface.focused && !self.plugins.open {
            let area = self.plugin_surface_area()?;
            if let Some(native) = self.canvas_input_caret_bounds() {
                return Some((
                    f32::from(native.origin.x - self.metrics.origin.x) / self.metrics.cw,
                    f32::from(native.origin.y - self.metrics.origin.y) / self.metrics.lh,
                    1.,
                    true,
                    true,
                ));
            }
            let (column, row, width) = self.input_cell(area);
            let units = self
                .plugins
                .surface
                .field
                .layout(
                    &self.plugins.surface.draft,
                    &self.plugins.composition,
                    width,
                    &self.spacing,
                )
                .caret;
            return Some((
                (area.x + column) as f32 + units as f32 / UNITS_PER_COLUMN as f32,
                (area.y + row) as f32,
                1.,
                true,
                true,
            ));
        }
        if !self.plugins.open {
            return None;
        }
        let area = self.plugin_manager_area();
        self.plugin_manager_view().caret(area)
    }

    /// Render the manager or the focused guest surface in `window` using retained panels from `cx`.
    pub(in crate::grid::workspace) fn plugin_element(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.builtin_native_open() {
            return self.native_plugin_element(window, cx);
        }
        if self.plugins.open {
            return Some(self.plugin_manager_element(self.plugin_manager_area(), window, cx));
        }
        if self.native_overlay().is_some() {
            return self.native_plugin_element(window, cx);
        }
        let area = self.plugin_surface_area()?;
        if self.update_plugin_viewport(area, window, cx) {
            self.update_cursor(window, cx);
        }
        self.schedule_canvas_frame(window, cx);
        let frame = self.plugins.surface.frame(
            area,
            &self.plugins.composition,
            self.metrics,
            &self.spacing,
            self.current_native_field().is_some(),
        );
        let panel = self.plugins.panel.clone();
        panel.update(cx, |panel, cx| panel.set(frame, cx));
        let bounds = area.pixels(self.metrics);
        let input = self.plugin_surface_input_area(area);
        let report = self.canvas_underline_report(cx);
        let paint = self
            .plugins
            .surface
            .begin_legacy_frame(bounds, self.plugin_input_bounds(area));
        let weak = cx.entity().downgrade();
        Some(
            div()
                .absolute()
                .left(bounds.origin.x)
                .top(bounds.origin.y)
                .w(bounds.size.width)
                .h(bounds.size.height)
                .overflow_hidden()
                .bg(rgba(style(cx).panel()))
                .children(
                    self.displayed_plugin_surface()
                        .and_then(|surface| {
                            canvas::element(
                                surface,
                                self.plugin_input_bounds(area),
                                report.map(|report| {
                                    Box::new(move |lines, window: &Window, cx: &mut gpui::App| {
                                        report.schedule(lines, window, cx)
                                    })
                                        as canvas::UnderlineReport
                                }),
                            )
                        })
                        .map(|canvas| canvas.absolute().left_0().top_0().size_full()),
                )
                .children(input.and_then(|input| self.plugin_selection(area, input, cx)))
                .children(self.canvas_text_element(area, style(cx)))
                .child(
                    panel.cached(
                        gpui::StyleRefinement::default()
                            .absolute()
                            .left_0()
                            .top_0()
                            .size_full(),
                    ),
                )
                .children(paint.map(|paint| {
                    gpui::canvas(
                        |_, _, _| (),
                        move |_, _, window, cx| {
                            if paint.finish() {
                                window.defer(cx, move |_, cx| {
                                    let _ = weak.update(cx, |_, cx| cx.notify());
                                });
                            }
                        },
                    )
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                }))
                .into_any_element(),
        )
    }

    /// The manager is a grid plus an optional Markdown inspector. Reuse the displayed
    /// scroll offsets for the small parts intersecting the feather transition.
    pub(in crate::grid::workspace) fn plugin_manager_feather(
        &self,
        clip: Bounds<Pixels>,
        feather: &crate::ui::components::grid_dialog::FeatherClip,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let area = self.plugin_manager_area();
        let clip = clip.intersect(&area.pixels(self.metrics));
        if clip.is_empty() {
            return None;
        }
        let view = self.plugin_manager_view();
        let overview = view.layout_overview(area, self.metrics, window, cx);
        feather.element(clip, self.glyphs.as_ref(), window, cx, |raster| {
            self.plugins.panel.read(cx).stamp_backdrop(
                area.pixels(self.metrics),
                clip,
                raster,
                window,
                cx,
            );
            for (entries, panel, scroll) in [
                (
                    view.manager_frame(area).1,
                    &self.plugins.list_panel,
                    self.plugins.manager.list_scroll.y().fraction(),
                ),
                (
                    view.inspector_layer(area),
                    &self.plugins.inspector_panel,
                    self.plugins.manager.inspector.scroll.y().fraction(),
                ),
            ] {
                let Some((entries, _)) = entries else {
                    continue;
                };
                let viewport = Rect {
                    x: area.x + entries.x,
                    y: area.y + entries.y,
                    ..entries
                };
                let layer = GridLayer::scrolled(panel, viewport, scroll, self.metrics);
                panel.read(cx).stamp_backdrop(
                    layer.bounds,
                    viewport.pixels(self.metrics).intersect(&clip),
                    raster,
                    window,
                    cx,
                );
            }
            if let Some(doc) = &overview {
                doc.stamp(raster, cx);
            }
        })
    }

    /// Place the manager frame and its detail outline in `area`, using the retained panel in `cx`.
    pub(in crate::grid::workspace) fn plugin_manager_element(
        &mut self,
        area: Rect,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = self.plugin_manager_view();
        let overview = view.layout_overview(area, self.metrics, window, cx);
        let (mut frame, body) = view.manager_frame(area);
        if self.docked_plugins() {
            frame.align_pane_bottom(self.metrics);
        }
        let mut pictures = Vec::new();
        let modal = !self.docked_plugins();
        let inspector = view.inspector_layer(area).and_then(|(entries, body)| {
            let panel = &self.plugins.inspector_panel;
            panel.update(cx, |panel, cx| panel.set(body, cx));
            let viewport = Rect {
                x: area.x + entries.x,
                y: area.y + entries.y,
                ..entries
            };
            let layer = GridLayer::scrolled(
                panel,
                viewport,
                self.plugins.manager.inspector.scroll.y().fraction(),
                self.metrics,
            );
            if modal {
                pictures.push(layer.clone());
            }
            layer_element(layer, window, cx)
        });
        let body = body.and_then(|(entries, body)| {
            let panel = &self.plugins.list_panel;
            panel.update(cx, |panel, cx| panel.set(body, cx));
            let viewport = Rect {
                x: area.x + entries.x,
                y: area.y + entries.y,
                ..entries
            };
            let layer = GridLayer::scrolled(
                panel,
                viewport,
                self.plugins.manager.list_scroll.y().fraction(),
                self.metrics,
            );
            if modal {
                pictures.push(layer.clone());
            }
            layer_element(layer, window, cx)
        });
        let panel = self.plugins.panel.clone();
        panel.update(cx, |panel, cx| panel.set(frame, cx));
        let bounds = area.pixels(self.metrics);
        let manager = &self.plugins.manager;
        let description =
            if self.plugin_manager_view().uses_plugin_list_layout() || manager.showing_commands() {
                None
            } else if !manager.help
                && manager.confirm_remove.is_none()
                && self.plugins.view.review.is_none()
                && self.document_results_area().is_none()
            {
                Some((secondary_description(area), 0..0))
            } else {
                None
            };
        let outline = description
            .filter(|(rect, _)| rect.h >= 3 && rect.w >= 3)
            .map(|(rect, title)| {
                dashed_outline_element(
                    Rect {
                        x: area.x + rect.x,
                        y: area.y + rect.y,
                        ..rect
                    },
                    self.metrics,
                    title,
                )
            });
        if modal {
            self.motion.dialog.capture(&panel, bounds, cx);
            for layer in &pictures {
                self.motion.dialog.layer(layer, cx);
            }
        }
        div()
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .children(outline)
            // The panel receives its frame during this render. Paint it in this pass, with its
            // own row cache, so tab changes cannot reuse the previous frame's GPUI scene.
            .child(
                div()
                    .absolute()
                    .left(bounds.origin.x)
                    .top(bounds.origin.y)
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .child(panel),
            )
            .children(body)
            .children(inspector)
            .children(overview.map(|layer| layer.element()))
            .into_any_element()
    }

    /// Restore the page's stored offset, then follow selection in the shared animation clock.
    pub(in crate::grid::workspace) fn advance_plugin_list(
        &mut self,
        window: &Window,
        cx: &gpui::App,
    ) {
        if !self.plugins.open {
            return;
        }
        let area = self.plugin_manager_area();
        let view = self.plugin_manager_view();
        if view.uses_plugin_list_layout() {
            view.layout_overview(area, self.metrics, window, cx);
            let state = view.browser_state(area);
            let now = self.scroll_epoch.elapsed().as_secs_f64();
            self.plugins.manager.advance_browser(state, now);
            return;
        }
        let height = view.entries_area(area).h;
        let count = view.plugin_row_count(area);
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        self.plugins.manager.advance_list(count, height, now);
    }
    pub(in crate::grid::workspace) fn plugin_list_scrolling(&self) -> bool {
        self.plugins.open
            && (self.plugins.manager.list_scroll.is_active()
                || (self.plugins.manager.inspector.scroll.is_active()
                    && self.plugin_manager_view().uses_plugin_list_layout()))
    }

    /// Route browser wheels by pointer, leaving keyboard and text input focus untouched.
    pub(in crate::grid::workspace) fn wheel_plugin_list(
        &mut self,
        event: &gpui::ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.plugins.open {
            return false;
        }
        let area = self.plugin_manager_area();
        let view = self.plugin_manager_view();
        let (x, y) = self.metrics.cell(event.position);
        if view.uses_plugin_list_layout() {
            if area.contains(x, y)
                && !self.plugins.file_busy
                && !self.plugins.credential_waiting
                && let Some(target) = view.browser_wheel_target(area, x - area.x, y - area.y)
            {
                let rows = match event.delta {
                    gpui::ScrollDelta::Lines(delta) => -delta.y,
                    gpui::ScrollDelta::Pixels(delta) => -f32::from(delta.y) / self.metrics.lh,
                };
                let now = self.scroll_epoch.elapsed().as_secs_f64();
                if target.scroll(&mut self.plugins.manager, rows, now) {
                    self.plugin_refresh(window, cx);
                }
            }
            return true;
        }
        let manager = &self.plugins.manager;
        let entries = view.entries_area(area);
        if area.contains(x, y)
            && entries.contains(x - area.x, y - area.y)
            && matches!(self.shortcut_modal(), Some("plugins" | "credential"))
            && !manager.help
            && manager.prompt.is_none()
            && manager.confirm_remove.is_none()
            && self.plugins.view.review.is_none()
            && !self.plugins.file_busy
            && !self.plugins.credential_waiting
        {
            let count = view.plugin_row_count(area);
            let delta = self.take_wheel_rows(event).saturating_neg();
            if delta != 0 && count > 0 {
                let index = self.plugins.manager.moved_list_row(delta, count);
                self.select_manager_list_row(index, false, window, cx);
            }
        }
        true
    }

    /// Adapt operation results to the manager window without exposing workspace state to it.
    pub(in crate::grid::workspace) fn plugin_manager_view(&self) -> ManagerView<'_> {
        let ui = &self.plugins;
        let title = if ui.formatting.choices.is_some() {
            Some(i18n::text("plugin_manager.choose_formatter").into())
        } else if let Some(results) = &ui.language {
            Some(results.title().into())
        } else if ui.outline.is_some() {
            Some(i18n::text("editor.document_outline").into())
        } else if ui.file_plan.is_some() || ui.file_busy || !ui.file_report.is_empty() {
            Some(i18n::text("plugin_manager.file_operations").into())
        } else if ui.edit_plan.is_some() {
            Some(i18n::text("plugin_manager.edit_preview").into())
        } else if ui.close_draft.is_some() {
            Some(i18n::text("plugin_manager.save_inputs").into())
        } else {
            None
        };
        let bindings = if ui.manager.help {
            self.plugin_key_help()
        } else {
            Vec::new()
        };
        let keys = self.plugin_manager_keys();
        ManagerView {
            browser: Default::default(),
            manager: &ui.manager,
            data: ui.row_context(keys.activate.clone()),
            readme_syntax: ui.readme_syntax.colors(),
            mappings: &self.input_mappings,
            composition: &ui.composition,
            spacing: &self.spacing,
            presentation: Presentation {
                title,
                rows: ui.has_operation_rows().then(|| workflow::rows(ui)),
                document_list: ui.outline.is_some() || ui.language.is_some(),
                empty_label: ui.language.as_ref().map_or_else(
                    || i18n::text("plugin_manager.empty"),
                    |results| results.empty_label(),
                ),
                bindings,
                keys,
            },
        }
        .with_info_layout(self.plugin_manager_area())
    }
}
