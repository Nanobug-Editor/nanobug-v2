//! Project-local command registrations and asynchronous guest invocation.
mod ingress;
use super::Workspace;
use gpui::Context;
pub(super) use ingress::MenuArgument;
use nanobug::{
    commands::{CommandResult, Execution, Failure, Invocation, Ui},
    plugins::session::{RegisteredCommand, View},
};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

impl Workspace {
    pub(in crate::grid::workspace) fn plugin_command_observer(
        &self,
        id: &str,
        call: &nanobug::commands::Call,
    ) -> Option<nanobug::plugins::session::CommandObserver> {
        use nanobug::commands::Host;
        let session = self.plugins.session.as_ref()?;
        let view = &self.plugins.view;
        if view.command_instances.is_empty() {
            return None;
        }
        let project = call.target().project.or(self.plugins.active)?;
        let definition = self.command_registry().definition(id)?;
        session.command_observer(view, project, definition, call, || {
            self.resolve(definition.target, call.target()).ok()?.opening
        })
    }

    pub(super) fn refresh_plugin_commands(&mut self, previous: &View, cx: &mut Context<Self>) {
        if self.plugins.view.commands_changed(previous)
            && self.replace_plugin_commands(self.plugins.active)
        {
            self.refresh_palette_commands(cx);
            self.refresh_open_help(cx);
        }
    }

    pub(super) fn replace_plugin_commands(&mut self, scope: Option<u64>) -> bool {
        self.plugins.bindings_dirty = true;
        if let Some(previous) = self.plugins.active {
            self.keymap.variables.remove_project(previous);
        }
        if let Some(project) = scope {
            for (key, name, value) in self.plugins.view.command_context(project) {
                let owner = format!("{}.{}", key.namespace, key.instance.module);
                self.keymap
                    .variables
                    .set_plugin(project, &owner, name, value)
                    .expect("verified package, module and context name");
            }
        }
        let mut next: BTreeMap<_, _> = scope
            .into_iter()
            .flat_map(|project| self.plugins.view.registered_commands(project))
            .map(|registration| (registration.id(), registration))
            .collect();
        if next == self.plugins.registrations {
            return false;
        }
        let registry = Arc::make_mut(&mut self.command_registry);
        let old = &self.plugins.registrations;
        let mut changed = std::collections::BTreeSet::new();
        let mut track = |id: &str, command: &RegisteredCommand| {
            changed.insert(id.to_owned());
            changed.extend(command.declaration().aliases().map(|alias| {
                nanobug::plugins::package::command_id(&command.key().namespace, alias)
            }));
        };
        for (id, registration) in old {
            if next.get(id) != Some(registration) {
                track(id, registration);
                registry.unregister(id);
            }
        }
        next.retain(|id, entry| {
            if old.get(id) == Some(entry) {
                return true;
            }
            track(id, entry);
            let check = entry.clone();
            let run = entry.clone();
            registry
                .register_named::<Value, Value>(
                    id,
                    entry.definition(),
                    move |ws, invocation, _| ws.plugin_command_available(&check, invocation),
                    move |ws, ui, invocation, args| {
                        ws.invoke_registered_plugin(&run, ui, invocation, args)
                    },
                )
                .is_ok()
        });
        self.plugins.registrations = next;
        self.refresh_plugin_sequences(&changed);
        true
    }

    pub(in crate::grid::workspace) fn sync_plugin_bindings(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let markdown = self
            .projects
            .active_project()
            .is_some_and(|p| p.editor.markdown_view_mode().is_some());
        if markdown != self.plugins.markdown_context {
            self.plugins.markdown_context = markdown;
            self.keymap
                .variables
                .set_host("markdown", markdown)
                .expect("host key");
        }
        if std::mem::take(&mut self.plugins.bindings_dirty) {
            self.update_plugin_bindings();
            self.update_activity_bindings();
            self.publish_keymap(window, cx);
        }
        // An attached panel owns input immediately, even before the first render pass.
        self.sync_panel_controls();
        self.picker_sync_bindings(false);
    }

