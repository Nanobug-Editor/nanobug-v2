//! Independent native viewport animation and aligned comparison scrolling.
use super::*;
impl NativePanel {
    /// Horizontal comparison navigation uses shared visible rows; unrelated panes retain their caret.
    pub(super) fn transfer_comparison_caret(&mut self, destination: &str, spacing: &TextSpacing) {
        let group = |id: &str| self.frame.panes.iter().find(|pane| pane.id == id)
            .and_then(|pane| match &pane.content {
                Content::Text { document } => document.presentation.scroll_group.as_deref(),
                _ => None,
            });
        let Some(source_group) = group(&self.focus) else { return; };
        if group(destination) != Some(source_group) { return; }
        let Some(caret) = self.editor().and_then(|editor| editor.comparison_caret(spacing)) else { return; };
        if let Some(state) = self.panes.get_mut(destination)
            && let Some(editor) = &mut state.editor
        {
            state.reveal_pending |= editor.place_comparison_caret(caret, spacing);
        }
    }

    /// Update smooth viewport springs without moving the hidden ordinary editor.
    pub(in crate::grid) fn advance(
        &mut self,
        spacing: &TextSpacing,
        input: ScrollInput,
        horizontal: ScrollInput,
        now: f64,
    ) {
        self.collect_comparisons();
        if self.context_open() {
            let viewport = self.context_viewport();
            self.context_menu.as_mut().unwrap().advance(input, viewport, spacing, now);
            return;
        }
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
            // A transferred caret can be offscreen on either axis, even when the
            // frame advances without a movement key or a wheel event.
            let reveal = std::mem::take(&mut state.reveal_pending);
            let input = if reveal {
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
                        if reveal {
                            ScrollInput::Reveal
                        } else if active {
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

    /// Share one complete vertical animation while preserving each pane's horizontal position.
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
        let Some(scroll) = self
            .panes
            .get(&self.focus)
            .and_then(|state| state.editor.as_ref())
            .map(|editor| editor.buffer().scroll.y().clone())
        else {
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
                // Replaying a target delta would apply reversal policy twice and let the
                // peer's old spring pull the paired rows apart during a direction change.
                editor.synchronize_comparison_scroll(&scroll);
                editor.track_view(area, false, spacing, [ScrollInput::Advance; 2], now);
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
        if self.context_open() {
            let viewport = self.context_viewport();
            if let ScrollInput::Wheel(delta) = rows {
                if self.context_menu.as_mut().unwrap().wheel_rows(position, delta as f32, viewport, spacing, metrics).is_none() {
                    return Vec::new();
                }
            }
            self.advance(spacing, rows, ScrollInput::Advance, now);
            return Vec::new();
        }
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
        if self.comparisons.busy(){return true;}
        if self.context_open() { return self.context_menu.as_ref().is_some_and(|menu| menu.scrolling()); }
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
