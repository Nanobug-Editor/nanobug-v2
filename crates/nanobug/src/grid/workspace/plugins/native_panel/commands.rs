//! Host operations on the presented native pane. The guest never supplies a command or a path.
use super::{NativePanel, Workspace};
use crate::grid::{
    windows::native_panel::{ListStep, MenuStep},
    workspace::command_bus::HostRegistry,
};
use nanobug::{
    commands::{
        Alias, CommandResult, Definition, Execution, Failure, Invocation, OriginKind, Parameter,
        Repeat, Risk, TargetKind, Type, Ui,
    },
    shortcuts::bindings::{Binding, Layer, Variables},
    vim::Mode,
};
use nanobug_plugin_sdk::panel::Content;
use serde_json::json;
#[cfg(test)]
mod model_input;

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Args {
    to: String,
    id: Option<String>,
    wheel_rows: Option<isize>,
}

type Direction = (&'static str, &'static str, &'static str);
const SELECT: &[Direction] = &[
    ("down", "j Down", "panel_command.down"),
    ("up", "k Up", "panel_command.up"),
    ("first", "Home g", "panel_command.first"),
    ("last", "End G", "panel_command.last"),
    ("page_down", "Ctrl+d PageDown", "panel_command.page_down"),
    ("page_up", "Ctrl+u PageUp", "panel_command.page_up"),
    ("collapse", "h Left", "panel_command.collapse"),
    ("expand", "Right", "panel_command.expand"),
];
const MENU: &[Direction] = &[
    ("down", "j Down", "panel_command.menu_down"),
    ("up", "k Up", "panel_command.menu_up"),
    ("first", "Home", "panel_command.menu_first"),
    ("last", "End", "panel_command.menu_last"),
    ("page_down", "PageDown", "panel_command.menu_page_down"),
    ("page_up", "PageUp", "panel_command.menu_page_up"),
    ("expand", "Right l", "panel_command.menu_expand"),
    ("collapse", "Left h", "panel_command.menu_collapse"),
    ("cancel", "Escape", "panel_command.menu_cancel"),
    ("accept", "Enter", "panel_command.menu_accept"),
];
const FOCUS: &[Direction] = &[
    ("next", "Tab", "panel_command.focus_next"),
    ("previous", "Shift+Tab", "panel_command.focus_previous"),
    ("left", "Ctrl+h", "panel_command.focus_left"),
    ("right", "Ctrl+l", "panel_command.focus_right"),
    ("up", "Ctrl+k", "panel_command.focus_up"),
    ("down", "Ctrl+j", "panel_command.focus_down"),
];
const RESIZE: &[Direction] = &[
    ("wider", "Ctrl+Right", "panel_command.wider"),
    ("narrower", "Ctrl+Left", "panel_command.narrower"),
];
const CHANGE: &[Direction] = &[
    ("next", "] c", "panel_command.next_difference"),
    ("previous", "[ c", "panel_command.previous_difference"),
];

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    super::viewport::register(registry)?;
    for (name, choices) in [
        ("menu", MENU),
        ("select", SELECT),
        ("focus", FOCUS),
        ("resize", RESIZE),
        ("navigate", CHANGE),
        ("fold", &[]),
        ("activate", &[]),
        ("mark", &[]),
        ("unmark", &[]),
        ("close", &[]),
    ] {
        let id = format!("panel.{name}");
        let mut definition = Definition::new(format!("panel_command.{name}"), TargetKind::Project)
            .permission(&id)
            .sources([OriginKind::User])
            .risk(if name == "activate" {
                Risk::Medium
            } else {
                Risk::Low
            });
        if let Some((default, _, _)) = choices.first() {
            definition = definition
                .parameter(
                    Parameter::new("to", Type::choices(choices.iter().map(|entry| entry.0)))
                        .default_value(*default),
                )
                .repeat(Repeat::Allowed);
            for &(direction, _, label) in choices {
                let alias = label.trim_start_matches("panel_command.");
                let args = json!({"to":direction});
                definition = definition
                    .alias(Alias::new(format!("panel.{alias}"), args.clone()))
                    .preset_name(args, label);
            }
        }
        if name == "select" {
            definition = definition.parameter(Parameter::new("id", Type::String).optional());
        } else if name == "menu" {
            definition =
                definition.parameter(Parameter::new("wheel_rows", Type::Integer).optional());
        }
        registry.register_named::<Args, ()>(&id, definition, available, execute)?;
    }
    let apply = Definition::new("panel_command.apply_hunk", TargetKind::Project)
        .permission("panel.apply_hunk")
        .sources([OriginKind::User])
        .risk(Risk::Medium)
        .history(nanobug::commands::History::Conditional("document".into()))
        .parameter(Parameter::new("append", Type::Bool).default_value(false))
        .alias(Alias::new("panel.append_hunk", json!({"append":true})))
        .preset_name(json!({"append":true}), "panel_command.append_hunk");
    registry.register_named::<HunkArgs, ()>(
        "panel.apply_hunk",
        apply,
        |ws, req, args| authorized_hunk(ws, req, args).map(|_| ()),
        |ws, ui, req, args| {
            let hit = match authorized_hunk(ws, req, &args) {
                Ok(hit) => hit,
                Err(error) => return Execution::failure(error),
            };
            let scroll = ws.native_cursor_scroll();
            if !ws
                .native_overlay_mut()
                .unwrap()
                .apply_selected_hunk(hit, args.append)
            {
                return Execution::failure(Failure::unavailable("inactive_focus"));
            }
            ws.finish_native_input(vec![], scroll, req.call.clone(), ui.window, ui.cx)
        },
    )?;
    super::editing::register_commands(registry)
}

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    navigation_bindings(keys);
    super::editing::default_bindings(keys);
}