    fn plugin_command_available(
        &self,
        command: &RegisteredCommand,
        invocation: &Invocation,
    ) -> CommandResult<()> {
        let scope = command.key().instance.project;
        command.authorize(&invocation.call)?;
        if !command.is_current(&self.plugins.view) {
            return Err(Failure::unavailable("stale_plugin_command"));
        }
        if !self.projects.active_project().is_some_and(|project| {
            scope == project.plugin_scope
                && invocation.target.project == Some(scope)
                && invocation.target.pane == Some(project.active_editor_id())
                && invocation.target.opening == Some(project.editor.vim().doc.opening)
        }) {
            return Err(Failure::unavailable("inactive_target"));
        }
        if let Some(preview) = command.declaration().preview.as_ref() {
            return self.check_preview_command(command, preview, invocation);
        }
        if !self
            .plugin_command_context()
            .is_some_and(|context| command.declaration().applies(context))
        {
            return Err(Failure::unavailable("plugin_context"));
        }
        Ok(())
    }

    fn invoke_registered_plugin(
        &mut self,
        command: &RegisteredCommand,
        ui: Ui<'_, '_, Self>,
        invocation: &Invocation,
        args: Value,
    ) -> Execution {
        if command.declaration().preview.is_some() {
            return self.invoke_preview_command(command, ui);
        }
        let context = self
            .plugins
            .captured_command
            .take(invocation)
            .unwrap_or_else(|| self.plugin_command_argument(command.key()));
        let (execution, finish) = invocation.pending();
        let pending = PendingCommand {
            command: command.clone(),
            args,
            context,
            invocation: invocation.clone(),
            finish,
        };
        if let Some(pending) = self.defer_plugin_command_for_trust(pending, ui.window, ui.cx) {
            self.dispatch_plugin_command(pending, ui.window, ui.cx);
        }
        execution
    }

    pub(super) fn dispatch_plugin_command(
        &mut self,
        pending: PendingCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PendingCommand {
            command,
            invocation,
            args,
            context,
            mut finish,
        } = pending;
        if let Err(failure) = invocation
            .revalidate(self)
            .and_then(|()| self.plugin_command_available(&command, &invocation))
        {
            finish.finish(Err(failure));
            return;
        }
        self.sync_plugin_projects();
        let user = invocation.call.interactive();
        let key = command.key().clone();
        let (reply, receive) = async_channel::bounded(1);
        if !self
            .plugins
            .send(command.invoke(finish.delegate_document(), args, context, reply))
        {
            finish.finish(Err(Failure::unavailable("plugin_busy")));
            return;
        }
        let request = user.then(|| {
            self.plugins.pending_native_open =
                Some((key.clone(), super::native_panel::Opening::AwaitingReply));
            self.plugins.request_id += 1;
            self.plugins.request_id
        });
        cx.spawn_in(window, async move |workspace, cx| {
            let response = receive.recv().await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |ws, cx| {
                    let may_open = request.is_some_and(|id| {
                        ws.finish_activity_request(id);
                        ws.plugins.request_id == id
                            && ws
                                .plugins
                                .pending_native_open
                                .take_if(|(owner, _)| *owner == key)
                                .is_some()
                    });
                    finish.after_document_writes().commit(ws, |ws, invocation| {
                        if !command.is_current(&ws.plugins.view)
                            || ws.plugins.active != Some(key.instance.project)
                        {
                            return Err(Failure::unavailable("stale_plugin_command"));
                        }
                        let mut reply = response
                            .map_err(|_| Failure::unavailable("plugin_stopped"))?
                            .map_err(|reason| match reason.as_str() {
                                "stale_plugin_command" | "Plugin result is out of date" => {
                                    Failure::unavailable("stale_plugin_command")
                                }
                                "permission_denied" => Failure::denied("permission_denied"),
                                "cancelled" => Failure::cancelled(),
                                "command_timeout" | "Plugin request timed out" => {
                                    Failure::failed("command_timeout")
                                }
                                _ => Failure::failed("plugin_command_failed"),
                            })?;
                        let value = reply.output.service_value.take().unwrap_or_default();
                        if let Some(request) = request {
                            if ws.plugins.request_id != request {
                                return Err(Failure::unavailable("superseded"));
                            }
                            let owner = super::edits::PlanOwner {
                                key,
                                digest: command.digest().to_owned(),
                                generation: reply.generation,
                            };
                            if !may_open {
                                reply.panel = None;
                            }
                            let pane = invocation
                                .target
                                .pane
                                .ok_or_else(|| Failure::unavailable("pane_unavailable"))?;
                            ws.present_plugin_response(owner, pane, request, reply, window, cx)?;
                        }
                        Ok(value)
                    });
                })
            });
        })
        .detach();
    }
}

