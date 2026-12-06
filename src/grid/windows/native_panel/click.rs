//! Stable pointer identities across first-click accordion reflow and scroll following.
use super::*;
use nanobug_plugin_sdk::panel::KeyBinding;

/// One first press; the panel's owner/generation reset automatically drops this local capture.
pub(super) struct ListPress {
    /// List and row identities, independent of their later screen coordinates.
    pane: String,
    row: String,
    /// Original pointer pixel position bounds the correction to the same system double click.
    position: Point<Pixels>,
    /// Geometry and visible scroll position before following the first selection.
    body: Rect,
    scroll: f32,
    /// Only the same explicitly declared double-click action may consume this capture.
    binding: KeyBinding,
}

impl ListPress {
    /// Capture the selected `row` in `pane` at `position`, before `body` or `scroll` changes.
    pub(super) fn new(
        pane: &str,
        row: &str,
        position: Point<Pixels>,
        body: Rect,
        scroll: f32,
        binding: &KeyBinding,
    ) -> Self {
        Self {
            pane: pane.into(),
            row: row.into(),
            position,
            body,
            scroll,
            binding: binding.clone(),
        }
    }
}

impl NativePanel {
    /// Consume one prior press; return effects only when reflow changes the second hit target.
    /// Native `click_count` and nearby pixel `position` delimit the sequence; ordinary hits fall through.
    pub(super) fn relocated_double_click(
        &mut self,
        position: Point<Pixels>,
        click_count: usize,
        metrics: Metrics,
    ) -> Option<Vec<Effect>> {
        let first = self.list_press.take()?;
        if click_count != 2
            || self.menu_open()
            || self.frame.closed
            || f32::from(position.x - first.position.x).abs() > metrics.cw
            || f32::from(position.y - first.position.y).abs() > metrics.lh * 0.5
        {
            return None;
        }
        let body = self.body_area(&first.pane);
        let state = self.panes.get(&first.pane);
        if body == Some(first.body)
            && state.is_some_and(|state| state.scroll.y().position() == first.scroll)
        {
            return None;
        }
        // A changed/removed capture must not activate the unrelated row now under the pointer.
        let Some((state, pane)) =
            state.zip(self.frame.panes.iter().find(|pane| pane.id == first.pane))
        else {
            return Some(Vec::new());
        };
        let Content::List { rows, .. } = &pane.content else {
            return Some(Vec::new());
        };
        let valid = self.focus == first.pane
            // A contradictory reflow reply cannot authorize the old pointer capture, even
            // when newer host navigation correctly keeps its own current focus.
            && (body == Some(first.body)
                || self.frame.focus.as_deref().is_none_or(|id| id == first.pane))
            && state.selected.as_deref() == Some(first.row.as_str())
            && state
                .row_indices
                .get(&first.row)
                .and_then(|index| state.visible_rows(rows).get(*index))
                .is_some_and(|row| row.id == first.row && !row.disabled)
            && body.is_some_and(|body| body.h > 0)
            && pane.bindings.iter().any(|binding| {
                binding.key == "DoubleClick"
                    && binding.action == first.binding.action
                    && binding.argument == first.binding.argument
            });
        Some(if valid {
            vec![Effect::Action {
                pane: first.pane,
                argument: self.argument(&first.binding.action, first.binding.argument),
                action: first.binding.action,
            }]
        } else {
            Vec::new()
        })
    }
}
