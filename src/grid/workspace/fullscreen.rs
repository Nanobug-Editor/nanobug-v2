//! Temporary focused-window presentation, independent of the saved project and split layout.

use super::{Workspace, editor_splits::PaneId, layout::Focus};
use gpui::{Context, KeyDownEvent, Window};

/// The space occupied by the selected text window or comparison group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// Fill the main body while keeping the project tabs and status line.
    Content,
    /// Fill the native display and hide workspace chrome outside command entry.
    Screen,
}

/// Stable owner of a temporary presentation; changing owners restores the normal layout.
enum Target {
    /// One editor or terminal view on the selected project tabpage.
    Editor {
        /// Stable project-session scope.
        project: u64,
        /// Owning tabpage in that project.
        page: usize,
        /// Focused editor or terminal view.
        pane: PaneId,
    },
    /// One native text window or all columns of its comparison group.
    Native {
        /// Published native panel identity.
        panel: String,
        /// Text pane IDs retained together, in publication order.
        panes: Vec<String>,
    },
}

/// Fullscreen changes presentation only; document, split and terminal state remain in their owners.
pub(super) struct State {
    /// Allocation selected by the last distinct fullscreen shortcut.
    mode: Mode,
    /// Window or comparison group whose ordinary geometry is retained underneath.
    target: Target,
    /// Native presentation before the first toggle, retained while switching fullscreen modes.
    native_was_fullscreen: bool,
    /// Whether this presentation entered OS fullscreen and must restore the native window.
    restore_native: bool,
}

impl Workspace {
    /// Consume Alt+f/Alt+Shift+f before Vim, plugin and PTY input, including insert mode.
    pub(super) fn fullscreen_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = &event.keystroke;
        use nanobug::shortcuts::global::{FULLSCREEN, MAXIMIZE};
        let command = crate::ui::keys::chord(key);
        if !matches!(command.as_ref(), MAXIMIZE | FULLSCREEN)
            || self.modal_open()
            || self.command_window.is_some()
            || self.vim_menu.is_some()
        {
            return false;
        }
        self.sync_fullscreen(window);
        let target = if self.native_overlay_focused() {
            let Some(panel) = self.native_overlay() else {
                return false;
            };
            let Some(panes) = panel.fullscreen_target() else {
                return false;
            };
            Target::Native {
                panel: panel.frame().id.clone(),
                panes,
            }
        } else {
            let Some(project) = self.projects.active_project() else {
                return false;
            };
            if project.focus != Focus::Editor || self.native_overlay().is_some() {
                return false;
            }
            Target::Editor {
                project: project.plugin_scope,
                page: project.active_page(),
                pane: project.active_editor_id(),
            }
        };
        if event.is_held {
            return true;
        }
        let mode = if command == FULLSCREEN {
            Mode::Screen
        } else {
            Mode::Content
        };
        let previous = self.fullscreen.take();
        let previous_mode = previous.as_ref().map(|state| state.mode);
        let native_was_fullscreen = previous.as_ref().map_or_else(
            || window.is_fullscreen(),
            |state| state.native_was_fullscreen,
        );
        let previously_owned = previous.as_ref().is_some_and(|state| state.restore_native);
        let restore_native =
            previous_mode != Some(mode) && mode == Mode::Screen && !native_was_fullscreen;
        // Windows toggles asynchronously; balance requests across rapid mode changes.
        if previously_owned != restore_native {
            window.toggle_fullscreen();
        }
        if previous_mode != Some(mode) {
            self.fullscreen = Some(State {
                mode,
                target,
                native_was_fullscreen,
                restore_native,
            });
        }
        self.prefix = None;
        self.hint_delay = super::leader_hint::HintDelay::Idle;
        self.pane_resize = None;
        self.hovered_controls = None;
        self.last_cursor_space = None;
        self.last_cursor_pane_origin = None;
        self.sync(window, cx);
        true
    }

    /// Restore presentation when its owner closes or focus leaves it; apply native grouping in `window`.
    pub(super) fn sync_fullscreen(&mut self, window: &Window) {
        let valid = self
            .fullscreen
            .as_ref()
            .is_none_or(|state| match &state.target {
                Target::Editor {
                    project,
                    page,
                    pane,
                } => {
                    self.native_overlay().is_none()
                        && self.projects.active_project().is_some_and(|active| {
                            active.plugin_scope == *project
                                && active.active_page() == *page
                                && active.active_editor_id() == *pane
                                && active.focus == Focus::Editor
                        })
                }
                Target::Native { panel, panes } => {
                    self.native_overlay_focused()
                        && self.native_overlay().is_some_and(|native| {
                            !native.frame().closed
                                && native.frame().id == *panel
                                && native.fullscreen_target().as_ref() == Some(panes)
                        })
                }
            });
        if !valid && let Some(state) = self.fullscreen.take() {
            if state.restore_native {
                window.toggle_fullscreen();
            }
        }
        let panes = self
            .fullscreen
            .as_ref()
            .and_then(|state| match &state.target {
                Target::Native { panes, .. } => Some(panes.clone()),
                Target::Editor { .. } => None,
            });
        if let Some(native) = self.native_overlay_mut() {
            native.set_fullscreen_panes(panes);
        }
    }

    /// True while the presentation occupies the complete native display.
    pub(super) fn screen_fullscreen(&self) -> bool {
        self.fullscreen
            .as_ref()
            .is_some_and(|state| state.mode == Mode::Screen)
    }

    /// The editor/terminal view whose siblings are temporarily hidden.
    pub(super) fn fullscreen_editor(&self) -> Option<PaneId> {
        match &self.fullscreen.as_ref()?.target {
            Target::Editor { pane, .. } => Some(*pane),
            Target::Native { .. } => None,
        }
    }

    /// Keep command/search entry visible even when the ordinary status line is hidden.
    pub(super) fn show_workspace_footer(&self) -> bool {
        !self.screen_fullscreen()
            || self.settings.is_some()
            || self
                .native_overlay()
                .filter(|_| self.native_overlay_focused())
                .and_then(|native| native.editor())
                .or_else(|| self.active_vim_input().map(|(_, editor)| editor))
                .is_some_and(|editor| {
                    matches!(
                        editor.vim().mode,
                        nanobug::vim::Mode::Command | nanobug::vim::Mode::Search
                    )
                })
    }
}

#[cfg(all(test, windows))]
mod tests;
