//! Recheck the actual live owner on the supervisor, including queued notifications.
use super::*;
use crate::plugins::session::{CommandNotice, SaveRequest, command_events::Listener};
use nanobug_plugin_sdk::commands::{Filter, Status};

const IN_FLIGHT: usize = 4;
const ORDINARY_WAITING: usize = 32;
const FILE_WAITING: usize = 16;

struct Deferred {
    listener: Listener,
    status: Status,
    opening: Option<u64>,
    file: bool,
}

#[derive(Default)]
pub(in crate::plugins::session::engine) struct PendingNotices {
    packages: BTreeMap<String, VecDeque<Deferred>>,
    lost: bool,
}

impl Engine {
    pub(in crate::plugins::session::engine) fn before_save(&mut self, request: SaveRequest) {
        let SaveRequest {
            listener,
            mut document,
            reply,
            deadline,
            cancellation,
        } = request;
        if reply.is_closed()
            || cancellation.is_cancelled()
            || Instant::now() >= deadline
            || !matches!(listener.filter(&self.view), Some(Filter::BeforeSave { .. }))
            || !self.config.save_hook_enabled(&listener.key, &listener.id)
            || !self.listener_allowed(&listener, Permission::BeforeSave)
        {
            return;
        }
        let grants = &self.records[&listener.key.namespace].grants;
        if !grants.contains(&Permission::ReadDocument) {
            document = None;
        } else if let Some(doc) = &mut document {
            if doc.text.len() > MAX_DOC {
                return;
            }
            if !grants.contains(&Permission::ReadProject) {
                Arc::make_mut(doc).path = None;
            }
        } else {
            // Never substitute the active file when a captured document is unavailable.
            return;
        }
        self.invoke_scoped(
            listener.key,
            PluginEvent::BeforeSave {
                subscription: listener.id,
            },
            Some(reply),
            deadline.saturating_duration_since(Instant::now()),
            CallKind::BeforeSave(listener.serial),
            Some(InvocationScope::BeforeSave(document, deadline)),
        );
    }

    pub(in crate::plugins::session::engine) fn save_check_result(
        &self,
        key: &Key,
        runtime: &Runtime,
        serial: u64,
        call: Call,
        reply: Reply,
    ) {
        let Some(answer) = call.reply else { return };
        if answer.is_closed()
            || Instant::now() >= call.deadline
            || !self.lifecycle.wanted.contains_key(key)
            || self.installation.busy(&key.namespace)
            || self.is_draining(key.instance.project)
            || self.profile_generation(key) != call.profile_generation
            || !runtime.instances.get(&call.instance).is_some_and(|live| {
                live.failure.is_none()
                    && live.settings_error.is_none()
                    && self.settings_adopted(key, live)
            })
            || !self
                .view
                .command_instances
                .get(key)
                .is_some_and(|instance| {
                    instance.generation == runtime.generation
                        && instance.subscriptions.iter().any(|(name, (id, filter))| {
                            *id == serial
                                && matches!(filter, Filter::BeforeSave { .. })
                                && self.config.save_hook_enabled(key, name)
                        })
                        && self.records.get(&key.namespace).is_some_and(|record| {
                            record.enabled
                                && record.release.digest == instance.digest
                                && record.grants.contains(&Permission::BeforeSave)
                        })
                })
        {
            return;
        }
        if let Reply::Result { output, .. } = reply
            && let Some(decision) = output.save_decision
        {
            let _ = answer.try_send(Ok(CallResult {
                panel: None,
                generation: runtime.generation,
                version: call.version,
                output: nanobug_plugin_sdk::Output {
                    save_decision: Some(decision),
                    ..Default::default()
                },
            }));
        }
    }

    fn listener_allowed(&self, listener: &Listener, grant: Permission) -> bool {
        let key = &listener.key;
        self.lifecycle.wanted.contains_key(key)
            && !self.installation.busy(&key.namespace)
            && !self.is_draining(key.instance.project)
            && self
                .lifecycle
                .runtimes
                .get(&key.namespace)
                .is_some_and(|runtime| runtime.generation == listener.generation)
            && self.records.get(&key.namespace).is_some_and(|record| {
                record.enabled
                    && record.release.manifest.command_contract()
                    && record.grants.contains(&grant)
                    && self
                        .view
                        .command_instances
                        .get(key)
                        .is_some_and(|owner| record.release.digest == owner.digest)
            })
    }

