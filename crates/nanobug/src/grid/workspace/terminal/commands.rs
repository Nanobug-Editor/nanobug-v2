//! Terminal controls use the host keymap. Raw text, VT bytes and Ex syntax stay with their owners.
use super::{EditorCommand, EditorWindow, Focus, KeyResult, Mode, Workspace};
use crate::grid::workspace::{command_bus::HostRegistry, editor_splits::PaneId};
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{
        Call, CommandResult, Definition, Execution, Failure, GuardedValue, History, Invocation,
        Origin, OriginKind, Parameter, Repeat, Risk, Source, Target, TargetKind, Type, Ui,
    },
    shortcuts::{
        bindings::{Binding, Context as KeyContext, Layer},
        global::{self, terminal as cmd},
    },
};
use serde_json::json;

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Args {
    action: String,
    count: Option<usize>,
    column: usize,
    row: usize,
    root: bool,
    source: String,
}

type Actions = &'static [(&'static str, &'static [&'static str])];
const MOTIONS: Actions = &[
    ("left", &["h", "Left", "Backspace"]),
    ("down", &["j", "Down", "Ctrl+n"]),
    ("up", &["k", "Up", "Ctrl+p"]),
    ("right", &["l", "Right"]),
    ("first", &["g g"]),
    ("last", &["G"]),
    ("line_start", &["0", "Home"]),
    ("line_end", &["$", "End"]),
    ("first_text", &["^"]),
    ("word", &["w"]),
    ("back_word", &["b"]),
    ("word_end", &["e"]),
    ("back_word_end", &["g e"]),
    ("token", &["W"]),
    ("back_token", &["B"]),
    ("token_end", &["E"]),
    ("back_token_end", &["g E"]),
    ("high", &["H"]),
    ("middle", &["M"]),
    ("low", &["L"]),
    ("bracket", &["%"]),
    ("paragraph_up", &["{"]),
    ("paragraph_down", &["}"]),
];
const SCROLL: Actions = &[
    ("page_up", &["Ctrl+b", "PageUp"]),
    ("page_down", &["Ctrl+f", "PageDown"]),
    ("half_up", &["Ctrl+u"]),
    ("half_down", &["Ctrl+d"]),
    ("line_up", &["Ctrl+y"]),
    ("line_down", &["Ctrl+e"]),
];
const SELECT: Actions = &[
    ("characters", &["v"]),
    ("lines", &["V"]),
    ("block", &["Ctrl+v"]),
    ("clear", &["Escape"]),
];
const COPY: Actions = &[("copy", &["y"]), ("to_end", &["Y"])];
const SEARCH: Actions = &[
    ("forward", &["/"]),
    ("backward", &["?"]),
    ("next", &["n"]),
    ("previous", &["N"]),
    ("word", &["*"]),
    ("back_word", &["#"]),
    ("find", &["f"]),
    ("back_find", &["F"]),
    ("until", &["t"]),
    ("back_until", &["T"]),
    ("repeat", &[";"]),
    ("reverse", &[","]),
];
const REVIEW: &[(&str, &str, Actions)] = &[
    ("terminal.move", "terminal.move", MOTIONS),
    ("terminal.scroll", "terminal.scroll", SCROLL),
    ("terminal.select", "terminal.select", SELECT),
    ("terminal.copy", "terminal.copy", COPY),
    ("terminal.search", "terminal.search", SEARCH),
];

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    let bind =
        |keys: &str, id: &str| Binding::new(Layer::Profile, keys, id).expect("terminal shortcut");
    keys.push(
        bind(global::TERMINAL, "terminal.toggle_panel")
            .when("host.terminal_panel")
            .unwrap(),
    );
    for (key, id) in [
        (cmd::REVIEW, "terminal.review"),
        (cmd::NORMAL, "terminal.review"),
        (cmd::ONCE, "terminal.once"),
        (cmd::SEND_ESCAPE, "terminal.send_escape"),
        (cmd::PASTE, "terminal.paste"),
    ] {
        keys.push(bind(key, id).focus("terminal").mode("input"));
    }
    for key in [
        cmd::INSERT,
        cmd::APPEND,
        cmd::INSERT_UPPER,
        cmd::APPEND_UPPER,
    ] {
        keys.push(bind(key, "terminal.input").focus("terminal").mode("browse"));
    }
    keys.push(
        bind(":", "terminal.open_ex")
            .focus("terminal")
            .mode("browse")
            .when("host.terminal_vim")
            .unwrap(),
    );
    keys.push(
        bind("Enter", "terminal.close")
            .focus("terminal")
            .mode("browse")
            .when("host.terminal_exited")
            .unwrap(),
    );
    for &(id, _, actions) in REVIEW {
        for &(action, aliases) in actions {
            for &alias in aliases {
                let mut binding = bind(alias, id)
                    .focus("terminal")
                    .mode("browse")
                    .args(json!({"action":action}));
                if id == "terminal.search" {
                    binding = binding.when("host.terminal_vim").unwrap();
                }
                if alias == "0" {
                    binding = binding.when("!host.terminal_count").unwrap();
                }
                keys.push(binding);
            }
        }
    }
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<serde_json::Value, ()>(
        "terminal.run",
        Definition::new("terminal.run", TargetKind::Document)
            .permission("terminal.open")
            .permission("shell.run")
            .parameter(Parameter::new("program", Type::String).sensitive("shell.run"))
            .risk(Risk::High)
            // The actual operand is deliberately absent from the confirmation cache.
            .confirm_each_time()
            .history(History::Irreversible)
            .navigates(),
        |ws, req, _| {
            available(ws, req, &Args::default())?;
            program(ws, req).map(drop)
        },
        |ws, ui, req, _| match program(ws, req) {
            Ok(command) => open(ws, Some(command.to_owned()), ui),
            Err(error) => Execution::failure(error),
        },
    )?;
    for (id, label) in [
        ("terminal.open", "terminal.open"),
        ("terminal.open_in", "file_tree.terminal"),
        ("terminal.toggle_panel", "global_shortcuts.toggle_terminal"),
        ("terminal.review", "terminal.normal_key"),
        ("terminal.once", "terminal.once_key"),
        ("terminal.input", "terminal.input"),
        ("terminal.send_escape", "terminal.send_escape"),
        ("terminal.paste", "terminal.paste"),
        ("terminal.close", "terminal.close"),
        ("terminal.open_ex", "vim_command.open_ex"),
        ("terminal.place_cursor", "terminal.place_cursor"),
    ] {
        let target = if id == "terminal.place_cursor" {
            TargetKind::Document
        } else {
            TargetKind::Project
        };
        let mut def = Definition::new(label, target)
            .permission(id)
            .risk(Risk::Low);
        if id == "terminal.place_cursor" {
            def = def
                .parameter(Parameter::new("column", Type::Unsigned))
                .parameter(Parameter::new("row", Type::Unsigned));
        }
        if id == "terminal.open_ex" {
            def = def.permission("edit.vim");
        }
        if id == "terminal.open_in" {
            def = def
                .parameter(
                    Parameter::new("source", Type::choices(["explorer"])).default_value("explorer"),
                )
                .parameter(Parameter::new("root", Type::Bool).default_value(false));
        }
        if matches!(
            id,
            "terminal.open"
                | "terminal.open_in"
                | "terminal.toggle_panel"
                | "terminal.close"
                | "terminal.paste"
                | "terminal.send_escape"
        ) {
            def = def.history(History::Irreversible).risk(Risk::Medium);
        }
        if matches!(
            id,
            "terminal.open" | "terminal.open_in" | "terminal.toggle_panel" | "terminal.close"
        ) {
            def = def.navigates();
        }
        if id == "terminal.toggle_panel" {
            def = def.history(History::Conditional("layout".into()));
        }
        if id == "terminal.paste" {
            def = def.sources([OriginKind::User]);
        }
        registry.register_named::<Args, ()>(id, def, available, execute)?;
    }
    for &(id, label, actions) in REVIEW {
        let mut def = Definition::new(label, TargetKind::Project)
            .permission(id)
            .risk(Risk::Low)
            .parameter(
                Parameter::new(
                    "action",
                    Type::choices(actions.iter().map(|(name, _)| *name)),
                )
                .default_value(actions[0].0),
            )
            .parameter(Parameter::new("count", Type::Unsigned).optional());
        if matches!(id, "terminal.move" | "terminal.scroll") {
            def = def.repeat(Repeat::Allowed);
        }
        if id == "terminal.copy" {
            def = def.risk(Risk::Medium).history(History::Irreversible);
        }
        registry.register_named::<Args, ()>(id, def, available, execute)?;
    }
    Ok(())
}

