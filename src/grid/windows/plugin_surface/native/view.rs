//! Retained native grid/editor drawing and pointer geometry.
use super::*;
impl NativePanel {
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

    /// Observe the actual retained list labels in native rendering regressions without changing state.
    #[cfg(all(test, windows))]
    pub(in crate::grid) fn rendered_row_labels(
        &self,
        pane: &str,
        row: usize,
        cx: &App,
    ) -> Option<Vec<String>> {
        Some(
            self.panes
                .get(pane)?
                .layers
                .as_ref()?
                .text
                .read(cx)
                .row_labels(row),
        )
    }

    /// Native caret position for the workspace cursor and system IME anchor.
    pub(in crate::grid) fn caret(
        &self,
        spacing: &TextSpacing,
    ) -> Option<(f32, f32, f32, bool, bool)> {
        Some(
            self.editor()?
                .body_caret(*self.areas.get(&self.focus)?, spacing),
        )
    }
    /// Retained text layer and clip used by the shared workspace cursor.
    pub(in crate::grid) fn cursor_panel(&self) -> Option<(Entity<RenderPanel>, Rect)> {
        let editor = self.editor()?;
        let state = self.panes.get(&self.focus)?;
        Some((
            state.layers.as_ref()?.text.clone(),
            editor.text_area(*self.areas.get(&self.focus)?),
        ))
    }

