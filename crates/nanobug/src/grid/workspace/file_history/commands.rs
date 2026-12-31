//! Host commands consume identities from the published history panel, not arbitrary paths or data.
mod keys;
mod review;
use super::{HistoryWindow, Workspace};
use crate::grid::{
    windows::native_panel::{Effect, ListStep},
    workspace::{command_bus::HostRegistry, input_fields, layout::Focus},
};
use gpui::{Context, Window};
pub(in crate::grid::workspace) use keys::default_bindings;
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{
        Alias, Call, CommandResult, Definition, Execution, Failure, History, Invocation, Origin,
        OriginKind, Parameter, Repeat, Risk, Source, TargetKind, Type, Ui, Visibility,
    },
};
pub(super) use review::Review;
use serde_json::{Value, json};

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Args {
    source: String,
    to: String,
    id: Option<String>,
    label: Option<String>,
    text: Option<String>,
    before: bool,
    all: bool,
    wheel: bool,
    wheel_rows: Option<isize>,
    count: usize,
    generation: u64,
}

const ACTIONS: &[&str] = &[
    "open",
    "move",
    "focus",
    "activate",
    "difference",
    "resize",
    "menu",
    "back",
    "close",
    "browse",
    "browse_open",
    "select",
    "compare",
    "preview_change",
    "open_change",
    "click_change",
    "mark_change",
    "change_scope",
    "toggle_snapshots",
    "toggle_compare",
    "open_snapshot",
    "scope_file",
    "scope_directory",
    "scope_project",
    "refresh",
    "update",
    "filter",
    "filter_apply",
    "filter_clear",
    "filter_cancel",
    "filter_source",
    "filter_kind",
    "filter_notes",
    "checkpoint",
    "label_confirm",
    "paste_text",
    "cancel",
    "restore",
    "restore_paths",
    "restore_remove",
    "confirm",
    "confirm_save",
    "skip",
    "skip_save",
];

fn name(action: &str) -> String {
    let command = match action {
        "open" => "open_snapshot",
        "label" => "checkpoint",
        other => other,
    };
    format!("history.{command}")
}

