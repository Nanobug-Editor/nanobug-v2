//! Independent native viewport animation and aligned comparison scrolling.
use super::*;
impl NativePanel {
    /// Update smooth viewport springs without moving the hidden ordinary editor.
    pub(in crate::grid) fn advance(
        &mut self,
        spacing: &TextSpacing,
        input: ScrollInput,
        horizontal: ScrollInput,
        now: f64,
    ) {
        if self.menu_open() {
            let area = self.menu_area();
            let count = self.frame.menu.as_ref().map_or(0, |menu| menu.items.len());
            let (selected, _) = self.menu_scroll.y_mut().track_rows(
                input,
                Some(self.menu_selected),
                area.h.saturating_sub(2),
                count,
                now,
            );
            if let Some(selected) = selected {
                self.menu_selected = selected;
            }
            return;
        }
        for pane in &self.frame.panes {
            let Some(area) = self.editor_area(&pane.id) else {
                continue;
            };
            let body = self.body_area(&pane.id).unwrap_or_default();
            let Some(state) = self.panes.get_mut(&pane.id) else {
                continue;
            };
            let active = pane.id == self.focus;
            let input = if std::mem::take(&mut state.reveal_pending) {
                ScrollInput::Reveal
            } else if active {
                input
            } else {
                ScrollInput::Advance
            };
            if let Some(editor) = &mut state.editor {
                editor.track_view(
                    area,
                    active,
                    spacing,
                    [
                        input,
                        if active {
                            horizontal
                        } else {
                            ScrollInput::Advance
                        },
                    ],
                    now,
                );
            } else if let Content::List { rows, .. } = &pane.content {
                let rows = state.visible_rows(rows);
                let selected = state.selected_index(rows);
                let (next, _) =
                    state
                        .scroll
                        .y_mut()
                        .track_rows(input, selected, body.h, rows.len(), now);
                if next != selected {
                    state.selected = next
                        .and_then(|index| rows.get(index))
                        .map(|row| row.id.clone());
                }
            }
        }
        self.synchronize_scroll(spacing, now);
    }

    /// Share the aligned display-row target while preserving each pane's horizontal position.
    pub(super) fn synchronize_scroll(&mut self, spacing: &TextSpacing, now: f64) {
        let group = self
            .frame
            .panes
            .iter()
            .find(|pane| pane.id == self.focus)
            .and_then(|pane| match &pane.content {
                Content::Text { document } => document.presentation.scroll_group.as_deref(),
                _ => None,
            });
        let Some(group) = group else {
            return;
        };
        let Some((target, wheel)) = self.panes.get(&self.focus).and_then(|state| {
            state.editor.as_ref().map(|editor| {
                let scroll = editor.buffer().scroll.y();
                (scroll.target(), scroll.wheel_active())
            })
        }) else {
            return;
        };
        for pane in &self.frame.panes {
            if pane.id == self.focus
                || !matches!(&pane.content, Content::Text { document } if document.presentation.scroll_group.as_deref() == Some(group))
            {
                continue;
            }
            if let Some(area) = self.editor_area(&pane.id)
                && let Some(editor) = self
                    .panes
                    .get_mut(&pane.id)
                    .and_then(|state| state.editor.as_mut())
            {
                // Preserve wheel ownership in the peer so its focused caret can follow on
                // the next frame, even when the pointer scrolled the unfocused comparison side.
                let input = if wheel {
                    ScrollInput::Wheel(
                        target as isize - editor.buffer().scroll.y().target() as isize,
                    )
                } else {
                    ScrollInput::Position(target)
                };
                editor.track_view(area, false, spacing, [input, ScrollInput::Advance], now);
            }
        }
    }

    /// Wheel input addresses the hovered component without changing its keyboard focus.
    pub(in crate::grid) fn scroll_at(
        &mut self,
        position: Point<Pixels>,
        metrics: Metrics,
        spacing: &TextSpacing,
        rows: ScrollInput,
        columns: ScrollInput,
        now: f64,
    ) -> Vec<Effect> {
        self.list_press = None;
        if self.menu_open() {
            self.advance(spacing, rows, ScrollInput::Advance, now);
            return Vec::new();
        }
        let (x, y) = metrics.cell(position);
        let Some(id) = self.pane_at(x, y) else {
            return Vec::new();
        };
        let focus = std::mem::replace(&mut self.focus, id.clone());
        self.advance(spacing, rows, columns, now);
        self.focus = focus;
        if matches!(rows, ScrollInput::Wheel(delta) if delta > 0) {
            self.reach_end(&id, now).into_iter().collect()
        } else {
            Vec::new()
        }
    }

    /// Accumulate horizontal wheel pixels on the hovered native editor, independently per side.
    pub(in crate::grid) fn wheel_columns_at(
        &mut self,
        position: Point<Pixels>,
        metrics: Metrics,
        delta: f32,
    ) -> isize {
        self.list_press = None;
        if self.menu_open() {
            return 0;
        }
        let (x, y) = metrics.cell(position);
        self.pane_at(x, y)
            .and_then(|id| self.panes.get_mut(&id))
            .and_then(|pane| pane.editor.as_mut())
            .map_or(0, |editor| editor.wheel_columns(delta / metrics.cw))
    }

    /// Extend the actual native Vim selection during a pointer drag.
    pub(in crate::grid) fn drag(
        &mut self,
        position: Point<Pixels>,
        metrics: Metrics,
        spacing: &TextSpacing,
    ) -> bool {
        let Some(area) = self.editor_area(&self.focus) else {
            return false;
        };
        self.editor_mut()
            .is_some_and(|editor| editor.drag(position, area, metrics, spacing))
    }
    /// End a native text drag before ordinary workspace pointer handling resumes.
    pub(in crate::grid) fn stop_drag(&mut self) -> bool {
        self.editor_mut().is_some_and(|editor| editor.stop_drag())
    }

    /// Whether a retained viewport still needs animation ticks.
    pub(in crate::grid) fn scrolling(&self) -> bool {
        if self.menu_open() {
            return self.menu_scroll.is_active();
        }
        self.frame
            .panes
            .iter()
            .filter_map(|pane| {
                self.areas
                    .get(&pane.id)
                    .filter(|area| {
                        area.w > 0
                            && if self.inline.contains(&pane.id) {
                                self.body_area(&pane.id).is_some_and(|body| body.h > 0)
                            } else {
                                area.h > 1
                            }
                    })
                    .and_then(|_| self.panes.get(&pane.id))
            })
            .any(|pane| {
                pane.scroll.is_active()
                    || pane
                        .editor
                        .as_ref()
                        .is_some_and(|editor| editor.buffer().scroll.is_active())
            })
    }
}
