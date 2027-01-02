//! Typed settings operations. Raw input never doubles as an editing command.
mod bindings;
pub(in crate::grid::workspace) use bindings::default_bindings;
pub(super) use bindings::legend;

use crate::grid::{
    windows::settings::{Action, Button, Intent, LineEdit, Movement, Region, Settings},
    workspace::{Workspace, command_bus::HostRegistry, input_fields, keymap::Hints},
};
use gpui::{ClipboardItem, Context, Window};
use nanobug::commands::{
    Call, CommandResult, Definition, Execution, Failure, History, Invocation, NoArgs, Origin,
    OriginKind, Parameter, Repeat, Risk, Source, TargetKind, Type, Ui, Visibility,
};
use serde::Deserialize;
use serde_json::{Value, json};

const CONTROLS: &[(Intent, &str)] = &[
    (Intent::SwapPane, "settings.switch_pane"),
    (Intent::Expand, "settings.expand"),
    (Intent::Collapse, "settings.collapse"),
    (Intent::Activate, "settings.edit"),
    (Intent::Finish, "settings.finish_edit"),
    (Intent::Discard, "settings.discard_edit"),
    (Intent::Button(Button::Cancel), "settings.cancel"),
    (Intent::Button(Button::Apply), "settings.apply"),
    (Intent::Button(Button::Confirm), "settings.confirm"),
    (Intent::Button(Button::Reset), "settings.reset"),
    (Intent::Button(Button::Restore), "settings.restore"),
    (Intent::Host(Action::Shortcuts), "settings.shortcuts"),
    (
        Intent::Host(Action::AcceptCleanup),
        "settings.accept_cleanup",
    ),
    (
        Intent::Host(Action::DismissCleanup),
        "settings.dismiss_cleanup",
    ),
    (Intent::Copy, "settings.copy"),
    (Intent::Paste, "settings.paste"),
    (Intent::Cut, "settings.cut"),
];

fn executable_id(action: Action) -> &'static str {
    if action == Action::BrowseExecutable {
        "settings.browse_executable"
    } else {
        "settings.detect_executable"
    }
}

fn route(intent: Intent) -> (&'static str, Value) {
    match intent {
        Intent::Move(to) => ("settings.move", json!({"to":to})),
        Intent::Line(action, extend) => ("settings.code", json!({"action":action,"extend":extend})),
        Intent::Text(action, extend) => ("settings.text", json!({"action":action,"extend":extend})),
        Intent::Node(index) => ("settings.select_node", json!({"index":index})),
        Intent::Field(index, edit) => ("settings.select_field", json!({"index":index,"edit":edit})),
        Intent::Caret(index, line, x) => {
            let mut args = json!({"index":index,"column":x});
            if let Some(line) = line {
                args["line"] = json!(line);
            }
            ("settings.place_caret", args)
        }
        Intent::Choose(index) => (
            "settings.choose",
            index.map_or_else(|| json!({}), |index| json!({"index":index})),
        ),
        Intent::Executable(index, action) => (executable_id(action), json!({"index":index})),
        Intent::Host(action @ (Action::BrowseExecutable | Action::DetectExecutable)) => {
            (executable_id(action), json!({}))
        }
        Intent::Scroll(region, rows) => ("settings.scroll", json!({"region":region,"rows":rows})),
        _ => (
            CONTROLS
                .iter()
                .find(|(entry, _)| *entry == intent)
                .expect("registered setting control")
                .1,
            json!({}),
        ),
    }
}

fn definition(id: &str) -> Definition {
    Definition::new(
        id.replacen("settings.", "setting_commands.", 1),
        TargetKind::Global,
    )
    .sources([OriginKind::User])
    .permission("settings.edit")
    .risk(Risk::Low)
}

fn permit(ws: &Workspace, req: &Invocation, intent: Intent) -> CommandResult<()> {
    if matches!(intent, Intent::Copy | Intent::Cut | Intent::Paste) {
        input_fields::permit(ws, req, ws.shortcut_modal() == Some("settings"))?;
    }
    if matches!(
        intent,
        Intent::Host(Action::AcceptCleanup | Action::DismissCleanup)
    ) && !(req.call.chain().count() == 1
        && matches!(
            req.call.origin(),
            Origin::User(Source::Pointer | Source::Keyboard)
        ))
    {
        return Err(Failure::denied("settings_confirmation_required"));
    }
    if matches!(req.call.origin(), Origin::Background)
        && intent == Intent::Button(Button::Confirm)
        && ws.settings.as_ref().is_some_and(Settings::has_draft)
    {
        return Err(Failure::denied("settings_confirmation_required"));
    }
    if ws.shortcut_modal() != Some("settings")
        || ws.settings_writing
        || !ws
            .settings
            .as_ref()
            .is_some_and(|s| s.available(intent, ws.settings_area()))
    {
        return Err(Failure::unavailable("settings_control_unavailable"));
    }
    Ok(())
}

