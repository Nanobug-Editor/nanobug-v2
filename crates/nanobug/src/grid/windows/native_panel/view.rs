//! Retained native grid/editor drawing and pointer geometry.
use super::*;
use crate::grid::render::pane_border_offsets;
use crate::ui::{components::grid_file_row::FileRowState, theme::ThemeComponent};

fn assigned_title<'a>(
    pane: &Pane,
    title: &'a str,
    keys: &BTreeMap<String, Option<String>>,
) -> Option<GridShortcut<'a>> {
    title_shortcut(pane)?;
    Some(match keys.get(&format!("title:{}", pane.id)) {
        Some(key) => GridShortcut::assigned(title, key.clone()),
        None => GridShortcut::localized(title),
    })
}

fn paint_pane_border(
    frame: &mut Frame,
    pane: &Pane,
    selected: bool,
    modified: bool,
    spacing: &TextSpacing,
    keys: &BTreeMap<String, Option<String>>,
) {
    let dirty_title;
    let title = if modified {
        dirty_title = format!("{} [+]", pane.title);
        &dirty_title
    } else {
        &pane.title
    };
    if let Some(shortcut) = assigned_title(pane, title, keys) {
        frame.border_with_title(selected, false, false, |frame, slot, color| {
            shortcut.draw(frame, 0, slot, color, spacing)
        });
    } else {
        frame.border(title, selected, false, spacing);
    }
}

/// Overlay a bounded hint on empty host text, without altering drafts or IME composition.
fn paint_placeholder(
    frame: &mut Frame,
    editor: &EditorWindow,
    area: Rect,
    hint: &str,
    spacing: &TextSpacing,
) {
    if !hint.is_empty() && editor.vim().doc.text.is_empty() && editor.composition().is_empty() {
        frame.styled_label(
            0,
            0..editor.text_area(area).w,
            hint,
            TEXT,
            spacing,
            LabelStyle::Dimmed,
        );
    }
}

impl NativePanel {
    /// Embedded file surfaces use the enabled provider without opening a filesystem path.
    pub(in crate::grid) fn snapshot_scenes(
        &mut self,
        metrics: Metrics,
        now: f64,
        dpi: f32,
        providers: &nanobug::plugins::session::View,
        project: u64,
        cx: &mut App,
    ) -> Vec<super::super::editor::file_surface::SurfaceScene> {
        if self.menu_open() {
            return Vec::new();
        }
        let areas = self
            .panes
            .keys()
            .filter_map(|id| self.content_area(id).map(|area| (id.clone(), area)))
            .collect::<Vec<_>>();
        let mut scenes = Vec::new();
        for (id, area) in areas {
            if let Some(surface) = self
                .panes
                .get_mut(&id)
                .and_then(|state| state.surface.as_mut())
            {
                surface.bind_snapshot(providers, project);
                scenes.push(surface.prepare(area.pixels(metrics), now, dpi, cx));
                if let Some(error) = surface.take_error() {
                    self.error = Some(error);
                }
            }
        }
        scenes
    }