    pub(in crate::plugins::session::engine) fn command_completed(&mut self, notice: CommandNotice) {
        for listener in notice.listeners {
            let Some(Filter::Completed { command, status }) = listener.filter(&self.view) else {
                continue;
            };
            if command != &notice.command
                || status.is_some_and(|expected| expected != notice.status)
                || !self.listener_allowed(&listener, Permission::ObserveCommands)
            {
                continue;
            }
            let namespace = listener.key.namespace.clone();
            let item = Deferred {
                listener,
                status: notice.status,
                opening: notice.opening,
                file: notice.file,
            };
            if !self
                .requests
                .notifications
                .packages
                .contains_key(&namespace)
                && self.notification_capacity(&namespace)
            {
                self.send_notification(item);
                continue;
            }
            let waiting = self
                .requests
                .notifications
                .packages
                .entry(namespace)
                .or_default();
            let files = waiting.iter().take_while(|entry| entry.file).count();
            if (notice.file && files >= FILE_WAITING)
                || (!notice.file && waiting.len() - files >= ORDINARY_WAITING)
            {
                item.listener.lost.fetch_add(1, Ordering::Relaxed);
                self.requests.notifications.lost = true;
            } else if notice.file {
                waiting.insert(files, item);
            } else {
                waiting.push_back(item);
            }
        }
    }

    /// The same child also serves gestures and save checks. Keep capacity for both.
    fn notification_capacity(&self, namespace: &str) -> bool {
        self.lifecycle
            .runtimes
            .get(namespace)
            .is_none_or(|runtime| {
                runtime.calls.len() < MAX_RUNTIME_CALLS - 1
                    && runtime
                        .calls
                        .values()
                        .filter(|call| call.kind == CallKind::CommandCompleted)
                        .count()
                        < IN_FLIGHT
            })
    }

    fn send_notification(&mut self, item: Deferred) {
        let listener = item.listener;
        let Some(Filter::Completed { command, .. }) = listener.filter(&self.view) else {
            return;
        };
        if !self.listener_allowed(&listener, Permission::ObserveCommands) {
            return;
        }
        let grants = &self.records[&listener.key.namespace].grants;
        if crate::plugins::package::command_namespace(command).is_some()
            && !grants.contains(&Permission::Collaborate)
        {
            return;
        }
        let event = PluginEvent::CommandCompleted {
            subscription: listener.id,
            command: command.clone(),
            status: item.status,
            opening: item
                .opening
                .filter(|_| grants.contains(&Permission::ReadDocument)),
        };
        let namespace = listener.key.namespace.clone();
        if !self.invoke_scoped(
            listener.key,
            event,
            None,
            Duration::from_secs(2),
            CallKind::CommandCompleted,
            None,
        ) {
            self.log(
                &namespace,
                "Command notification skipped: runtime unavailable",
            );
        }
    }

    pub(in crate::plugins::session::engine) fn advance_notifications(&mut self) {
        if std::mem::take(&mut self.requests.notifications.lost) {
            self.report_lost_notifications();
        }
        let packages = std::mem::take(&mut self.requests.notifications.packages);
        for (namespace, mut queue) in packages {
            while !queue.is_empty() && self.notification_capacity(&namespace) {
                self.send_notification(queue.pop_front().expect("queued notification"));
            }
            if !queue.is_empty() {
                self.requests
                    .notifications
                    .packages
                    .insert(namespace, queue);
            }
        }
    }

    pub(in crate::plugins::session::engine) fn report_lost_notifications(&mut self) {
        let instances = self.view.command_instances.clone();
        for (key, instance) in instances.iter() {
            let lost = instance.lost.swap(0, Ordering::Relaxed);
            if lost > 0 {
                self.log(
                    &key.namespace,
                    &format!(
                        "Module {} · notification queue full ({lost} dropped)",
                        key.instance.module
                    ),
                );
            }
        }
    }
}