pub(super) struct PendingCommand {
    pub(super) command: RegisteredCommand,
    pub(super) invocation: Invocation,
    pub(super) finish: nanobug::commands::Completion<Value>,
    args: Value,
    context: Value,
}

use gpui::Window;
use nanobug::plugins::session::{Action, CommandRequest};

impl Workspace {
    pub(super) fn process_plugin_commands(
        &mut self,
        previous: &View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tasks: Vec<_> = self
            .plugins
            .view
            .command_requests
            .iter()
            .filter(|(id, _)| !previous.command_requests.contains_key(id))
            .map(|(id, request)| (*id, request.clone()))
            .collect();
        for (id, request) in tasks {
            let execution = self
                .run_guest_request(id, &request, window, cx)
                .unwrap_or_else(Execution::failure);
            cx.spawn_in(window, async move |ws, cx| {
                // Ordinary wait denies any sensitive output. No protected input crosses IPC.
                let result = execution.wait().await;
                let _ = cx.update(|_, cx| {
                    ws.update(cx, |ws, _| {
                        if let Some(session) = &ws.plugins.session {
                            let _ = session.send(Action::CommandResult(id, result));
                        }
                    })
                });
            })
            .detach();
        }
    }

    /// A pending write must still belong to the running guest which requested this file.
    pub(in crate::grid::workspace) fn guest_save_authorized(
        &self,
        invocation: &Invocation,
    ) -> bool {
        use crate::grid::workspace::file_commands::SAVE;
        let Some(session) = self.plugins.session.as_ref() else {
            return false;
        };
        let view = session.view();
        self.current_file(&invocation.target)
            && !self.modal_open()
            && (!self.accepts_native_text() || self.plain_command_context())
            && view.command_requests.values().any(|request| {
                request.resolve(&view).is_ok_and(|(id, _, mut call)| {
                    id == SAVE.id
                        && call.permits(SAVE.id)
                        && call.chain().eq(invocation.call.chain())
                        && call
                            .cancellation()
                            .same_request(invocation.call.cancellation())
                        // Only the host's receipt for this very request can advance
                        // the version after committing a pending editor prefix.
                        && call.advance_document(self, Some(nanobug::commands::TargetKind::File)).is_ok()
                        && call.target() == &invocation.target
                })
            })
    }

    fn run_guest_request(
        &mut self,
        id: u64,
        request: &Arc<CommandRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<Execution> {
        let view = self
            .plugins
            .session
            .as_ref()
            .ok_or_else(|| Failure::unavailable("plugin_stopped"))?
            .view();
        if !view
            .command_requests
            .get(&id)
            .is_some_and(|current| Arc::ptr_eq(current, request))
        {
            return Err(Failure::unavailable("stale_plugin_command"));
        }
        let (name, args, call) = request.resolve(&view)?;
        if !self.projects.active_project().is_some_and(|p| {
            Some(p.plugin_scope) == call.target().project
                && Some(p.active_editor_id()) == call.target().pane
                && Some(p.editor.vim().doc.opening) == call.target().opening
        }) {
            return Err(Failure::unavailable("inactive_target"));
        }
        if self.vim_command_disabled(&name) {
            return Err(Failure::unavailable("vim_unavailable"));
        }
        if self.modal_open() || self.accepts_native_text() && !self.plain_command_context() {
            return Err(Failure::unavailable("plugin_context"));
        }
        let definition = self
            .command_registry()
            .definition(&name)
            .ok_or_else(|| Failure::unavailable("unknown_command"))?;
        request.accepts(definition)?;
        Ok(self.execute_command(&name, args, call, window, cx))
    }
}