fn action<'a>(req: &'a Invocation, args: &Args) -> &'a str {
    match req.id.as_str() {
        "history.open_snapshot" => "open",
        "history.checkpoint" => "label",
        "history.restore" => match (args.before, args.all) {
            (false, false) => "restore",
            (true, false) => "restore_before",
            (false, true) => "restore_all",
            _ => "restore_before_all",
        },
        _ => req.id.trim_start_matches("history."),
    }
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    for &command in ACTIONS {
        let id = format!("history.{command}");
        let mut def = Definition::new(format!("history_command.{command}"), TargetKind::Project)
            .permission("history.read")
            .risk(Risk::Low);
        let directions: &[(&str, &str)] = match command {
            "move" => &[
                ("down", "history_command.down"),
                ("up", "history_command.up"),
                ("first", "history_command.first"),
                ("last", "history_command.last"),
                ("page_down", "history_command.page_down"),
                ("page_up", "history_command.page_up"),
                ("expand", "history_command.expand"),
                ("collapse", "history_command.collapse"),
            ],
            "focus" => &[
                ("next", "history_command.focus_next"),
                ("previous", "history_command.focus_previous"),
                ("left", "history_command.focus_left"),
                ("right", "history_command.focus_right"),
                ("up", "history_command.focus_up"),
                ("down", "history_command.focus_down"),
            ],
            "difference" => &[
                ("next", "history_command.next_difference"),
                ("previous", "history_command.previous_difference"),
            ],
            "resize" => &[
                ("wider", "history_command.wider"),
                ("narrower", "history_command.narrower"),
            ],
            _ => &[],
        };
        if let Some((default, _)) = directions.first() {
            def = def
                .parameter(
                    Parameter::new("to", Type::choices(directions.iter().map(|v| v.0)))
                        .default_value(*default),
                )
                .repeat(Repeat::Allowed);
            for &(to, label) in directions {
                let alias = label.trim_start_matches("history_command.");
                def = def
                    .alias(Alias::new(format!("history.{alias}"), json!({"to":to})))
                    .preset_name(json!({"to":to}), label);
            }
        }
        def = match command {
            "open" => def.parameter(
                Parameter::new("source", Type::choices(["focus", "explorer", "editor"]))
                    .default_value("focus"),
            ),
            "move" => def
                .parameter(Parameter::new("count", Type::Unsigned).default_value(1))
                .parameter(Parameter::new("wheel_rows", Type::Integer).optional()),
            "select" | "compare" | "browse" | "browse_open" | "preview_change" | "open_change"
            | "click_change" | "mark_change" => {
                def = def.parameter(Parameter::new("id", Type::String).optional());
                if command == "browse" {
                    def = def.parameter(Parameter::new("wheel", Type::Bool).default_value(false));
                }
                def
            }
            "filter" => def.parameter(Parameter::new("text", Type::String).optional()),
            "checkpoint" => def
                .parameter(Parameter::new("label", Type::String).optional())
                .risk(Risk::Medium)
                .permission("history.checkpoint"),
            "label_confirm" => def.permission("history.checkpoint").risk(Risk::Medium),
            "paste_text" => def.sources([OriginKind::User]).permission("clipboard.read"),
            "restore" => {
                def = def
                    .parameter(Parameter::new("before", Type::Bool).default_value(false))
                    .parameter(Parameter::new("all", Type::Bool).default_value(false))
                    .permission("history.restore")
                    .risk(Risk::High)
                    .confirm_each_time()
                    .history(History::Conditional("documents".into()));
                for (alias, before, all, label) in [
                    (
                        "history.restore_before",
                        true,
                        false,
                        "history_command.restore_before",
                    ),
                    (
                        "history.restore_all",
                        false,
                        true,
                        "history_command.restore_all",
                    ),
                    (
                        "history.restore_before_all",
                        true,
                        true,
                        "history_command.restore_before_all",
                    ),
                ] {
                    let args = json!({"before":before,"all":all});
                    def = def
                        .alias(Alias::new(alias, args.clone()))
                        .preset_name(args, label);
                }
                def
            }
            "confirm" | "confirm_save" | "skip" | "skip_save" | "restore_paths"
            | "restore_remove" => def
                .sources([OriginKind::User])
                .permission("history.restore"),
            "update" => def
                .sources([OriginKind::Background])
                .visibility(Visibility::Internal)
                .parameter(Parameter::new("generation", Type::Unsigned)),
            _ => def,
        };
        registry.register_named::<Args, Value>(&id, def, available, execute)?;
    }
    Ok(())
}

fn available(ws: &Workspace, req: &Invocation, args: &Args) -> CommandResult<()> {
    let inactive = || Failure::unavailable("inactive_focus");
    let Some(project) = ws
        .projects
        .active_project()
        .filter(|p| Some(p.plugin_scope) == req.target.project)
    else {
        return Err(Failure::unavailable("inactive_target"));
    };
    if ws.file_history.store.is_none() {
        return Err(Failure::unavailable("history_unavailable"));
    }
    if ws.file_history.writing.is_some() && req.id != "history.close" {
        return Err(Failure::unavailable("save_in_progress"));
    }
    if matches!(
        req.id.as_str(),
        "history.confirm_save" | "history.skip_save"
    ) && !req.call.permits("file.save")
    {
        return Err(Failure::denied("permission_denied"));
    }
    if req.id == "history.open" {
        return if !ws.can_switch_activity() || ws.file_history.review.is_some() {
            Err(inactive())
        } else {
            Ok(())
        };
    }
    let Some(history) = ws
        .file_history
        .window
        .as_ref()
        .filter(|h| h.owner() == project.plugin_scope)
    else {
        return Err(inactive());
    };
    if ws.shortcut_context().focus != "native" || ws.file_changes.conflict.is_some() {
        return Err(inactive());
    }
    let action = action(req, args);
    if matches!(
        action,
        "confirm" | "confirm_save" | "skip" | "skip_save" | "restore_paths" | "restore_remove"
    ) && (!matches!(
        req.call.origin(),
        Origin::User(Source::Keyboard | Source::Pointer | Source::Menu)
    ) || req.call.chain().count() != 1)
    {
        return Err(Failure::denied("user_response_required"));
    }
    let menu = history.panel.menu_open();
    let offered = match req.id.as_str() {
        "history.restore" if ws.file_history.answer.is_some() => history.confirming(),
        "history.restore" => ws.file_history.review.is_none() && history.permits(action, None),
        "history.update" => history.browsing_list() && ws.file_history.reads.pending.is_none(),
        "history.close" => true,
        "history.paste_text" => {
            input_fields::permit(ws, req, !menu && history.panel.accepts_text())?;
            history
                .panel
                .editor()
                .is_some_and(|e| e.composition().is_empty())
        }
        "history.move" => match args.wheel_rows {
            Some(rows) => {
                menu && args.count == 1 && ws.accepts_native_menu_wheel(req, &args.to, rows)
            }
            None => (menu || history.active_list()) && (1..=9999).contains(&args.count),
        },
        "history.focus" => {
            !menu && (history.can_navigate() || history.editing_filter() || history.editing_label())
        }
        "history.resize" => !menu && history.can_navigate(),
        "history.difference" => {
            !menu && history.comparison().is_some() && history.panel.editor().is_some()
        }
        "history.activate" => {
            if menu {
                history.panel.selected_menu_action().is_some()
            } else {
                history.active_list() && history.panel.selection_context()["id"].is_string()
            }
        }
        _ => history.permits(action, args.id.as_deref()),
    };
    if !offered {
        return Err(inactive());
    }
    Ok(())
}

