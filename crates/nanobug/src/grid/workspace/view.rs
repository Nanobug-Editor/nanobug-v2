//! Compose retained panels, the cursor and workspace overlays.

use crate::grid::windows::manager::ManagerWindow;
use crate::ui::components::grid_dialog::{PopupMask, PopupRegion};

use crate::grid::render::{GridLayer, Panel, Rect, exposed_regions};
use crate::grid::windows::{
    editor::{CompletionMenu, DefinitionHoverPopup},
    help::HelpWindow,
};

use super::motion::group;
use super::{
    Workspace, editor_splits::SplitAxis, language::language_list_bounds, layout::ShellWindow,
    layout_motion::PaneKey, markdown::external_markdown_url, pointer::PaneResize,
};
use crate::ui::{
    icons::{Icon, IconCache},
    theme::style,
};
use gpui::{
    AnyElement, Bounds, ClickEvent, Context, CursorStyle, ElementInputHandler, Entity,
    InteractiveElement, IntoElement, MouseButton, NavigationDirection, ParentElement, Pixels,
    Render, StatefulInteractiveElement, StyleRefinement, Styled, Window, canvas, div, point, px,
    rgba, size,
};
use nanobug::animation::transition::Effect;
use std::rc::Rc;

/// Cross drawn in the border gap for a hovered popup.
const CLOSE_ICON: Icon = Icon::new(
    include_bytes!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/assets/icons/pane-close.svg"
    )),
    1.,
);
/// The close icon's square size in logical pixels, excluding the clickable padding.
const CLOSE_ICON_SIZE: f32 = 12.;

/// Map the resized grid dimension to the corresponding native cursor.
fn divider_cursor(axis: SplitAxis) -> CursorStyle {
    match axis {
        SplitAxis::Columns => CursorStyle::ResizeLeftRight,
        SplitAxis::Rows => CursorStyle::ResizeUpDown,
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::grid::workspace::layout::Focus;
    use anyhow::{Context as _, ensure};
    use gpui::AppContext;
    use nanobug::plugins::session::Options;

    /// Compare rendered pixels across the Explorer edge, including the covered border.
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_overflowing_tree_name_has_a_continuous_background() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        std::fs::create_dir(&project)?;
        let filename = format!("{}.txt", "long-file-name-".repeat(7));
        std::fs::write(project.join(filename), "")?;
        let options = Options::take(
            &mut vec![
                "--plugin-profile".into(),
                temp.path().join("profile").into_os_string(),
                "--no-plugins".into(),
            ],
            temp.path(),
        )?;
        super::super::native_test::run_async(
            project,
            options,
            |workspace| {
                let project = workspace.projects.active_mut();
                project.focus_pane(Focus::Manager);
                project.manager.as_mut().unwrap().move_row(false, 1);
            },
            async move |handle, app| {
                let _keep_project = temp;
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(size(px(920.), px(580.)))
                })?;
                app.background_executor()
                    .timer(std::time::Duration::from_millis(60))
                    .await;
                let (left, right, y) = app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> anyhow::Result<_> {
                        workspace.sync(window, cx);
                        // Sample the settled pane: an active resize intentionally clips its preview.
                        workspace
                            .layout_motion
                            .advance(workspace.scroll_epoch.elapsed().as_secs_f64() + 1.);
                        workspace.sync_pane_translations(cx);
                        let preview = workspace
                            .tree_name_preview_layer()
                            .context("long name preview")?;
                        let row = preview.clip.context("visible selection row")?;
                        let edge = ManagerWindow::body(workspace.layout.tree)
                            .pixels(workspace.metrics)
                            .right();
                        let distance = px(workspace.metrics.cw);
                        ensure!(row.left() < edge - distance && row.right() > edge + distance);
                        let device =
                            |value| (f32::from(value) * window.scale_factor()).round() as u32;
                        let left = device(edge - distance);
                        let right = device(edge + distance);
                        let y = device(row.top()) + 1;
                        Ok((left, right, y))
                    })
                })??;
                let image = app.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })??;
                ensure!(right < image.width() && y < image.height());
                let expected = image.get_pixel(left, y);
                for x in left + 1..=right {
                    ensure!(
                        image.get_pixel(x, y) == expected,
                        "background changes at x={x}: {expected:?} vs {:?}",
                        image.get_pixel(x, y),
                    );
                }
                Ok(())
            },
        )
    }
}

