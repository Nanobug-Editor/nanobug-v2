//! Wheel adapters accumulate fractional device deltas. The same commands accept
//! whole rows/columns from bindings without changing which pane owns the keyboard.
use super::{Call, Context, PaneId, ScrollInput, Source, Target, TargetKind, Window, Workspace};
use crate::grid::render::Rect;
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::commands::{
    CommandResult, Definition, Execution, Failure, Invocation, Origin, Parameter, Repeat, Risk,
    Type, Ui,
};
use serde_json::json;

const EDITOR: &str = "editor.scroll";
const PICKER: &str = "picker.scroll_editor";
const HISTORY: &str = "command_history.scroll";
const TABS: &str = "buffer.scroll_tabs";

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Delta {
    rows: isize,
    columns: isize,
    steps: isize,
}

pub(in crate::grid::workspace) fn register_scroll(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    for (id, title, target) in [
        (EDITOR, "commands.scroll_editor", TargetKind::Pane),
        (PICKER, "commands.scroll_preview", TargetKind::FileSelection),
        (HISTORY, "commands.scroll_history", TargetKind::Project),
        (TABS, "commands.scroll_tabs", TargetKind::Pane),
    ] {
        let def = Definition::new(title, target)
            .permission(id)
            .risk(Risk::Low)
            .repeat(Repeat::Allowed);
        let def = if id == TABS {
            def.parameter(Parameter::new("steps", Type::Integer))
        } else {
            def.parameter(Parameter::new("rows", Type::Integer).default_value(0))
                .parameter(Parameter::new("columns", Type::Integer).default_value(0))
        };
        registry.register_named::<Delta, ()>(id, def, check, run)?;
    }
    Ok(())
}

// Only the viewport knows whether scrolling will carry the caret off screen.
// Let it release pending input immediately before that change, never on a
// horizontal wheel, an inactive pane, or a motion clamped to the current edge.
pub(in crate::grid::workspace) fn pointer_scroll(id: &str, call: &Call) -> bool {
    matches!(
        id,
        EDITOR
            | PICKER
            | HISTORY
            | TABS
            | "activity.scroll"
            | "panel.scroll"
            | "history.scroll_panel"
    ) && matches!(call.origin(), Origin::User(Source::Pointer))
        && call.chain().count() == 1
}

fn pane_area(ws: &Workspace, pane: PaneId) -> Option<Rect> {
    ws.editor_rects()
        .into_iter()
        .find_map(|(id, rect)| (id == pane).then_some(rect))
}

fn check(ws: &Workspace, req: &Invocation, d: &Delta) -> CommandResult<()> {
    if [d.rows, d.columns, d.steps]
        .into_iter()
        .any(|n| n.unsigned_abs() > 100_000)
    {
        return Err(Failure::failed("invalid_parameter"));
    }
    let project = ws
        .projects
        .active_project()
        .filter(|p| Some(p.plugin_scope) == req.target.project);
    let allowed = match req.id.as_str() {
        PICKER => {
            ws.shortcut_modal() == Some("picker")
                && ws.file_picker.as_ref().is_some_and(|s| {
                    s.owns(req)
                        && s.focused_editor()
                            .is_some_and(|e| e.composition().is_empty())
                })
        }
        HISTORY => {
            project.is_some()
                && ws.shortcut_modal() == Some("command_history")
                && ws
                    .command_window
                    .as_ref()
                    .is_some_and(|h| h.editor.composition().is_empty())
        }
        _ => {
            !ws.modal_open()
                && project.is_some_and(|p| {
                    req.target.pane.is_some_and(|pane| {
                        pane_area(ws, pane).is_some()
                            && p.editor_by_id(pane).is_some_and(|e| {
                                req.target.buffer.is_none_or(|id| e.buffer().id == id)
                                    && (req.id == TABS || e.composition().is_empty())
                            })
                    })
                })
        }
    };
    allowed
        .then_some(())
        .ok_or_else(|| Failure::unavailable("inactive_target"))
}

fn run(ws: &mut Workspace, ui: Ui<'_, '_, Workspace>, req: &Invocation, d: Delta) -> Execution<()> {
    let [rows, columns] = [d.rows, d.columns].map(|n| {
        if n == 0 {
            ScrollInput::Advance
        } else {
            ScrollInput::Wheel(n)
        }
    });
    let (window, cx) = (ui.window, ui.cx);
    let project = ws.projects.active_project();
    if matches!(req.id.as_str(), HISTORY | PICKER)
        || req.id == EDITOR && req.target.pane == project.map(|p| p.active_editor_id())
    {
        ws.scroll_frame([ScrollInput::Advance, rows, columns], window, cx);
        return Execution::success(());
    }
    let pane = req.target.pane.expect("validated pane");
    let area = pane_area(ws, pane).expect("visible pane");
    let now = ws.scroll_epoch.elapsed().as_secs_f64();
    let editor = ws
        .projects
        .active_mut()
        .editor_by_id_mut(pane)
        .expect("visible editor");
    let changed = if req.id == TABS {
        editor.scroll_header(d.steps, area, &ws.spacing, ws.layout.visible_cols, now)
    } else {
        editor
            .track_view(area, false, &ws.spacing, [rows, columns], now)
            .0
    };
    if changed {
        ws.refresh_panels(cx);
    }
    ws.scroll_frame([ScrollInput::Advance; 3], window, cx);
    Execution::success(())
}

impl Workspace {
    fn pane_wheel(&self, pane: PaneId) -> Call {
        Call::user(Source::Pointer).with_target(Target {
            project: Some(self.projects.active().plugin_scope),
            pane: Some(pane),
            ..Target::default()
        })
    }

    pub(super) fn scroll_titles(
        &mut self,
        pane: PaneId,
        steps: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if steps != 0 {
            self.execute_command(
                TABS,
                json!({"steps":steps}),
                self.pane_wheel(pane),
                window,
                cx,
            );
        }
    }

    pub(in crate::grid::workspace) fn scroll_text_view(
        &mut self,
        pane: Option<PaneId>,
        rows: isize,
        columns: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if rows == 0 && columns == 0 {
            return;
        }
        let (id, call) = if self.command_window.is_some() {
            (HISTORY, Call::user(Source::Pointer))
        } else if self.file_picker.is_some() {
            (PICKER, Call::user(Source::Pointer))
        } else {
            let pane = pane.unwrap_or_else(|| self.projects.active().active_editor_id());
            (EDITOR, self.pane_wheel(pane))
        };
        self.execute_command(
            id,
            json!({"rows":rows, "columns":columns}),
            call,
            window,
            cx,
        );
    }
}
