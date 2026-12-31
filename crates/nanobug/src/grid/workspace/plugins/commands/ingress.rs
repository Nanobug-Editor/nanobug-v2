//! Legacy UI and :plugin names enter the same registry. Only native code can attach a menu capture.
use super::*;
use nanobug::{
    commands::{Call, Cancellation, Status, Visibility},
    i18n,
    plugins::{package::command_id, session::Key},
};
use serde_json::json;
use std::sync::Mutex;

/// A menu can be closed before the user finishes supplying arguments. Keep
/// its context only for this invocation, never for the next use of the ID.
#[derive(Default)]
pub(in crate::grid::workspace::plugins) struct MenuArgument {
    request: Option<(Cancellation, String)>,
    value: Arc<Mutex<Option<Value>>>,
}

impl MenuArgument {
    pub(super) fn take(&mut self, invocation: &Invocation) -> Option<Value> {
        self.request.as_ref().filter(|(token, id)| {
            id == &invocation.id && token.same_request(invocation.call.cancellation())
        })?;
        self.request = None;
        self.value.lock().unwrap().take()
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn invoke_plugin_menu(
        &mut self,
        menu: crate::grid::windows::vim_menu::PluginCommand,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        let fresh = menu.registration.as_ref().is_some_and(|registered| {
            registered.key() == &menu.key
                && registered.declaration().id == menu.id
                && registered.is_current(&self.plugins.view)
                && self
                    .plugins
                    .session
                    .as_ref()
                    .is_some_and(|session| registered.is_current(&session.view()))
        });
        if !fresh || self.plugins.active != Some(menu.key.instance.project) {
            return Execution::failure(Failure::unavailable("stale_plugin_command"));
        }
        if !call.interactive() || call.chain().count() != 1 {
            return Execution::failure(Failure::denied("source_denied"));
        }
        if self.command_prompt.is_some() {
            return Execution::failure(Failure::unavailable("modal_busy"));
        }
        let name = command_id(&menu.key.namespace, &menu.id);
        let value = Arc::new(Mutex::new(Some(menu.argument)));
        self.plugins.captured_command = MenuArgument {
            request: Some((call.cancellation().clone(), name.clone())),
            value: value.clone(),
        };
        let task =
            self.execute_command(&name, json!({}), call.with_target(menu.target), window, cx);
        task.on_finish(move |_| {
            value.lock().unwrap().take();
        });
        task
    }

    pub(in crate::grid::workspace) fn plugin_command_by_id(
        &mut self,
        id: &str,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        self.replace_plugin_commands(self.plugins.active);
        let context = self.plugin_command_context();
        let mut matches = self
            .plugins
            .registrations
            .iter()
            .filter_map(|(full, entry)| {
                let command = entry.declaration();
                if full != id
                    && command.id != id
                    && !command
                        .aliases()
                        .any(|alias| alias == id || command_id(&entry.key().namespace, alias) == id)
                {
                    return None;
                }
                // Resolve the visible name first. A denied command must not turn
                // into an unrelated match, or appear to have succeeded in Ex.
                if !context.is_some_and(|context| command.applies(context))
                    || self
                        .command_registry()
                        .definition(full)
                        .is_none_or(|definition| definition.visibility == Visibility::Internal)
                {
                    return None;
                }
                Some(full.clone())
            });
        let (first, second) = (matches.next(), matches.next());
        match (first, second) {
            (Some(name), None) => self.execute_command(&name, json!({}), call, window, cx),
            (_, other) => {
                self.warn_file_change(
                    i18n::format(
                        if other.is_some() {
                            "plugin_feedback.command_multiple"
                        } else {
                            "plugin_feedback.command_missing"
                        },
                        &[("id", &id)],
                    ),
                    window,
                    cx,
                );
                Execution::failure(Failure::unavailable(if other.is_some() {
                    "ambiguous_plugin_command"
                } else {
                    "unknown_plugin_command"
                }))
            }
        }
    }

    pub(in crate::grid::workspace::plugins) fn execute_plugin_action(
        &mut self,
        key: Key,
        id: String,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        self.replace_plugin_commands(self.plugins.active);
        let name = command_id(&key.namespace, &id);
        if self
            .plugins
            .registrations
            .get(&name)
            .is_none_or(|registered| registered.key() != &key)
        {
            return Execution::failure(Failure::unavailable("stale_plugin_command"));
        }
        self.execute_command(&name, json!({}), call, window, cx)
    }

    pub(in crate::grid::workspace) fn track_plugin_action(
        &mut self,
        task: Execution,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = self.plugins.active;
        cx.spawn_in(window, async move |ws, cx| {
            if let Err(reason) = task.wait().await {
                if reason.status == Status::Cancelled
                    || matches!(
                        reason.code.as_str(),
                        "superseded"
                            | "project_restricted"
                            | "unknown_plugin_command"
                            | "ambiguous_plugin_command"
                    )
                {
                    return;
                }
                let message = match reason.code.as_str() {
                    "stale_plugin_command" => "plugin_feedback.command_changed",
                    "mixed_plugin_plans" => "plugin_feedback.separate_plans",
                    "plugin_command_failed" | "plugin_stopped" | "command_timeout" => {
                        "plugin_feedback.command_stopped"
                    }
                    _ => "plugin_feedback.command_unavailable",
                };
                let _ = cx.update(|window, cx| {
                    ws.update(cx, |ws, cx| {
                        if ws.plugins.active == project {
                            ws.warn_file_change(i18n::text(message).into(), window, cx);
                        }
                    })
                });
            }
        })
        .detach();
    }
}
