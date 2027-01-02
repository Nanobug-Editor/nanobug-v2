//! Divider motion previews the current gesture. One command commits its release.
use super::Workspace;
use crate::grid::workspace::{
    command_bus::HostRegistry,
    editor_splits::{DividerHit, SplitAxis},
    pointer::PaneResize,
};
use gpui::{Context, Window};
use nanobug::commands::{
    Call, CommandResult, Definition, Execution, Failure, History, NoArgs, OriginKind, Parameter,
    Risk, Source, TargetKind, Type,
};

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Position {
    /// Visible editor divider in layout order. Omitted for the outer Explorer seam.
    #[serde(skip_serializing_if = "Option::is_none")]
    divider: Option<usize>,
    position: usize,
}

pub(super) fn register(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<NoArgs, ()>(
        "workspace.cancel_drag",
        Definition::new("project_command.cancel_drag", TargetKind::Global)
            .sources([OriginKind::User])
            .permission("workspace.cancel_drag")
            .risk(Risk::Low),
        |ws, _, _| {
            (ws.shortcut_modal() == Some("divider"))
                .then_some(())
                .ok_or_else(|| Failure::unavailable("inactive_divider"))
        },
        |ws, ui, _, _| {
            ws.cancel_layout_drag();
            ws.sync(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<Position, ()>(
        "workspace.set_divider",
        Definition::new("project_command.divider", TargetKind::Project)
            .permission("workspace.set_divider")
            .risk(Risk::Low)
            .history(History::Undoable("layout".into()))
            .parameter(Parameter::new("divider", Type::Unsigned).optional())
            .parameter(Parameter::new("position", Type::Unsigned)),
        |ws, r, a| {
            ws.projects
                .active_project()
                .filter(|p| {
                    Some(p.plugin_scope) == r.target.project
                        && r.target
                            .pane
                            .is_none_or(|pane| pane == p.active_editor_id())
                        && r.target
                            .buffer
                            .is_none_or(|buffer| buffer == p.editor.buffer().id)
                        && !ws.modal_open()
                        && !ws.plugins.owns_input()
                        && !ws.native_overlay_focused()
                        && ws.pane_resize.is_none()
                        && a.position <= 100_000
                        && a.divider.map_or_else(
                            || ws.explorer_divider().is_some(),
                            |n| ws.divider_hit(n).is_some(),
                        )
                })
                .map(|_| ())
                .ok_or_else(|| Failure::unavailable("inactive_divider"))
        },
        |ws, ui, _, a| {
            let before = ws.projects.active().layout_before();
            if let Some(index) = a.divider {
                let hit = ws.divider_hit(index).unwrap();
                ws.move_editor_divider(hit, a.position, a.position);
            } else {
                ws.set_explorer_divider(a.position);
            }
            ws.record_layout(before, None);
            ws.sync(ui.window, ui.cx);
            Execution::success(())
        },
    )
}

impl Workspace {
    fn divider_hit(&self, index: usize) -> Option<DividerHit> {
        let (axis, area) = *self.editor_dividers().get(index)?;
        self.projects.active().splits().divider_at(
            self.visible_editor_region(),
            axis,
            area.x,
            area.y,
        )
    }

    pub(in crate::grid::workspace) fn start_layout_drag(&mut self, resize: PaneResize) {
        self.layout_history.boundary();
        self.pane_resize = Some(resize);
        self.layout_history.drag = Some(self.projects.active().layout_before());
    }

    pub(in crate::grid::workspace) fn cancel_layout_drag(&mut self) -> bool {
        if let Some(PaneResize::Settings { original, .. }) = self.pane_resize {
            self.pane_resize = None;
            if let Some(settings) = &mut self.settings {
                settings.restore_tree_width(original);
                return true;
            }
            return false;
        }
        let Some(before) = self.layout_history.drag.take() else {
            return false;
        };
        self.pane_resize = None;
        self.projects
            .active_project_mut()
            .is_some_and(|p| p.restore_divider_preview(before))
    }

    pub(in crate::grid::workspace) fn finish_layout_drag(
        &mut self,
        resize: PaneResize,
        cell: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.cancel_layout_drag() {
            return;
        }
        if let PaneResize::Settings { correction, .. } = resize {
            let width = cell
                .0
                .saturating_add_signed(correction)
                .saturating_sub(self.settings_area().x);
            self.run_user_command(
                "settings.set_divider",
                serde_json::json!({"width":width}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
            return;
        }
        self.update_layout(window, cx);
        let (axis, correction, divider) = match resize {
            PaneResize::Editor(hit, offset) => {
                let Some(index) =
                    (0..self.editor_dividers().len()).find(|&n| self.divider_hit(n) == Some(hit))
                else {
                    return;
                };
                (hit.axis, offset, Some(index))
            }
            PaneResize::Explorer(offset) => {
                let Some((axis, _)) = self.explorer_divider() else {
                    return;
                };
                (axis, offset, None)
            }
            PaneResize::Settings { .. } => unreachable!(),
        };
        let coordinate = if axis == SplitAxis::Rows {
            cell.1
        } else {
            cell.0
        };
        let position = coordinate.saturating_add_signed(correction);
        self.run_user_command(
            "workspace.set_divider",
            serde_json::json!(Position { divider, position }),
            Call::user(Source::Pointer),
            window,
            cx,
        );
    }

    pub(in crate::grid::workspace) fn set_explorer_divider(&mut self, position: usize) {
        let Some((axis, seam)) = self.explorer_divider() else {
            return;
        };
        if position
            == if axis == SplitAxis::Rows {
                seam.y
            } else {
                seam.x
            }
        {
            return;
        }
        let project = self.projects.active_mut();
        if project.stacked {
            let first_rows = position.saturating_sub(1);
            let rows = self.layout.tree.h + self.layout.editor.h;
            project.manager_height = Some(if project.editor_first {
                rows.saturating_sub(first_rows)
            } else {
                first_rows
            });
        } else {
            project.sidebar = if project.editor_first {
                self.layout.cols.saturating_sub(position + 1)
            } else {
                position
            };
        }
    }
}