    /// Paint each native component into retained, independently clipped grid layers.
    pub(in crate::grid) fn layers(
        &mut self,
        metrics: Metrics,
        spacing: &TextSpacing,
        mappings: &InputMappings,
        cx: &mut App,
    ) -> Vec<GridLayer> {
        let mut result = Vec::new();
        let modal = self.menu_open();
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
            let selected = !modal
                && self
                    .areas
                    .get(&self.focus)
                    .is_some_and(|child| area.contains(child.x, child.y));
            let mut chrome = Frame::new(area.w, area.h);
            chrome.border(&container.title, selected, false, spacing);
            let layer = &self.frame_layers[index];
            layer.update(cx, |panel, cx| panel.set(chrome, cx));
            result.push(GridLayer {
                panel: layer.clone(),
                bounds: area.pixels(metrics),
                clip: None,
            });
        }
        for pane in &self.frame.panes {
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
            let state = self.panes.get_mut(&pane.id).unwrap();
            let layers = state.layers.get_or_insert_with(|| EditorLayers {
                chrome: cx.new(|_| RenderPanel::new(metrics)),
                numbers: cx.new(|_| RenderPanel::new(metrics)),
                text: cx.new(|_| RenderPanel::new(metrics)),
            });
            let selected = pane.id == self.focus && !modal;
            if let Content::Buttons { items } = &pane.content {
                let mut frame = Frame::new(area.w, area.h);
                for slot in buttons(items).trailing(0..area.w, 0..area.h, 1, spacing) {
                    frame.button(
                        slot.row,
                        &slot,
                        if items[slot.action].disabled {
                            MUTED
                        } else {
                            TEXT
                        },
                        spacing,
                    );
                }
                layers.chrome.update(cx, |panel, cx| panel.set(frame, cx));
                result.push(GridLayer {
                    panel: layers.chrome.clone(),
                    bounds: area.pixels(metrics),
                    clip: None,
                });
                continue;
            }
            if area.h > 1
                && let Some(editor) = &mut state.editor
            {
                editor.set_input_mappings(mappings.clone());
                let mut frames = editor.frames(
                    WindowFrame {
                        area,
                        selected,
                        modal_open: modal,
                        controls_hovered: false,
                        spacing,
                    },
                    area.x + area.w,
                    mappings,
                );
                frames.chrome = Frame::new(area.w, area.h);
                frames.chrome.border(&pane.title, selected, false, spacing);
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
                });
                result.extend(editor.content_layers(area, metrics, &layers.numbers, &layers.text));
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
                chrome.styled_label(
                    0,
                    0..area.w,
                    &pane.title,
                    if selected { GOLD } else { TEXT },
                    spacing,
                    LabelStyle::Text,
                );
            } else if !inline {
                chrome.border(&pane.title, selected, false, spacing);
            }
            if (inline || area.h > 2)
                && content.h > 0
                && let Content::List { header, .. } = &pane.content
            {
                for (column, slot) in header
                    .iter()
                    .zip(super::layout::column_slots(header, content.w))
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
            layers.chrome.update(cx, |panel, cx| panel.set(chrome, cx));
            result.push(GridLayer {
                panel: layers.chrome.clone(),
                bounds: area.pixels(metrics),
                clip: None,
            });
            if !inline && area.h <= 2 || body.w == 0 || body.h == 0 {
                continue;
            }
            let first = state.scroll.first_cell();
            let mut frame = Frame::viewport(body.w, body.h + 1, first);
            match &pane.content {
                Content::List { rows, .. } => {
                    if state.file_tree.is_some() {
                        frame.set_theme_component(crate::ui::theme::ThemeComponent::ExplorerTree);
                    }
                    let mut tree_rows = state
                        .file_tree
                        .as_ref()
                        .map(|tree| tree.visible_rows(first, body.h));
                    for (offset, row) in rows.iter().skip(first).take(body.h + 1).enumerate() {
                        if let Some((_, tree_row)) = tree_rows.as_mut().and_then(Iterator::next)
                            && file_tree::paint_row(
                                &mut frame,
                                offset,
                                body.w,
                                row,
                                &tree_row,
                                (state.selected.as_ref() == Some(&row.id)).then_some(!modal),
                                spacing,
                            )
                        {
                            continue;
                        }
                        if state.selected.as_ref() == Some(&row.id) {
                            frame.tint(offset, 0, body.w, CURRENT);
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
                        if row.columns.is_empty() {
                            frame.styled_label(
                                offset,
                                0..body.w,
                                &format!("{prefix}{}", row.text),
                                TEXT,
                                spacing,
                                style,
                            );
                        } else {
                            for (index, (column, slot)) in row
                                .columns
                                .iter()
                                .zip(super::layout::column_slots(&row.columns, body.w))
                                .enumerate()
                            {
                                let text = if index == 0 {
                                    format!("{prefix}{}", column.text)
                                } else {
                                    column.text.clone()
                                };
                                frame.styled_label(offset, slot, &text, TEXT, spacing, style);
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
                state.scroll.fraction(),
                metrics,
            ));
        }
        if modal {
            let area = self.menu_area();
            let menu = self.frame.menu.as_ref().unwrap();
            let mut frame = Frame::new(area.w, area.h);
            for row in 0..area.h {
                frame.tint(row, 0, area.w, style(cx).panel());
            }
            frame.border(&menu.title, true, false, spacing);
            let body = Rect {
                x: area.x + 1,
                y: area.y + 1,
                w: area.w.saturating_sub(2),
                h: area.h.saturating_sub(2),
            };
            let first = self.menu_scroll.first_cell();
            let mut content = Frame::viewport(body.w, body.h + 1, first);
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
                if index == self.menu_selected {
                    content.tint(offset, 0, body.w, CURRENT);
                }
                let row = BorrowedButtonRow::new([(index, BorrowedMnemonic::parse(&item.label))]);
                for slot in row.slots(1..body.w.saturating_sub(1), ButtonAlign::Start, 1, spacing) {
                    content.button(
                        offset,
                        &slot,
                        if item.disabled { MUTED } else { TEXT },
                        spacing,
                    );
                }
            }
            let panel = self
                .menu_panel
                .get_or_insert_with(|| cx.new(|_| RenderPanel::new(metrics)));
            panel.update(cx, |panel, cx| panel.set(frame, cx));
            result.push(GridLayer {
                panel: panel.clone(),
                bounds: area.pixels(metrics),
                clip: None,
            });
            let panel = self
                .menu_text_panel
                .get_or_insert_with(|| cx.new(|_| RenderPanel::new(metrics)));
            panel.update(cx, |panel, cx| panel.set(content, cx));
            result.push(GridLayer::scrolled(
                panel,
                body,
                self.menu_scroll.fraction(),
                metrics,
            ));
        }
        result
    }
}

/// Parse once per input or paint using the same component as ordinary native buttons.
pub(super) fn buttons(items: &[MenuItem]) -> BorrowedButtonRow<'_, usize> {
    BorrowedButtonRow::new(
        items
            .iter()
            .enumerate()
            .map(|(index, item)| (index, BorrowedMnemonic::parse(&item.label))),
    )
}
