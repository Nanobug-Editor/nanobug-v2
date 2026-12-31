//! Native window requests, application lifetime and cursor appearance.
use super::{CloseTarget, Workspace, command_bus::HostRegistry};
use crate::grid::render::MessageLevel;
use gpui::{Context, Window};
use nanobug::{
    animation::{cursor::CursorConfig, scroll::ScrollInput},
    commands::{
        Call, CommandResult, Definition, Execution, Failure, History, NoArgs, Origin, OriginKind,
        Parameter, Risk, TargetKind, Type,
    },
    i18n,
    shortcuts::bindings::{Binding, Layer},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Exit {
    force: bool,
    code: Option<i32>,
    command: Option<String>,
}

#[derive(Deserialize)]
struct Appearance {
    option: String,
    value: String,
}

#[derive(Deserialize)]
struct Cycle {
    direction: String,
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<Appearance, ()>(
        "ui.set_appearance",
        Definition::new("shell_commands.appearance", TargetKind::Global)
            .permission("ui.set_appearance")
            .sources([OriginKind::User])
            .risk(Risk::Medium)
            .history(History::Irreversible)
            .parameter(Parameter::new(
                "option",
                Type::choices(["theme", "font", "fontsize", "zoom"]),
            ))
            .parameter(Parameter::new("value", Type::String)),
        |ws, _, _| {
            (!ws.settings_writing && ws.shortcut_modal().is_none())
                .then_some(())
                .ok_or_else(|| Failure::unavailable("settings_busy"))
        },
        |ws, ui, _, args| {
            Execution::ready(ws.change_appearance(&args.option, &args.value, ui.window, ui.cx))
        },
    )?;
    for (id, name, restart) in [
        ("app.quit", "leader.quit_app", false),
        ("app.restart", "shell_commands.restart", true),
    ] {
        let mut def = Definition::new(name, TargetKind::Global)
            .permission(id)
            .sources([OriginKind::User])
            .history(History::Irreversible)
            .risk(Risk::Medium)
            .parameter(
                Parameter::new("force", Type::Bool)
                    .default_value(false)
                    .risk_when(true, Risk::High),
            );
        if restart {
            def = def.parameter(Parameter::new("command", Type::String).optional());
        } else {
            def = def
                .visibility(nanobug::commands::Visibility::Workspace)
                .sources([OriginKind::User, OriginKind::Background])
                .parameter(Parameter::new("code", Type::Integer).optional());
        }
        registry.register_named::<Exit, ()>(
            id,
            def,
            |ws, req, args| {
                if req.call.chain().count() != 1
                    || (args.force || args.code.is_some() || args.command.is_some())
                        && (!req.is_command_line() || !matches!(req.call.origin(), Origin::User(_)))
                {
                    return Err(Failure::denied("exit_requires_user"));
                }
                if !matches!(req.call.origin(), Origin::Background)
                    && (ws.editor_close.is_some()
                        || ws.close_receipt.is_some()
                        || ws.plugin_close_warning_area().is_some()
                        || ws.picker_operation_pending()
                        || ws.settings_writing
                        || ws.plugins.file_busy
                        || !matches!(
                            ws.shortcut_modal(),
                            None | Some("plugins" | "settings" | "recent" | "hover")
                        ))
                {
                    return Err(Failure::unavailable("window_busy"));
                }
                Ok(())
            },
            move |ws, ui, req, args| {
                if matches!(req.call.origin(), Origin::Background) {
                    // Only the native callback returns permission to destroy the window.
                    return if ws.prepare_native_close(ui.window, ui.cx) {
                        Execution::success(())
                    } else {
                        Execution::failure(Failure::cancelled())
                    };
                }
                let target = if restart {
                    ws.restart_ex_command = args.command;
                    CloseTarget::Restart
                } else {
                    args.code
                        .map_or(CloseTarget::Quit, CloseTarget::QuitWithCode)
                };
                if args.force {
                    ws.force_close_for_command(target, req, ui.window, ui.cx)
                } else {
                    ws.close_for_command(target, req, ui.window, ui.cx)
                }
            },
        )?;
    }
    for (id, name, minimize) in [
        ("window.minimize", "shell_commands.minimize", true),
        ("window.zoom", "shell_commands.zoom", false),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            Definition::new(name, TargetKind::Global)
                .sources([OriginKind::User])
                .permission(id)
                .risk(Risk::Low),
            |ws, _, _| {
                (!ws.main_window_removing)
                    .then_some(())
                    .ok_or_else(|| Failure::unavailable("window_closed"))
            },
            move |_, ui, _, _| {
                if minimize {
                    ui.window.minimize_window();
                } else {
                    ui.window.zoom_window();
                }
                Execution::success(())
            },
        )?;
    }
    registry.register_named::<Cycle, ()>(
        "cursor.cycle",
        Definition::new("global_shortcuts.cycle_cursor", TargetKind::Global)
            .preset_name(json!({"direction":"next"}), "cursor.next")
            .preset_name(json!({"direction":"previous"}), "cursor.previous")
            .permission("cursor.cycle")
            .risk(Risk::Low)
            .parameter(
                Parameter::new("direction", Type::choices(["next", "previous"]))
                    .default_value("next"),
            ),
        |ws, _, _| {
            (matches!(
                ws.shortcut_modal(),
                None | Some("hover" | "recent" | "plugins")
            ) && !ws.has_active_composition())
            .then_some(())
            .ok_or_else(|| Failure::unavailable("cursor_unavailable"))
        },
        |ws, ui, _, args| {
            ws.finish_terminal_normal(ui.window, ui.cx);
            ws.cycle_cursor_effect(args.direction == "previous", ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        "cursor.reload",
        Definition::new("global_shortcuts.reload_cursor", TargetKind::Global)
            .permission("cursor.reload")
            .risk(Risk::Low),
        |ws, _, _| {
            (ws.projects.active_project().is_some()
                && ws.shortcut_modal().is_none()
                && !ws.has_active_composition())
            .then_some(())
            .ok_or_else(|| Failure::unavailable("cursor_unavailable"))
        },
        |ws, ui, _, _| {
            ws.finish_terminal_normal(ui.window, ui.cx);
            let project = ws.projects.active_mut();
            let result = match CursorConfig::load(&project.root) {
                Ok(config) => {
                    project.cursor_config = config.clone();
                    ws.cursor
                        .update(ui.cx, |cursor, cx| cursor.configure(config, ui.window, cx));
                    ws.show_notice(
                        MessageLevel::Info,
                        i18n::text("cursor.config_reloaded").into(),
                        ui.window,
                        ui.cx,
                    );
                    Execution::success(())
                }
                Err(error) => {
                    ws.show_notice(
                        MessageLevel::Error,
                        i18n::format("cursor.config_error", &[("error", &error)]),
                        ui.window,
                        ui.cx,
                    );
                    Execution::failure(Failure::failed("cursor_reload_failed"))
                }
            };
            ws.repaint([ScrollInput::Advance; 3], ui.window, ui.cx);
            result
        },
    )
}

pub(super) fn default_bindings(keys: &mut Vec<Binding>) {
    for leader in ["<Leader>", "\\"] {
        keys.push(Binding::new(Layer::Profile,&format!("{leader} q q"),"app.quit").unwrap()
            .when(r#"focus == "start" || focus == "explorer" || (focus == "editor" && !vim.pending && (mode == "normal" || mode == "visual" || mode == "visual_line" || mode == "visual_block"))"#).unwrap());
    }
    for (key, direction) in [("F6", "next"), ("Shift+F6", "previous")] {
        let binding = Binding::new(Layer::Profile, key, "cursor.cycle")
            .unwrap()
            .args(json!({"direction":direction}));
        for modal in ["hover", "recent", "plugins"] {
            keys.push(binding.clone().modal(modal));
        }
        keys.push(binding);
    }
    keys.push(
        Binding::new(Layer::Profile, "F7", "cursor.reload")
            .unwrap()
            .when(r#"focus != "start" && focus != "native""#)
            .unwrap(),
    );
}

impl Workspace {
    fn cycle_cursor_effect(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let effect = self
            .cursor
            .update(cx, |cursor, cx| cursor.cycle(reverse, window, cx));
        let hints = self.command_hints();
        let keys = [
            ("next", "cursor.next_hint"),
            ("previous", "cursor.previous_hint"),
        ]
        .into_iter()
        .filter_map(|(direction, label)| {
            let key = hints.primary_for("cursor.cycle", &json!({"direction":direction}))?;
            Some(i18n::format(label, &[("key", &key)]))
        })
        .collect::<Vec<_>>();
        let mut message = i18n::format("cursor.changed", &[("effect", &effect.label())]);
        if !keys.is_empty() {
            message.push_str(" · ");
            message.push_str(&keys.join(" | "));
        }
        self.show_cursor_notice(message, window, cx);
        self.repaint([ScrollInput::Advance; 3], window, cx);
    }

    pub(super) fn exit_from_ex(
        &mut self,
        id: &str,
        args: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vim_destination(id, args, window, cx);
    }

    pub(super) fn native_close_request(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.execute_command(
            "app.quit",
            json!({}),
            Call::background(["app.quit"]),
            window,
            cx,
        )
        .into_ready()
        .is_some_and(|result| result.is_ok())
    }

    fn prepare_native_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.close_receipt.is_some() {
            return false;
        }
        self.stop_macro(nanobug::commands::Failure::cancelled(), window, cx);
        self.finish_text_input(window, cx);
        // A title-bar menu must yield keyboard input to the save confirmation.
        self.vim_menu = None;
        if self
            .manager_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.busy)
        {
            return false;
        }
        self.cancel_manager_question();
        self.cancel_plugin_removal();
        self.palette = None;
        self.diagnosis = None;
        if let Some(prompt) = self.command_prompt.take() {
            prompt.cancel();
        }
        if self.settings.is_some() {
            if self.settings_writing {
                return false;
            }
            self.execute_command(
                "settings.cancel",
                json!({}),
                Call::background(["settings.edit", "settings.write"]),
                window,
                cx,
            );
            if self.settings.is_some() {
                self.close_after_settings = self.settings_writing;
                return false;
            }
        }
        if self.editor_close.is_some() || self.picker_operation_pending() || self.plugins.file_busy
        {
            return false;
        }
        if self.file_picker.is_some() {
            self.help.close();
            self.finish_file_picker(None, window, cx);
        }
        if self.prepare_plugin_close(CloseTarget::Quit, window, cx) {
            return false;
        }
        if self.begin_close(CloseTarget::Quit) {
            self.sync(window, cx);
            false
        } else if !self.save_closing_project_sessions(CloseTarget::Quit) {
            self.warn_project_session_close(CloseTarget::Quit, window, cx);
            false
        } else {
            self.save_numbered_mark();
            self.save_window_geometry(window, cx);
            self.recovery.finish();
            true
        }
    }
}
