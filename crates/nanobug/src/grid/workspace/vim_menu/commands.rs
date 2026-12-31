//! Menu navigation is local to its current level. Leaves keep the captured business target.
use super::{Focus, ScrollInput, Workspace};
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::{
    commands::{
        Call, CommandResult, Definition, Execution, Failure, FocusTarget, History, Invocation,
        NoArgs, Origin, OriginKind, Parameter, Repeat, Risk, Source, TargetKind, Type,
    },
    shortcuts::bindings::{Binding, Layer, Variables},
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Open {
    kind: Kind,
    path: Option<Vec<String>>,
    column: Option<usize>,
    row: Option<usize>,
    project: Option<u64>,
    pane: Option<usize>,
    buffer: Option<u64>,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Tab,
    Popup,
    Caption,
    Recent,
    Project,
}

#[derive(Deserialize)]
struct Selection {
    mnemonic: Option<char>,
}

#[derive(Deserialize)]
struct VimLeaf {
    path: Vec<String>,
}

#[derive(Deserialize)]
struct Move {
    to: Direction,
    wheel_rows: Option<isize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Direction {
    Next,
    Previous,
    PageUp,
    PageDown,
    First,
    Last,
}

fn definition(name: &str) -> Definition {
    Definition::new(format!("menu_commands.{name}"), TargetKind::Global)
        .permission("menu.control")
        .sources([OriginKind::User])
        .risk(Risk::Low)
}

fn current(ws: &Workspace, request: &Invocation) -> CommandResult<Source> {
    if ws.shortcut_context().modal != Some("menu") {
        return Err(Failure::unavailable("menu_unavailable"));
    }
    match request.call.origin() {
        Origin::User(source) if request.call.chain().count() == 1 => Ok(*source),
        _ => Err(Failure::denied("menu_input_required")),
    }
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<Open, ()>(
        "menu.open",
        definition("open")
            .parameter(
                Parameter::new(
                    "kind",
                    Type::choices(["tab", "popup", "caption", "recent", "project"]),
                )
                .default_value("tab"),
            )
            .preset_name(json!({"kind":"project"}), "menu_commands.project")
            .parameter(Parameter::new("project", Type::Unsigned).optional())
            .parameter(Parameter::new("path", Type::List(Box::new(Type::String))).optional())
            .parameter(Parameter::new("column", Type::Unsigned).optional())
            .parameter(Parameter::new("row", Type::Unsigned).optional())
            .parameter(Parameter::new("pane", Type::Unsigned).optional())
            .parameter(Parameter::new("buffer", Type::Unsigned).optional()),
        |ws, req, args| {
            if req.call.chain().count() != 1
                || args.pane.is_some() != args.buffer.is_some()
                || args.kind != Kind::Tab && args.pane.is_some()
                || args.kind != Kind::Project && args.project.is_some()
                || args.kind != Kind::Popup && (args.row.is_some() || args.path.is_some())
                || args.kind != Kind::Project && args.column.is_some() != args.row.is_some()
            {
                return Err(Failure::unavailable("menu_unavailable"));
            }
            let available = match args.kind {
                Kind::Project => {
                    if args
                        .column
                        .is_some_and(|column| column > ws.layout.visible_cols)
                    {
                        return Err(Failure::unavailable("menu_unavailable"));
                    }
                    ws.project_menu_target(args.project, &req.call)?;
                    true
                }
                Kind::Caption | Kind::Recent => {
                    ws.vim_menu.is_some()
                        || ws.caption_enabled()
                            && !ws.picker_operation_pending()
                            && !ws.settings_writing
                }
                Kind::Tab | Kind::Popup => {
                    !ws.modal_open()
                        && !ws.plugins.owns_input()
                        && !ws.builtin_native_open()
                        && ws.projects.active_project().is_some_and(|project| {
                            (args.pane.is_some() || project.focus == Focus::Editor)
                                && project.hidden_pane != Some(Focus::Editor)
                        })
                }
            };
            available
                .then_some(())
                .ok_or_else(|| Failure::unavailable("menu_unavailable"))
        },
        |ws, ui, req, args| {
            let opened = match args.kind {
                Kind::Project => {
                    return Execution::ready(ws.show_project_menu(
                        args.project,
                        args.column,
                        &req.call,
                        ui.window,
                        ui.cx,
                    ));
                }
                Kind::Tab => {
                    if let Some((pane, buffer)) = args.pane.zip(args.buffer) {
                        ws.show_tab_menu(pane, buffer, ui.window, ui.cx)
                    } else {
                        ws.open_active_tab_menu(ui.window, ui.cx)
                    }
                }
                Kind::Popup => {
                    let anchor = args.column.zip(args.row).unwrap_or_else(|| {
                        let (x, y, ..) = ws.caret();
                        (x.max(0.) as usize, y.max(0.) as usize + 1)
                    });
                    let viewport = ws.vim_menu_viewport();
                    anchor.0 <= viewport.x + viewport.w
                        && anchor.1 <= viewport.y + viewport.h
                        && ws.show_vim_menu(
                            args.path.unwrap_or_else(|| vec!["PopUp".into()]),
                            anchor,
                            ui.window,
                            ui.cx,
                        )
                }
                Kind::Caption | Kind::Recent => {
                    ws.show_caption_menu(args.kind == Kind::Recent, ui.window, ui.cx);
                    true
                }
            };
            if opened {
                Execution::success(())
            } else {
                Execution::failure(Failure::unavailable("menu_unavailable"))
            }
        },
    )?;
    registry.register_named::<Move, ()>(
        "menu.move",
        definition("move")
            .repeat(Repeat::Allowed)
            .parameter(
                Parameter::new(
                    "to",
                    Type::choices(["next", "previous", "page_up", "page_down", "first", "last"]),
                )
                .default_value("next"),
            )
            .parameter(Parameter::new("wheel_rows", Type::Integer).optional()),
        |ws, request, args| {
            let source = current(ws, request)?;
            if let Some(rows) = args.wheel_rows
                && (source != Source::Pointer
                    || ws.cursor_menu().and_then(|m| m.pending_wheel()) != Some(rows)
                    || !matches!(
                        (&args.to, rows > 0),
                        (Direction::Next, true) | (Direction::Previous, false)
                    ))
            {
                return Err(Failure::unavailable("menu_unavailable"));
            }
            Ok(())
        },
        |ws, ui, _, args| {
            if let Some(rows) = args.wheel_rows {
                ws.scroll_frame(
                    [
                        ScrollInput::Advance,
                        ScrollInput::Wheel(rows),
                        ScrollInput::Advance,
                    ],
                    ui.window,
                    ui.cx,
                );
                return Execution::success(());
            }
            let page = ws
                .vim_menu_area()
                .map_or(1, |area| area.h.saturating_sub(2)) as isize;
            ws.vim_menu
                .as_mut()
                .unwrap()
                .menu
                .move_selection(match args.to {
                    Direction::Next => 1,
                    Direction::Previous => -1,
                    Direction::PageUp => -page,
                    Direction::PageDown => page,
                    Direction::First => isize::MIN,
                    Direction::Last => isize::MAX,
                });
            ws.scroll_frame(
                [
                    ScrollInput::Advance,
                    ScrollInput::Reveal,
                    ScrollInput::Advance,
                ],
                ui.window,
                ui.cx,
            );
            Execution::success(())
        },
    )?;
    registry.register_named::<Selection, ()>(
        "menu.activate",
        definition("activate").parameter(Parameter::new("mnemonic", Type::String).optional()),
        |ws, request, args| {
            current(ws, request)?;
            let active = ws.vim_menu.as_ref().unwrap();
            if let Some(scope) = active.trust_scope {
                if ws
                    .projects
                    .active_project()
                    .is_none_or(|project| project.plugin_scope != scope)
                {
                    return Err(Failure::unavailable("stale_target"));
                }
                ws.check_trust_management(scope, &request.call)?;
            }
            let menu = &active.menu;
            let enabled = match args.mnemonic {
                Some(letter) => menu.has_mnemonic(letter),
                None => menu.selected().is_some_and(|item| item.enabled),
            };
            enabled
                .then_some(())
                .ok_or_else(|| Failure::unavailable("menu_unavailable"))
        },
        |ws, ui, request, args| {
            if let Some(letter) = args.mnemonic {
                ws.vim_menu.as_mut().unwrap().menu.select_mnemonic(letter);
                ws.advance_vim_menu(ScrollInput::Reveal, ui.cx);
            }
            ws.dispatch_vim(request, |ws| {
                ws.activate_vim_menu(request.call.clone(), ui.window, ui.cx);
            })
        },
    )?;
    registry.register_named::<VimLeaf, ()>(
        "vim.menu.execute",
        Definition::new("menu_commands.vim_execute", TargetKind::Focused)
            .permission("menu.control")
            .permission("edit.vim")
            .sources([OriginKind::User])
            .history(History::Conditional("document".into()))
            .risk(Risk::Medium)
            .parameter(Parameter::new("path", Type::List(Box::new(Type::String)))),
        |ws, request, args| {
            let Some((_, parent)) = args.path.split_last() else {
                return Err(Failure::failed("invalid_parameter").field("path"));
            };
            if !ws.keymap.vim_enabled
                || request.target.focus != Some(FocusTarget::Editor)
                || !ws.current_file(&request.target)
                || ws.modal_open()
            {
                return Err(Failure::unavailable("inactive_focus"));
            }
            let editor = &ws.projects.active().editor;
            editor
                .vim()
                .menu_entries(editor.register(), parent)
                .iter()
                .any(|entry| {
                    entry.path == args.path && entry.enabled && !entry.submenu && !entry.separator
                })
                .then_some(())
                .ok_or_else(|| Failure::unavailable("menu_unavailable"))
        },
        |ws, ui, request, args| {
            ws.dispatch_vim(request, |ws| {
                ws.execute_vim_menu_leaf(&args.path, &request.call, ui.window, ui.cx)
            })
        },
    )?;
    for (id, name) in [
        ("menu.open_child", "child"),
        ("menu.back", "back"),
        ("menu.dismiss", "dismiss"),
        ("menu.escape", "escape"),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            definition(name),
            |ws, req, _| current(ws, req).map(drop),
            move |ws, ui, _, _| {
                let menu = &mut ws.vim_menu.as_mut().unwrap().menu;
                match id {
                    "menu.open_child" => {
                        menu.open_submenu();
                    }
                    "menu.back" => {
                        menu.back();
                    }
                    "menu.escape" if menu.back() => {}
                    _ => ws.vim_menu = None,
                }
                ws.sync(ui.window, ui.cx);
                Execution::success(())
            },
        )?;
    }
    Ok(())
}

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    for key in ["Shift+F10", "Menu"] {
        bindings.push(
            Binding::new(Layer::Profile, key, "menu.open")
                .unwrap()
                .focus("editor"),
        );
    }
    for key in ["<Leader> b m", "\\ b m"] {
        bindings.push(
            Binding::new(Layer::Profile, key, "menu.open")
                .unwrap()
                .focus("editor")
                .when(r#"mode == "normal" && !vim.pending"#)
                .unwrap(),
        );
    }
    for (key, id) in [
        ("Enter", "menu.activate"),
        ("Escape", "menu.escape"),
        ("Ctrl+c", "menu.dismiss"),
        ("Backspace", "menu.back"),
        ("Left", "menu.back"),
        ("h", "menu.back"),
        ("Right", "menu.open_child"),
        ("l", "menu.open_child"),
    ] {
        bindings.push(nav_binding(key, id));
    }
    for (key, to) in [
        ("Up", "previous"),
        ("k", "previous"),
        ("Down", "next"),
        ("j", "next"),
        ("PageUp", "page_up"),
        ("PageDown", "page_down"),
        ("Home", "first"),
        ("End", "last"),
    ] {
        bindings.push(nav_binding(key, "menu.move").args(json!({"to":to})));
    }
    for letter in ('a'..='z').chain('0'..='9') {
        let mut keys = vec![letter.to_string(), format!("Alt+{letter}")];
        if letter.is_ascii_alphabetic() {
            keys.extend([
                letter.to_ascii_uppercase().to_string(),
                format!("Alt+Shift+{letter}"),
            ]);
        }
        for key in keys {
            bindings.push(
                Binding::new(Layer::Profile, &key, "menu.activate")
                    .unwrap()
                    .modal("menu")
                    .args(json!({"mnemonic":letter}))
                    .when(&format!("host.menu_{letter}"))
                    .unwrap(),
            );
        }
    }
}

fn nav_binding(key: &str, id: &str) -> Binding {
    let binding = Binding::new(Layer::Profile, key, id).unwrap().modal("menu");
    if matches!(key, "h" | "j" | "k" | "l") {
        binding.when(&format!("!host.menu_{key}")).unwrap()
    } else {
        binding
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn menu_variables(&self, vars: &mut Variables) {
        let Some(menu) = self.vim_menu.as_ref() else {
            return;
        };
        for letter in ('a'..='z').chain('0'..='9') {
            vars.set_host(&format!("menu_{letter}"), menu.menu.has_mnemonic(letter))
                .unwrap();
        }
    }

    pub(in crate::grid::workspace) fn menu_request(
        &mut self,
        args: serde_json::Value,
        source: Source,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        self.execute_command("menu.open", args, Call::user(source), window, cx)
            .into_ready()
            .is_some_and(|r| r.is_ok())
    }
}
