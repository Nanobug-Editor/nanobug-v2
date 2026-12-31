//! File tabs address a captured buffer. A title close may retire the last split while
//! the buffer-only action keeps its editor open. Ranges always skip pinned tabs.
use super::{BufferRange, Call, Focus, Source, TabAction, TabTarget, Workspace};
use crate::grid::workspace::{
    command_bus::HostRegistry,
    editor_close::{CloseTarget, editor_title_close_target},
    window_keys::split_id,
};
use gpui::{Context, Window};
use nanobug::commands::{
    CommandResult, Definition, Execution, Failure, History, Invocation, Parameter, Risk,
    TargetKind, Type, Ui,
};
use nanobug::shortcuts::bindings::{Binding, Layer};
use serde_json::{Value, json};

pub(super) fn tab_operation(action: TabAction) -> Option<(&'static str, Value)> {
    use TabAction::*;
    Some(match action {
        Split { stacked, first } => (split_id(stacked), json!({"source":"buffer","first":first})),
        Move(pane) => ("buffer.move", json!({"pane":pane})),
        Close => ("buffer.close", json!({"target":"title"})),
        Reopen => ("buffer.reopen", json!({})),
        Others | Left | Right | Saved | All => (
            "buffer.close_range",
            json!({"range":match action{Others=>"others",Left=>"left",Right=>"right",Saved=>"saved",All=>"all",_=>unreachable!()}}),
        ),
        _ => return None,
    })
}

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    for leader in ["<Leader>", "\\"] {
        for (suffix, id, args) in [
            ("b b", "buffer.switch_alternate", json!({})),
            ("`", "buffer.switch_alternate", json!({})),
            ("b d", "buffer.close", json!({})),
            ("b o", "buffer.close_range", json!({"range":"others"})),
            ("b l", "buffer.close_range", json!({"range":"left"})),
            ("b r", "buffer.close_range", json!({"range":"right"})),
            ("b D", "buffer.close", json!({"target":"window"})),
        ] {
            keys.push(
                Binding::new(Layer::Profile, &format!("{leader} {suffix}"), id)
                    .unwrap()
                    .args(args)
                    .when(if suffix == "b D" {
                        "host.window_editor && host.window_zoom"
                    } else {
                        "host.window_editor"
                    })
                    .unwrap(),
            );
        }
    }
    for key in ["Ctrl+6", "Ctrl+^", "Ctrl+Shift+6"] {
        keys.push(
            Binding::new(Layer::Profile, key, "buffer.switch_alternate")
                .unwrap()
                .focus("editor")
                .when(r#"mode == "normal" && !vim.pending"#)
                .unwrap(),
        );
    }
}

#[derive(serde::Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Args {
    index: Option<usize>,
    pane: Option<usize>,
    buffer: Option<u64>,
    range: String,
    target: String,
}

