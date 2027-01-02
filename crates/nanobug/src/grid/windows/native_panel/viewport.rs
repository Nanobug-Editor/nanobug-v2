//! Independent native viewport animation and aligned comparison scrolling.
use super::*;
impl NativePanel {
    /// Horizontal comparison navigation uses shared visible rows; unrelated panes retain their caret.
    pub(super) fn transfer_comparison_caret(&mut self, destination: &str, spacing: &TextSpacing) {
        let group = |id: &str| {
            self.frame
                .panes
                .iter()
                .find(|pane| pane.id == id)
                .and_then(|pane| match &pane.content {
                    Content::Text { document } => document.presentation.scroll_group.as_deref(),
                    _ => None,
                })
        };
        let Some(source_group) = group(&self.focus) else {
            return;
        };
        if group(destination) != Some(source_group) {
            return;
        }
        let Some(caret) = self
            .editor()
            .and_then(|editor| editor.comparison_caret(spacing))
        else {
            return;
        };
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
        self.advance_from(None, spacing, input, horizontal, now);
    }

    /// Pointer input may scroll a sibling without taking ownership of a shared selection.
    fn advance_from(
        &mut self,
        hovered: Option<&str>,
        spacing: &TextSpacing,
        input: ScrollInput,
        horizontal: ScrollInput,
        now: f64,
    ) {
        self.collect_comparisons();
        if self.context_open() {
            let viewport = self.context_viewport();
            self.context_menu
                .as_mut()
                .unwrap()
                .advance(input, viewport, spacing, now);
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
        let mut paired_focus = false;
        for index in 0..self.frame.panes.len() {
            let source = hovered.unwrap_or(&self.focus);
            let pane = &self.frame.panes[index];
            if let Some([(first, a), (second, b)]) = self.comparison_pair(&pane.content) {
                if index == first {
                    let first = pane.id.as_str();
                    let second = self.frame.panes[second].id.as_str();
                    paired_focus |= source == first || source == second;
                    let pair = if source == second {
                        [(second, b), (first, a)]
                    } else {
                        [(first, a), (second, b)]
                    };
                    advance_pair(
                        &mut self.panes,
                        pair,
                        source,
                        spacing,
                        [input, horizontal],
                        now,
                    );
                }
                continue;
            }
            let Some(area) = self.editor_area(&pane.id) else {
                continue;
            };
            let body = self.body_area(&pane.id).unwrap_or_default();
            let Some(state) = self.panes.get_mut(&pane.id) else {
                continue;
            };
            let active = pane.id == source;
            let inputs = state.scroll_inputs(active, [input, horizontal]);
            if let Some(editor) = &mut state.editor {
                editor.track_view(area, active, spacing, inputs, now);
            } else if let Content::List { rows, .. } = &pane.content {
                let rows = state.visible_rows(rows);
                let selected = state.selected_index(rows);
                let (next, _) =
                    state
                        .scroll
                        .y_mut()
                        .track_rows(inputs[0], selected, body.h, rows.len(), now);
                if next != selected {
                    state.wheel_selected = true;
                    let row = next.and_then(|index| rows.get(index));
                    state.selected = row.map(|row| row.id.clone());
                    if row.is_some_and(|row| !row.disabled) {
                        self.follow_list_caret(index);
                    }
                }
            }
        }
        if !paired_focus {
            self.synchronize_scroll(hovered, spacing, now);
        }
    }

    /// Built-in owners may follow the caret as the wheel moves it between rows.
    /// Acknowledge that selection without asking the next frame to interrupt the spring.
    pub(in crate::grid) fn take_scroll_selections(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        for pane in &self.frame.panes {
            if let Content::List {
                on_select: Some(action),
                ..
            } = &pane.content
                && let Some(state) = self.panes.get_mut(&pane.id)
                && std::mem::take(&mut state.wheel_selected)
                && let Some(id) = &state.selected
                && state.published_selection.as_ref() != Some(id)
            {
                state.published_selection = Some(id.clone());
                effects.push(Effect::Action {
                    pane: pane.id.clone(),
                    action: action.clone(),
                    argument: serde_json::json!({"id":id, "wheel":true}),
                });
            }
        }
        effects
    }

    /// A two-source comparison has one shared column range. Three-way merges keep independent columns.
    fn comparison_pair(&self, content: &Content) -> Option<[(usize, Rect); 2]> {
        let Content::Text { document } = content else {
            return None;
        };
        let group = document.presentation.scroll_group.as_deref()?;
        let mut ids = self
            .frame
            .panes
            .iter()
            .enumerate()
            .filter_map(|(index, pane)| {
                matches!(&pane.content, Content::Text { document }
                if document.presentation.scroll_group.as_deref() == Some(group))
                .then_some(index)
            });
        let (first, second) = (ids.next()?, ids.next()?);
        if ids.next().is_some() {
            return None;
        }
        let text = |index: usize| {
            let id = &self.frame.panes[index].id;
            let editor = self.panes.get(id)?.editor.as_ref()?;
            let area = editor.text_area(self.editor_area(id)?);
            (editor.has_comparison_view() && area.w > 0 && area.h > 0).then_some(area)
        };
        Some([(first, text(first)?), (second, text(second)?)])
    }

    /// Remaining groups share only the vertical animation.
    fn synchronize_scroll(&mut self, hovered: Option<&str>, spacing: &TextSpacing, now: f64) {
        let source = hovered.unwrap_or(&self.focus);
        let group = self
            .frame
            .panes
            .iter()
            .find(|pane| pane.id == source)
            .and_then(|pane| match &pane.content {
                Content::Text { document } => document.presentation.scroll_group.as_deref(),
                _ => None,
            });
        let Some(group) = group else {
            return;
        };
        let Some(scroll) = self
            .panes
            .get(source)
            .and_then(|state| state.editor.as_ref())
            .map(|editor| editor.buffer().scroll.y().clone())
        else {
            return;
        };
        for pane in &self.frame.panes {
            if pane.id == source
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

    /// Deliver raw pixel deltas to the preview provider, bypassing text row quantization.
    pub(in crate::grid) fn wheel_surface(
        &mut self,
        position: Point<Pixels>,
        metrics: Metrics,
        delta: [f32; 2],
    ) -> bool {
        if self.menu_open() || self.context_open() {
            return false;
        }
        let (x, y) = metrics.cell(position);
        let Some(id) = self.pane_at(x, y) else {
            return false;
        };
        let Some(area) = self.content_area(&id) else {
            return false;
        };
        let Some(surface) = self
            .panes
            .get_mut(&id)
            .and_then(|state| state.surface.as_mut())
        else {
            return false;
        };
        if area.contains(x, y) {
            surface.wheel(delta);
        }
        true
    }

    /// Accumulate fractions on the pointed menu level before dispatching navigation.
    pub(in crate::grid) fn menu_wheel_rows(
        &mut self,
        position: Point<Pixels>,
        metrics: Metrics,
        spacing: &TextSpacing,
        rows: f32,
    ) -> Option<isize> {
        self.list_press = None;
        let viewport = self.context_viewport();
        self.context_menu
            .as_mut()?
            .wheel_rows(position, rows, viewport, spacing, metrics)
    }

    pub(in crate::grid) fn pending_menu_wheel(&self) -> Option<isize> {
        self.context_menu.as_ref()?.pending_wheel()
    }

    pub(in crate::grid) fn finish_menu_wheel(&mut self) {
        if let Some(menu) = self.context_menu.as_mut() {
            menu.finish_wheel();
        }
    }

    pub(in crate::grid) fn menu_navigation_target(&self) -> Option<(usize, Option<usize>)> {
        self.context_open()
            .then(|| self.context_menu.as_ref().unwrap().navigation_target())
    }

    /// Wheel input addresses the hovered component without changing its keyboard focus.
    #[cfg(test)]
    pub(in crate::grid) fn scroll_at(
        &mut self,
        position: Point<Pixels>,
        metrics: Metrics,
        spacing: &TextSpacing,
        rows: ScrollInput,
        columns: ScrollInput,
        now: f64,
    ) -> Vec<Effect> {
        let (x, y) = metrics.cell(position);
        let Some(id) = self.pane_at(x, y) else {
            return Vec::new();
        };
        self.scroll_pane(&id, spacing, rows, columns, now)
    }

    pub(in crate::grid) fn scroll_pane(
        &mut self,
        id: &str,
        spacing: &TextSpacing,
        rows: ScrollInput,
        columns: ScrollInput,
        now: f64,
    ) -> Vec<Effect> {
        self.list_press = None;
        if self.menu_open() || !self.can_scroll_pane(id) {
            return Vec::new();
        }
        self.advance_from(Some(id), spacing, rows, columns, now);
        if matches!(rows, ScrollInput::Wheel(delta) if delta > 0) {
            self.reach_end(id, now).into_iter().collect()
        } else {
            Vec::new()
        }
    }

    pub(in crate::grid) fn can_scroll_pane(&self, id: &str) -> bool {
        self.body_area(id)
            .is_some_and(|area| area.w > 0 && area.h > 0)
    }

    /// Keep fractional wheel pixels on one stable editor when the pointer crosses the divider.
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
        let Some(id) = self.pane_at(x, y) else {
            return 0;
        };
        let owner = self
            .frame
            .panes
            .iter()
            .find(|pane| pane.id == id)
            .and_then(|pane| self.comparison_pair(&pane.content))
            .map_or(&id, |pair| &self.frame.panes[pair[0].0].id);
        self.panes
            .get_mut(owner)
            .and_then(|pane| pane.editor.as_mut())
            .map_or(0, |editor| editor.wheel_columns(delta / metrics.cw))
    }

    /// Keep raw pointer motion inside an opaque guest surface.
    pub(in crate::grid) fn drag_surface(
        &mut self,
        position: Point<Pixels>,
        metrics: Metrics,
    ) -> bool {
        if let Some(area) = self.content_area(&self.focus)
            && let Some(surface) = self
                .panes
                .get_mut(&self.focus)
                .and_then(|state| state.surface.as_mut())
            && surface.dragging()
        {
            let local = position - area.pixels(metrics).origin;
            surface.drag([local.x.into(), local.y.into()]);
            return true;
        }
        false
    }

    pub(in crate::grid) fn selection_offsets(
        &self,
        position: Point<Pixels>,
        metrics: Metrics,
        spacing: &TextSpacing,
    ) -> Option<(usize, usize)> {
        let area = self.editor_area(&self.focus)?;
        self.unlocked_editor()?
            .drag_offsets(position, area, metrics, spacing)
    }
    /// End a native text drag before ordinary workspace pointer handling resumes.
    pub(in crate::grid) fn stop_drag(&mut self) -> bool {
        for state in self.panes.values_mut() {
            if let Some(surface) = &mut state.surface
                && surface.release()
            {
                return true;
            }
        }
        self.editor_mut().is_some_and(|editor| editor.stop_drag())
    }

    /// Whether a retained viewport still needs animation ticks.
    pub(in crate::grid) fn scrolling(&self) -> bool {
        if self.comparisons.busy() {
            return true;
        }
        if self.context_open() {
            return self
                .context_menu
                .as_ref()
                .is_some_and(|menu| menu.scrolling());
        }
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
                pane.surface
                    .as_ref()
                    .is_some_and(|surface| surface.animating())
                    || pane.scroll.is_active()
                    || pane
                        .editor
                        .as_ref()
                        .is_some_and(|editor| editor.buffer().scroll.is_active())
            })
    }
}