impl Workspace {
    /// Consume vertical wheel samples over a terminal, including sub-row motion at the edges.
    pub(in crate::grid::workspace) fn wheel_terminal(
        &mut self,
        pane: PaneId,
        event: &gpui::ScrollEvent,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        let project = self.projects.active_mut();
        let scope = project.plugin_scope;
        let Some(editor) = project
            .editor_by_id_mut(pane)
            .filter(|e| e.terminal().is_some())
        else {
            return false;
        };
        if !editor.composition().is_empty() || editor.vim().accepts_text() {
            return true;
        }
        let target = Target {
            project: Some(scope),
            pane: Some(pane),
            buffer: Some(editor.buffer().id),
            opening: Some(editor.vim().doc.opening),
            ..Default::default()
        };
        let delta = event.delta.pixel_delta(gpui::px(self.metrics.lh)).y;
        let rows = editor
            .terminal_mut()
            .unwrap()
            .take_wheel_rows(f32::from(delta) / self.metrics.lh);
        if rows != 0 {
            let action = if rows > 0 { "line_up" } else { "line_down" };
            self.run_user_command(
                "terminal.scroll",
                json!({"action":action, "count": rows.unsigned_abs().min(9999)}),
                Call::user(Source::Pointer).with_target(target),
                window,
                cx,
            );
        }
        true
    }

