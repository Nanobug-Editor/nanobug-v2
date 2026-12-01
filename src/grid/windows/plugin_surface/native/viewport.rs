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
            self.menu_scroll.track_rows(
                input,
                Some(self.menu_selected),
                area.h.saturating_sub(2),
                count,
                now,
            );
            return;
        }
        for pane in &self.frame.panes {
            let Some(area) = self.areas.get(&pane.id).copied() else {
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
                let selected = rows
                    .iter()
                    .position(|row| state.selected.as_ref() == Some(&row.id));
                state
                    .scroll
                    .track_rows(input, selected, body.h, rows.len(), now);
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
        let Some(target) = self
            .panes
            .get(&self.focus)
            .and_then(|state| state.editor.as_ref())
            .map(|editor| editor.buffer().scroll.target())
        else {
            return;
        };
        for pane in &self.frame.panes {
            if pane.id == self.focus
                || !matches!(&pane.content, Content::Text { document } if document.presentation.scroll_group.as_deref() == Some(group))
            {
                continue;
            }
            if let Some(area) = self.areas.get(&pane.id)
                && let Some(editor) = self
                    .panes
                    .get_mut(&pane.id)
                    .and_then(|state| state.editor.as_mut())
            {
                editor.track_view(
                    *area,
                    false,
                    spacing,
                    [ScrollInput::Position(target), ScrollInput::Advance],
                    now,
                );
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
    ) {
        if self.menu_open() {
            self.advance(spacing, rows, ScrollInput::Advance, now);
            return;
        }
        let (x, y) = metrics.cell(position);
        let Some(id) = self
            .areas
            .iter()
            .find(|(_, area)| area.contains(x, y))
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        let focus = std::mem::replace(&mut self.focus, id);
        self.advance(spacing, rows, columns, now);
        self.focus = focus;
    }

    /// Accumulate horizontal wheel pixels on the hovered native editor, independently per side.
    pub(in crate::grid) fn wheel_columns_at(
        &mut self,
        position: Point<Pixels>,
        metrics: Metrics,
        delta: f32,
    ) -> isize {
        if self.menu_open() {
            return 0;
        }
        let (x, y) = metrics.cell(position);
        self.areas
            .iter()
            .find(|(_, area)| area.contains(x, y))
            .and_then(|(id, _)| self.panes.get_mut(id))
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
        let Some(area) = self.pane_area(&self.focus) else {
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
                    || pane.editor.as_ref().is_some_and(|editor| {
                        editor.buffer().scroll.is_active() || editor.buffer().columns.is_active()
                    })
            })
    }
}
