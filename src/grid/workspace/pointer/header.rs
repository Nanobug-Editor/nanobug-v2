//! Route Shift-wheel to the hovered title strip without changing pane or buffer focus.

use super::*;
use gpui::ScrollDelta;
use nanobug::shortcuts::editor as editor_keys;

impl Workspace {
    /// Consume a Shift-wheel `event` over any visible editor's title, including empty title space.
    /// `window` and `cx` publish the independent header scroll and schedule its animation.
    pub(super) fn wheel_editor_header(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !editor_keys::wheel_matches(editor_keys::TAB_SCROLL, event.modifiers.shift)
            || self.file_picker.is_some()
            || self.help.is_open()
        {
            return false;
        }
        let Some(project) = self.projects.active_project() else {
            return false;
        };
        let panes = self.workspace_pane_areas();
        let hit = self.editor_rects().into_iter().find(|(pane, area)| {
            let top = pane_border_offsets(*area, &panes, self.metrics).0;
            project.editor_by_id(*pane).is_some_and(|editor| {
                editor
                    .header(*area, &self.spacing, self.layout.visible_cols)
                    .contains_position(event.position - gpui::point(px(0.), top), self.metrics)
            })
        });
        let Some((pane, area)) = hit else {
            return false;
        };
        let notches = match event.delta {
            ScrollDelta::Lines(delta) => {
                let value = if delta.x != 0. { delta.x } else { delta.y };
                -value / wheel_characters_per_notch()
            }
            ScrollDelta::Pixels(delta) => {
                let value = if delta.x != px(0.) { delta.x } else { delta.y };
                -f32::from(value) / (3. * self.metrics.cw)
            }
        };
        let editor = self
            .projects
            .active_mut()
            .editor_by_id_mut(pane)
            .expect("visible editor");
        let steps = editor.header_wheel_steps(notches);
        if editor.scroll_header(
            steps,
            area,
            &self.spacing,
            self.layout.visible_cols,
            self.scroll_epoch.elapsed().as_secs_f64(),
        ) {
            self.refresh_panels(cx);
            self.scroll_frame([ScrollInput::Advance; 3], window, cx);
        }
        true
    }
}

/// Undo the Windows host's Shift-wheel character multiplier so one wheel detent moves one title.
pub(super) fn wheel_characters_per_notch() -> f32 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_GETWHEELSCROLLCHARS, SystemParametersInfoW,
        };
        let mut characters = 3u32;
        // The API writes one DWORD into this local value; it does not retain the pointer.
        if unsafe {
            SystemParametersInfoW(
                SPI_GETWHEELSCROLLCHARS,
                0,
                (&mut characters as *mut u32).cast(),
                0,
            )
        } != 0
        {
            return characters.max(1) as f32;
        }
        3.
    }
    #[cfg(not(windows))]
    {
        1.
    }
}