impl Workspace {
    pub(super) fn history_input_action(
        &mut self,
        action: &str,
        argument: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        // Native text-field revisions are data, not commands or recordable arguments.
        if matches!(
            action,
            "filter_focus" | "filter_text" | "filter_since" | "filter_until" | "label_changed"
        ) {
            if self
                .file_history
                .window
                .as_ref()
                .is_some_and(|h| h.permits(action, None))
            {
                return self.file_history_action(action, argument, window, cx);
            }
            return Ok(());
        }
        let mut args = json!({});
        if matches!(
            action,
            "select"
                | "compare"
                | "browse"
                | "browse_open"
                | "open_change"
                | "click_change"
                | "mark_change"
                | "preview_change"
        ) && let Some(id) = argument["id"].as_str()
        {
            args["id"] = json!(id);
        }
        if action == "browse" && argument["wheel"] == true {
            args["wheel"] = json!(true);
        }
        self.run_user_command(&name(action), args, Call::user(Source::Pointer), window, cx);
        Ok(())
    }

    fn history_feedback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.advance_native_plugin(ScrollInput::Advance, ScrollInput::Advance, cx);
        self.sync_text_input(window, cx);
        self.refresh_footer(cx);
        self.update_cursor(window, cx);
        self.schedule_scroll(window, cx);
        cx.notify();
    }
}

fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    args: Args,
) -> Execution {
    let (window, cx) = (ui.window, ui.cx);
    if let Some(rows) = args.wheel_rows {
        ws.scroll_native_menu(rows, window, cx);
        return Execution::success(Value::Null);
    }
    if req.id == "history.restore" {
        return ws.commit_history_restore(req, window, cx);
    }
    if matches!(
        req.id.as_str(),
        "history.confirm" | "history.confirm_save" | "history.skip" | "history.skip_save"
    ) {
        return ws.answer_history_restore(req, action(req, &args), window, cx);
    }
    let previous = ws.file_history.reads.pending.clone();
    if req.id == "history.activate"
        && let Some(selected) = ws
            .file_history
            .window
            .as_ref()
            .filter(|h| h.panel.menu_open())
            .and_then(|h| h.panel.selected_menu_action())
    {
        return ws.execute_command(&name(selected), json!({}), req.call.clone(), window, cx);
    }
    if let Err(error) = apply(ws, req, &args, window, cx) {
        ws.warn_file_history(format!("{error:#}"), window, cx);
        ws.history_feedback(window, cx);
        return Execution::failure(Failure::failed("history_action_failed"));
    }
    ws.history_feedback(window, cx);
    let reads = &mut ws.file_history.reads;
    if let Some(next) = &reads.pending
        && previous.is_none_or(|p| !p.same_channel(next))
    {
        let (job, completion) = req.pending();
        reads.completion = Some(completion);
        return job;
    }
    Execution::success(Value::Null)
}

