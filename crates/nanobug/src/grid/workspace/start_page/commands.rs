//! Project order and recent-project selection have distinct targets on the launcher.
use super::{CloseTarget, StartLayout, Workspace};
use crate::grid::{
    windows::start::ProjectPane,
    workspace::{command_bus::HostRegistry, input_fields},
};
use nanobug::{
    commands::{
        Alias, CommandResult, Definition, Execution, Failure, History, Invocation, Origin,
        Parameter, Repeat, Risk, Source, TargetKind, Type, Ui,
    },
    shortcuts::{
        bindings::{Binding, Layer},
        global,
    },
};
use serde_json::json;
use std::path::PathBuf;

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ProjectArgs {
    path: Option<PathBuf>,
    index: Option<usize>,
    to: String,
    count: Option<usize>,
    pane: Option<ProjectPane>,
    rows: Option<isize>,
    byte: Option<usize>,
    extend: bool,
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<input_fields::FieldArgs, ()>(
        "project.recent_text",
        input_fields::definition(
            "project.recent_text",
            "project_command.recent_text",
            TargetKind::Global,
        ),
        |ws, req, _| {
            input_fields::permit(
                ws,
                req,
                ws.shortcut_modal() == Some("recent") && !ws.picker_operation_pending(),
            )
        },
        |ws, ui, _, args| {
            let page = ws.projects.start_mut().unwrap();
            page.picker
                .as_mut()
                .unwrap()
                .edit_filter(args.action, args.extend);
            page.status.clear();
            ws.sync(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    for (id, label) in [
        ("project.close_tab", "project_command.close_tab"),
        ("project.close_all", "project_command.close_all"),
        ("project.new_start", "leader.open_start"),
        ("project.recent", "leader.recent_projects"),
        ("project.open", "project_command.open"),
        ("project.select", "global_shortcuts.switch_project"),
        ("project.move", "global_shortcuts.reorder_project"),
        ("project.recent_move", "project_command.move"),
        ("project.recent_select", "project_command.select"),
        ("project.recent_filter", "picker.hint_filter"),
        ("project.recent_clear", "project_command.clear"),
        ("project.recent_back", "picker.hint_back"),
        ("project.recent_close_pane", "project_command.close_pane"),
        (
            "project.recent_scroll_preview",
            "project_command.scroll_preview",
        ),
    ] {
        let mut def = Definition::new(label, TargetKind::Global)
            .risk(Risk::Low)
            .permission(id);
        match id {
            "project.close_tab" | "project.close_all" => {
                def = def.history(History::Irreversible).risk(Risk::Medium)
            }
            "project.open" => {
                use nanobug::commands::{OriginKind, Visibility};
                def = def
                    .visibility(Visibility::Workspace)
                    .sources([
                        OriginKind::User,
                        OriginKind::Macro,
                        OriginKind::Composite,
                        OriginKind::Background,
                    ])
                    .parameter(Parameter::new("path", Type::String).optional())
                    .risk(Risk::Medium)
            }
            "project.select" | "project.move" => {
                def = def
                    .parameter(Parameter::new("index", Type::Unsigned).optional())
                    .parameter(
                        Parameter::new("to", Type::choices(["next", "previous", "first", "last"]))
                            .default_value("next"),
                    )
                    .repeat(Repeat::Allowed);
                if id == "project.move" {
                    def = def.history(History::Undoable("layout".into()));
                }
            }
            "project.recent_move" => {
                def = def
                    .parameter(
                        Parameter::new("to", Type::choices(["up", "down", "page_up", "page_down"]))
                            .default_value("down"),
                    )
                    .parameter(Parameter::new("count", Type::Unsigned).optional())
                    .repeat(Repeat::Allowed);
                for (to, name) in [
                    ("up", "project_command.up"),
                    ("down", "project_command.down"),
                    ("page_up", "project_command.page_up"),
                    ("page_down", "project_command.page_down"),
                ] {
                    def = def
                        .alias(Alias::new(format!("project.recent_{to}"), json!({"to":to})))
                        .preset_name(json!({"to":to}), name);
                }
            }
            "project.recent_select" => def = def.parameter(Parameter::new("index", Type::Unsigned)),
            "project.recent_filter" => {
                def = def
                    .parameter(Parameter::new("byte", Type::Unsigned).optional())
                    .parameter(Parameter::new("extend", Type::Bool).default_value(false));
            }
            "project.recent_scroll_preview" => {
                def = def
                    .parameter(Parameter::new("rows", Type::Integer).default_value(1))
                    .repeat(Repeat::Allowed);
            }
            "project.recent_close_pane" => {
                def = def
                    .parameter(Parameter::new("pane", Type::choices(["list", "preview"])))
                    .preset_name(json!({"pane":"list"}), "project_command.close_list")
                    .preset_name(json!({"pane":"preview"}), "project_command.close_preview");
            }
            _ => {}
        }
        registry.register_named::<ProjectArgs, ()>(id, def, available, execute)?;
    }
    super::remove::register(registry)
}

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    super::remove::bindings(bindings);
    bindings.extend(input_fields::bindings("recent", "project.recent_text"));
    for (keys, id) in [("p a", "project.new_start"), ("p r", "project.recent")] {
        super::super::keyboard::leader_bindings(bindings, keys, id, true);
    }
    for (keys, id, to) in [
        (global::PREVIOUS, "project.select", "previous"),
        (global::NEXT, "project.select", "next"),
        (global::NEXT_ALT, "project.select", "next"),
        (global::MOVE_LEFT, "project.move", "previous"),
        (global::MOVE_LEFT_ALT, "project.move", "previous"),
        (global::MOVE_RIGHT, "project.move", "next"),
        (global::MOVE_RIGHT_ALT, "project.move", "next"),
        (global::FIRST, "project.move", "first"),
        (global::LAST, "project.move", "last"),
    ] {
        for modal in [None, Some("recent"), Some("plugins"), Some("settings")] {
            let mut b = Binding::new(Layer::Profile, keys, id)
                .unwrap()
                .args(json!({"to":to}));
            b.modal = modal.map(String::from);
            if matches!(modal, Some("plugins" | "settings")) {
                b.text = Some(false);
            }
            bindings.push(b);
        }
    }
    for (keys, id, mode) in [
        ("j", "project.recent_down", "browse"),
        ("k", "project.recent_up", "browse"),
        ("Down", "project.recent_down", ""),
        ("Up", "project.recent_up", ""),
        ("Ctrl+j", "project.recent_down", ""),
        ("Ctrl+k", "project.recent_up", ""),
        ("PageDown", "project.recent_page_down", ""),
        ("PageUp", "project.recent_page_up", ""),
        ("Ctrl+u", "project.recent_clear", "input"),
        ("/", "project.recent_filter", "browse"),
        ("Enter", "project.open", ""),
        ("Escape", "project.recent_back", ""),
    ] {
        let mut binding = Binding::new(Layer::Profile, keys, id)
            .unwrap()
            .modal("recent");
        if !mode.is_empty() {
            binding = binding.mode(mode);
        }
        binding.primary = matches!(keys, "j" | "k");
        bindings.push(binding);
    }
}

fn available(ws: &Workspace, req: &Invocation, args: &ProjectArgs) -> CommandResult<()> {
    let unavailable = || Failure::unavailable("inactive_target");
    if ws.picker_operation_pending() {
        return Err(unavailable());
    }
    let modal = ws.shortcut_context().modal;
    if req.id == "project.open"
        && matches!(req.call.origin(), Origin::Background)
        && (modal.is_some()
            || !args
                .path
                .as_ref()
                .is_some_and(|path| ws.authorized_plugin_project(&req.call, path)))
    {
        return Err(Failure::denied("permission_denied"));
    }
    match req.id.as_str() {
        "project.select" | "project.move" => {
            if !ws.caption_enabled() || args.index.is_some_and(|i| i >= ws.projects.len()) {
                return Err(unavailable());
            }
        }
        "project.close_tab" | "project.close_all"
            if ws.editor_close.is_none() && !ws.small_modal_open() && ws.settings.is_none() => {}
        "project.close_tab" | "project.close_all" => return Err(unavailable()),
        "project.new_start" | "project.recent"
            if modal.is_none()
                || modal == Some("picker")
                    && ws.file_picker.as_ref().is_some_and(|p| !p.choosing_file()) => {}
        "project.open" if args.path.is_some() && matches!(modal, None | Some("recent")) => {}
        _ => {
            let picker = ws
                .recent_picker()
                .filter(|_| modal == Some("recent"))
                .ok_or_else(unavailable)?;
            if req.id == "project.open" && picker.selected_root().is_none()
                || req.id == "project.recent_filter" && !picker.shows_list()
                || args.byte.is_some_and(|byte| !picker.can_place_filter(byte))
                || args.extend && args.byte.is_none()
                || req.id == "project.recent_clear" && !picker.filter_focused()
                || args.pane.is_some_and(|pane| !picker.shows_pane(pane))
                || args
                    .rows
                    .is_some_and(|rows| rows == 0 || !picker.shows_preview())
                || args
                    .index
                    .is_some_and(|index| picker.row_root(index).is_none())
                || args.count.is_some_and(|count| !(1..=9999).contains(&count))
                || matches!(req.id.as_str(), "project.new_start" | "project.recent")
            {
                return Err(unavailable());
            }
        }
    }
    Ok(())
}

fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    args: ProjectArgs,
) -> Execution<()> {
    if matches!(req.id.as_str(), "project.new_start" | "project.recent") {
        ws.file_picker = None;
    }
    let (window, cx) = (ui.window, ui.cx);
    match req.id.as_str() {
        "project.close_tab" => return ws.close_for_command(CloseTarget::Tab, req, window, cx),
        "project.close_all" => {
            return ws.close_for_command(CloseTarget::AllProjects, req, window, cx);
        }
        "project.new_start" => ws.open_start_tab(window, cx),
        "project.recent" => ws.open_recent_projects(window, cx),
        "project.recent_scroll_preview" => {
            let Some(StartLayout::Projects(layout)) = ws.start_layout() else {
                return Execution::failure(Failure::unavailable("inactive_target"));
            };
            let count = ws.start_preview_rows();
            let picker = ws.projects.start_mut().unwrap().picker.as_mut().unwrap();
            picker.scroll_preview(
                args.rows.unwrap(),
                count,
                layout.preview_rows(),
                ws.scroll_epoch.elapsed().as_secs_f64(),
            );
            ws.sync(window, cx);
        }
        "project.open" => {
            let path = args.path.unwrap_or_else(|| {
                ws.recent_picker()
                    .unwrap()
                    .selected_root()
                    .unwrap()
                    .to_owned()
            });
            ws.set_status(String::new());
            let opened = ws.try_open_project(&path, window, cx);
            ws.sync(window, cx);
            if !opened {
                return Execution::failure(Failure::failed("open_failed"));
            }
        }
        "project.select" | "project.move" => {
            ws.layout_history.boundary();
            let current = ws.projects.selected;
            let last = ws.projects.len() - 1;
            let target = args.index.unwrap_or_else(|| match args.to.as_str() {
                "first" => 0,
                "last" => last,
                "previous" => current.saturating_sub(1),
                _ => (current + 1).min(last),
            });
            #[cfg(feature = "plugin-probe")]
            if ws.probe_has_focus() {
                ws.set_probe_focus(false, window, cx);
            }
            ws.dismiss_sequence_hint(cx);
            ws.finish_terminal_normal(window, cx);
            if current != target {
                if req.id == "project.move" {
                    ws.move_project_tab(target);
                    ws.refresh_tab_bar(cx);
                    cx.notify();
                } else if ws.leave_settings(window, cx) && ws.select_tab(target, window, cx) {
                    ws.sync(window, cx);
                } else {
                    return Execution::failure(Failure::cancelled());
                }
            }
        }
        _ => {
            let Some(StartLayout::Projects(layout)) = ws.start_layout() else {
                return Execution::failure(Failure::unavailable("inactive_target"));
            };
            let page = ws.projects.start_mut().unwrap();
            let picker = page.picker.as_mut().unwrap();
            let selected = picker.selected();
            page.status.clear();
            match req.id.as_str() {
                "project.recent_move" => {
                    let count = args
                        .count
                        .map(|n| n as isize)
                        .unwrap_or_else(|| picker.take_count());
                    let step = match args.to.as_str() {
                        "page_up" => -(layout.project_rows() as isize),
                        "page_down" => layout.project_rows() as isize,
                        "up" => -count,
                        _ => count,
                    };
                    picker.move_selection(step);
                }
                "project.recent_select" => picker.select_row(
                    args.index.unwrap(),
                    matches!(req.call.origin(), Origin::User(Source::Pointer)),
                ),
                "project.recent_filter" => {
                    picker.focus_filter();
                    if let Some(byte) = args.byte {
                        picker.place_filter(byte, args.extend);
                    }
                }
                "project.recent_clear" => picker.clear_filter(),
                "project.recent_back" if picker.filter_focused() => picker.focus_list(),
                "project.recent_back" => return ws.close_project_picker(req, window, cx),
                "project.recent_close_pane" => {
                    if picker.close_pane(args.pane.unwrap()) {
                        return ws.close_project_picker(req, window, cx);
                    }
                }
                _ => unreachable!(),
            }
            if selected != picker.selected() && ws.keymap.resolver.prefix().is_some() {
                ws.cancel_registered_prefix(cx);
            }
            ws.sync(window, cx);
        }
    }
    Execution::success(())
}

impl Workspace {
    pub(in crate::grid::workspace) fn refresh_recent_hints(&mut self) {
        let Some(picker) = self.projects.start().and_then(|p| p.picker.as_ref()) else {
            return;
        };
        if self.shortcut_context().modal != Some("recent") {
            return;
        }
        let hints = self.command_hints();
        let key = |id| {
            hints
                .primary(id)
                .map(|key| match key.as_str() {
                    "Escape" => "Esc".into(),
                    "Down" => "↓".into(),
                    "Up" => "↑".into(),
                    _ => key,
                })
                .unwrap_or_default()
        };
        let movement = if picker.filter_focused() {
            [key("project.recent_up"), key("project.recent_down")]
        } else {
            [key("project.recent_down"), key("project.recent_up")]
        };
        let legends = [
            key("project.recent_filter"),
            key("project.recent_back"),
            movement
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("/"),
            key("project.open"),
            key("project.remove_recent"),
        ];
        self.projects
            .start_mut()
            .unwrap()
            .picker
            .as_mut()
            .unwrap()
            .hints = legends;
    }
}