    pub(in crate::grid::workspace) fn can_toggle_terminal(
        &self,
        owner: Option<&KeyContext>,
    ) -> bool {
        self.projects
            .active_project()
            .is_some_and(|p| match p.focus {
                Focus::Editor => {
                    matches!(p.editor.vim().mode, Mode::Normal | Mode::Plain)
                        && !owner.filter(|owner| owner.focus == "editor").map_or_else(
                            || p.editor.vim().awaiting_key(),
                            |owner| owner.vim_pending,
                        )
                }
                Focus::Manager => !self.accepts_native_text(),
            })
    }

    /// Keep the optional native Ex process operand out of bindings, observers and command logs.
    pub(in crate::grid::workspace) fn ex_terminal(
        &mut self,
        command: Option<String>,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(command) = command else {
            self.vim_destination("terminal.open", json!({}), w, cx);
            return;
        };
        let id = "terminal.run";
        let result = match GuardedValue::protected_text(command.into(), "shell.run") {
            Ok(operand) => self.execute_guarded_command(
                id,
                GuardedValue::object([("program", operand)]),
                self.command_line_call(id),
                w,
                cx,
            ),
            Err(error) => Execution::failure(error),
        };
        self.follow_ex_command(result, w, cx);
    }
}

fn program<'a>(ws: &Workspace, req: &'a Invocation) -> CommandResult<&'a str> {
    req.guarded_inputs()
        .ok_or_else(inactive)?
        .expose(&req.call, ws)?["program"]
        .as_str()
        .filter(|program| !program.trim().is_empty() && !program.contains('\0'))
        .ok_or_else(|| Failure::failed("invalid_parameter").field("program"))
}

fn open(ws: &mut Workspace, command: Option<String>, ui: Ui<'_, '_, Workspace>) -> Execution<()> {
    let old = ws.projects.active().editor.vim().doc.buffer_number();
    let before = ws.projects.active().layout_before();
    ws.open_terminal(command, ui.window, ui.cx);
    ws.record_layout(before, None);
    let editor = &ws.projects.active().editor;
    if editor.terminal().is_some() && editor.vim().doc.buffer_number() != old {
        Execution::success(())
    } else {
        Execution::failure(Failure::failed("terminal_open_failed"))
    }
}

