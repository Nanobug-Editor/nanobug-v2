//! Bindings and command routing for shortcut help. The popup owns selection and filtering.
use super::{Workspace, command_bus::HostRegistry, input_fields, layout::ShellWindow};
use crate::grid::windows::help::{HELP_KEYS, HelpAction, HelpCommand, Move, Scope};
use gpui::{Context, Window};
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{
        Call, CommandResult, Definition, Execution, Failure, NoArgs, Origin, OriginKind, Parameter,
        Repeat, Risk, Source, TargetKind, Type, Ui,
    },
    i18n,
    shortcuts::bindings::{Binding, Layer},
};
use serde::Deserialize;
use serde_json::{Value, json};

fn assignment(action: HelpAction) -> (&'static str, Value) {
    use HelpAction::*;
    match action {
        Close => ("shortcuts.close", json!({})),
        Filter => ("shortcuts.filter", json!({})),
        Apply => ("shortcuts.apply_filter", json!({})),
        Cancel => ("shortcuts.cancel_filter", json!({})),
        Backspace => ("shortcuts.backspace", json!({})),
        Paste => ("shortcuts.paste", json!({})),
        Count(n) => ("shortcuts.count", json!({"digit":n})),
        Move(to) => ("shortcuts.move", json!({"to":to})),
        Adjacent(next) => (
            "shortcuts.select_scope",
            json!({"scope":if next{"next"}else{"previous"}}),
        ),
        Scope(scope) => ("shortcuts.select_scope", json!({"scope":scope})),
        Repeat(backward) => ("shortcuts.repeat_search", json!({"backward":backward})),
    }
}

pub(super) fn default_bindings(keys: &mut Vec<Binding>) {
    super::keyboard::leader_bindings(keys, "?", "shortcuts.open", false);
    for &(key, action) in HELP_KEYS {
        let (id, args) = assignment(action);
        let mut binding = Binding::new(Layer::Profile, key, id)
            .unwrap()
            .modal("help")
            .args(args);
        binding.text = action.text();
        keys.push(binding);
    }
}

fn available(ws: &Workspace, action: Option<HelpAction>) -> CommandResult<()> {
    if ws.shortcut_modal() != Some("help")
        || action
            .and_then(HelpAction::text)
            .is_some_and(|text| ws.help.is_filtering() != text)
        || matches!(action, Some(HelpAction::Scope(Scope::Vim)))
            && !ws.help.list.as_ref().is_some_and(|list| list.has_vim())
        || matches!(action,Some(HelpAction::Count(n)) if n>9)
    {
        return Err(Failure::unavailable("help_unavailable"));
    }
    Ok(())
}

fn definition(name: &str) -> Definition {
    Definition::new(format!("help_commands.{name}"), TargetKind::Global)
        .permission("shortcuts.control")
        .sources([OriginKind::User])
        .risk(Risk::Low)
}

fn control<A: serde::de::DeserializeOwned + 'static>(
    registry: &mut HostRegistry,
    id: &str,
    definition: Definition,
    action: fn(&A) -> HelpAction,
) -> CommandResult<()> {
    registry.register_named::<A, ()>(
        id,
        definition,
        move |ws, _, args| available(ws, Some(action(args))),
        move |ws, ui, _, args| ws.help_action(action(&args), ui),
    )
}