fn navigation_bindings(keys: &mut Vec<Binding>) {
    let mut add = |key: &str, command: &str, when: &str, to: Option<&str>| {
        // Local declarations (including @ignore) override navigation fallbacks.
        let mut binding = Binding::new(Layer::Host, key, command)
            .unwrap()
            .focus("native")
            .when(&format!("host.panel_{when}"))
            .unwrap();
        if let Some(to) = to {
            binding.args = json!({"to":to});
        }
        keys.push(binding);
    };
    for (id, flag, controls) in [
        ("panel.menu", "menu", MENU),
        ("panel.focus", "browse", FOCUS),
        ("panel.select", "list", SELECT),
        ("panel.resize", "resize", RESIZE),
    ] {
        for &(to, aliases, _) in controls {
            for key in aliases.split_ascii_whitespace() {
                add(key, id, flag, Some(to));
            }
        }
    }
    for &(to, sequence, _) in CHANGE {
        add(sequence, "panel.navigate", "changes", Some(to));
    }
    for key in ["Enter", "l"] {
        add(key, "panel.activate", "list", None);
    }
    add("V", "panel.mark", "multiselect", None);
    add("Escape", "panel.unmark", "marked", None);
    add("Escape", "panel.close", "dismiss", None);
}

struct Context<'a> {
    panel: &'a NativePanel,
    list: bool,
    browse: bool,
    resize: bool,
    changes: bool,
}

impl Workspace {
    pub(super) fn panel_browsing(&self) -> bool {
        self.panel_context().is_some_and(|context| context.browse)
    }

    fn panel_context(&self) -> Option<Context<'_>> {
        if !self.native_overlay_focused()
            || self.file_history.window.is_some() && self.file_changes.conflict.is_none()
        {
            return None;
        }
        Context::for_panel(self.native_overlay()?)
    }

    pub(in crate::grid::workspace) fn panel_variables(&self, variables: &mut Variables) {
        if let Some(context) = self.panel_context() {
            context.variables(variables, self.keymap.vim_enabled);
        } else if self.history_view_active()
            && self
                .native_overlay()
                .is_some_and(|panel| !panel.menu_open() && panel.unlocked_editor().is_some())
        {
            // History-specific actions have higher priority than shared text navigation.
            variables
                .set_host("panel_vim", self.keymap.vim_enabled)
                .unwrap();
        }
    }
}

impl<'a> Context<'a> {
    fn for_panel(panel: &'a NativePanel) -> Option<Self> {
        let pane = panel.frame().panes.iter().find(|p| p.id == panel.focus())?;
        let browse = !panel.menu_open()
            && panel.unlocked_editor().is_none_or(|editor| {
                let vim = editor.vim();
                !vim.awaiting_key()
                    && (matches!(vim.mode, Mode::Normal | Mode::Visual | Mode::VisualLine)
                        || vim.mode == Mode::Plain && vim.is_read_only())
            });
        let list = browse && matches!(pane.content, Content::List { .. });
        let changes = browse
            && panel.unlocked_editor().is_some()
            && matches!(&pane.content, Content::Text { document } if !document.presentation.marks.is_empty());
        let resize = browse
            && panel
                .editor()
                .is_none_or(|editor| editor.vim().mode == Mode::Normal);
        Some(Context {
            panel,
            list,
            browse,
            resize,
            changes,
        })
    }

