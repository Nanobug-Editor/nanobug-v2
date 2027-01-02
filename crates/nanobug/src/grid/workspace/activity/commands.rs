//! The host owns activity selection and resumption. A guest can only offer its own button.
use super::{Action, ActivityBar, Context, Window, Workspace, shortcuts::letters};
use super::{Focus, SPLIT};
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::shortcuts::global;
use nanobug::{
    commands::{
        Call, CommandResult, Definition, Execution, Failure, History, NoArgs, Origin, OriginKind,
        Parameter, Risk, Source, TargetKind, Type,
    },
    plugins::package::command_id,
    shortcuts::bindings::{Binding, Layer, Variables},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Serialize, Deserialize)]
struct Activate {
    id: String,
}

#[derive(Deserialize)]
struct Scroll {
    rows: isize,
}

#[derive(Deserialize)]
struct Move {
    id: String,
    before: Option<String>,
}

const BUILTINS: [(&str, &str, char, &str); 4] = [
    ("files", global::ACTIVITY_FILES, 'E', "manager.title"),
    (
        "file_history",
        global::ACTIVITY_HISTORY,
        'H',
        "file_history.title",
    ),
    (
        "plugins",
        global::ACTIVITY_PLUGINS,
        'P',
        "leader.open_plugins",
    ),
    (
        "settings",
        global::ACTIVITY_SETTINGS,
        'S',
        "leader.open_settings",
    ),
];

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    for (id, key, letter, _) in BUILTINS {
        for modal in [None, Some("settings"), Some("plugins")] {
            let mut b = Binding::new(Layer::Profile, key, "activity.activate")
                .unwrap()
                .args(json!({"id":id}))
                .when(&format!("host.activity.{letter}"))
                .unwrap();
            b.modal = modal.map(str::to_owned);
            b.text = Some(false);
            keys.push(b);
        }
    }
    for prefix in ["<Leader>", "\\"] {
        keys.push(
            Binding::new(Layer::Profile, &format!("{prefix} e"), "explorer.toggle")
                .unwrap()
                .when("host.window_keys && host.has_explorer")
                .unwrap(),
        );
    }
}

fn unavailable() -> Failure {
    Failure::unavailable("activity_unavailable")
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    let mut activate = Definition::new("commands.activate_activity", TargetKind::Project)
        .parameter(Parameter::new("id", Type::String))
        .permission("activity.activate")
        .sources([OriginKind::User])
        .returns(Type::Json)
        .risk(Risk::Low)
        .history(History::Conditional("layout".into()))
        .navigates();
    for (id, _, _, title) in BUILTINS {
        activate = activate.preset_name(json!({"id":id}), title);
    }
    registry.register_named::<Activate, Value>(
        "activity.activate",
        activate,
        |ws, r, a| {
            if r.call.chain().count() != 1
                || !ws.can_switch_activity()
                || matches!(r.call.origin(), Origin::User(Source::Keyboard))
                    && !ws.activity_keyboard_ready()
            {
                return Err(unavailable());
            }
            if let Action::Command(key, id, _) = ws.activity_target(&a.id, r.target.project)? {
                // Check before leaving a settings form or dismissing another panel.
                ws.command_registry().review(
                    &command_id(&key.namespace, &id),
                    &json!({}),
                    &r.call,
                    ws,
                )?;
            }
            Ok(())
        },
        |ws, ui, r, a| match ws.activity_target(&a.id, r.target.project) {
            Ok(action) => ws.activate_activity(action, r, ui.window, ui.cx),
            Err(e) => Execution::failure(e),
        },
    )?;
    registry.register_named::<Scroll, ()>(
        "activity.scroll",
        Definition::new("commands.scroll_activity", TargetKind::Project)
            .permission("activity.scroll")
            .risk(Risk::Low)
            .repeat(nanobug::commands::Repeat::Allowed)
            .parameter(Parameter::new("rows", Type::Integer)),
        |ws, r, args| {
            if args.rows.unsigned_abs() > 100_000 {
                return Err(Failure::failed("invalid_parameter"));
            }
            if !ws.can_switch_activity()
                || ws.activity_bounds().is_none()
                || ws
                    .projects
                    .active_project()
                    .is_none_or(|p| Some(p.plugin_scope) != r.target.project)
            {
                return Err(unavailable());
            }
            Ok(())
        },
        |ws, ui, _, args| {
            ws.activity_layout(super::ScrollInput::Wheel(args.rows));
            ws.schedule_scroll(ui.window, ui.cx);
            ui.cx.notify();
            Execution::success(())
        },
    )?;
    registry.register_named::<Move, ()>(
        "activity.move",
        Definition::new("project_command.move_activity", TargetKind::Project)
            .permission("activity.move")
            .risk(Risk::Low)
            .history(History::Undoable("layout".into()))
            .parameter(Parameter::new("id", Type::String))
            .parameter(Parameter::new("before", Type::String).optional()),
        |ws, r, a| {
            if !ws.can_switch_activity()
                || ws.activity_bounds().is_none()
                || ws
                    .projects
                    .active_project()
                    .is_none_or(|p| Some(p.plugin_scope) != r.target.project)
            {
                return Err(unavailable());
            }
            let buttons = ws.activity_buttons();
            if !buttons.iter().any(|b| b.action.id() == a.id)
                || a.before
                    .as_ref()
                    .is_some_and(|id| id != SPLIT && !buttons.iter().any(|b| b.action.id() == *id))
            {
                return Err(unavailable());
            }
            Ok(())
        },
        |ws, ui, _, a| {
            let mut buttons = ws.activity_buttons();
            ws.activity.arrange(&mut buttons);
            let initial = ws.activity.order.clone();
            let result = ws.activity.place(a.id, a.before.as_deref());
            ws.layout_history
                .record_activity(initial, &ws.activity.order);
            ui.cx.notify();
            Execution::ready(result)
        },
    )?;
    for (id, title) in [
        ("explorer.focus", "project_command.focus_explorer"),
        ("explorer.toggle", "leader.toggle_manager"),
    ] {
        let def = Definition::new(title, TargetKind::Project)
            .permission(id)
            .risk(Risk::Low)
            .history(if id == "explorer.toggle" {
                History::Undoable("layout".into())
            } else {
                History::Conditional("layout".into())
            })
            .navigates();
        registry.register_named::<NoArgs, ()>(
            id,
            def,
            |ws, r, _| {
                if ws
                    .projects
                    .active_project()
                    .is_none_or(|p| p.manager.is_none() || Some(p.plugin_scope) != r.target.project)
                    || !ws.can_switch_activity()
                    || ws.modal_open()
                {
                    Err(unavailable())
                } else {
                    Ok(())
                }
            },
            |ws, ui, r, _| {
                ws.layout_history.boundary();
                let project = ws.projects.active();
                let hide = r.id == "explorer.toggle" && project.hidden_pane != Some(Focus::Manager);
                let before = if hide {
                    Some(project.layout_before())
                } else {
                    project.layout_before_focus()
                };
                ws.dismiss_activity_surface();
                if hide {
                    ws.hide_pane(Focus::Manager, ui.window, ui.cx);
                } else {
                    ws.select_pane(Focus::Manager);
                }
                ws.hovered_controls = None;
                if let Some(before) = before {
                    ws.record_layout(before, None);
                }
                ws.sync(ui.window, ui.cx);
                Execution::success(())
            },
        )?;
    }
    Ok(())
}

