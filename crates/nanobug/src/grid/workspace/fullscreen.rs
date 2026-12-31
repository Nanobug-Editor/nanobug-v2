//! Temporary focused-window presentation, independent of the saved project and split layout.

use super::{Workspace, editor_splits::PaneId, layout::Focus};
use gpui::{Context, Window};
use nanobug::commands::{
    CommandResult, Definition, Execution, Failure, Invocation, Parameter, Risk, TargetKind, Type,
    declare_commands,
};
use nanobug::shortcuts::{
    bindings::{Binding, Layer},
    global::{FULLSCREEN, MAXIMIZE},
};
use serde::{Deserialize, Serialize};

/// The space occupied by the selected text window or comparison group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
    /// Fill the main body while keeping the project tabs and status line.
    Content,
    /// Fill the native display and hide workspace chrome outside command entry.
    Screen,
}

#[derive(Serialize, Deserialize)]
struct Toggle {
    mode: Mode,
}

declare_commands! {
    pub(super) fn register_commands(registry: &mut super::command_bus::HostRegistry) {
        const TOGGLE: Command<Toggle, bool> = "workspace.toggle_fullscreen" {
            definition: Definition::new("commands.fullscreen", TargetKind::Pane)
                .parameter(Parameter::new("mode", Type::choices(["content", "screen"])).default_value("content"))
                .returns(Type::Bool)
                .preset_name(serde_json::json!({"mode":"content"}),"commands.maximize")
                .preset_name(serde_json::json!({"mode":"screen"}),"commands.fullscreen")
                .permission("workspace.presentation")
                .risk(Risk::Low),
            available: available,
            handler: |ws, ui, _, args| {
                Execution::ready(ws.toggle_fullscreen(args.mode, ui.window, ui.cx))
            },
        }
    }
}

fn available(workspace: &Workspace, invocation: &Invocation, _: &Toggle) -> CommandResult<()> {
    let target = &invocation.target;
    if !workspace.projects.active_project().is_some_and(|project| {
        Some(project.plugin_scope) == target.project
            && Some(project.active_editor_id()) == target.pane
    }) {
        return Err(Failure::unavailable("inactive_pane"));
    }
    workspace.fullscreen_target().map(|_| ())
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

/// Defaults stay in this domain. The per-window resolver owns overrides and repeat handling.
pub(super) fn default_bindings(bindings: &mut Vec<Binding>) {
    for (keys, mode) in [(MAXIMIZE, Mode::Content), (FULLSCREEN, Mode::Screen)] {
        bindings.push(
            Binding::new(Layer::Profile, keys, TOGGLE.id)
                .expect("fullscreen key")
                .when(r#"focus == "editor" || focus == "terminal" || focus == "native""#)
                .expect("fullscreen context")
                .args(serde_json::json!({ "mode": mode })),
        );
    }
}

impl Workspace {
    fn fullscreen_target(&self) -> CommandResult<Target> {
        let unavailable = || Failure::unavailable("no_fullscreen_target");
        if self.modal_open() {
            return Err(unavailable());
        }
        if self.native_overlay_focused() {
            let panel = self.native_overlay().ok_or_else(unavailable)?;
            Ok(Target::Native {
                panel: panel.frame().id.clone(),
                panes: panel.fullscreen_target().ok_or_else(unavailable)?,
            })
        } else {
            let project = self.projects.active_project().ok_or_else(unavailable)?;
            if project.focus != Focus::Editor || self.native_overlay().is_some() {
                return Err(unavailable());
            }
            Ok(Target::Editor {
                project: project.plugin_scope,
                page: project.active_page(),
                pane: project.active_editor_id(),
            })
        }
    }

    fn toggle_fullscreen(
        &mut self,
        mode: Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<bool> {
        self.sync_fullscreen(window);
        let target = self.fullscreen_target()?;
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
        self.cancel_registered_prefix(cx);
        self.hint_delay = super::leader_hint::HintDelay::Idle;
        self.pane_resize = None;
        self.hovered_controls = None;
        self.last_cursor_space = None;
        self.last_cursor_pane_origin = None;
        self.sync(window, cx);
        Ok(previous_mode != Some(mode))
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
        if !valid
            && let Some(state) = self.fullscreen.take()
            && state.restore_native
        {
            window.toggle_fullscreen();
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
            || self.playback.is_some()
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