    /// Read the retained text layer without rebuilding it, for first-frame input regressions.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn rendered_text_row(
        &self,
        pane: &str,
        row: usize,
        cx: &App,
    ) -> Option<String> {
        Some(
            self.panes
                .get(pane)?
                .layers
                .as_ref()?
                .text
                .read(cx)
                .row_text(row),
        )
    }

    /// Observe a painted body without forcing a synchronous redraw or publishing a test frame.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn presented_text_at(
        &self,
        pane: &str,
        needle: &str,
        cx: &App,
    ) -> Option<std::time::Instant> {
        let panel = self.panes.get(pane)?.layers.as_ref()?.text.read(cx);
        panel
            .presented_contains(needle)
            .then(|| panel.presented_at())?
    }

    /// Observe the actual title runs independently of the pane's scrolling body.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn rendered_title_labels(
        &self,
        pane: &str,
        cx: &App,
    ) -> Option<Vec<String>> {
        Some(
            self.panes
                .get(pane)?
                .layers
                .as_ref()?
                .chrome
                .read(cx)
                .row_labels(0),
        )
    }

    /// Fixed headings from the actual retained chrome layer, excluding scrolling row labels.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn rendered_header_labels(
        &self,
        pane: &str,
        cx: &App,
    ) -> Option<Vec<String>> {
        let area = self.areas.get(pane)?;
        let content = self.content_area(pane)?;
        Some(
            self.panes
                .get(pane)?
                .layers
                .as_ref()?
                .chrome
                .read(cx)
                .row_labels(content.y - area.y),
        )
    }

    /// Inspect the actual retained labels and controls without changing list state.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn rendered_list<'a>(
        &self,
        pane: &str,
        cx: &'a App,
    ) -> Option<&'a RenderPanel> {
        Some(self.panes.get(pane)?.layers.as_ref()?.text.read(cx))
    }

    pub(in crate::grid) fn is_menu_layer(&self, layer: &GridLayer) -> bool {
        if self.context_open() {
            self.context_menu
                .as_ref()
                .is_some_and(|menu| menu.owns_layer(layer))
        } else {
            self.menu_open()
                && [self.menu_panel.as_ref(), self.menu_text_panel.as_ref()]
                    .contains(&Some(&layer.panel))
        }
    }

    pub(in crate::grid) fn menu_masks(
        &self,
        metrics: Metrics,
        window: &gpui::Window,
        cx: &App,
    ) -> Vec<crate::grid::render::PopupMask> {
        if self.context_open() {
            return self
                .context_menu
                .as_ref()
                .map(|menu| menu.masks(metrics, window, cx))
                .unwrap_or_default();
        }
        if self.menu_open()
            && let Some(panel) = &self.menu_panel
        {
            return vec![
                panel
                    .read(cx)
                    .popup_mask(self.menu_area().pixels(metrics), window, cx),
            ];
        }
        Vec::new()
    }

    /// Paint each native component into retained, independently clipped grid layers.
    pub(in crate::grid) fn layers(
        &mut self,
        metrics: Metrics,
        spacing: &TextSpacing,
        mappings: &InputMappings,
        window: Option<&gpui::Window>,
        cx: &mut App,
    ) -> Vec<GridLayer> {
        self.animated_layers(
            metrics,
            spacing,
            mappings,
            window.map(|w| (w, nanobug::animation::transition::Effect::Menu.pose(1.))),
            cx,
        )
    }

    pub(in crate::grid) fn animated_layers(
        &mut self,
        metrics: Metrics,
        spacing: &TextSpacing,
        mappings: &InputMappings,
        presentation: Option<(&gpui::Window, nanobug::animation::transition::Pose)>,
        cx: &mut App,
    ) -> Vec<GridLayer> {
        let mut result = Vec::new();
        let mut name_preview = None;
        let modal = self.menu_open();
        let right = self
            .areas
            .values()
            .map(|area| area.x + area.w)
            .max()
            .unwrap_or(0)
            .saturating_sub(1);
        let bordered_areas = self.bordered_areas();
        let focused_frame = self.focused_frame();
        self.frame_layers.truncate(self.frames.len());
        for (index, container) in self.frames.iter().enumerate() {
            if self.frame_layers.len() == index {
                self.frame_layers
                    .push(cx.new(|_| RenderPanel::new(metrics)));
            }
            let area = container.area;
            if area.w == 0 || area.h == 0 {
                continue;
            }
            let selected = !modal && focused_frame == Some(index);
            let mut chrome = Frame::new(area.w, area.h);
            if let Some(id) = &container.toolbar
                && let Some(pane) = self.frame.panes.iter().find(|pane| pane.id == *id)
                && let Content::Buttons { items } = &pane.content
            {
                let bar = self.areas[id];
                let start = bar.x - area.x;
                let slots = buttons(items, &self.assigned_keys).trailing(
                    start..start + bar.w,
                    0..1,
                    1,
                    spacing,
                );
                let first = slots
                    .iter()
                    .find(|slot| !slot.columns.is_empty())
                    .map(|slot| slot.columns.start);
                chrome.border_with_title(selected, false, false, |frame, mut columns, color| {
                    if let Some(x) = first {
                        columns.end = x.saturating_sub(2).max(columns.start);
                    }
                    frame.label(0, columns, &container.title, color, spacing)
                });
                if let Some(x) = first {
                    chrome.outline_header_gap(x - 1..start + bar.w + 1);
                }
                for slot in slots {
                    let color = button_color(&self.frame, id, slot.action);
                    chrome.button_enabled(0, &slot, color, spacing, !items[slot.action].disabled);
                }
            } else {
                chrome.border(&container.title, selected, false, spacing);
            }
            let (top, bottom) = pane_border_offsets(area, &bordered_areas, metrics);
            chrome.offset_pane_borders(top, bottom);
            let layer = &self.frame_layers[index];
            layer.update(cx, |panel, cx| panel.set(chrome, cx));
            result.push(GridLayer {
                panel: layer.clone(),
                bounds: area.pixels(metrics),
                clip: None,
                feather: Default::default(),
            });
        }
        self.graph_bridge_layers.truncate(self.graph_bridges.len());
        for (index, bridge) in self.graph_bridges.iter().enumerate() {
            if self.graph_bridge_layers.len() == index {
                self.graph_bridge_layers
                    .push(cx.new(|_| RenderPanel::new(metrics)));
            }
            let frame = bridge.frame();
            let layer = &self.graph_bridge_layers[index];
            layer.update(cx, |panel, cx| panel.set(frame, cx));
            result.push(GridLayer {
                panel: layer.clone(),
                bounds: bridge.area.pixels(metrics),
                clip: None,
                feather: Default::default(),
            });
        }
        for pane in &self.frame.panes {
            if self
                .frames
                .iter()
                .any(|frame| frame.toolbar.as_ref() == Some(&pane.id))
            {
                continue;
            }
            let Some(area) = self
                .areas
                .get(&pane.id)
                .copied()
                .filter(|area| area.w > 0 && area.h > 0)
            else {
                continue;
            };
            let inline = self.inline.contains(&pane.id);
            let content = self.content_area(&pane.id).unwrap_or_default();
            let body = self.body_area(&pane.id).unwrap_or_default();
            let editor_area = self.editor_area(&pane.id).unwrap_or(area);
            let selection_members = self
                .frame
                .selection_groups
                .get(&pane.id)
                .and_then(|group| self.selections.get(group));
            let state = self.panes.get_mut(&pane.id).unwrap();
            let list_rows = match &pane.content {
                Content::List { rows, .. } => Some(state.visible_rows(rows)),
                _ => None,
            };
            // Only visible graph geometry reserves width; include the partial row while scrolling.
            let lanes = state.fixed_graph_lanes.unwrap_or_else(|| {
                let visible = body.h + usize::from(state.scroll.y().fraction() > 0.);
                super::graph::occupied_lanes(
                    list_rows
                        .unwrap_or_default()
                        .iter()
                        .skip(state.scroll.y().first_cell())
                        .take(visible),
                )
            });
            let layers = state.layers.get_or_insert_with(|| EditorLayers {
                chrome: cx.new(|_| RenderPanel::new(metrics)),
                numbers: cx.new(|_| RenderPanel::new(metrics)),
                text: cx.new(|_| RenderPanel::new(metrics)),
            });
            let selected = pane.id == self.focus && !modal;
            // Context lists retain their selected row without a second cursor or active border.
            let row_selected = selected
                || (!modal && self.frame.retained_selections.contains(&pane.id))
                || selection_members.is_some();
            if let Content::Buttons { items } = &pane.content {
                // Standalone panes keep content margins; inline footers already exclude their frame.
                let mut frame = Frame::new(content.w, content.h);
                for slot in buttons(items, &self.assigned_keys).trailing(
                    0..content.w,
                    0..content.h,
                    1,
                    spacing,
                ) {
                    frame.button_enabled(
                        slot.row,
                        &slot,
                        button_color(&self.frame, &pane.id, slot.action),
                        spacing,
                        !items[slot.action].disabled,
                    );
                }
                layers.chrome.update(cx, |panel, cx| panel.set(frame, cx));
                result.push(GridLayer {
                    panel: layers.chrome.clone(),
                    bounds: content.pixels(metrics),
                    clip: None,
                    feather: Default::default(),
                });
                continue;
            }
            if area.h > 1
                && let Some(editor) = &mut state.editor
            {
                editor.set_input_mappings(mappings.clone());
                let mut frames = editor.frames(
                    WindowFrame {
                        area: editor_area,
                        selected,
                        modal_open: modal,
                        controls_hovered: false,
                        spacing,
                    },
                    editor_area.x + editor_area.w,
                    mappings,
                );
                if let Content::Text { document } = &pane.content {
                    paint_placeholder(
                        &mut frames.text,
                        editor,
                        editor_area,
                        &document.placeholder,
                        spacing,
                    );
                }
                frames.chrome = Frame::new(area.w, area.h);
                // Shared documents own their dirty state; guest snapshot text cannot infer it.
                let modified = matches!(&pane.content, Content::Text { document }
                    if document.binding.is_some())
                    && editor.modified();
                paint_pane_border(
                    &mut frames.chrome,
                    pane,
                    selected,
                    modified,
                    spacing,
                    &self.assigned_keys,
                );
                let (top, bottom) = pane_border_offsets(area, &bordered_areas, metrics);
                frames.chrome.offset_pane_borders(top, bottom);
                layers
                    .chrome
                    .update(cx, |panel, cx| panel.set(frames.chrome, cx));
                layers
                    .numbers
                    .update(cx, |panel, cx| panel.set(frames.numbers, cx));
                layers
                    .text
                    .update(cx, |panel, cx| panel.set(frames.text, cx));
                result.push(GridLayer {
                    panel: layers.chrome.clone(),
                    bounds: area.pixels(metrics),
                    clip: None,
                    feather: Default::default(),
                });
                result.extend(editor.content_layers(
                    editor_area,
                    metrics,
                    &layers.numbers,
                    &layers.text,
                ));
                continue;
            }
            let mut chrome = Frame::new(area.w, area.h);
            if !inline
                && area.h <= 2
                && let Content::Label { text } = &pane.content
            {
                for (row, line) in text.lines().take(area.h).enumerate() {
                    chrome.label(row, 1..area.w.saturating_sub(1), line, TEXT, spacing);
                }
            } else if !inline && area.h == 1 {
                let ink = if selected { GOLD } else { TEXT };
                if let Some(shortcut) = assigned_title(pane, &pane.title, &self.assigned_keys) {
                    shortcut.draw(&mut chrome, 0, 0..area.w, ink, spacing);
                } else {
                    chrome.styled_label(0, 0..area.w, &pane.title, ink, spacing, LabelStyle::Text);
                }
            } else if !inline {
                paint_pane_border(
                    &mut chrome,
                    pane,
                    selected,
                    false,
                    spacing,
                    &self.assigned_keys,
                );
            }
            if (inline || area.h > 2)
                && content.h > 0
                && let Content::List { header, .. } = &pane.content
            {
                for (column, slot) in header
                    .iter()
                    .zip(super::layout::list_slots(header, content.w, lanes).columns)
                {
                    let left = content.x - area.x;
                    chrome.label(
                        content.y - area.y,
                        left + slot.start..left + slot.end,
                        &column.text,
                        TEXT,
                        spacing,
                    );
                }
            }
            let (top, bottom) = pane_border_offsets(area, &bordered_areas, metrics);
            chrome.offset_pane_borders(top, bottom);
            layers.chrome.update(cx, |panel, cx| panel.set(chrome, cx));
            result.push(GridLayer {
                panel: layers.chrome.clone(),
                bounds: area.pixels(metrics),
                clip: None,
                feather: Default::default(),
            });
            if !inline && area.h <= 2 || body.w == 0 || body.h == 0 {
                continue;
            }
            let first = state.scroll.y().first_cell();
            let mut frame = Frame::viewport(body.w, body.h + 1, first);
            match &pane.content {
                Content::List { .. } => {
                    let rows = list_rows.unwrap();
                    // All lists share Explorer's selection palette; tables keep the window material.
                    frame.set_theme_component(ThemeComponent::ExplorerTree);
                    if state.tree.is_none() {
                        frame.hide_theme_background();
                    }
                    let mut tree_rows = state
                        .tree
                        .as_ref()
                        .map(|tree| tree.visible_rows(first, body.h));
                    for (offset, row) in rows.iter().skip(first).take(body.h + 1).enumerate() {
                        let overlay = self
                            .frame
                            .row_overlays
                            .get(&pane.id)
                            .map(|states| states.row(first + offset, row));
                        let row = overlay.as_deref().unwrap_or(row);
                        if let Some((_, tree_row)) = tree_rows.as_mut().and_then(Iterator::next) {
                            if selected
                                && state.selected.as_ref() == Some(&row.id)
                                && let Some((columns, preview, inset)) = file_tree::name_preview(
                                    body.w,
                                    right.saturating_sub(body.x),
                                    row,
                                    &tree_row,
                                    spacing,
                                )
                            {
                                let area = Rect {
                                    x: body.x + columns.start,
                                    y: body.y + offset,
                                    w: columns.len(),
                                    h: 1,
                                };
                                let mut bounds = area.pixels(metrics);
                                bounds.origin.x += gpui::px(
                                    inset as f32 / crate::ui::text::UNITS_PER_COLUMN as f32
                                        * metrics.cw,
                                );
                                bounds.origin.y -=
                                    gpui::px(state.scroll.y().fraction() * metrics.lh);
                                let viewport = body.pixels(metrics);
                                let clip = bounds.intersect(&gpui::Bounds::from_corners(
                                    gpui::point(bounds.left(), viewport.top()),
                                    gpui::point(bounds.right(), viewport.bottom()),
                                ));
                                if !clip.is_empty() {
                                    name_preview = Some((bounds, clip, preview));
                                }
                            }
                            list_tree::paint_row(
                                &mut frame,
                                offset,
                                row,
                                &tree_row,
                                (row_selected && state.selected.as_ref() == Some(&row.id))
                                    .then_some(true),
                                spacing,
                                row.svg_icon
                                    .as_ref()
                                    .and_then(|key| self.frame.svg_icons.get(key))
                                    .map(String::as_str),
                            );
                            continue;
                        }
                        if row_selected
                            && selection_members.map_or_else(
                                || state.selected.as_ref() == Some(&row.id),
                                |selection| selection.ids.contains(&row.id),
                            )
                            && let Some(tint) = FileRowState::selection(true).tint()
                        {
                            frame.tint(offset, 0, body.w, tint);
                        }
                        let prefix = format!(
                            "{}{}{}{}",
                            "  ".repeat(row.depth),
                            row.expanded
                                .map_or("", |open| if open { "▾ " } else { "▸ " }),
                            row.checked
                                .map_or("", |checked| if checked { "[x] " } else { "[ ] " }),
                            if row.current { "● " } else { "" }
                        );
                        let style = if row.disabled {
                            LabelStyle::Dimmed
                        } else {
                            LabelStyle::Text
                        };
                        let slots = super::layout::list_slots(&row.columns, body.w, lanes);
                        if let Some(graph) = state
                            .local_graph
                            .as_ref()
                            .and_then(|rows| rows.get(first + offset))
                        {
                            super::graph::paint_local(
                                &mut frame,
                                offset,
                                slots.graph.clone(),
                                graph,
                            );
                        } else if let Some(graph) = &row.graph {
                            super::graph::paint(&mut frame, offset, slots.graph.clone(), graph);
                        }
                        if row.columns.is_empty() {
                            frame.styled_label(
                                offset,
                                slots.text_start..body.w,
                                &format!("{prefix}{}", row.text),
                                TEXT,
                                spacing,
                                style,
                            );
                        } else {
                            for (index, (column, slot)) in
                                row.columns.iter().zip(slots.columns).enumerate()
                            {
                                let text = if index == 0 {
                                    format!("{prefix}{}", column.text)
                                } else {
                                    column.text.clone()
                                };
                                let text = spacing.ellipsize(&text, slot.len());
                                let column_style = if self.frame.dim_column_styles
                                    && row.dimmed_columns.contains(&index)
                                    && !(row_selected
                                        && (selection_members
                                            .is_some_and(|members| members.ids.contains(&row.id))
                                            || state.selected.as_ref() == Some(&row.id)))
                                {
                                    LabelStyle::Dimmed
                                } else {
                                    style
                                };
                                if let Some(ink) = self
                                    .column_ink
                                    .get(&row.id)
                                    .filter(|ink| ink.column == index)
                                {
                                    frame.status_label(
                                        offset,
                                        slot,
                                        &text,
                                        spacing,
                                        column_style,
                                        &ink.spans,
                                    );
                                } else {
                                    frame.styled_label(
                                        offset,
                                        slot,
                                        &text,
                                        TEXT,
                                        spacing,
                                        column_style,
                                    );
                                }
                            }
                        }
                    }
                }
                Content::Label { text } => {
                    for (row, line) in text.lines().skip(first).take(body.h + 1).enumerate() {
                        frame.label(row, 0..body.w, line, TEXT, spacing);
                    }
                }
                Content::Text { .. } | Content::Buttons { .. } => {}
            }
            layers.text.update(cx, |panel, cx| panel.set(frame, cx));
            result.push(GridLayer::scrolled(
                &layers.text,
                body,
                state.scroll.y().fraction(),
                metrics,
            ));
        }
        if let Some((bounds, clip, frame)) = name_preview {
            // Expose the same window material beneath the extension as Explorer does;
            // otherwise transparent selection tints leave neighboring code visible through names.
            result = result
                .into_iter()
                .flat_map(|layer| {
                    crate::grid::render::exposed_regions(layer.clip.unwrap_or(layer.bounds), clip)
                        .into_iter()
                        .filter(|region| !region.is_empty())
                        .map(move |region| GridLayer {
                            panel: layer.panel.clone(),
                            bounds: layer.bounds,
                            clip: Some(region),
                            feather: Default::default(),
                        })
                })
                .collect();
            let panel = self
                .tree_name_preview
                .get_or_insert_with(|| cx.new(|_| RenderPanel::new(metrics)));
            panel.update(cx, |panel, cx| panel.set(frame, cx));
            result.push(GridLayer {
                panel: panel.clone(),
                bounds,
                clip: Some(clip),
                feather: Default::default(),
            });
        }
        result.extend(self.hunk_layers(metrics, spacing, cx));
        if self.context_open() {
            self.anchor_context_menu();
            let viewport = self.context_viewport();
            let menu = self.context_menu.as_mut().unwrap();
            menu.refresh(viewport, spacing, metrics, cx);
            if let Some((window, pose)) = presentation {
                for mask in menu.masks(metrics, window, cx) {
                    let mask = GridLayer::fit_popup(&result, mask.motion(pose), cx);
                    result = result
                        .into_iter()
                        .flat_map(|layer| layer.excluding(&mask, window.scale_factor(), cx))
                        .collect();
                }
                result.extend(menu.layers(viewport, spacing, metrics, window, cx));
            }
        } else if modal {
            let area = self.menu_area();
            let menu = self.frame.menu.as_ref().unwrap();
            let mut frame = Frame::new(area.w, area.h);
            frame.border(&menu.title, true, false, spacing);
            let body = self.menu_body_area();
            let first = self.menu_scroll.y().first_cell();
            let mut content = Frame::viewport(body.w, body.h + 1, first);
            content.set_theme_component(ThemeComponent::ExplorerTree);
            content.hide_theme_background();
            for row in 0..body.h + 1 {
                content.tint(row, 0, body.w, style(cx).panel());
            }
            for (offset, (index, item)) in menu
                .items
                .iter()
                .enumerate()
                .skip(first)
                .take(body.h + 1)
                .enumerate()
            {
                if index == self.menu_selected
                    && let Some(tint) = FileRowState::selection(true).tint()
                {
                    content.tint(offset, 0, body.w, tint);
                }
                let row =
                    BorrowedButtonRow::new([(index, button(index, item, &self.assigned_keys))]);
                for slot in row.slots(1..body.w.saturating_sub(1), ButtonAlign::Start, 1, spacing) {
                    content.button_enabled(
                        offset,
                        &slot,
                        if item.disabled { MUTED } else { TEXT },
                        spacing,
                        !item.disabled,
                    );
                }
            }
            let panel = self
                .menu_panel
                .get_or_insert_with(|| cx.new(|_| RenderPanel::new(metrics)));
            panel.update(cx, |panel, cx| {
                panel.set_appearance(metrics, cx);
                panel.set(frame, cx);
            });
            if let Some((window, pose)) = presentation {
                let mask = panel
                    .read(cx)
                    .popup_mask(area.pixels(metrics), window, cx)
                    .motion(pose);
                let mask = GridLayer::fit_popup(&result, mask, cx);
                result = result
                    .into_iter()
                    .flat_map(|layer| layer.excluding(&mask, window.scale_factor(), cx))
                    .collect();
            }
            result.push(GridLayer {
                panel: panel.clone(),
                bounds: area.pixels(metrics),
                clip: None,
                feather: Default::default(),
            });
            let panel = self
                .menu_text_panel
                .get_or_insert_with(|| cx.new(|_| RenderPanel::new(metrics)));
            panel.update(cx, |panel, cx| panel.set(content, cx));
            result.push(GridLayer::scrolled(
                panel,
                body,
                self.menu_scroll.y().fraction(),
                metrics,
            ));
        }
        // Retained glyphs and their workspace-anchored clips must use the same current
        // grid metrics as these layer bounds, including after zoom and client resizing.
        for layer in &result {
            layer
                .panel
                .update(cx, |panel, cx| panel.set_appearance(metrics, cx));
        }
        result
    }
}

