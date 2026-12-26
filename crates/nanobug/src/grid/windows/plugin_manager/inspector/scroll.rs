//! Wheel input moves a viewport independently of the keyboard and the selected package.

use super::{GridList, GridView, ManagerView, ManagerWindow, Rect, ScrollInput};

#[derive(Default)]
pub(in crate::grid::windows::plugin_manager) struct PaneWheel {
    remainder: f32,
    /// Keep the manual offset until navigation changes the selection or requests a reveal.
    manual_at: Option<usize>,
}

impl PaneWheel {
    pub(super) fn advance(
        &mut self,
        view: &mut GridView,
        count: usize,
        height: usize,
        selected: Option<usize>,
        now: f64,
    ) {
        if let Some(row) = selected
            && self.manual_at != Some(row)
        {
            self.manual_at = None;
            GridList::follow(view, count, height, row, now);
        } else {
            view.y_mut()
                .track_rows(ScrollInput::Advance, None, height, count, now);
        }
    }
}

enum Pane {
    Source,
    Inspector,
}

pub(in crate::grid) struct WheelTarget {
    pane: Pane,
    count: usize,
    height: usize,
}

impl ManagerView<'_> {
    /// Match the pane currently drawn at the pointer, including the compact single-pane layout.
    pub(in crate::grid) fn browser_wheel_target(
        &self,
        area: Rect,
        x: usize,
        y: usize,
    ) -> Option<WheelTarget> {
        let layout = self.plugin_list_layout(area);
        let review = self.reading_review();
        let detail = self.manager.detail.is_some() || review;
        if !review && (!layout.compact || !detail) && layout.list.contains(x, y) {
            return Some(WheelTarget {
                pane: Pane::Source,
                count: self.source_rows().len(),
                height: layout.entries.h,
            });
        }
        if (!layout.compact || detail) && layout.detail.contains(x, y) {
            let state = self.inspector_state(&layout);
            return Some(WheelTarget {
                pane: Pane::Inspector,
                count: state.count,
                height: state.height,
            });
        }
        None
    }
}

impl WheelTarget {
    /// Keep fractional touchpad rows local to the hovered pane, including at the limits.
    pub(in crate::grid) fn scroll(self, manager: &mut ManagerWindow, rows: f32, now: f64) -> bool {
        let Self {
            pane,
            count,
            height,
        } = self;
        let (wheel, view, selected) = match pane {
            Pane::Source => {
                let selected = manager.source_selection();
                (
                    &mut manager.source_wheel,
                    &mut manager.list_scroll,
                    selected,
                )
            }
            Pane::Inspector => {
                let selected = if manager.detail.is_some() {
                    manager.selection
                } else {
                    0
                };
                let inspector = &mut manager.inspector;
                (&mut inspector.wheel, &mut inspector.scroll, selected)
            }
        };
        if height == 0 || count <= height {
            wheel.remainder = 0.;
            return false;
        }
        if wheel.remainder * rows < 0. {
            wheel.remainder = 0.;
        }
        wheel.remainder += rows;
        let whole = wheel.remainder.trunc() as isize;
        if whole == 0 {
            return false;
        }
        wheel.remainder -= whole as f32;
        wheel.manual_at = Some(selected);
        view.y_mut()
            .track_rows(ScrollInput::Wheel(whole), None, height, count, now);
        if matches!(pane, Pane::Source) {
            manager.offset = view.y().target();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BrowserState, Detail};
    use super::*;

    #[test]
    fn list_and_logs_keep_their_offsets_until_keyboard_navigation() {
        let state = || BrowserState {
            source_count: 60,
            source_height: 8,
            owner: Some(("fixture".into(), Detail::Logs, String::new())),
            count: 60,
            height: 8,
            document: false,
        };
        let mut manager = ManagerWindow {
            detail_page: Detail::Logs,
            ..Default::default()
        };
        manager.open_search();
        manager.advance_browser(state(), 0.);
        let target = |pane| WheelTarget {
            pane,
            count: 60,
            height: 8,
        };
        assert!(target(Pane::Inspector).scroll(&mut manager, 6., 0.01));
        assert!(target(Pane::Source).scroll(&mut manager, 9., 0.01));
        for frame in 1..=120 {
            manager.advance_browser(state(), frame as f64 / 60.);
        }
        assert_eq!(manager.list_scroll.y().position(), 9.);
        assert_eq!(manager.inspector.scroll.y().position(), 6.);
        assert_eq!(manager.source_selection(), 0);
        assert!(manager.prompt.is_some() && manager.detail.is_none());

        manager.prompt = None;
        manager.focus_detail("fixture".into(), Detail::Logs);
        state().move_by(&mut manager, isize::MIN, 2.1);
        manager.advance_browser(state(), 2.1);
        assert_eq!(manager.inspector.scroll.y().target(), 0);
        assert_eq!(manager.list_scroll.y().target(), 9);
    }
}