pub(in crate::grid::workspace) fn register_operations(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    for (id, title) in [
        ("buffer.select", "project_command.select_buffer"),
        ("buffer.switch_alternate", "leader.alternate_buffer"),
        ("buffer.move", "project_command.move_buffer"),
        ("buffer.close", "leader.close_buffer"),
        ("buffer.close_range", "project_command.close_range"),
        ("buffer.reopen", "project_command.reopen_buffer"),
    ] {
        let mut def = Definition::new(title, TargetKind::Document)
            .permission(id)
            .navigates()
            .risk(Risk::Low);
        match id {
            "buffer.select" => {
                def = def.parameter(Parameter::new("index", Type::Unsigned).optional())
            }
            "buffer.switch_alternate" => {
                def = def.parameter(Parameter::new("buffer", Type::Unsigned).optional())
            }
            "buffer.move" => {
                def = def
                    .parameter(Parameter::new("pane", Type::Unsigned))
                    .history(History::Undoable("layout".into()))
            }
            "buffer.close" => {
                def = def
                    .parameter(
                        Parameter::new("target", Type::choices(["buffer", "title", "window"]))
                            .default_value("buffer"),
                    )
                    .preset_name(json!({"target":"window"}), "leader.close_buffer_window")
                    .risk(Risk::Medium)
                    .history(History::Conditional("layout".into()))
            }
            "buffer.close_range" => {
                def = def
                    .parameter(Parameter::new(
                        "range",
                        Type::choices(["others", "left", "right", "saved", "all"]),
                    ))
                    .risk(Risk::Medium)
                    .history(History::Irreversible);
                for (range, title) in [
                    ("others", "leader.close_other_buffers"),
                    ("left", "leader.close_left_buffers"),
                    ("right", "leader.close_right_buffers"),
                    ("saved", "project_command.close_saved"),
                    ("all", "project_command.close_all_buffers"),
                ] {
                    def = def.preset_name(json!({"range":range}), title);
                }
            }
            "buffer.reopen" => def = def.risk(Risk::Medium),
            _ => unreachable!(),
        }
        registry.register_named::<Args, ()>(id, def, available, execute)?;
    }
    Ok(())
}
fn stale() -> Failure {
    Failure::unavailable("inactive_tab")
}
fn tab(req: &Invocation) -> CommandResult<TabTarget> {
    let target = &req.target;
    Ok(TabTarget {
        scope: target.project.ok_or_else(stale)?,
        pane: target.pane.ok_or_else(stale)?,
        buffer: target.buffer.ok_or_else(stale)?,
    })
}
fn range(args: &Args) -> BufferRange {
    match args.range.as_str() {
        "left" => BufferRange::Left,
        "right" => BufferRange::Right,
        "saved" => BufferRange::Saved,
        "all" => BufferRange::All,
        _ => BufferRange::Others,
    }
}
fn available(ws: &Workspace, req: &Invocation, args: &Args) -> CommandResult<()> {
    let target = tab(req)?;
    let p = ws.projects.active_project().ok_or_else(stale)?;
    let index = p.tab_index(target).ok_or_else(stale)?;
    let e = p.editor_by_id(target.pane).ok_or_else(stale)?;
    let b = &e.buffers()[index];
    if ws.modal_open()
        || ws.plugins.owns_input()
        || ws.native_overlay_focused()
        || ws.close_receipt.is_some()
        || args.index.is_some_and(|i| i >= e.buffers().len())
        || args.pane.is_some_and(|id| {
            id == target.pane
                || !p.splits().ids().contains(&id)
                || !b.supports_file_view() && b.terminal().is_none()
        })
        || args.target == "window" && p.split_count() == 1
        || args.target == "buffer" && p.active_editor_id() != target.pane
        || req.id == "buffer.close_range" && range(args).indices(e, target.buffer).next().is_none()
        || req.id == "buffer.reopen" && p.closed_tabs.is_empty()
        || req.id == "buffer.switch_alternate"
            && (p.focus != Focus::Editor
                || p.active_editor_id() != target.pane
                || args.buffer.map_or_else(
                    || e.alternate_buffer_id().is_none() && e.alternate_path().is_none(),
                    |id| e.buffer_index(id).is_none(),
                ))
    {
        return Err(stale());
    }
    Ok(())
}
fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    args: Args,
) -> Execution<()> {
    let target = tab(req).expect("validated target");
    let (window, cx) = (ui.window, ui.cx);
    ws.layout_history.boundary();
    let p = ws.projects.active();
    let e = p.editor_by_id(target.pane).unwrap();
    let now = ws.scroll_epoch.elapsed().as_secs_f64();
    match req.id.as_str() {
        "buffer.select" => {
            let id = args.index.map_or(target.buffer, |i| e.buffers()[i].id);
            if !ws.focus_editor_pane(target.pane, window, cx) {
                ws.finish_editor_input(window, cx);
            }
            let p = ws.projects.active_mut();
            p.editor.select_buffer(id, now);
            p.focus_pane(Focus::Editor);
            p.status.clear();
            ws.last_cursor_space = None;
        }
        "buffer.switch_alternate" => ws.switch_alternate_buffer(args.buffer, window, cx),
        "buffer.move" => {
            ws.finish_editor_input(window, cx);
            if !ws.layout_history.move_tab(
                ws.projects.active_mut(),
                target,
                args.pane.unwrap(),
                now,
            ) {
                return Execution::failure(stale());
            }
            ws.reset_tab_view(window, cx);
        }
        "buffer.close" | "buffer.close_range" => {
            let active = target.pane == p.active_editor_id();
            let (dest, finish) = match args.target.as_str() {
                "buffer" => (
                    CloseTarget::Buffer(target.buffer),
                    target.buffer == e.buffer().id,
                ),
                "window" => (CloseTarget::Split(target.pane), true),
                "title" => {
                    let Some(title) =
                        editor_title_close_target(&ws.projects, target.pane, target.buffer)
                    else {
                        return Execution::failure(stale());
                    };
                    (title, target.buffer == e.buffer().id)
                }
                _ => (
                    CloseTarget::BufferRange(target.pane, target.buffer, range(&args)),
                    range(&args)
                        .indices(e, target.buffer)
                        .any(|i| i == e.active_index()),
                ),
            };
            if active && finish {
                ws.finish_editor_input(window, cx);
            }
            return ws.close_for_command(dest, req, window, cx);
        }
        "buffer.reopen" => {
            if let Err(error) = ws.reopen_tab(target, window, cx) {
                ws.warn_file_change(format!("{error:#}"), window, cx);
                return Execution::failure(Failure::failed("reopen_failed"));
            }
        }
        _ => unreachable!(),
    }
    ws.sync(window, cx);
    Execution::success(())
}

impl Workspace {
    pub(in crate::grid::workspace) fn pointer_tab_command(
        &mut self,
        pane: usize,
        buffer: u64,
        id: &str,
        args: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.projects.active_project() else {
            return;
        };
        let tab = TabTarget {
            scope: p.plugin_scope,
            pane,
            buffer,
        };
        self.run_user_command(
            id,
            args,
            Call::user(Source::Pointer).with_target(tab.into()),
            window,
            cx,
        );
    }
}