    fn variables(&self, variables: &mut Variables, vim_enabled: bool) {
        let context = self;
        for (key, value) in [
            ("panel_menu", context.panel.context_open()),
            ("panel_browse", context.browse),
            ("panel_list", context.list),
            ("panel_resize", context.resize),
            ("panel_changes", context.changes),
            ("panel_fold", context.panel.fold_shortcut().is_some()),
            (
                "panel_vim",
                vim_enabled && context.panel.unlocked_editor().is_some(),
            ),
            (
                "panel_dismiss",
                !context.panel.menu_open()
                    && !context.panel.marked()
                    && context.panel.unlocked_editor().is_none_or(|editor| {
                        matches!(editor.vim().mode, Mode::Normal | Mode::Plain)
                            && !editor.vim().awaiting_key()
                    }),
            ),
            (
                "panel_multiselect",
                context.list && context.panel.has_selection_group(),
            ),
            ("panel_marked", context.list && context.panel.marked()),
        ] {
            variables.set_host(key, value).unwrap();
        }
    }
}

impl Workspace {
    pub(super) fn current_panel(&self, req: &Invocation) -> bool {
        if self.modal_open()
            || !req.call.interactive()
            || self
                .projects
                .active_project()
                .is_none_or(|p| Some(p.plugin_scope) != req.target.project)
        {
            return false;
        }
        if self.file_changes.conflict.is_some() {
            return true;
        }
        let Some(key) = self.plugins.surface.key.as_ref() else {
            return false;
        };
        let Some(frame) = self.plugins.surface.accepted_surface() else {
            return false;
        };
        if self.retained_close(&req.id)
            && matches!(
                self.plugins.view.modules.get(key),
                Some(nanobug::plugins::session::State::Failed(_))
            )
        {
            return Some(key.instance.project) == req.target.project;
        }
        // Folding and column widths are local presentation preferences. A retained
        // comparison can still be read while its publisher is absent.
        if matches!(
            req.id.as_str(),
            "panel.fold" | "panel.resize" | "panel.navigate" | "panel.close" | "panel.scroll"
        ) || (req.id.starts_with("panel.vim.") || req.id == "panel.select_range")
            && self.native_overlay().is_some_and(|p| {
                p.unlocked_editor()
                    .is_some_and(|ed| ed.vim().is_read_only())
            })
        {
            return Some(key.instance.project) == req.target.project;
        }
        let Some(session) = self.plugins.session.as_ref() else {
            return false;
        };
        let view = session.view();
        Some(key.instance.project) == req.target.project
            && view.modules.get(key) == Some(&nanobug::plugins::session::State::Ready)
            && view.surfaces.get(key).is_some_and(|live| {
                live.generation == frame.generation
                    && live
                        .frame
                        .panel
                        .as_ref()
                        .zip(frame.frame.panel.as_ref())
                        .is_some_and(|(current, shown)| {
                            // Host actions like copying run before any guest callback.
                            // A closed panel may still retain its full menu declaration.
                            current.id == shown.id
                                && (self.native_overlay().is_none_or(|panel| !panel.menu_open())
                                    || !current.closed
                                        && !shown.closed
                                        && current.context_menu == shown.context_menu
                                        && current.menu == shown.menu)
                        })
            })
    }
}

fn available(ws: &Workspace, req: &Invocation, args: &Args) -> CommandResult<()> {
    let unavailable = || Failure::unavailable("inactive_focus");
    let context = ws.panel_context().ok_or_else(unavailable)?;
    if !ws.current_panel(req) {
        return Err(unavailable());
    }
    let allowed = match req.id.as_str() {
        "panel.menu" => {
            if let Some(rows) = args.wheel_rows {
                return ws
                    .accepts_native_menu_wheel(req, &args.to, rows)
                    .then_some(())
                    .ok_or_else(unavailable);
            }
            if args.to == "accept" {
                authorize_menu(req, context.panel.selected_menu_action())?;
            }
            context.panel.context_open()
                && !(req.call.is_held() && matches!(args.to.as_str(), "accept" | "cancel"))
        }
        "panel.focus" => context.browse,
        "panel.select" => {
            context.list
                && args
                    .id
                    .as_ref()
                    .is_none_or(|id| context.panel.has_list_row(context.panel.focus(), id))
        }
        "panel.activate" => context.list || ws.has_panel_press(req),
        "panel.mark" => context.list && context.panel.has_selection_group(),
        "panel.unmark" => context.list && context.panel.marked(),
        "panel.close" => {
            !context.panel.menu_open()
                && !context.panel.marked()
                && context.panel.unlocked_editor().is_none_or(|editor| {
                    matches!(editor.vim().mode, Mode::Normal | Mode::Plain)
                        && !editor.vim().awaiting_key()
                })
        }
        "panel.fold" => context.panel.fold_shortcut().is_some(),
        "panel.navigate" => context.changes,
        "panel.resize" => context.resize,
        _ => false,
    };
    allowed.then_some(()).ok_or_else(unavailable)
}

