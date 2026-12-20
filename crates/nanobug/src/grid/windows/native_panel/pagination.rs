//! Bounded native list pagination notifications; the guest owns fetching and append order.

use super::*;

/// Fetch before a keyboard or wheel viewport reaches the final loaded row.
const PREFETCH_ROWS: usize = 20;
/// Repeated downward input can recover a discarded request while keeping guest calls bounded.
const RETRY_SECONDS: f64 = 1.;

impl NativePanel {
    /// Explicit input can retry a loaded tail at most once per second; animation never dispatches.
    pub(super) fn reach_end(&mut self, id: &str, now: f64) -> Option<Effect> {
        let height = self.body_area(id)?.h;
        if height == 0 {
            return None;
        }
        let pane = self.frame.panes.iter().find(|pane| pane.id == id)?;
        let Content::List {
            rows,
            on_reach_end: Some(action),
            ..
        } = &pane.content
        else {
            return None;
        };
        let state = self.panes.get_mut(id)?;
        // Expanded boundary summaries are fixed excerpts, never a pageable viewport.
        if state.fixed_rows.is_some() {
            return None;
        }
        let last = rows.last()?;
        let visible_start = state.scroll.y().target();
        let visible_end = visible_start.saturating_add(height).min(rows.len());
        let selected_end = state.selected_index(rows).map_or(0, |index| index + 1);
        if visible_end.max(selected_end).saturating_add(PREFETCH_ROWS) < rows.len()
            || state
                .requested_tail
                .as_ref()
                .is_some_and(|(count, last_id)| {
                    *count == rows.len()
                        && last_id == &last.id
                        && now - state.requested_at < RETRY_SECONDS
                })
        {
            return None;
        }
        state.requested_tail = Some((rows.len(), last.id.clone()));
        state.requested_at = now;
        Some(Effect::Action {
            pane: id.into(),
            action: action.clone(),
            argument: json!({
                "pane":id,"focus":self.focus,"selected":state.selected,"id":state.selected,
                "loaded":rows.len(),"last_id":last.id,
                "visible_start":visible_start,"visible_end":visible_end
            }),
        })
    }
}
