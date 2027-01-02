//! Recheck the actual worker and installation after the UI has relinquished control.
mod registration;
mod subscriptions;
use super::*;
use crate::commands::{Call as HostCall, CommandResult, Failure};
use crate::plugins::session::{CommandInvocation, CommandRequest, RegisteredCommand};
use serde_json::{Value, json};
pub(super) use subscriptions::PendingNotices;

pub(super) struct Scope {
    source: RegisteredCommand,
    parent: HostCall,
    remaining: u8,
}

pub(super) struct Pending {
    scope: Box<Scope>,
    token: u32,
    deadline: Instant,
    reply: Option<Answer>,
}

/// An interactive command must publish on its own call. If the publisher is still waiting
/// for a receipt it would coalesce the new panel into a later, non-authoritative callback.
pub(super) struct Waiting {
    invocation: Box<CommandInvocation>,
    version: Version,
    profile_generation: Option<u64>,
    deadline: Instant,
}

impl Scope {
    /// A delegated command may only return data or await another checked command. In
    /// particular, a peer cannot trigger a raw tool, register defaults or publish UI.
    pub(super) fn restrict_output(&self, output: &mut nanobug_plugin_sdk::Output) -> bool {
        if self.parent.interactive() {
            return true;
        }
        let await_service = output.await_service;
        if (await_service || !output.services.is_empty())
            && !(await_service
                && matches!(
                    &output.services[..],
                    [ServiceRequest {
                        operation: Service::Command {
                            request: nanobug_plugin_sdk::commands::Request::Execute { .. }
                        },
                        ..
                    }]
                ))
        {
            return false;
        }
        *output = nanobug_plugin_sdk::Output {
            await_service,
            services: std::mem::take(&mut output.services),
            service_value: output.service_value.take(),
            ..Default::default()
        };
        true
    }
}

impl Engine {
    pub(super) fn command_token_pending(&self, key: &Key, generation: u64, token: u32) -> bool {
        self.requests.commands.values().any(|pending| {
            pending.token == token
                && pending.scope.source.key == *key
                && pending.scope.source.generation == generation
        })
    }

    pub(super) fn invoke_command(&mut self, invocation: Box<CommandInvocation>) {
        let key = invocation.command.key();
        self.dispatch_command(Waiting {
            version: self
                .active_document(key)
                .map(|doc| (doc.opening, doc.revision)),
            profile_generation: self.profile_generation(key),
            deadline: Instant::now() + Duration::from_secs(10),
            invocation,
        });
    }

    pub(super) fn waiting_command_count(&self, namespace: &str) -> usize {
        self.requests
            .waiting_commands
            .iter()
            .filter(|item| item.invocation.command.key().namespace == namespace)
            .count()
    }

    pub(super) fn waiting_command(&self, key: &Key) -> bool {
        self.requests
            .waiting_commands
            .iter()
            .any(|item| item.invocation.command.key() == key)
    }

    /// Poll each entry once so a blocked instance never holds up unrelated commands.
    /// Keep the original target and deadline across ticks until the worker can accept the call.
    pub(super) fn advance_waiting_commands(&mut self) {
        for _ in 0..self.requests.waiting_commands.len() {
            let waiting = self.requests.waiting_commands.pop_front().unwrap();
            self.dispatch_command(waiting);
        }
    }

    fn dispatch_command(&mut self, waiting: Waiting) {
        let CommandInvocation {
            command,
            call,
            reply,
            ..
        } = &*waiting.invocation;
        let key = &command.key;
        if command.declaration.preview.is_some() {
            let _ = reply.try_send(Err("preview_target_required".into()));
            return;
        }
        if command.authorize(call).is_err() {
            let _ = reply.try_send(Err("permission_denied".into()));
            return;
        }
        if reply.is_closed() || call.cancellation().is_cancelled() {
            let _ = reply.try_send(Err("cancelled".into()));
            return;
        }
        let now = Instant::now();
        if now >= waiting.deadline {
            let _ = reply.try_send(Err("command_timeout".into()));
            return;
        }
        let runtime = self.lifecycle.runtimes.get(&key.namespace);
        if self.active != Some(key.instance.project)
            || call.target().project != self.active
            || self
                .active_document(key)
                .map(|doc| (doc.opening, doc.revision))
                != waiting.version
            || self.profile_generation(key) != waiting.profile_generation
            || !self
                .records
                .get(&key.namespace)
                .is_some_and(|record| command.matches(record))
            || !runtime.is_some_and(|r| r.generation == command.generation && r.worker.is_some())
            || !command.is_current(&self.view)
            || self.is_draining(key.instance.project)
            || self.installation.busy(&key.namespace)
        {
            let _ = reply.try_send(Err("stale_plugin_command".into()));
            return;
        }
        if call.interactive()
            && self.ui_publications.contains_key(key)
            && (self.ui_control_pending(key)
                || runtime.is_some_and(|r| r.calls.values().any(|c| c.instance == key.instance)))
        {
            if self.waiting_command_count(&key.namespace) >= MAX_RUNTIME_CALLS {
                let _ = reply.try_send(Err("Plugin is busy".into()));
            } else {
                self.requests.waiting_commands.push_back(waiting);
            }
            return;
        }
        let CommandInvocation {
            command,
            call,
            argument,
            reply,
        } = *waiting.invocation;
        let event = PluginEvent::Command {
            id: command.declaration.id.clone(),
            argument,
        };
        let kind = if call.interactive() {
            CallKind::User
        } else {
            CallKind::Explicit
        };
        self.invoke_scoped(
            command.key.clone(),
            event,
            Some(reply),
            waiting.deadline - now,
            kind,
            Some(InvocationScope::Command(Box::new(Scope {
                source: command,
                parent: call,
                remaining: 16,
            }))),
        );
    }

