//! The project shell and its bottom pane within each tabpage's editor group.

use super::{Focus, PaneId, Project, Rect, SplitAxis, SplitDocument};
use crate::grid::windows::editor::EditorWindow;
use crate::grid::workspace::window_modifiers::SplitPosition;

/// Bounds for the first terminal viewport, measured inside the window frame.
const DEFAULT_MIN_TEXT_ROWS: usize = 4;
const DEFAULT_MAX_TEXT_ROWS: usize = 12;

/// A tabpage's bottom terminal pane and the surface that invoked it.
#[derive(Clone, Copy)]
pub(super) struct TerminalPanel {
    /// Editor pane that owns the panel's view on this tabpage.
    pub(super) pane: PaneId,
    /// Surface to focus when this panel is hidden with the shortcut.
    return_focus: Focus,
}

impl Project {
    /// Return the project's shortcut shell while its process is still running.
    pub(in crate::grid::workspace) fn shortcut_terminal(&self) -> Option<u64> {
        self.shortcut_terminal
            .filter(|number| self.terminal(*number).is_some_and(|term| !term.exited()))
    }

    /// An explicitly closed, detached or promoted last pane no longer acts as a bottom panel.
    fn terminal_panel(&self) -> Option<TerminalPanel> {
        let panel = self.pages[self.active_page].terminal_panel?;
        let panes = self.splits().ids();
        (panes.len() > 1 && panes.contains(&panel.pane)).then_some(panel)
    }

    /// Measure the panel before starting its PTY, including the editor frame in its bounds.
    pub(in crate::grid::workspace) fn terminal_panel_bounds(&self, area: Rect) -> Option<Rect> {
        let body = EditorWindow::body(area);
        if body.w == 0 || body.h == 0 {
            return None;
        }
        if let Some(panel) = self.terminal_panel() {
            return Some(self.splits().rect(panel.pane, area).unwrap_or(area));
        }
        let available = self.splits().max_edge_extent(SplitAxis::Rows, area)?;
        let frame_rows = area.h - body.h;
        let remembered = self.pages[self.active_page].terminal_rows;
        if remembered.is_none() && available < DEFAULT_MIN_TEXT_ROWS + frame_rows {
            return None;
        }
        let rows = remembered
            .unwrap_or_else(|| (body.h / 3).clamp(DEFAULT_MIN_TEXT_ROWS, DEFAULT_MAX_TEXT_ROWS));
        let h = available.min(rows.saturating_add(frame_rows));
        Some(Rect {
            y: area.y + area.h - h,
            h,
            ..area
        })
    }

    /// Focus the panel displaying `number`, or add it below all editors at the measured height.
    pub(in crate::grid::workspace) fn show_terminal_panel(
        &mut self,
        number: u64,
        area: Rect,
        height: usize,
        now: f64,
    ) -> anyhow::Result<bool> {
        let return_focus = self.focus;
        if let Some(panel) = self.terminal_panel() {
            self.focus_editor_by_id(panel.pane, now);
            if !self.select_session_buffer(number, now) {
                return Ok(false);
            }
        } else {
            let position = SplitPosition {
                axis: SplitAxis::Rows,
                first: false,
                outer: true,
            };
            if !self.open_split_positioned(
                position,
                SplitDocument::SessionBuffer(number),
                area,
                now,
            )? {
                return Ok(false);
            }
            self.splits_mut().set_bottom_height(height);
        }
        self.pages[self.active_page].terminal_panel = Some(TerminalPanel {
            pane: self.active_editor_id(),
            return_focus,
        });
        self.shortcut_terminal = Some(number);
        self.editor
            .terminal_mut()
            .expect("selected terminal buffer")
            .enter_input();
        Ok(true)
    }

    /// Remember the visible text height for shortcut, window-close and session restore paths.
    pub(in crate::grid::workspace) fn remember_terminal_rows(&mut self, area: Rect) {
        let page = &mut self.pages[self.active_page];
        if !page.editor_zoomed
            && area.w > 0
            && let Some(panel) = page.terminal_panel
            && let Some(rect) = page.splits.rect(panel.pane, area)
        {
            let rows = EditorWindow::body(rect).h;
            if rows > 0 {
                page.terminal_rows = Some(rows);
            }
        }
    }

    /// Hide the focused panel, retaining its shell and any file buffers opened in it.
    pub(in crate::grid::workspace) fn hide_focused_terminal_panel(&mut self, now: f64) -> bool {
        let Some(panel) = self.terminal_panel() else {
            return false;
        };
        let id = self.active_editor_id();
        if self.focus != Focus::Editor || panel.pane != id || self.editor.terminal().is_none() {
            return false;
        }
        let previous = self.splits().previous();
        self.retain_hidden_editor(id);
        self.close_split();
        self.pages[self.active_page].terminal_panel = None;
        if let Some(previous) = previous {
            self.focus_editor_by_id(previous, now);
        }
        if panel.return_focus == Focus::Manager
            && self.manager.is_some()
            && self.hidden_pane != Some(Focus::Manager)
        {
            self.focus_pane(Focus::Manager);
        }
        true
    }
}