pub(super) struct Shortcut {
    letter: char,
    flag: String,
    command: String,
    binding: Binding,
}

impl ActivityBar {
    pub(in crate::grid::workspace) fn plugin_bindings(&self) -> impl Iterator<Item = Binding> + '_ {
        self.plugin_keys.iter().flat_map(|key| {
            [None, Some("plugins"), Some("settings")]
                .into_iter()
                .map(|modal| Binding {
                    modal: modal.map(str::to_owned),
                    ..key.binding.clone()
                })
        })
    }
}

impl Workspace {
    fn activity_target(&self, id: &str, project: Option<u64>) -> CommandResult<Action> {
        if self.activity_bounds().is_none()
            || self
                .projects
                .active_project()
                .is_none_or(|p| Some(p.plugin_scope) != project)
        {
            return Err(unavailable());
        }
        self.activity_buttons().into_iter().find(|button|button.enabled && button.action.id()==id
            && !matches!(&button.action,Action::Command(key,_,_) if Some(key.instance.project)!=project))
            .map(|button|button.action).ok_or_else(unavailable)
    }

    pub(super) fn click_activity(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_user_command(
            "activity.activate",
            json!({"id":action.id()}),
            Call::user(Source::Pointer),
            window,
            cx,
        );
    }

    pub(in crate::grid::workspace) fn update_activity_bindings(&mut self) {
        let mut buttons = Vec::new();
        self.append_plugin_activities(&mut buttons);
        self.activity.plugin_keys = letters(&buttons)
            .into_iter()
            .zip(buttons)
            .filter_map(|(letter, button)| {
                let letter = letter?;
                let Action::Command(key, local, _) = &button.action else {
                    return None;
                };
                let id = command_id(&key.namespace, local);
                self.command_registry().definition(&id)?;
                let flag = format!("activity.{letter}");
                let mut binding =
                    Binding::new(Layer::Plugin, &format!("Alt+{letter}"), "activity.activate")
                        .ok()?
                        .when(&format!("host.{flag}"))
                        .ok()?;
                binding.args = json!({"id":button.action.id()});
                binding.origin = Some(format!("activity/{id}"));
                binding.text = Some(false);
                binding.project = Some(key.instance.project);
                Some(Shortcut {
                    letter,
                    flag,
                    command: id,
                    binding,
                })
            })
            .collect();
    }

    pub(in crate::grid::workspace) fn activity_variables(&self, vars: &mut Variables) {
        if !self.projects.manager_available() {
            return;
        }
        vars.set_host("has_explorer", true).unwrap();
        let active = self.activity_keyboard_ready() && self.activity_width() > 0.;
        if active {
            for (id, _, letter, _) in BUILTINS {
                if (id != "plugins" || self.plugins.session.is_some())
                    && self.free_activity_letter(letter)
                {
                    vars.set_host(&format!("activity.{letter}"), true).unwrap();
                }
            }
        }
        for key in &self.activity.plugin_keys {
            let enabled = active
                && self.activity_command_applies(&key.command)
                && self.free_activity_letter(key.letter);
            vars.set_host(&key.flag, enabled)
                .expect("host activity variable");
        }
    }
}