pub(super) fn authorize_menu(req: &Invocation, action: Option<&str>) -> CommandResult<()> {
    let permission = match action {
        Some("@clipboard") => "clipboard.write",
        Some("@open-url") => "url.open",
        _ => "panel.activate",
    };
    if req.call.permits("panel.activate") && req.call.permits(permission) {
        Ok(())
    } else {
        Err(Failure::denied("permission_denied"))
    }
}

fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    args: Args,
) -> Execution<()> {
    if let Some(rows) = args.wheel_rows {
        ws.scroll_native_menu(rows, ui.window, ui.cx);
        return Execution::success(());
    }
    if req.id == "panel.activate" && ws.has_panel_press(req) {
        let press = ws.plugins.panel_controls.press.take().unwrap();
        return ws.apply_panel_press(press, req.call.clone(), ui.window, ui.cx);
    }
    let scroll = ws.native_cursor_scroll();
    let effects = ws
        .with_native_navigation(ui.cx, |panel, spacing, _, now| {
            perform(panel, req.id.as_str(), &args, spacing, now)
        })
        .unwrap_or_default();
    ws.finish_native_input(effects, scroll, req.call.clone(), ui.window, ui.cx)
}

fn perform(
    panel: &mut NativePanel,
    id: &str,
    args: &Args,
    spacing: &crate::ui::text::TextSpacing,
    now: f64,
) -> Vec<super::Effect> {
    let to = args.to.as_str();
    match id {
        "panel.menu" => {
            let step = match to {
                "down" => MenuStep::Move(1),
                "up" => MenuStep::Move(-1),
                "first" => MenuStep::Move(isize::MIN),
                "last" => MenuStep::Move(isize::MAX),
                "page_up" | "page_down" => MenuStep::Page(to == "page_down"),
                "expand" => MenuStep::Expand,
                "collapse" => MenuStep::Collapse,
                "cancel" => MenuStep::Cancel,
                _ => MenuStep::Activate,
            };
            return panel.step_context_menu(step, spacing, now);
        }
        "panel.focus" => return panel.step_focus(to, spacing),
        "panel.select" => {
            let step = if let Some(id) = &args.id {
                ListStep::Row(id)
            } else {
                match to {
                    "down" => ListStep::Relative(1),
                    "up" => ListStep::Relative(-1),
                    "first" | "last" => ListStep::Edge(to == "last"),
                    "page_up" | "page_down" => ListStep::Page(to == "page_down"),
                    _ => ListStep::Branch(to == "expand"),
                }
            };
            return panel.select_list(step, now);
        }
        "panel.activate" => return panel.select_list(ListStep::Activate, now),
        "panel.mark" => panel.set_visual_selection(true),
        "panel.unmark" => panel.set_visual_selection(false),
        "panel.close" => return panel.dismiss_panel(),
        "panel.fold" => {
            panel.toggle_comparison_fold(spacing, now);
        }
        "panel.resize" => {
            panel.resize_native(if to == "wider" { 2 } else { -2 }, spacing, now);
        }
        "panel.navigate" => {
            panel.move_difference(to == "next", spacing, now);
        }
        _ => unreachable!(),
    }
    vec![]
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HunkArgs {
    append: bool,
}

fn authorized_hunk(
    ws: &Workspace,
    req: &Invocation,
    args: &HunkArgs,
) -> CommandResult<crate::grid::windows::native_panel::Hunk> {
    use nanobug::commands::{Origin, Source};
    let unavailable = || Failure::unavailable("inactive_focus");
    if !ws.current_panel(req) || !ws.native_overlay_focused() || ws.builtin_native_open() {
        return Err(unavailable());
    }
    let panel = ws.native_overlay().ok_or_else(unavailable)?;
    let hit = if matches!(req.call.origin(), Origin::User(Source::Pointer)) {
        ws.plugins.panel_controls.clicked.clone()
    } else {
        panel.nearest_hunk()
    }
    .ok_or_else(unavailable)?;
    let (binding, doc) = panel
        .hunk_target(&hit, args.append)
        .ok_or_else(unavailable)?;
    ws.native_bound_target(binding, doc)
        .ok_or_else(unavailable)?;
    let key = ws.plugins.surface.key.as_ref().ok_or_else(unavailable)?;
    let view = ws.plugins.session.as_ref().ok_or_else(unavailable)?.view();
    let generation = view.surfaces.get(key).ok_or_else(unavailable)?.generation;
    if panel.snapshot_bindings().iter().any(|(_, snapshot)| {
        view.comparison_bindings
            .get(&snapshot.handle)
            .is_none_or(|g| &g.owner != key || g.generation != generation)
    }) {
        return Err(unavailable());
    }
    Ok(hit)
}