fn apply(
    ws: &mut Workspace,
    req: &Invocation,
    args: &Args,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> anyhow::Result<()> {
    let action = action(req, args);
    let now = ws.scroll_epoch.elapsed().as_secs_f64();
    match req.id.as_str() {
        "history.open" => {
            anyhow::ensure!(
                ws.leave_settings(window, cx),
                nanobug::i18n::text("settings.finish_before_leaving")
            );
            if ws.docked_plugins() {
                ws.finish_plugin_prompt(true, window, cx);
                ws.plugins.composition.clear();
                ws.plugins.open = false;
            }
            let explorer = args.source == "explorer"
                || args.source == "focus" && ws.projects.active().focus == Focus::Manager;
            ws.open_live_history(explorer, window, cx);
            return Ok(());
        }
        "history.close" => {
            ws.file_history.close();
            ws.sync(window, cx);
            return Ok(());
        }
        "history.update" => {
            ws.update_history_list(args.generation, window, cx);
            return Ok(());
        }
        _ => {}
    }
    let history = ws.file_history.window.as_mut().unwrap();
    let mut argument = history.panel.selection_context();
    if let Some(id) = &args.id {
        argument["id"] = json!(id);
    }
    if args.wheel {
        argument["wheel"] = Value::Bool(true);
    }
    let effects = match action {
        "paste_text" => {
            let text = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .ok_or_else(|| {
                    anyhow::anyhow!(nanobug::i18n::text("history_command.empty_clipboard"))
                })?;
            history.panel.paste(&text)
        }
        "move" | "activate" => {
            let step = if action == "activate" {
                ListStep::Activate
            } else {
                match args.to.as_str() {
                    "first" => ListStep::Edge(false),
                    "last" => ListStep::Edge(true),
                    "page_up" => ListStep::Page(false),
                    "page_down" => ListStep::Page(true),
                    "collapse" => ListStep::Branch(false),
                    "expand" => ListStep::Branch(true),
                    "up" => ListStep::Relative(-(args.count as isize)),
                    _ => ListStep::Relative(args.count as isize),
                }
            };
            if history.panel.menu_open() {
                history.panel.step_menu(step, &ws.spacing, now);
                return Ok(());
            }
            history.panel.step_list(step, now)
        }
        "focus" if history.editing_filter() => {
            history.prompt_focus(args.to == "previous");
            return Ok(());
        }
        "focus" => history.panel.step_focus(&args.to, &ws.spacing),
        "difference" => {
            history
                .panel
                .move_difference(args.to == "next", &ws.spacing, now);
            return Ok(());
        }
        "resize" => {
            history
                .panel
                .resize_native(if args.to == "wider" { 2 } else { -2 }, &ws.spacing, now);
            return Ok(());
        }
        "cancel" => {
            ws.file_history.cancel_review();
            return ws.file_history_action(action, argument, window, cx);
        }
        "filter" if args.text.is_some() => {
            ws.file_history_action("filter", Value::Null, window, cx)?;
            ws.file_history_action("filter_text", json!({"text":args.text}), window, cx)?;
            return ws.file_history_action("filter_apply", Value::Null, window, cx);
        }
        "label" if args.label.is_some() => {
            ws.file_history_action("label", Value::Null, window, cx)?;
            ws.file_history_action("label_changed", json!({"text":args.label}), window, cx)?;
            return ws.file_history_action("label_confirm", Value::Null, window, cx);
        }
        _ => {
            if let Some(id) = &args.id
                && !args.wheel
                && history.panel.selection_context()["id"].as_str() != Some(id)
            {
                history.panel.step_list(ListStep::Row(id), now);
            }
            return ws.file_history_action(action, argument, window, cx);
        }
    };
    for effect in effects {
        if let Effect::Action {
            action, argument, ..
        } = effect
        {
            if action == "cancel" {
                ws.file_history.cancel_review();
            }
            ws.file_history_action(&action, argument, window, cx)?;
        }
    }
    Ok(())
}