impl PaneState {
    /// A transferred caret must be revealed on both axes even without another movement event.
    fn scroll_inputs(&mut self, active: bool, inputs: [ScrollInput; 2]) -> [ScrollInput; 2] {
        if std::mem::take(&mut self.reveal_pending) {
            [ScrollInput::Reveal; 2]
        } else if active {
            inputs
        } else {
            [ScrollInput::Advance; 2]
        }
    }
}

/// Advance the hovered or focused source once. Measure the peer at the same display rows
/// before clamping, so short lines and alignment gaps cannot pull the longer side back.
fn advance_pair(
    panes: &mut BTreeMap<String, PaneState>,
    [(owner, area), (peer, peer_area)]: [(&str, Rect); 2],
    focus: &str,
    spacing: &TextSpacing,
    inputs: [ScrollInput; 2],
    now: f64,
) {
    let state = panes.get_mut(owner).unwrap();
    let active = owner == focus;
    let inputs = state.scroll_inputs(active, inputs);
    let editor = state.editor.as_mut().unwrap();
    let (_, mut columns) = editor.prepare_native_view(area, active, spacing, inputs, now);
    let rows = editor.buffer().scroll.y().clone();

    let other = panes.get_mut(peer).unwrap().editor.as_mut().unwrap();
    other.synchronize_comparison_scroll(&rows);
    let (_, peer_columns) =
        other.prepare_native_view(peer_area, false, spacing, [ScrollInput::Advance; 2], now);
    columns.include_peer(peer_columns);

    let editor = panes.get_mut(owner).unwrap().editor.as_mut().unwrap();
    editor.track_native_columns(columns, now);
    let motion = editor.buffer().scroll.x().clone();
    panes
        .get_mut(peer)
        .unwrap()
        .editor
        .as_mut()
        .unwrap()
        .synchronize_comparison_columns(&motion);
}