impl Workspace {
    /// Route external links from the painted `popup` in `window` through the workspace `cx`.
    fn definition_hover_links(
        &self,
        popup: DefinitionHoverPopup,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row_height = self.metrics.lh;
        let bounds = popup.body_bounds();
        let request = self.hover_request();
        let popup = Rc::new(popup);
        let link = move |position| {
            popup
                .link_at(position, row_height)
                .and_then(external_markdown_url)
        };
        let hot = link(window.mouse_position()).is_some();
        let move_link = link.clone();
        let press_link = link.clone();
        let layer = div()
            .id("definition-hover-links")
            .absolute()
            .left(bounds.left())
            .top(bounds.top())
            .w(bounds.size.width)
            .h(bounds.size.height)
            .on_mouse_move(cx.listener(move |_, event: &gpui::MouseMoveEvent, _, cx| {
                if move_link(event.position).is_some() != hot {
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                if press_link(event.position).is_some() {
                    cx.stop_propagation();
                }
            })
            .on_click(cx.listener(move |workspace, event, window, cx| {
                if let ClickEvent::Mouse(click) = event
                    && click.down.click_count == 1
                    && workspace.hover_request() == request
                    && let Some(url) = link(click.down.position)
                    && workspace
                        .definition_hover_popup(window, cx)
                        .and_then(|current| {
                            current
                                .link_at(click.up.position, row_height)
                                .and_then(external_markdown_url)
                        })
                        .as_ref()
                        == Some(&url)
                {
                    workspace.open_hover_link_at_pointer(url, window, cx);
                    cx.stop_propagation();
                }
            }));
        if hot { layer.cursor_pointer() } else { layer }.into_any_element()
    }

    /// Pair ready completion labels with the menu fitted inside `window` at the logical caret.
    pub(super) fn completion_menu(
        &self,
        window: &Window,
    ) -> Option<(CompletionMenu, Vec<&str>, usize)> {
        self.completion_menu_in(window.viewport_size())
    }

    pub(super) fn completion_menu_in(
        &self,
        size: gpui::Size<gpui::Pixels>,
    ) -> Option<(CompletionMenu, Vec<&str>, usize)> {
        let (labels, selected) = self.completion_items()?;
        let editor = &self.projects.active_project()?.editor;
        let viewport = Bounds::new(point(px(0.), px(0.)), size);
        let mut menu = editor.completion_menu(
            self.active_editor_area(),
            self.metrics,
            &self.spacing,
            viewport,
            &labels,
            selected,
        )?;
        self.position_completion_menu(&mut menu, labels.len(), selected, false);
        Some((menu, labels, selected))
    }

    /// Place pane panels at their current animated geometry, keeping the footer fixed.
    fn grid_layers(&self) -> Option<Vec<GridLayer>> {
        use crate::grid::windows::editor::MarkdownViewMode;

        let project = self.projects.active_project()?;
        let fixed = |panel: &Entity<Panel>, rect: Rect| GridLayer {
            panel: panel.clone(),
            bounds: rect.pixels(self.metrics),
            clip: None,
            feather: Default::default(),
        };
        let scrolled =
            |panel, rect, fraction| GridLayer::scrolled(panel, rect, fraction, self.metrics);
        let editor_area = self.active_editor_area();
        let editor_key = PaneKey::Editor(project.active_editor_id());
        let [numbers, text] = project.editor.content_layers(
            editor_area,
            self.metrics,
            &self.editor_panels.numbers,
            &self.editor_panels.text,
        );
        let [pinned_area, scrolling_clip] = project
            .manager
            .as_ref()
            .map_or([Rect::default(); 2], |manager| {
                manager.content_areas(self.layout.tree)
            });
        let mut manager_rows = scrolled(
            &self.manager_body,
            ManagerWindow::body(self.layout.tree),
            project
                .manager
                .as_ref()
                .map_or(0., |manager| manager.scroll().fraction()),
        );
        manager_rows.clip = Some(scrolling_clip.pixels(self.metrics));
        let mut layers = vec![
            self.animate_pane_layer(
                PaneKey::Manager,
                fixed(&self.manager_chrome, self.layout.tree),
                true,
                true,
            ),
            self.animate_pane_layer(
                editor_key,
                fixed(&self.editor_panels.chrome, editor_area),
                true,
                true,
            ),
            GridLayer {
                panel: self.footer_panel.clone(),
                bounds: self.footer_bounds(),
                clip: None,
                feather: Default::default(),
            },
            self.animate_pane_layer(PaneKey::Manager, manager_rows, true, true),
            self.animate_pane_layer(
                PaneKey::Manager,
                fixed(&self.manager_pinned, pinned_area),
                true,
                false,
            ),
            self.animate_pane_layer(editor_key, numbers, false, true),
            self.animate_pane_layer(
                editor_key,
                text,
                project.editor.markdown_view_mode() != Some(MarkdownViewMode::Split),
                true,
            ),
        ];
        for (pane, area) in self.editor_rects() {
            let Some(panels) = self
                .inactive_editor_panels
                .iter()
                .find(|entry| entry.pane == pane)
            else {
                continue;
            };
            let Some(editor) = project.editor_by_id(pane) else {
                continue;
            };
            let key = PaneKey::Editor(pane);
            layers.push(self.animate_pane_layer(
                key,
                fixed(&panels.layers.chrome, area),
                true,
                true,
            ));
            let [numbers, text] = editor.content_layers(
                area,
                self.metrics,
                &panels.layers.numbers,
                &panels.layers.text,
            );
            layers.push(self.animate_pane_layer(key, numbers, false, true));
            // The split's inner rule stays at its retained grid position; only the preview
            // reaches the moving right edge, so the source must keep that same fixed width.
            layers.push(self.animate_pane_layer(
                key,
                text,
                editor.markdown_view_mode() != Some(MarkdownViewMode::Split),
                true,
            ));
        }
        if !self.show_workspace_footer() {
            layers.retain(|layer| layer.panel != self.footer_panel);
        }
        Some(layers)
    }

    /// Position the preview over its scrolled tree row, clipping vertically to the tree body.
    fn tree_name_preview_layer(&self) -> Option<GridLayer> {
        let mut bounds = self.tree_name_preview_rect?.pixels(self.metrics);
        let manager = self.projects.active().manager.as_ref()?;
        bounds.origin.y -= px(manager.scroll().fraction() * self.metrics.lh);
        let body = manager.content_areas(self.layout.tree)[1].pixels(self.metrics);
        let clip = bounds.intersect(&Bounds::new(
            point(bounds.origin.x, body.origin.y),
            size(bounds.size.width, body.size.height),
        ));
        (!clip.is_empty()).then(|| {
            self.animate_pane_layer(
                PaneKey::Manager,
                GridLayer {
                    panel: self.tree_name_preview.clone(),
                    bounds,
                    clip: Some(clip),
                    feather: Default::default(),
                },
                false,
                false,
            )
        })
    }
}

/// Position a cached panel using the logical `bounds` relative to its parent.
pub(super) fn positioned(bounds: Bounds<Pixels>) -> StyleRefinement {
    StyleRefinement::default()
        .absolute()
        .left(bounds.origin.x)
        .top(bounds.origin.y)
        .w(bounds.size.width)
        .h(bounds.size.height)
}

/// Draw a retained `layer`, with an independent fixed clip for scrollable content.
pub(super) fn layer_element(
    layer: GridLayer,
    window: &Window,
    cx: &gpui::App,
) -> Option<AnyElement> {
    paint_layer(layer, None, window, cx)
}

/// Preserve the visible part, including its current opacity, for a paint-only exit.
fn paint_layer(
    GridLayer {
        panel,
        bounds,
        clip,
        feather,
    }: GridLayer,
    exit: Option<&mut super::motion::Overlay>,
    window: &Window,
    cx: &gpui::App,
) -> Option<AnyElement> {
    if bounds.is_empty() {
        return None;
    }
    let epoch = panel.read(cx).backdrop_revision();
    let owner = panel.entity_id();
    let opacity = feather.opacity();
    let shade = move |content: AnyElement| {
        if opacity < 1. {
            group(nanobug::animation::transition::Pose { opacity })
                .child(content)
                .into_any_element()
        } else {
            content
        }
    };
    let content = if !feather.is_empty() {
        let clip = clip.unwrap_or(bounds);
        let picture = feather.picture(clip, Panel::glyphs(cx), window, cx, |raster| {
            panel
                .read(cx)
                .stamp_backdrop(bounds, clip, raster, window, cx);
        })?;
        let content = picture();
        if let Some(exit) = exit {
            exit.remember(Rc::new(move || shade(picture())));
        }
        content
    } else {
        if let Some(exit) = exit {
            // The live clipped entity snaps its two origins separately. Reuse the
            // same device seam or neighbouring pieces can both paint a glyph row.
            let bounds = Bounds::new(window.pixel_snap_point(bounds.origin), bounds.size);
            let picture = panel.read(cx).picture(bounds, clip);
            if opacity < 1. {
                exit.remember(Rc::new(move || shade(picture())));
            } else {
                exit.remember(picture);
            }
        }
        if let Some(clip) = clip {
            clipped_entity(panel, bounds, clip, window).into_any_element()
        } else {
            panel.cached(positioned(bounds)).into_any_element()
        }
    };
    Some(crate::ui::update::retained_epoch(
        owner,
        epoch,
        shade(content),
    ))
}

/// Exclude overlaid popups from a retained layer while painting it in `window`.
/// The clipped strips have separate cache scopes inside this layer.
fn layer_around_popups(
    layer: GridLayer,
    popups: &[PopupMask],
    mut exit: Option<&mut super::motion::Overlay>,
    window: &Window,
    cx: &gpui::App,
) -> Option<AnyElement> {
    // A simultaneous exit must never replay ink hidden by the active warning.
    let mut paint = |part| paint_layer(part, exit.as_deref_mut(), window, cx);
    let clip = layer.clip.unwrap_or(layer.bounds);
    if popups.is_empty() {
        return paint(layer);
    }
    let parts = layer.outside(popups, window.scale_factor(), cx);
    if let [part] = parts.as_slice()
        && part.clip == Some(clip)
        && part.feather == layer.feather
    {
        return paint(layer);
    }
    Some(crate::ui::update::retained_epoch(
        layer.panel.entity_id(),
        layer.panel.read(cx).backdrop_revision(),
        div()
            .id(("popup-layer-underlay", layer.panel.entity_id()))
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .children(parts.into_iter().enumerate().filter_map(|(side, part)| {
                let content = paint(part)?;
                Some(
                    div()
                        .id(("inline-popup-text-strip", side))
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full()
                        .child(content),
                )
            }))
            .into_any_element(),
    ))
}

/// Draw `entity` at its window-relative `bounds` through a fixed rectangular `clip`.
/// Use `window` to align both origins before computing the relative inset.
fn clipped_entity<V: Render>(
    entity: Entity<V>,
    bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    window: &Window,
) -> impl IntoElement {
    // GPUI snaps parent and child insets independently. Subtract only after snapping
    // their absolute origins, so a different clip cannot move the content by a pixel.
    let clip = Bounds::from_corners(
        window.pixel_snap_point(clip.origin),
        window.pixel_snap_point(clip.bottom_right()),
    );
    let local = Bounds::new(
        window.pixel_snap_point(bounds.origin) - clip.origin,
        bounds.size,
    );
    div()
        .absolute()
        .left(clip.origin.x)
        .top(clip.origin.y)
        .w(clip.size.width)
        .h(clip.size.height)
        .overflow_hidden()
        .child(entity.cached(positioned(local)))
}

/// A toast can span several windows. Only the pane at its upper right supplies the two stops.
pub(super) fn fit_toast(
    mask: PopupMask,
    layers: &[GridLayer],
    fallback: Bounds<Pixels>,
    cx: &gpui::App,
) -> PopupMask {
    let anchor = mask.bounds.top_right();
    let pane = layers
        .iter()
        .rev()
        .filter(|layer| layer.clip.unwrap_or(layer.bounds).contains(&anchor))
        .find_map(|layer| layer.panel.read(cx).pane_interior(layer.bounds, anchor))
        .unwrap_or(fallback);
    mask.fit_top_right(pane)
}

fn toast_masks(
    toasts: &[(PopupMask, Bounds<Pixels>)],
    layers: &[GridLayer],
    cx: &gpui::App,
) -> Vec<PopupMask> {
    let mut result = Vec::<PopupMask>::with_capacity(toasts.len());
    for &(mask, fallback) in toasts {
        let mut mask = fit_toast(mask, layers, fallback, cx);
        for above in &result {
            if above.bounds.left() < mask.bounds.right()
                && mask.bounds.left() < above.bounds.right()
            {
                mask = mask.limit_top(above.bounds.bottom());
            }
        }
        result.push(mask);
    }
    result
}

/// Use each popup's visible shape for compositing, independently of its hit rectangle.
fn fitted_popups<'a>(
    popups: impl IntoIterator<Item = &'a PopupMask>,
    layers: &[GridLayer],
    cx: &gpui::App,
) -> Vec<PopupMask> {
    let mut masks: Vec<_> = popups
        .into_iter()
        .map(|mask| GridLayer::fit_popup(layers, *mask, cx))
        .collect();
    PopupMask::separate(&mut masks);
    masks
}

/// Keep the portions of `viewport` outside the overlay `cutouts`.
fn visible_regions(
    viewport: Bounds<Pixels>,
    cutouts: impl IntoIterator<Item = Bounds<Pixels>>,
) -> Vec<Bounds<Pixels>> {
    cutouts.into_iter().fold(vec![viewport], |visible, cut| {
        visible
            .into_iter()
            .flat_map(|region| exposed_regions(region, cut))
            .filter(|region| !region.is_empty())
            .collect()
    })
}

impl Render for Workspace {
    /// Compose the workspace with the active popup, if any.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.maybe_prompt_project_trust(window, cx);
        self.sync_fullscreen(window);
        if self.prepare_markdown_sources(cx) {
            self.refresh_panels(cx);
        }
        if self.update_display_scale(window, cx) || self.derive_layout(window) != self.layout {
            self.sync(window, cx);
        }
        self.flush_notifications(window, cx);
        let mut manager_drawn = false;
        if let Some(error) = self
            .projects
            .active_project()
            .and_then(|project| project.manager.as_ref())
            .and_then(|manager| manager.take_publication_error())
        {
            self.warn_file_change(error, window, cx);
        }
        self.update_tab_close_hover(
            window.is_window_hovered().then(|| window.mouse_position()),
            cx,
        );
        if !window.is_window_hovered() {
            self.set_controls_hover(None, cx);
        }
        let mut root = div()
            .id("nanobug")
            .relative()
            .size_full()
            .bg(rgba(style(cx).background()))
            .track_focus(&self.focus_handle)
            .on_modifiers_changed(cx.listener(Self::activity_modifiers_changed))
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::middle_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::right_mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_exit(cx.listener(|workspace, _, _, cx| {
                workspace.update_tab_close_hover(None, cx);
                workspace.set_controls_hover(None, cx);
                workspace.update_markdown_pointer(None, cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::scroll));
        if self.settings.is_none() && self.has_canvas_button_callbacks() {
            root = root
                .on_mouse_up(MouseButton::Middle, cx.listener(Self::plugin_canvas_up))
                .on_mouse_up(MouseButton::Right, cx.listener(Self::plugin_canvas_up));
            for button in [
                MouseButton::Navigate(NavigationDirection::Back),
                MouseButton::Navigate(NavigationDirection::Forward),
            ] {
                root = root
                    .on_mouse_down(button, cx.listener(Self::plugin_canvas_aux_down))
                    .on_mouse_up(button, cx.listener(Self::plugin_canvas_up));
            }
        }
        let mut page_pose = self.begin_motion(window, cx);
        page_pose.opacity = page_pose.opacity.min(self.layout_motion.opacity());
        let outer = root;
        let mut root = group(page_pose);
        let confirmation = self
            .project_trust_area()
            .or_else(|| self.editor_close_area())
            .or_else(|| self.remove_recent_project_area());
        let language_picker = self.language_picker_area();
        let picker_prompt = self
            .command_prompt_area()
            .or_else(|| self.palette_area())
            .or_else(|| self.manager_dialog_area())
            .or_else(|| self.file_picker_prompt_area());
        let document_results = self.document_results_area();
        let plugin_popup = self.plugin_popup_area();
        let dialog_area = plugin_popup
            .or(document_results)
            .or_else(|| self.help.is_open().then(|| self.help_layout()))
            .or(confirmation)
            .or(language_picker)
            .or(picker_prompt);
        let docked = self.docked_plugins() || self.settings.is_some();
        // A dialog blocks input to native panes, but their layers still replace the editor.
        let native_backdrop = if (dialog_area.is_some() || self.small_modal_open())
            && !docked
            && self.file_picker.is_none()
            && self.native_overlay().is_some()
        {
            self.plugin_scene_area()
                .and_then(|area| self.native_panel_layers(area, window, cx))
        } else {
            None
        };
        let native_in_layers = native_backdrop.is_some();
        let native_panel = native_in_layers
            || self.native_overlay().is_some() && self.plugin_surface_area().is_some();
        let selector = self
            .settings
            .as_ref()
            .and_then(|settings| settings.selector_layers(self.settings_area(), self.metrics));
        let layers = if native_panel || docked {
            let mut layers = if self.show_workspace_footer() {
                vec![GridLayer {
                    panel: self.footer_panel.clone(),
                    bounds: self.footer_bounds(),
                    clip: None,
                    feather: Default::default(),
                }]
            } else {
                Vec::new()
            };
            if let Some(settings) = &self.settings {
                layers.extend(settings.layers(self.settings_area(), self.metrics));
            }
            if let Some(native) = native_backdrop {
                layers.extend(native);
            }
            Some(layers)
        } else {
            self.file_picker_layers().or_else(|| self.grid_layers())
        };
        let start_layout = (self.file_picker.is_none() && !native_panel && !docked)
            .then(|| self.start_layout())
            .flatten();
        let start = self.start_layers(start_layout);
        let shell_scene = self.publish_shell_scene(layers, start, cx);
        let layers = &shell_scene.layers;
        let start = &shell_scene.start;
        let command_window = self.command_window_area();
        let vim_menu = self.vim_menu_area();
        let menu_metrics = self.vim_menu_metrics();
        let scale = window.scale_factor();
        let menu_masks = self
            .vim_menu
            .as_ref()
            .map(|menu| menu.menu.masks(menu_metrics, window, cx))
            .unwrap_or_default();
        let small_modal = document_results
            .or(confirmation)
            .or(language_picker)
            .or(picker_prompt)
            .or(command_window)
            .or(vim_menu);
        let sequence_hint = self.sequence_hint_area();
        let loading_hint = self.language_loading_hint_area();
        let small_popup = (!self.help.is_open())
            .then(|| small_modal.or(sequence_hint).or(loading_hint))
            .flatten();
        let tree_filter_active = self.tree_filter_active();
        let messages = if dialog_area.is_some()
            && self.command_prompt.is_none()
            && self.palette.is_none()
            && !tree_filter_active
            && plugin_popup.is_none()
        {
            Vec::new()
        } else {
            self.notification_layers(cx)
        };
        let small_popup_bounds = small_popup.map(|area| area.pixels(menu_metrics));
        let corner_hint_bounds = sequence_hint
            .or(loading_hint)
            .map(|area| area.pixels(self.metrics));
        let corner_mask = if let Some(area) = sequence_hint {
            Some(self.sequence_hint_panel().read(cx).popup_mask(
                area.pixels(self.metrics),
                window,
                cx,
            ))
        } else {
            loading_hint.map(|area| self.prepare_loading_hint(area, window, cx))
        }
        .map(|outline| outline.with_feather(self.appearance.feathers.hint));
        let history_mask =
            self.command_window
                .as_ref()
                .zip(command_window)
                .map(|(history, area)| {
                    let [layer, ..] = history.layers(area, self.metrics);
                    layer.panel.read(cx).popup_mask(layer.bounds, window, cx)
                });
        let (completion_bounds, completion) = (!native_panel && !docked)
            .then(|| self.completion_menu(window))
            .flatten()
            .map_or((None, None), |(mut menu, labels, selected)| {
                self.position_completion_menu(&mut menu, labels.len(), selected, true);
                let bounds = menu.bounds();
                let element = menu.element(
                    &labels,
                    self.completion_query(),
                    selected,
                    self.metrics,
                    &self.spacing,
                );
                (Some(bounds), Some(element))
            });
        if self.completion_scrolling() {
            self.schedule_scroll(window, cx);
        }
        let hover = if !native_panel
            && small_modal.is_none()
            && sequence_hint.is_none()
            && !docked
            && plugin_popup.is_none()
        {
            self.definition_hover_popup(window, cx)
        } else {
            None
        };
        let inline_popup_bounds = selector
            .as_ref()
            .map(|(bounds, _)| *bounds)
            .or(completion_bounds)
            .or_else(|| hover.as_ref().map(|popup| popup.bounds()));
        let inline_mask = selector
            .as_ref()
            .map(|(bounds, layers)| layers[0].panel.read(cx).popup_mask(*bounds, window, cx))
            .or_else(|| {
                completion_bounds.map(|bounds| {
                    PopupMask::new(bounds, self.metrics.cw)
                        .align_rows(self.metrics.origin.y, self.metrics.lh)
                })
            })
            .or_else(|| hover.as_ref().map(|popup| popup.mask(self.metrics)))
            .map(|outline| outline.with_feather(self.appearance.feathers.popup));
        let hover_focused = hover.is_some() && self.hover_navigation().is_some();
        let tooltip_mask = self.activity.tooltip.map(|(_, bounds)| {
            PopupMask::new(bounds, self.metrics.cw)
                .align_rows(self.metrics.origin.y, self.metrics.lh)
                .with_feather(self.appearance.feathers.popup)
        });
        let markdown = if self.file_picker.is_none() && !native_panel && !docked {
            self.prepare_markdown_previews(window, cx)
        } else {
            Vec::new()
        };
        let file_surfaces = if self.file_picker.is_none() && !native_panel && !docked {
            self.prepare_file_surfaces(window, cx)
        } else if native_panel && self.file_picker.is_none() {
            let metrics = self.metrics;
            let now = self.scroll_epoch.elapsed().as_secs_f64();
            let providers = self.preview_session_view();
            let scope = self.projects.active_project().map_or(0, |p| p.plugin_scope);
            self.native_overlay_mut()
                .map(|panel| {
                    panel.snapshot_scenes(
                        metrics,
                        now,
                        window.scale_factor(),
                        &providers,
                        scope,
                        cx,
                    )
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if !file_surfaces.is_empty() {
            self.sync_preview_shortcuts(window, cx);
        }
        self.retain_surface_textures(&file_surfaces, window, cx);
        self.motion.dialog.update(
            dialog_area.is_some(),
            Effect::Dialog,
            self.scroll_epoch.elapsed().as_secs_f64(),
            cx.reduce_motion(),
            window,
        );
        // Resolve the dialog before clipping the live workspace underneath it.
        let mut plugin_dialog = plugin_popup
            .or(document_results)
            .and_then(|_| self.plugin_element(window, cx));
        let dialog_mask = dialog_area.map(|area| {
            let panel = if plugin_dialog.is_some() {
                self.plugin_panel()
            } else if self.help.is_open() {
                &self.help.panel
            } else {
                &self.popup_panel
            };
            panel
                .read(cx)
                .popup_mask(area.pixels(self.metrics), window, cx)
        });
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let reduced = cx.reduce_motion();
        let native_menu_open = self.native_overlay().is_some_and(|panel| panel.menu_open());
        let motion = &mut self.motion;
        motion.position_toasts(&messages, &self.notifications, now, reduced, window);
        let toasts: Vec<_> = messages
            .iter()
            .map(|(layer, viewport)| {
                let mask = layer
                    .panel
                    .read(cx)
                    .popup_mask(layer.bounds, window, cx)
                    .with_feather(self.appearance.feathers.toast);
                let fallback = crate::grid::render::OutlineStyle::Solid
                    .interior(viewport.pixels(self.metrics), self.metrics);
                (mask, fallback)
            })
            .collect();
        motion
            .menu
            .update(!menu_masks.is_empty(), Effect::Menu, now, reduced, window);
        motion
            .history
            .update(history_mask.is_some(), Effect::Menu, now, reduced, window);
        motion.inline.update(
            inline_mask.is_some(),
            if hover.is_some() {
                Effect::Hint
            } else {
                Effect::Menu
            },
            now,
            reduced,
            window,
        );
        motion
            .hint
            .update(corner_mask.is_some(), Effect::Hint, now, reduced, window);
        motion
            .native_menu
            .update(native_menu_open, Effect::Menu, now, reduced, window);
        motion
            .tooltip
            .update(tooltip_mask.is_some(), Effect::Hint, now, reduced, window);
        let dialog_mask = dialog_mask.map(|mask| motion.dialog.mask(mask));
        let mut message_masks = toast_masks(&toasts, layers.as_deref().unwrap_or_default(), cx);
        let mut toast_poses = Vec::with_capacity(messages.len());
        for (i, mask) in message_masks.iter_mut().enumerate() {
            let overlay = motion.toast_overlay(i);
            *mask = overlay.mask(*mask);
            toast_poses.push(overlay.pose());
        }
        let corner_mask = corner_mask.map(|mask| motion.hint.mask(mask));
        let history_mask = history_mask.map(|mask| motion.history.mask(mask));
        let inline_mask = inline_mask.map(|mask| motion.inline.mask(mask));
        let tooltip_mask = tooltip_mask.map(|mask| {
            let title = self.activity.tooltip_title.clone();
            let bounds = mask.bounds;
            let bg = style(cx).panel();
            let ink = style(cx).foreground(crate::ui::theme::TEXT);
            motion.tooltip.remember(Rc::new(move || {
                div()
                    .absolute()
                    .left(bounds.left())
                    .top(bounds.top())
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .truncate()
                    .bg(rgba(bg))
                    .text_color(gpui::rgb(ink))
                    .text_sm()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .child(title.clone())
                    .into_any_element()
            }));
            motion.tooltip.mask(mask)
        });
        let menu_masks = menu_masks
            .into_iter()
            .map(|mask| motion.menu.mask(mask))
            .collect::<Vec<_>>();
        let closing_masks = motion.cuts();
        let prompt_cuts = if self.command_prompt.is_some() || dialog_area.is_none() {
            motion.prompt_toast_masks()
        } else {
            Vec::new()
        };
        let returning_caret = dialog_area.is_none() && !prompt_cuts.is_empty();
        // Only the overlay's feather can dim a preview within the same pane.
        let preview_element = |element: Option<AnyElement>, opacity: f32| {
            let element = element?;
            Some(if opacity < 1. {
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .opacity(opacity)
                    .child(element)
                    .into_any_element()
            } else {
                element
            })
        };
        {
            let preview = if dialog_area.is_none()
                && !native_panel
                && !docked
                && self.file_picker.is_none()
                && layers.is_some()
            {
                self.tree_name_preview_layer()
            } else {
                None
            };
            let preview_extension = preview.as_ref().and_then(|preview| {
                let clip = preview.clip?;
                let tree_edge = self
                    .animate_pane_bounds(
                        PaneKey::Manager,
                        ManagerWindow::body(self.layout.tree).pixels(self.metrics),
                        true,
                        true,
                    )
                    .right();
                (clip.right() > tree_edge).then(|| {
                    Bounds::from_corners(point(tree_edge, clip.top()), clip.bottom_right())
                })
            });
            let clip_cursor =
                small_popup_bounds.is_some() || !messages.is_empty() || returning_caret;
            if !closing_masks.is_empty()
                || dialog_mask.is_some()
                || clip_cursor
                || inline_mask.is_some()
                || tooltip_mask.is_some()
                || preview_extension.is_some()
            {
                let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
                let popup_cuts = closing_masks
                    .iter()
                    .chain(&dialog_mask)
                    .chain(&corner_mask)
                    .chain(history_mask.iter())
                    .chain(&menu_masks)
                    .chain(&message_masks)
                    .chain(&inline_mask)
                    .chain(&tooltip_mask);
                let mut masks =
                    fitted_popups(popup_cuts, layers.as_deref().unwrap_or_default(), cx);
                for mask in &mut masks {
                    *mask = GridLayer::fit_popup(start, *mask, cx);
                }
                // Each retained panel owns its row height and scrolling origin.
                // Only non-grid previews and the caret use the workspace grid.
                let mut index = 0usize;
                for layer in layers.iter().flatten().chain(start) {
                    for part in layer.outside(&masks, scale, cx) {
                        for clip in
                            visible_regions(part.clip.unwrap_or(part.bounds), preview_extension)
                        {
                            manager_drawn |=
                                part.panel == self.manager_body && !part.bounds.is_empty();
                            if let Some(element) = layer_element(
                                GridLayer {
                                    clip: Some(clip),
                                    ..part.clone()
                                },
                                window,
                                cx,
                            ) {
                                root = root.child(
                                    div()
                                        .id(("popup-panel-strip", index))
                                        .absolute()
                                        .left_0()
                                        .top_0()
                                        .size_full()
                                        .child(element),
                                );
                                index += 1;
                            }
                        }
                    }
                }
                let regions = PopupMask::visible_parts(viewport, masks.iter().copied(), scale);
                // Give each clip its own cached-view scope for the shared panels and cursor.
                for (
                    index,
                    PopupRegion {
                        bounds: region,
                        feather,
                    },
                ) in regions.into_iter().enumerate()
                {
                    // Expose the window material under the extension so it composites like the tree row.
                    let base = visible_regions(region, preview_extension)
                        .into_iter()
                        .enumerate()
                        .map(|(strip, region)| {
                            let previews = (!feather.is_empty()
                                && (!markdown.is_empty() || !file_surfaces.is_empty()))
                            .then(|| {
                                feather.element(
                                    region,
                                    self.glyphs.as_ref(),
                                    window,
                                    cx,
                                    |raster| {
                                        for (_, preview) in &markdown {
                                            if !preview.bounds().intersect(&region).is_empty() {
                                                preview.stamp_backdrop(raster, cx);
                                            }
                                        }
                                        for preview in &file_surfaces {
                                            preview.stamp_backdrop(raster);
                                        }
                                    },
                                )
                            })
                            .flatten();
                            div()
                                .id(("popup-underlay-strip", strip))
                                .absolute()
                                .left_0()
                                .top_0()
                                .size_full()
                                .children(previews)
                                .children(
                                    markdown.iter().filter(|_| feather.is_empty()).filter_map(
                                        |(_, preview)| {
                                            preview_element(
                                                preview.element(Some(region)),
                                                feather.opacity(),
                                            )
                                        },
                                    ),
                                )
                                .children(
                                    file_surfaces
                                        .iter()
                                        .filter(|_| feather.is_empty())
                                        .filter_map(|preview| {
                                            preview_element(
                                                preview.element(Some(region)),
                                                feather.opacity(),
                                            )
                                        }),
                                )
                        });
                    let mut underlay = div()
                        .id(("popup-underlay", index))
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full()
                        .children(base);
                    if clip_cursor
                        && self.cursor_menu().is_none()
                        && dialog_area.is_none()
                        && !hover_focused
                        && !self.small_modal_open()
                        && picker_prompt.is_none()
                        && document_results.is_none()
                    {
                        // Input is already back in the editor. The visual caret can
                        // still be travelling from a field concealed by the warning.
                        let cursor =
                            |clip| clipped_entity(self.cursor.clone(), viewport, clip, window);
                        if returning_caret {
                            let parts =
                                visible_regions(region, prompt_cuts.iter().map(|m| m.bounds));
                            underlay = underlay.children(parts.into_iter().map(cursor));
                        } else {
                            underlay = underlay.child(cursor(region));
                        }
                    }
                    root = root.child(underlay);
                }
                if let Some(preview) = preview {
                    for (index, part) in preview.outside(&masks, scale, cx).into_iter().enumerate()
                    {
                        root = root.child(
                            div()
                                .id(("popup-preview-strip", index))
                                .absolute()
                                .left_0()
                                .top_0()
                                .size_full()
                                .children(layer_element(part, window, cx)),
                        );
                    }
                }
                for (slot, (message, _)) in messages.iter().enumerate().rev() {
                    let toast_pose = toast_poses[slot];
                    let mut toast_group =
                        group(toast_pose).id(("message-underlay", message.panel.entity_id()));
                    // Only the question's own warnings can cover its content.
                    let covering_prompt = dialog_mask.as_ref().filter(|_| {
                        self.command_prompt.is_some() && !self.motion.toast_above_prompt(slot)
                    });
                    // Outgoing pictures paint last. Never resurrect pixels hidden by the question.
                    let overlay = self.motion.toast_overlay(slot);
                    if covering_prompt.is_none() {
                        overlay.layer(message, cx);
                    }
                    // An interactive popup can cover part of the message while the timer runs.
                    let cuts = message_masks[..slot]
                        .iter()
                        .chain(covering_prompt)
                        .chain(history_mask.iter())
                        .chain(&menu_masks)
                        .chain(&corner_mask)
                        .chain(&inline_mask)
                        .chain(&tooltip_mask)
                        .filter(|mask| {
                            !mask
                                .bounds
                                .intersect(&message_masks[slot].bounds)
                                .is_empty()
                        });
                    for (
                        index,
                        PopupRegion {
                            bounds: clip,
                            feather,
                        },
                    ) in PopupMask::visible_parts(
                        message.bounds,
                        fitted_popups(cuts, &[], cx).into_iter().map(|m| {
                            m.align_rows(message.bounds.top(), message.panel.read(cx).metrics().lh)
                        }),
                        scale,
                    )
                    .into_iter()
                    .enumerate()
                    {
                        let part = GridLayer {
                            clip: Some(clip),
                            feather,
                            ..message.clone()
                        };
                        if covering_prompt.is_some() {
                            overlay.layer(&part, cx);
                        }
                        toast_group = toast_group.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .size_full()
                                .id(("toast-clip", index))
                                .children(layer_element(part, window, cx)),
                        );
                    }
                    root = root.child(toast_group);
                }
                if let Some(menu) = self.vim_menu.as_ref() {
                    let items = menu.menu.layers(
                        self.vim_menu_viewport(),
                        &self.spacing,
                        menu_metrics,
                        window,
                        cx,
                    );
                    for layer in &items {
                        self.motion.menu.layer(layer, cx);
                    }
                    root = root.child(group(self.motion.menu.pose()).children(
                        items.into_iter().enumerate().filter_map(|(index, layer)| {
                            // A submenu can split the same retained panel into several clips.
                            // Each clip needs its own GPUI view cache, just like native panes.
                            layer_element(layer, window, cx).map(|element| {
                                div()
                                    .id(("vim-menu-layer", index))
                                    .absolute()
                                    .left_0()
                                    .top_0()
                                    .size_full()
                                    .child(element)
                            })
                        }),
                    ));
                } else if let Some((history, area)) =
                    self.command_window.as_ref().zip(command_window)
                {
                    let items = history.layers(area, self.metrics);
                    for layer in &items {
                        self.motion.history.layer(layer, cx);
                    }
                    let corner_mask = corner_mask.map(|hint| {
                        history_mask.map_or(hint, |history| hint.avoid(history.bounds))
                    });
                    root = root.child(group(self.motion.history.pose()).children(
                        items.into_iter().filter_map(|layer| {
                            layer_around_popups(layer, corner_mask.as_slice(), None, window, cx)
                        }),
                    ));
                }
            } else {
                root = root
                    .children(
                        layers
                            .iter()
                            .flatten()
                            .chain(start)
                            .cloned()
                            .chain(preview)
                            .filter_map(|layer| {
                                manager_drawn |= layer.panel.entity_id()
                                    == self.manager_body.entity_id()
                                    && !layer.bounds.is_empty();
                                layer_element(layer, window, cx)
                            }),
                    )
                    .children(
                        markdown
                            .iter()
                            .filter_map(|(_, preview)| preview.element(None)),
                    )
                    .children(
                        file_surfaces
                            .iter()
                            .filter_map(|preview| preview.element(None)),
                    );
            }
        }
        #[cfg(feature = "plugin-probe")]
        {
            root = root.children(
                self.probe_layer(window, cx)
                    .and_then(|layer| layer_element(layer, window, cx)),
            );
            self.probe_after_frame(window, cx);
        }
        let mut root = outer.child(root);
        let tab_metrics = self.tab_metrics();
        let show_project_caption = self.show_project_caption();
        if show_project_caption {
            root = root.child(self.tabs.element(tab_metrics, window, cx));
            root = root.children(self.activity_element(window, cx));
        }
        let outer = root;
        let mut root = group(if plugin_dialog.is_some() {
            self.motion.dialog.pose()
        } else {
            page_pose
        });
        let guest_dialog = dialog_mask
            .as_ref()
            .filter(|_| plugin_dialog.is_none() && !native_panel);
        let plugin_cuts = || {
            closing_masks
                .iter()
                .chain(guest_dialog)
                .chain(&corner_mask)
                .chain(&history_mask)
                .chain(&menu_masks)
                .chain(&tooltip_mask)
        };
        let has_overlays = !message_masks.is_empty() || plugin_cuts().next().is_some();
        if native_in_layers && !self.plugins.open {
            // Native panels were already painted with the other grid layers under this dialog.
        } else if self.settings.is_none()
            && has_overlays
            && dialog_area.is_none()
            && (self.builtin_native_open()
                || (!self.plugins.open && self.native_overlay().is_some()))
        {
            root = root.children(self.native_plugin_element_clipped(
                |layers, cx| {
                    let message: Vec<_> = toast_masks(&toasts, layers, cx)
                        .into_iter()
                        .zip(&toast_poses)
                        .map(|(mask, pose)| mask.motion(*pose))
                        .collect();
                    Some(fitted_popups(plugin_cuts().chain(&message), layers, cx))
                },
                window,
                cx,
            ));
        } else if self.settings.is_none()
            && (self.plugins.surface.key.is_some() || self.plugins.open)
            && has_overlays
        {
            let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
            let guest = self.plugin_surface_backdrop(window, cx);
            // Guest panes and the plugin manager keep passive warnings visible above their content.
            for (
                index,
                PopupRegion {
                    bounds: clip,
                    feather,
                },
            ) in PopupMask::visible_parts(
                viewport,
                fitted_popups(
                    plugin_cuts().chain(&message_masks),
                    layers.as_deref().unwrap_or_default(),
                    cx,
                ),
                scale,
            )
            .into_iter()
            .enumerate()
            {
                if !feather.is_empty() {
                    if let Some(scene) = &guest {
                        root = root.children(feather.element(
                            clip,
                            self.glyphs.as_ref(),
                            window,
                            cx,
                            |raster| scene.stamp(raster, window, cx),
                        ));
                    } else if self.plugins.open {
                        root =
                            root.children(self.plugin_manager_feather(clip, &feather, window, cx));
                    }
                    continue;
                }
                let element = if self.modal_open()
                    && let Some(scene) = &guest
                {
                    Some(scene.element(cx))
                } else {
                    plugin_dialog
                        .take()
                        .or_else(|| self.plugin_element(window, cx))
                };
                if let Some(element) = element {
                    root = root.child(
                        div()
                            .id(("plugin-hint-underlay", index))
                            .opacity(feather.opacity())
                            .absolute()
                            .left(clip.left())
                            .top(clip.top())
                            .w(clip.size.width)
                            .h(clip.size.height)
                            .overflow_hidden()
                            .child(
                                div()
                                    .absolute()
                                    .left(-clip.left())
                                    .top(-clip.top())
                                    .w(viewport.size.width)
                                    .h(viewport.size.height)
                                    .child(element),
                            ),
                    );
                }
            }
        } else if self.settings.is_none() && (dialog_area.is_none() || self.plugins.open) {
            root = root.children(plugin_dialog.or_else(|| self.plugin_element(window, cx)));
        }
        let root = outer.child(root);
        self.plugin_after_frame(window, cx);
        let outer = root;
        let mut root = group(self.motion.dialog.pose());
        // All visible messages in a tree filter belong to the filter.
        let dialog_cuts = if tree_filter_active {
            message_masks.as_slice()
        } else {
            prompt_cuts.as_slice()
        };
        if plugin_popup.or(document_results).is_some() {
            // The plugin dialog is painted above its own live content.
        } else if let Some(list) = &self.help.list {
            let area = self.help_layout();
            let grid = area.pixels(self.metrics);
            let filtering = list.is_filtering();
            let body = GridLayer::scrolled(
                &self.help.body,
                self.help.body(area),
                list.scroll.y().fraction(),
                HelpWindow::content_metrics(self.metrics),
            );
            let tab_targets = list.tab_targets(
                area,
                self.metrics,
                &self.spacing,
                self.hovered_controls == Some(ShellWindow::ShortcutHelp),
            );
            self.motion.dialog.capture(&self.help.panel, grid, cx);
            self.motion.dialog.layer(&body, cx);
            let rules = list.rules(self.help.body(area), self.metrics, cx);
            let border = self.help.filter_border(area, self.metrics, cx);
            let decorations = Rc::new(move || {
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .child(rules())
                    .child(border())
                    .into_any_element()
            });
            self.motion.dialog.remember(decorations.clone());
            self.motion.dialog.capture(
                &self.help.footer,
                HelpWindow::footer_bounds(area, self.metrics),
                cx,
            );
            root = root
                .child(self.help.panel.clone().cached(positioned(grid)))
                .children(layer_element(body, window, cx))
                .child(decorations())
                .child(
                    self.help
                        .footer
                        .clone()
                        .cached(positioned(HelpWindow::footer_bounds(area, self.metrics))),
                );
            let help_button = |bounds: Bounds<Pixels>| {
                div()
                    .absolute()
                    .left(bounds.origin.x)
                    .top(bounds.origin.y)
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            };
            for (index, (scope, bounds)) in tab_targets
                .into_iter()
                .enumerate()
                .filter(|(_, (_, bounds))| !bounds.is_empty())
            {
                root = root.child(help_button(bounds).id(("help-tab", index)).on_click(
                    cx.listener(move |workspace, _, window, cx| {
                        workspace.select_help_scope(scope, window, cx);
                        cx.stop_propagation();
                    }),
                ));
            }
            {
                let search = HelpWindow::search_bounds(area, self.metrics);
                self.motion.dialog.capture(&self.help.search, search, cx);
                root = root.child(self.help.search.clone().cached(positioned(search)));
                if filtering {
                    let [apply, cancel] =
                        self.help.search_buttons(area, self.metrics, &self.spacing);
                    for (id, bounds, cancel) in [
                        ("help-search-apply", apply, false),
                        ("help-search-cancel", cancel, true),
                    ] {
                        root = root.child(help_button(bounds).id(id).on_click(cx.listener(
                            move |workspace, _, window, cx| {
                                workspace.help_click(
                                    if cancel {
                                        "shortcuts.cancel_filter"
                                    } else {
                                        "shortcuts.apply_filter"
                                    },
                                    serde_json::json!({}),
                                    window,
                                    cx,
                                );
                                cx.stop_propagation();
                            },
                        )));
                    }
                }
            }
        } else if dialog_area.is_some()
            && self.settings.is_none()
            && let Some(area) = small_popup
        {
            let bounds = area.pixels(self.metrics);
            if dialog_cuts.is_empty() {
                self.motion.dialog.capture(&self.popup_panel, bounds, cx);
                root = root.child(self.popup_panel.clone().cached(positioned(bounds)));
            } else {
                let frame = GridLayer {
                    panel: self.popup_panel.clone(),
                    bounds,
                    clip: None,
                    feather: Default::default(),
                };
                root = root.children(layer_around_popups(
                    frame,
                    dialog_cuts,
                    Some(&mut self.motion.dialog),
                    window,
                    cx,
                ));
            }
            let list = self
                .palette
                .as_ref()
                .map(|palette| (palette.body(area), palette.fraction()))
                .or_else(|| {
                    self.tree_filter()
                        .map(|filter| (filter.body(area), filter.fraction()))
                });
            if let Some((body, fraction)) = list {
                let body = GridLayer::scrolled(&self.palette_body, body, fraction, self.metrics);
                root = root.children(layer_around_popups(
                    body,
                    dialog_cuts,
                    Some(&mut self.motion.dialog),
                    window,
                    cx,
                ));
            }
            if language_picker.is_some() {
                self.motion.dialog.capture(
                    &self.language_list,
                    language_list_bounds(area, self.metrics),
                    cx,
                );
                root = root.child(
                    self.language_list
                        .clone()
                        .cached(positioned(language_list_bounds(area, self.metrics))),
                );
            }
        }
        let mut root = outer.child(root);
        if let Some(area) = loading_hint {
            self.motion
                .hint
                .capture(&self.plugins.loading_panel, area.pixels(self.metrics), cx);
            root =
                root.child(group(self.motion.hint.pose()).child(
                    self.language_loading_hint_element(area, inline_mask.as_ref(), window, cx),
                ));
        }
        let mut shortcut_rows = None;
        if let Some(area) = sequence_hint {
            let panel = self.sequence_hint_panel().clone();
            self.motion
                .hint
                .capture(&panel, area.pixels(self.metrics), cx);
            let (hint, rows) = self.sequence_hint_element(area, cx);
            shortcut_rows = rows;
            root = root.child(group(self.motion.hint.pose()).child(hint));
        }
        // Selecting a continuation still belongs to the original prefix.
        // Commit before any other child changes its selection, even if it stops bubbling.
        root = root.capture_any_mouse_down(cx.listener(move |workspace, event, window, cx| {
            if workspace.middle_hint_title(event, window, cx) {
                cx.stop_propagation();
                return;
            }
            if shortcut_rows
                .as_ref()
                .is_some_and(|rows| rows.retains_text(workspace, event))
            {
                return;
            }
            if workspace.flush_palette_hit(event, window, cx)
                || workspace.flush_recent_hit(event, window, cx)
                || workspace.flush_tree_filter_hit(event, window, cx)
            {
                cx.stop_propagation();
                return;
            }
            workspace.flush_pending_text(window, cx);
        }));
        if self.cursor_menu().is_some() {
            // The cursor travels between levels. Its viewport clips scrolling internally.
            root = root.child(
                group(self.motion.menu.pose()).child(
                    self.cursor.clone().cached(
                        StyleRefinement::default()
                            .absolute()
                            .left_0()
                            .top_0()
                            .size_full(),
                    ),
                ),
            );
        } else if self.settings.is_none()
            && !hover_focused
            && (plugin_popup.is_some()
                || confirmation.is_none()
                    && (language_picker.is_some()
                        || picker_prompt.is_some()
                        || document_results.is_some()
                        || command_window.is_some()
                        || small_popup.is_none() && messages.is_empty() && !returning_caret))
        {
            let history_hint = corner_hint_bounds.filter(|hint| {
                command_window
                    .is_some_and(|area| !area.pixels(self.metrics).intersect(hint).is_empty())
            });
            if let Some(area) = dialog_area {
                // Keep the moving caret inside the active dialog.
                let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
                let dialog = area.pixels(self.metrics);
                let cursor = |clip| clipped_entity(self.cursor.clone(), viewport, clip, window);
                let mut caret = group(self.motion.dialog.pose());
                if prompt_cuts.is_empty() {
                    caret = caret.child(cursor(dialog));
                } else {
                    let parts = PopupMask::visible_parts(dialog, prompt_cuts, scale);
                    for (index, PopupRegion { bounds, feather }) in parts.into_iter().enumerate() {
                        caret = caret.child(
                            div()
                                .id(("prompt-cursor", index))
                                .absolute()
                                .left_0()
                                .top_0()
                                .size_full()
                                .opacity(feather.opacity())
                                .child(cursor(bounds)),
                        );
                    }
                }
                root = root.child(caret);
            } else if let Some(hint) = history_hint.and(corner_mask.as_ref()) {
                let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
                for (index, PopupRegion { bounds: region, .. }) in
                    hint.regions(viewport, scale).into_iter().enumerate()
                {
                    root = root.child(
                        div()
                            .id(("history-hint-cursor", index))
                            .absolute()
                            .left_0()
                            .top_0()
                            .size_full()
                            .child(clipped_entity(
                                self.cursor.clone(),
                                viewport,
                                region,
                                window,
                            )),
                    );
                }
            } else {
                root = root.child(
                    self.cursor.clone().cached(
                        StyleRefinement::default()
                            .absolute()
                            .left_0()
                            .top_0()
                            .size_full(),
                    ),
                );
            }
        }
        if let Some(visible) = completion {
            root = root.child(group(self.motion.inline.pose()).child(visible()));
            self.motion.inline.remember(visible);
        }
        if let Some(popup) = hover {
            let nav = self.hover_navigation();
            self.popup_panel.update(cx, |panel, cx| {
                panel.set(popup.footer_frame(&self.spacing, self.metrics.lh, nav), cx)
            });
            let metrics = self.metrics;
            let copy = popup.clone();
            self.motion.inline.remember(Rc::new(move || {
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .child(copy.chrome_element(metrics))
                    .child(copy.body_element(metrics.lh))
                    .into_any_element()
            }));
            self.motion
                .inline
                .capture(&self.popup_panel, popup.footer_bounds(self.metrics.lh), cx);
            root = root.child(
                group(self.motion.inline.pose())
                    .child(popup.chrome_element(self.metrics))
                    .child(
                        self.popup_panel
                            .clone()
                            .cached(positioned(popup.footer_bounds(self.metrics.lh))),
                    )
                    .child(popup.body_element(self.metrics.lh))
                    .children(hover_focused.then(|| {
                        let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
                        clipped_entity(self.cursor.clone(), viewport, popup.bounds(), window)
                    }))
                    .child(self.definition_hover_links(popup, window, cx)),
            );
        }
        if !self.screen_fullscreen() {
            root = root.child(self.caption_controls(show_project_caption, window, cx));
        }
        #[cfg(not(windows))]
        let shell_action_stamp = self.shell_stamp();
        #[cfg(not(windows))]
        if self.caption_enabled() && show_project_caption {
            use super::tabs::CaptionTarget;

            root = root.children(
                self.tabs
                    .click_targets(tab_metrics)
                    .filter(|(target, _)| *target != CaptionTarget::Project(self.projects.selected))
                    .map(|(target, bounds)| {
                        let id = match target {
                            CaptionTarget::Project(index) => ("project-tab", index),
                            CaptionTarget::Page(index) => ("tabpage", index),
                        };
                        div()
                            .id(id)
                            .absolute()
                            .left(bounds.origin.x)
                            .top(bounds.origin.y)
                            .w(bounds.size.width)
                            .h(bounds.size.height)
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |workspace, _, window, cx| {
                                if workspace.shell_action_is_current(&shell_action_stamp) {
                                    workspace.activate_caption_target(target, window, cx);
                                }
                                cx.stop_propagation();
                            }))
                    }),
            );
        }
        if self.hovered_controls == Some(ShellWindow::ShortcutHelp)
            && let Some(controls) = self.help_layout().corner_controls(false)
        {
            let corner_button = |bounds: Bounds<Pixels>| {
                div()
                    .absolute()
                    .left(bounds.origin.x)
                    .top(bounds.origin.y)
                    .w(bounds.size.width)
                    .h(bounds.size.height)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            };
            root = root.child(
                corner_button(controls.close.pixels(self.metrics))
                    .id("close-shortcuts")
                    .on_click(cx.listener(|workspace, event, window, cx| {
                        workspace.click_close_button(ShellWindow::ShortcutHelp, event, window, cx);
                    }))
                    .child(
                        canvas(
                            |_, _, _| (),
                            |bounds, _, window, cx| {
                                let half =
                                    point(px(CLOSE_ICON_SIZE / 2.), px(CLOSE_ICON_SIZE / 2.));
                                let center = bounds.center();
                                let icon = Bounds::from_corners(center - half, center + half);
                                cx.global::<IconCache>().paint(CLOSE_ICON, icon, window, cx);
                            },
                        )
                        .size_full(),
                    ),
            );
        }
        let plugin_surface = self
            .plugin_surface_area()
            .map(|area| area.pixels(self.metrics));
        if self.set_painted_markdown_preview(
            markdown,
            [small_popup_bounds, inline_popup_bounds, plugin_surface],
            window,
        ) {
            root = root.cursor_pointer();
        }
        if let Some(error) = self.markdown_cache.take_error().or_else(|| {
            self.inactive_editor_panels
                .iter()
                .find_map(|pane| pane.markdown.take_error())
        }) {
            self.warn_file_change(error, window, cx);
        }
        // Place resize cursors above pane content, using exactly the mouse-down targets.
        // A captured drag keeps its axis cursor even after leaving the six-pixel strip.
        if self.settings.is_some() || !self.modal_open() && !native_panel {
            let captured = self.pane_resize.and_then(|resize| match resize {
                PaneResize::Editor(divider, _) => Some(divider.axis),
                PaneResize::Explorer(_) => self.explorer_divider().map(|(axis, _)| axis),
                PaneResize::Settings { .. } => Some(SplitAxis::Columns),
            });
            if let Some(axis) = captured {
                root = root.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full()
                        .cursor(divider_cursor(axis)),
                );
            } else {
                let cutouts = [inline_popup_bounds, corner_hint_bounds, plugin_surface];
                let mut dividers = self.editor_dividers();
                dividers.extend(self.explorer_divider());
                for (axis, band) in dividers
                    .into_iter()
                    .enumerate()
                    .map(|(index, (axis, seam))| {
                        (axis, self.animated_divider_bounds(index, axis, seam))
                    })
                    .chain(
                        self.settings_divider()
                            .map(|(_, bounds)| (SplitAxis::Columns, bounds)),
                    )
                    // Paint the first input match last at overlapping nested divider bands.
                    .rev()
                {
                    for bounds in visible_regions(
                        band,
                        cutouts
                            .into_iter()
                            .flatten()
                            .chain(messages.iter().map(|(layer, _)| layer.bounds)),
                    ) {
                        root = root.child(
                            div()
                                .absolute()
                                .left(bounds.origin.x)
                                .top(bounds.origin.y)
                                .w(bounds.size.width)
                                .h(bounds.size.height)
                                .cursor(divider_cursor(axis)),
                        );
                    }
                }
            }
        }
        if self.settings.is_some() {
            if let Some((_, layers)) = selector {
                for layer in &layers {
                    self.motion.inline.layer(layer, cx);
                }
                root = root.child(
                    group(self.motion.inline.pose()).children(
                        layers
                            .into_iter()
                            .filter_map(|layer| layer_element(layer, window, cx)),
                    ),
                );
            }
            let viewport = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
            root = root.child(clipped_entity(
                self.cursor.clone(),
                viewport,
                self.settings_area().pixels(self.metrics),
                window,
            ));
        }
        let root = root.children(self.motion.exits());
        let manager_bounds = self.animate_pane_bounds(
            PaneKey::Manager,
            ManagerWindow::body(self.layout.tree).pixels(self.metrics),
            true,
            true,
        );
        let manager_publication = manager_drawn
            .then(|| {
                self.projects
                    .active_project()
                    .and_then(|project| project.manager.as_ref())
                    .and_then(|manager| {
                        manager.begin_publication_frame(manager_bounds, self.metrics)
                    })
            })
            .flatten();
        let view = cx.entity();
        let shell_frame = self.shell_publication.begin_frame();
        let settings_controls = self
            .settings
            .as_ref()
            .and_then(|settings| settings.begin_controls_frame());
        let plugin_controls = self.plugin_controls_frame();
        let picker_list = (!native_panel && self.file_picker_layout().current.w > 0)
            .then(|| {
                self.file_picker
                    .as_ref()
                    .and_then(|picker| picker.state.begin_list_frame())
            })
            .flatten();
        let plugin_list = self.plugin_list_frame();
        let result_lists: Vec<_> = (!native_panel && self.file_picker.is_none())
            .then(|| self.projects.active_project())
            .flatten()
            .into_iter()
            .flat_map(|project| project.page_editors())
            .filter_map(|(_, editor)| editor.begin_result_frame())
            .collect();
        root.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    if shell_scene.matches_layers(cx) {
                        if shell_frame.as_ref().is_some_and(|frame| frame.finish()) {
                            window.refresh();
                        }
                    } else {
                        window.refresh();
                    }
                    if manager_publication
                        .as_ref()
                        .is_some_and(|publication| publication.finish())
                    {
                        window.refresh();
                    }
                    if settings_controls
                        .as_ref()
                        .is_some_and(|publication| publication.finish())
                        | plugin_controls
                            .as_ref()
                            .is_some_and(|publication| publication.finish())
                    {
                        window.refresh();
                    }
                    if picker_list
                        .as_ref()
                        .is_some_and(|publication| publication.finish())
                    {
                        window.refresh();
                    }
                    if plugin_list
                        .as_ref()
                        .is_some_and(|publication| publication.finish())
                    {
                        window.refresh();
                    }
                    if result_lists
                        .iter()
                        .fold(false, |dirty, publication| publication.finish() | dirty)
                    {
                        window.refresh();
                    }
                    view.update(cx, |workspace, cx| {
                        window.handle_input(
                            &workspace.focus_handle,
                            ElementInputHandler::new(bounds, cx.entity()),
                            cx,
                        );
                        workspace.trace_document_scene();
                        workspace.retire_canvas_images_after_paint(window, cx);
                        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
                        crate::ui::native_atlas::finish_frame(window, cx);
                    });
                },
            )
            .absolute()
            .left_0()
            .top_0()
            .size_full(),
        )
    }
}