fn control<A: serde::de::DeserializeOwned + 'static>(
    registry: &mut HostRegistry,
    id: &str,
    def: Definition,
    action: impl Fn(&A) -> Intent + Copy + Send + Sync + 'static,
) -> CommandResult<()> {
    registry.register_named::<A, ()>(
        id,
        def,
        move |ws, req, args| permit(ws, req, action(args)),
        move |ws, ui, req, args| ws.dispatch_setting(action(&args), req, ui),
    )
}

#[derive(Deserialize)]
struct Open {
    page: Option<String>,
}
#[derive(Deserialize)]
struct Move {
    to: Movement,
}
#[derive(Deserialize)]
struct Code {
    action: LineEdit,
    extend: bool,
}
#[derive(Deserialize)]
struct Index {
    index: Option<usize>,
}
#[derive(Deserialize)]
struct Node {
    index: usize,
}
#[derive(Deserialize)]
struct Field {
    index: usize,
    edit: bool,
}
#[derive(Deserialize)]
struct Caret {
    index: usize,
    line: Option<usize>,
    column: f32,
}
#[derive(Deserialize)]
struct Scroll {
    region: Region,
    rows: f32,
}

#[derive(Deserialize)]
struct Divider {
    width: usize,
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<Divider, ()>(
        "settings.set_divider",
        definition("settings.set_divider").parameter(Parameter::new("width", Type::Unsigned)),
        |ws, _, args| {
            if args.width > 100_000 {
                return Err(Failure::failed("invalid_parameter").field("width"));
            }
            (ws.shortcut_modal() == Some("settings")
                && !ws.settings_writing
                && ws.settings_divider().is_some()
                && ws
                    .settings
                    .as_ref()
                    .is_some_and(|s| !s.confirming_cleanup()))
            .then_some(())
            .ok_or_else(|| Failure::unavailable("inactive_divider"))
        },
        |ws, ui, _, args| {
            let area = ws.settings_area();
            ws.settings
                .as_mut()
                .unwrap()
                .move_divider(area, area.x + args.width);
            ws.repaint_settings(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<Open, ()>(
        "settings.open",
        Definition::new("leader.open_settings", TargetKind::Global)
            .permission("settings.open")
            .risk(Risk::Low)
            .navigates()
            .parameter(Parameter::new("page", Type::String).optional()),
        |ws, _, _| {
            ((matches!(ws.shortcut_modal(), None | Some("settings")) || ws.idle_picker_browsing())
                && !ws.settings_writing
                && !ws.picker_operation_pending())
            .then_some(())
            .ok_or_else(|| Failure::unavailable("settings_unavailable"))
        },
        |ws, ui, _, args| {
            Execution::ready(ws.open_settings_page(args.page.as_deref(), ui.window, ui.cx))
        },
    )?;
    for &(intent, id) in CONTROLS {
        let mut def = definition(id);
        match intent {
            Intent::Button(Button::Apply | Button::Confirm | Button::Cancel)
            | Intent::Host(Action::AcceptCleanup) => {
                def = def
                    .permission("settings.write")
                    .risk(Risk::Medium)
                    .history(History::Irreversible);
                if matches!(intent, Intent::Button(Button::Cancel | Button::Confirm)) {
                    def = def
                        .visibility(Visibility::Workspace)
                        .sources([OriginKind::User, OriginKind::Background]);
                }
            }
            Intent::Expand | Intent::Collapse => def = def.repeat(Repeat::Allowed),
            Intent::Copy | Intent::Cut => {
                def = def.permission("clipboard.write").risk(Risk::Medium)
            }
            Intent::Paste => def = def.permission("clipboard.read").risk(Risk::Medium),
            _ => {}
        }
        control::<NoArgs>(registry, id, def, move |_| intent)?;
    }
    let index = || Parameter::new("index", Type::Unsigned);
    for action in [Action::BrowseExecutable, Action::DetectExecutable] {
        let id = executable_id(action);
        control::<Index>(
            registry,
            id,
            definition(id)
                .parameter(index().optional())
                .permission("settings.executable")
                .risk(Risk::Medium),
            move |args| {
                args.index.map_or(Intent::Host(action), |index| {
                    Intent::Executable(index, action)
                })
            },
        )?;
    }
    control::<Move>(
        registry,
        "settings.move",
        definition("settings.move")
            .repeat(Repeat::Allowed)
            .parameter(Parameter::new(
                "to",
                Type::choices(["next", "previous", "first", "last", "page_up", "page_down"]),
            )),
        |args| Intent::Move(args.to),
    )?;
    control::<Code>(
        registry,
        "settings.code",
        definition("settings.code")
            .repeat(Repeat::Allowed)
            .parameter(Parameter::new(
                "action",
                Type::choices([
                    "newline",
                    "indent",
                    "next",
                    "previous",
                    "page_up",
                    "page_down",
                ]),
            ))
            .parameter(Parameter::new("extend", Type::Bool).default_value(false)),
        |args| Intent::Line(args.action, args.extend),
    )?;
    control::<input_fields::FieldArgs>(
        registry,
        "settings.text",
        input_fields::schema(definition("settings.text")),
        |args| Intent::Text(args.action, args.extend),
    )?;
    control::<Index>(
        registry,
        "settings.choose",
        definition("settings.choose").parameter(index().optional()),
        |args| Intent::Choose(args.index),
    )?;
    control::<Node>(
        registry,
        "settings.select_node",
        definition("settings.select_node").parameter(index()),
        |args| Intent::Node(args.index),
    )?;
    control::<Field>(
        registry,
        "settings.select_field",
        definition("settings.select_field")
            .parameter(index())
            .parameter(Parameter::new("edit", Type::Bool).default_value(false)),
        |args| Intent::Field(args.index, args.edit),
    )?;
    control::<Caret>(
        registry,
        "settings.place_caret",
        definition("settings.place_caret")
            .parameter(index())
            .parameter(Parameter::new("line", Type::Unsigned).optional())
            .parameter(Parameter::new("column", Type::Number)),
        |args| Intent::Caret(args.index, args.line, args.column),
    )?;
    control::<Scroll>(
        registry,
        "settings.scroll",
        definition("settings.scroll")
            .repeat(Repeat::Allowed)
            .parameter(Parameter::new(
                "region",
                Type::choices(["tree", "form", "code", "selector"]),
            ))
            .parameter(Parameter::new("rows", Type::Number)),
        |args| Intent::Scroll(args.region, args.rows),
    )
}

impl Workspace {
    pub(super) fn setting_pointer(
        &mut self,
        intent: Intent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, args) = route(intent);
        self.run_user_command(id, args, Call::user(Source::Pointer), window, cx);
    }

    fn dispatch_setting(
        &mut self,
        intent: Intent,
        req: &Invocation,
        ui: Ui<'_, '_, Self>,
    ) -> Execution<()> {
        let area = self.settings_area();
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        self.cursor
            .update(ui.cx, |cursor, cx| cursor.activity(ui.window, cx));
        let form = self.settings.as_mut().unwrap();
        let previous = self
            .keymap
            .resolver
            .prefix()
            .map(|_| form.shortcut_target());
        let action = match intent {
            Intent::Paste => {
                if let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) {
                    form.insert_text(&text);
                }
                None
            }
            Intent::Copy | Intent::Cut => {
                if let Some(text) = form.selected_text() {
                    ui.cx
                        .write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                    if intent == Intent::Cut {
                        form.cut_selection();
                    }
                }
                None
            }
            _ => form.operate(intent, area, &self.spacing, now),
        };
        let failed = matches!(
            intent,
            Intent::Finish
                | Intent::Button(Button::Apply | Button::Confirm)
                | Intent::Executable(..)
        ) && form.invalid_input();
        if previous.is_some_and(|target| target != form.shortcut_target()) {
            self.cancel_registered_prefix(ui.cx);
        }
        if action == Some(Action::Shortcuts) {
            if !self.leave_settings(ui.window, ui.cx) {
                return Execution::failure(Failure::unavailable("settings_busy"));
            }
            return self.invoke_command(
                super::super::palette::SETTINGS,
                Default::default(),
                req.call.clone(),
                ui.window,
                ui.cx,
            );
        }
        if let Some(action) = action {
            let (execution, done) = req.pending();
            self.settings_requests.push(done);
            self.settings_action(action, ui.window, ui.cx);
            return execution;
        }
        self.repaint_settings(ui.window, ui.cx);
        if failed {
            Execution::failure(Failure::failed("settings_invalid"))
        } else {
            Execution::success(())
        }
    }

    pub(super) fn finish_settings_request(&mut self, result: CommandResult<()>) {
        for done in self.settings_requests.drain(..) {
            done.finish(result.clone());
        }
    }
}