fn inactive() -> Failure {
    Failure::unavailable("inactive_terminal")
}

/// A wheel gesture owns the visible view under the pointer, never a delegated caller's target.
fn wheel_target(req: &Invocation, a: &Args) -> Option<(PaneId, isize)> {
    if req.id != "terminal.scroll"
        || !req.call.has_explicit_target()
        || req.target.buffer.is_none()
        || !req.call.chain().eq([&Origin::User(Source::Pointer)])
    {
        return None;
    }
    let count = isize::try_from(a.count?).ok()?;
    let rows = match a.action.as_str() {
        "line_up" => -count,
        "line_down" => count,
        _ => return None,
    };
    Some((req.target.pane?, rows))
}

fn available(ws: &Workspace, req: &Invocation, a: &Args) -> CommandResult<()> {
    let project = ws
        .projects
        .active_project()
        .filter(|p| Some(p.plugin_scope) == req.target.project)
        .ok_or_else(inactive)?;
    if ws.modal_open()
        || ws.plugins.owns_input()
        || ws.native_overlay_focused()
        || a.count.is_some_and(|count| !(1..=9999).contains(&count))
    {
        return Err(inactive());
    }
    if let Some((pane, _)) = wheel_target(req, a) {
        let terminal = project
            .editor_by_id(pane)
            .filter(|editor| {
                Some(editor.buffer().id) == req.target.buffer
                    && editor.composition().is_empty()
                    && !editor.vim().accepts_text()
            })
            .and_then(EditorWindow::terminal)
            .ok_or_else(inactive)?;
        if ws.builtin_native_open()
            || !ws.editor_rects().into_iter().any(|(id, area)| {
                let cells = EditorWindow::terminal_viewport(area).cells;
                id == pane && cells.w != 0 && cells.h != 0
            })
        {
            return Err(inactive());
        }
        if terminal.accepts_text() && !req.call.permits("terminal.review") {
            return Err(Failure::denied("permission_denied"));
        }
        return Ok(());
    }
    if req
        .target
        .pane
        .is_some_and(|p| p != project.active_editor_id())
        || req
            .target
            .buffer
            .is_some_and(|b| b != project.editor.buffer().id)
    {
        return Err(inactive());
    }
    match req.id.as_str() {
        "terminal.open_in" if a.source == "explorer" => {
            return ws.explorer_destination(req, a.root).map(drop);
        }
        "terminal.open" | "terminal.run" if project.focus == Focus::Editor => return Ok(()),
        "terminal.toggle_panel" if ws.can_toggle_terminal(None) => return Ok(()),
        _ => {}
    }
    let terminal = project
        .editor
        .terminal()
        .filter(|_| ws.terminal_keys_active())
        .ok_or_else(inactive)?;
    let enabled = match req.id.as_str() {
        "terminal.place_cursor" => {
            let cells = EditorWindow::terminal_viewport(ws.active_editor_area()).cells;
            let width = cells.w + usize::from(terminal.columns().fraction() > 0.);
            let height = cells.h + usize::from(terminal.scroll().fraction() > 0.);
            if cells.w == 0 || cells.h == 0 || a.column >= width || a.row >= height {
                return Err(Failure::failed("invalid_position"));
            }
            true
        }
        "terminal.close" => terminal.exited(),
        "terminal.review" if req.is_command_line() => true,
        "terminal.input" if req.is_command_line() => !terminal.exited(),
        "terminal.review" | "terminal.once" | "terminal.paste" | "terminal.send_escape" => {
            terminal.accepts_text()
        }
        "terminal.search" | "terminal.open_ex" => {
            !terminal.accepts_text() && ws.keymap.vim_enabled && !terminal.pending_copy()
        }
        "terminal.input" | "terminal.select" | "terminal.copy" | "terminal.move"
        | "terminal.scroll" => !terminal.accepts_text(),
        _ => false,
    };
    enabled.then_some(()).ok_or_else(inactive)
}

fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    a: Args,
) -> Execution<()> {
    let id = req.id.as_str();
    if id == "terminal.open_in" {
        return ws.open_explorer_destination(req, a.root, ui);
    }
    if id == "terminal.open" {
        return open(ws, None, ui);
    }
    let (window, cx) = (ui.window, ui.cx);
    if let Some((pane, rows)) = wheel_target(req, &a) {
        let focused = ws.projects.active().active_editor_id() == pane && ws.terminal_keys_active();
        if focused {
            ws.cancel_registered_prefix(cx);
        }
        let terminal = ws
            .projects
            .active_mut()
            .editor_by_id_mut(pane)
            .and_then(EditorWindow::terminal_mut)
            .expect("validated terminal view");
        terminal.wheel_review(rows, ws.scroll_epoch.elapsed().as_secs_f64());
        if focused {
            ws.sync_text_input(window, cx);
        }
        // The mode or selection can change even at a scroll boundary.
        ws.terminal_frame_pending = true;
        ws.scroll_frame([ScrollInput::Advance; 3], window, cx);
        return Execution::success(());
    }
    if id == "terminal.toggle_panel" {
        let before = ws.projects.active_mut().begin_layout_close();
        let opened = ws.toggle_terminal_panel(window, cx);
        ws.record_layout(before, None);
        return if opened {
            Execution::success(())
        } else {
            Execution::failure(Failure::failed("terminal_open_failed"))
        };
    }
    if id == "terminal.place_cursor" {
        ws.finish_text_input(window, cx);
        ws.cancel_registered_prefix(cx);
    }
    let p = ws.projects.active_mut();
    let terminal = p.editor.terminal_mut().unwrap();
    match id {
        "terminal.place_cursor" => terminal.click(a.column, a.row),
        "terminal.open_ex" => {
            terminal.clear_prefix();
            let command = EditorCommand::named("vim.open_ex").unwrap();
            return ws.dispatch_vim(req, |ws| {
                ws.execute_focused_vim_command(command, window, cx);
            });
        }
        "terminal.review" => terminal.enter_normal(),
        "terminal.once" => terminal.enter_once(),
        "terminal.send_escape" => terminal.send_escape(),
        "terminal.paste" => {
            let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
                return Execution::failure(Failure::unavailable("empty_clipboard"));
            };
            terminal.commit(&text, true);
            p.editor.composition_mut().clear();
        }
        "terminal.input" if !terminal.exited() => terminal.enter_input(),
        "terminal.close" | "terminal.input" => {
            let number = p.editor.vim().doc.buffer_number();
            p.remove_session_buffer(number, ws.scroll_epoch.elapsed().as_secs_f64());
            ws.last_cursor_space = None;
        }
        "terminal.search" => {
            // Vim owns literal characters and text prompts after this operation.
            let (id, line_only) = match a.action.as_str() {
                "forward" => ("vim.motion.search", false),
                "backward" => ("vim.motion.search_back", false),
                "next" => ("vim.motion.search_next", false),
                "previous" => ("vim.motion.search_previous", false),
                "word" => ("vim.search_word", false),
                "back_word" => ("vim.search_word_back", false),
                "find" => ("vim.motion.find", true),
                "back_find" => ("vim.motion.find_back", true),
                "until" => ("vim.motion.till", true),
                "back_until" => ("vim.motion.till_back", true),
                "repeat" => ("vim.motion.repeat_find", true),
                "reverse" => ("vim.motion.reverse_find", true),
                _ => unreachable!(),
            };
            let command = EditorCommand::named(id).expect("terminal search operation");
            let count = a.count.or(terminal.take_window_count().flatten());
            return ws.dispatch_vim(req, |ws| {
                ws.search_terminal(command, line_only, count, window, cx);
                ws.sync(window, cx);
            });
        }
        _ => {
            if let KeyResult::Copy(text, kind) = terminal.review(&a.action, a.count) {
                if ws.keymap.vim_enabled {
                    ws.copy_terminal_selection(text, kind, cx);
                } else {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                }
            }
        }
    }
    ws.sync(window, cx);
    Execution::success(())
}