    pub(super) fn validate_command_scope(&self, scope: &Scope) -> Result<(), &'static str> {
        let source = &scope.source;
        let key = &source.key;
        if scope.parent.cancellation().is_cancelled() {
            return Err("cancelled");
        }
        if self.active != Some(key.instance.project)
            || !source.is_current(&self.view)
            || !self
                .records
                .get(&key.namespace)
                .is_some_and(|record| source.matches(record))
            || !self.lifecycle.wanted.contains_key(key)
            || self.installation.busy(&key.namespace)
            || self.is_draining(key.instance.project)
        {
            return Err("stale_plugin_command");
        }
        Ok(())
    }

    pub(super) fn await_command(
        &mut self,
        key: Key,
        generation: u64,
        call: Call,
        request: ServiceRequest,
    ) {
        let Some(mut scope) = call.command else {
            if let Some(reply) = call.reply {
                let _ = reply.try_send(Err("command_source".into()));
            }
            return;
        };
        let Service::Command { request: operation } = request.operation else {
            unreachable!()
        };
        if scope.remaining == 0
            || self.requests.commands.len() >= 16
            || self.command_token_pending(&key, generation, request.token)
            || self
                .requests
                .continuations
                .contains_key(&(key.clone(), generation, request.token))
            || scope.source.key != key
            || scope.source.generation != generation
            || !self
                .records
                .get(&key.namespace)
                .is_some_and(|record| record.release.manifest.command_contract())
        {
            if let Some(reply) = call.reply {
                let _ = reply.try_send(Err("command_budget".into()));
            }
            return;
        }
        scope.remaining -= 1;
        let id = self.next();
        let deadline = call.deadline;
        if let nanobug_plugin_sdk::commands::Request::Execute { target, arguments } = operation {
            self.view.command_requests.insert(
                id,
                Arc::new(CommandRequest {
                    caller: scope.source.clone(),
                    parent: scope.parent.clone(),
                    target,
                    arguments,
                    deadline,
                }),
            );
        } else {
            let result = self.change_registration(&key, generation, operation);
            let _ = self.finish.send(ResultEvent::Command(id, result));
        }
        *self
            .requests
            .service_pending
            .entry(key.namespace)
            .or_default() += 1;
        self.requests.commands.insert(
            id,
            Pending {
                scope,
                token: request.token,
                deadline,
                reply: call.reply,
            },
        );
        self.changed = true;
    }

    pub(super) fn advance_commands(&mut self) {
        if self.requests.commands.is_empty() {
            return;
        }
        let expired: Vec<_> = self
            .requests
            .commands
            .iter()
            .filter_map(|(id, pending)| {
                (Instant::now() >= pending.deadline
                    || self.validate_command_scope(&pending.scope).is_err())
                .then_some(*id)
            })
            .collect();
        for id in expired {
            self.command_result(id, Err(Failure::unavailable("stale_plugin_command")));
        }
    }

    pub(super) fn command_result(&mut self, id: u64, result: CommandResult<Value>) {
        let Some(Pending {
            scope,
            token,
            deadline,
            reply,
        }) = self.requests.commands.remove(&id)
        else {
            return;
        };
        self.view.command_requests.remove(&id);
        self.changed = true;
        let key = scope.source.key.clone();
        self.finish_service(&key.namespace);
        let now = Instant::now();
        if let Err(reason) = self
            .validate_command_scope(&scope)
            .and_then(|()| (now < deadline).then_some(()).ok_or("command_timeout"))
        {
            if let Some(reply) = reply {
                let _ = reply.try_send(Err(reason.into()));
            }
            return;
        }
        let response = Self::command_response(result);
        self.invoke_scoped(
            key,
            PluginEvent::ServiceResult {
                result: ServiceResult {
                    token,
                    value: Ok(response),
                },
            },
            reply,
            deadline - now,
            CallKind::Continued,
            Some(InvocationScope::Command(scope)),
        );
    }

    pub(super) fn command_response(result: CommandResult<Value>) -> Value {
        match result {
            Ok(value)
                if serde_json::to_vec(&value)
                    .is_ok_and(|v| v.len() <= nanobug_plugin_sdk::commands::MAX_REQUEST_BYTES) =>
            {
                json!({"status":"success","value":value})
            }
            Ok(_) => json!({"status":"failed","code":"result_too_large"}),
            Err(error) => json!({"status":error.status,"code":error.code}),
        }
    }
}