#[derive(Deserialize)]
struct Count {
    digit: u8,
}
#[derive(Deserialize)]
struct Movement {
    to: Move,
}
#[derive(Deserialize)]
struct Search {
    backward: bool,
}
#[derive(Deserialize)]
struct Tab {
    scope: String,
}
#[derive(Deserialize)]
struct Select {
    row: usize,
    top: Option<usize>,
}
#[derive(Deserialize)]
struct Scroll {
    rows: isize,
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<NoArgs, ()>(
        "shortcuts.open",
        Definition::new("leader.open_help", TargetKind::Global)
            .risk(Risk::Low)
            .permission("shortcuts.open"),
        |ws, _, _| {
            if matches!(ws.shortcut_modal(), Some("picker")) && ws.file_picker_help_available()
                || ws.shortcut_modal().is_none() && ws.projects.active_project().is_some()
            {
                Ok(())
            } else {
                Err(Failure::unavailable("help_unavailable"))
            }
        },
        |ws, ui, _, _| {
            if ws.file_picker.is_some() {
                ws.open_file_picker_help(ui.window, ui.cx);
            } else {
                ws.open_shortcut_help(ws.projects.active().focus, ui.window, ui.cx);
            }
            Execution::success(())
        },
    )?;
    for (action, name) in [
        (HelpAction::Close, "close"),
        (HelpAction::Filter, "filter"),
        (HelpAction::Cancel, "cancel"),
        (HelpAction::Apply, "apply"),
        (HelpAction::Backspace, "backspace"),
        (HelpAction::Paste, "paste"),
    ] {
        let mut spec = definition(name);
        if action == HelpAction::Backspace {
            spec = spec.repeat(Repeat::Allowed);
        }
        if action == HelpAction::Paste {
            spec = spec.permission("clipboard.read").risk(Risk::Medium);
        }
        registry.register_named::<NoArgs, ()>(
            assignment(action).0,
            spec,
            move |ws, req, _| {
                available(ws, (action != HelpAction::Close).then_some(action))?;
                if matches!(action, HelpAction::Paste | HelpAction::Backspace) {
                    input_fields::permit(ws, req, ws.help.is_filtering())?;
                }
                Ok(())
            },
            move |ws, ui, _, _| ws.help_action(action, ui),
        )?;
    }
    control::<Count>(
        registry,
        "shortcuts.count",
        definition("count").parameter(Parameter::new("digit", Type::Unsigned)),
        |n| HelpAction::Count(n.digit),
    )?;
    control::<Movement>(
        registry,
        "shortcuts.move",
        definition("move").repeat(Repeat::Allowed).parameter(
            Parameter::new(
                "to",
                Type::choices(["next", "previous", "page_down", "page_up", "first", "last"]),
            )
            .default_value("next"),
        ),
        |m| HelpAction::Move(m.to),
    )?;
    control::<Search>(
        registry,
        "shortcuts.repeat_search",
        definition("repeat")
            .repeat(Repeat::Allowed)
            .parameter(Parameter::new("backward", Type::Bool).default_value(false)),
        |s| HelpAction::Repeat(s.backward),
    )?;
    control::<Tab>(
        registry,
        "shortcuts.select_scope",
        definition("scope").parameter(
            Parameter::new(
                "scope",
                Type::choices(["previous", "next", "vim", "window", "global"]),
            )
            .default_value("next"),
        ),
        |tab| match tab.scope.as_str() {
            "vim" => HelpAction::Scope(Scope::Vim),
            "window" => HelpAction::Scope(Scope::Window),
            "global" => HelpAction::Scope(Scope::Global),
            other => HelpAction::Adjacent(other == "next"),
        },
    )?;
    registry.register_named::<Select, ()>(
        "shortcuts.select",
        definition("select")
            .parameter(Parameter::new("row", Type::Unsigned))
            .parameter(Parameter::new("top", Type::Unsigned).optional()),
        |ws, _, args| {
            available(ws, None)?;
            (ws.help.composition.is_empty() && args.row < ws.help.list.as_ref().unwrap().len())
                .then_some(())
                .ok_or_else(|| Failure::unavailable("help_unavailable"))
        },
        |ws, ui, request, args| {
            let top = args
                .top
                .filter(|_| matches!(request.call.origin(), Origin::User(Source::Pointer)));
            let input = ws.help.select(
                args.row,
                top,
                ws.help.body(ws.help_layout()).h,
                ws.scroll_epoch.elapsed().as_secs_f64(),
            );
            ws.repaint_help(input, ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<Scroll, ()>(
        "shortcuts.scroll",
        definition("scroll")
            .repeat(Repeat::Allowed)
            .parameter(Parameter::new("rows", Type::Integer)),
        |ws, _, _| available(ws, None),
        |ws, ui, _, args| {
            ws.repaint_help(ScrollInput::Wheel(args.rows), ui.window, ui.cx);
            Execution::success(())
        },
    )
}

impl Workspace {
    fn help_action(&mut self, action: HelpAction, ui: Ui<'_, '_, Self>) -> Execution<()> {
        self.cursor
            .update(ui.cx, |cursor, cx| cursor.activity(ui.window, cx));
        let height = self.help.body(self.help_layout()).h;
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let result = if action == HelpAction::Close {
            HelpCommand::Close
        } else {
            self.help.operate(action, height, now)
        };
        match result {
            HelpCommand::Close => {
                self.close_grid_window(ShellWindow::ShortcutHelp, ui.window, ui.cx);
                self.repaint([ScrollInput::Advance; 3], ui.window, ui.cx);
            }
            HelpCommand::Update(input) => self.repaint_help(input, ui.window, ui.cx),
            HelpCommand::FinishFilter { cancel } => {
                self.finish_help_filter(cancel, ui.window, ui.cx)
            }
            HelpCommand::Paste => {
                if let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.help.composition.clear();
                    self.commit_pasted_text(&text, ui.window, ui.cx);
                }
            }
            HelpCommand::Ignore => {}
        }
        Execution::success(())
    }

    pub(super) fn help_click(
        &mut self,
        id: &str,
        args: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_user_command(id, args, Call::user(Source::Pointer), window, cx);
    }

    pub(super) fn select_help_scope(
        &mut self,
        scope: Scope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, args) = assignment(HelpAction::Scope(scope));
        self.help_click(id, args, window, cx);
    }

    /// Precompute captions on open and when the bindings change, not on scroll frames.
    pub(super) fn help_labels(&mut self) {
        let mut context = self.shortcut_context();
        context.focus = "help";
        context.modal = Some("help");
        context.text = false;
        context.mode = "browse";
        let browse = self.command_hints_for(&context);
        context.mode = "input";
        context.text = true;
        let edit = self.command_hints_for(&context);
        let key = |action| {
            let (id, args) = assignment(action);
            let hints = if action.text() == Some(true) {
                &edit
            } else {
                &browse
            };
            hints
                .primary_for(id, &args)
                .unwrap_or_else(|| i18n::text("palette.unbound").into())
        };
        let close = key(HelpAction::Close);
        let filter = key(HelpAction::Filter);
        let clear = key(HelpAction::Cancel);
        let movement = format!(
            "{}/{}",
            key(HelpAction::Move(Move::Next)),
            key(HelpAction::Move(Move::Previous))
        );
        let tabs = format!(
            "{}/{}",
            key(HelpAction::Adjacent(false)),
            key(HelpAction::Adjacent(true))
        );
        let captions: &[(&str, &dyn std::fmt::Display)] = &[
            ("close", &close),
            ("filter", &filter),
            ("clear", &clear),
            ("move", &movement),
            ("tabs", &tabs),
        ];
        let apply = edit.primary("shortcuts.apply_filter");
        let cancel = edit.primary("shortcuts.cancel_filter");
        let backspace = key(HelpAction::Backspace);
        let unbound = i18n::text("palette.unbound");
        let input = i18n::format(
            "help.filter_hint",
            &[
                ("apply", &apply.as_deref().unwrap_or(unbound)),
                ("cancel", &cancel.as_deref().unwrap_or(unbound)),
                ("delete", &backspace),
            ],
        );
        self.help.hints = [
            i18n::format("help.hint", captions),
            i18n::format("help.short_hint", captions),
            input,
        ];
        self.help.buttons = [apply, cancel];
    }
}