fn button_color(panel: &Panel, id: &str, index: usize) -> u32 {
    if panel.frame_toolbars.get(id) == Some(&Some(index)) {
        crate::ui::theme::ACCENT
    } else {
        TEXT
    }
}

/// Parse once per input or paint using the same component as ordinary native buttons.
fn button<'a>(
    index: usize,
    item: &'a MenuItem,
    keys: &'a BTreeMap<String, Option<String>>,
) -> GridShortcut<'a> {
    match keys
        .get(&format!("button:{index}:{}", item.action))
        .or_else(|| keys.get(&item.action))
    {
        Some(key) => GridShortcut::assigned_label(&item.label, key.as_deref()),
        None => GridShortcut::localized_button(&item.label),
    }
}

pub(super) fn buttons<'a>(
    items: &'a [MenuItem],
    keys: &'a BTreeMap<String, Option<String>>,
) -> BorrowedButtonRow<'a, usize> {
    BorrowedButtonRow::new(
        items
            .iter()
            .enumerate()
            .map(|(index, item)| (index, button(index, item, keys))),
    )
}

#[cfg(test)]
mod placeholder_tests {
    use super::*;
    use std::sync::Arc;

    /// Real host drafts and transient IME text control the overlay, even before the guest catches up.
    #[test]
    fn placeholder_tracks_live_draft_without_editing_document() {
        let spacing = TextSpacing::new(
            Arc::new(gpui::NoopTextSystem::new()),
            gpui::FontId(0),
            16.,
            9.,
        );
        let area = Rect {
            x: 0,
            y: 0,
            w: 30,
            h: 8,
        };
        let mut declaration: Panel = serde_json::from_value(json!({
            "id":"input", "focus":"commit", "layout":{"type":"pane","id":"commit"},
            "panes":[{"id":"commit","title":"Commit","content":{"type":"text","document":{
                "id":"message","draft":true,"placeholder":"暂无文件更改","presentation":{"gutter":"hidden"}
            }}}]
        })).unwrap();
        let mut panel = NativePanel::new(&declaration, 1, "");
        let paint = |panel: &NativePanel| {
            let editor = panel.panes["commit"].editor.as_ref().unwrap();
            let Content::Text { document } = &panel.frame.panes[0].content else {
                panic!()
            };
            let mut frame = Frame::new(30, 8);
            paint_placeholder(&mut frame, editor, area, &document.placeholder, &spacing);
            frame
        };
        let expected = |text: &str| {
            let mut frame = Frame::new(30, 8);
            frame.styled_label(0, 0..28, text, TEXT, &spacing, LabelStyle::Dimmed);
            frame
        };
        assert!(paint(&panel) == expected("暂无文件更改"));
        assert!(panel.editor().unwrap().vim().doc.text.is_empty());
        assert_eq!(panel.editor().unwrap().vim().doc.revision, 0);

        // Repository metadata can change with the same document revision and identity.
        declaration.revision += 1;
        let Content::Text { document } = &mut declaration.panes[0].content else {
            panic!()
        };
        document.placeholder = "请输入描述".into();
        panel.sync(&declaration, 1, "");
        assert!(paint(&panel) == expected("请输入描述"));

        let editor = panel
            .panes
            .get_mut("commit")
            .unwrap()
            .editor
            .as_mut()
            .unwrap();
        editor.composition_mut().mark(None, "输入", None);
        assert!(paint(&panel) == Frame::new(30, 8));
        panel
            .panes
            .get_mut("commit")
            .unwrap()
            .editor
            .as_mut()
            .unwrap()
            .composition_mut()
            .clear();
        assert!(paint(&panel) == expected("请输入描述"));

        // A durable draft wins over the empty text in a newly received guest declaration.
        panel = NativePanel::new(&declaration, 1, "saved draft");
        assert!(paint(&panel) == Frame::new(30, 8));
        assert_eq!(panel.editor().unwrap().vim().doc.text, "saved draft");
        let editor = panel
            .panes
            .get_mut("commit")
            .unwrap()
            .editor
            .as_mut()
            .unwrap();
        editor.edit(|vim, _| {
            vim.doc.replace(0..vim.doc.text.len(), "", true);
            nanobug::vim::Action::None
        });
        assert!(paint(&panel) == expected("请输入描述"));
        let editor = panel
            .panes
            .get_mut("commit")
            .unwrap()
            .editor
            .as_mut()
            .unwrap();
        editor.edit(|vim, _| {
            vim.doc.replace(0..0, "typed draft", true);
            nanobug::vim::Action::None
        });
        assert!(paint(&panel) == Frame::new(30, 8));
        assert_eq!(panel.editor().unwrap().vim().doc.text, "typed draft");
    }
}
