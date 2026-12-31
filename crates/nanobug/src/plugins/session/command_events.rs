//! Freeze matching subscriptions at dispatch. Recheck their serials before crossing IPC.
use super::{
    Action, CallResult, ConfigScope, DocumentSnapshot, Key, Permission, SaveHookId, Session, State,
    View,
};
use crate::commands::{Call, Definition, Execution, Origin, Owner, Status, Visibility};
use nanobug_plugin_sdk::commands::{Filter, Status as EventStatus};
use std::{
    sync::{Arc, Weak, atomic::AtomicU64},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(super) struct Listener {
    pub(super) key: Key,
    pub(super) id: String,
    pub(super) serial: u64,
    pub(super) generation: u64,
    pub(super) lost: Arc<AtomicU64>,
}

impl Listener {
    pub(super) fn filter<'a>(&self, view: &'a View) -> Option<&'a Filter> {
        let instance = view.command_instances.get(&self.key)?;
        let (serial, filter) = instance.subscriptions.get(&self.id)?;
        (self.generation == instance.generation
            && *serial == self.serial
            && view.modules.get(&self.key) == Some(&State::Ready)
            && view.runtime_status.get(&self.key.namespace)?.generation == self.generation)
            .then_some(filter)
    }
}

/// The payload cannot be constructed by a guest. No values from the command are retained.
pub struct CommandNotice {
    pub(super) file: bool,
    pub(super) listeners: Vec<Listener>,
    pub(super) command: String,
    pub(super) opening: Option<u64>,
    pub(super) status: EventStatus,
}

pub struct CommandObserver {
    actions: Weak<super::delivery::Sender>,
    file: bool,
    wake: std::thread::Thread,
    listeners: Vec<(Listener, Option<EventStatus>)>,
    command: String,
    opening: Option<u64>,
}

impl CommandObserver {
    pub fn attach<R>(self, execution: &Execution<R>) {
        execution.on_finish(move |status| {
            let status = match status {
                Status::Success => EventStatus::Success,
                Status::Failed => EventStatus::Failed,
                Status::Cancelled => EventStatus::Cancelled,
                Status::Unavailable => EventStatus::Unavailable,
                Status::Denied => EventStatus::Denied,
                Status::Running => return,
            };
            let listeners: Vec<_> = self
                .listeners
                .into_iter()
                .filter_map(|(listener, filter)| {
                    filter.is_none_or(|s| s == status).then_some(listener)
                })
                .collect();
            if listeners.is_empty() {
                return;
            }
            let notice = CommandNotice {
                file: self.file,
                listeners,
                command: self.command,
                opening: self.opening,
                status,
            };
            // Bounded best effort. A busy or stopped supervisor never delays command completion.
            if let Some(actions) = self.actions.upgrade() {
                let _ = actions.try_send(Action::CommandCompleted(Box::new(notice)).into());
                self.wake.unpark();
            }
        });
    }
}

impl View {
    /// Include disabled checks so an owner can re-enable them from the same settings row.
    pub fn save_hook_ids(&self, project: u64, namespace: &str) -> Vec<SaveHookId> {
        self.listeners(project)
            .filter(|(key, _, _, _, filter)| {
                key.namespace == namespace && matches!(filter, Filter::BeforeSave { .. })
            })
            .map(|(key, id, _, _, _)| SaveHookId::new(key, id))
            .collect()
    }

    fn save_hook_enabled(&self, key: &Key, id: &str) -> bool {
        self.configurations
            .get(&ConfigScope::AllProjects)
            .is_none_or(|config| {
                !config
                    .applied
                    .disabled_save_hooks
                    .contains(&SaveHookId::new(key, id))
            })
    }

    fn listeners(&self, project: u64) -> impl Iterator<Item = (&Key, &str, u64, u64, &Filter)> {
        self.command_instances
            .iter()
            .filter(move |(key, owner)| {
                !owner.subscriptions.is_empty()
                    && key.instance.project == project
                    && self.modules.get(*key) == Some(&State::Ready)
            })
            .flat_map(|(key, owner)| {
                owner
                    .subscriptions
                    .iter()
                    .map(move |(id, (serial, filter))| {
                        (key, id.as_str(), *serial, owner.generation, filter)
                    })
            })
    }

    /// Freeze eligible checks for this save. Stable owner and local names resolve order ties.
    pub fn save_hooks(&self, project: u64) -> Vec<SaveHook> {
        let mut hooks: Vec<_> = self
            .listeners(project)
            .filter_map(|(key, id, serial, generation, filter)| {
                let Filter::BeforeSave { order, timeout_ms } = filter else {
                    return None;
                };
                if !self.save_hook_enabled(key, id) {
                    return None;
                }
                let record = self.installed.iter().find(|record| {
                    record.enabled
                        && record.release.manifest.identity().namespace() == key.namespace
                        && record.grants.contains(&Permission::BeforeSave)
                })?;
                let listener = Listener {
                    key: key.clone(),
                    id: id.into(),
                    serial,
                    generation,
                    lost: self.command_instances[key].lost.clone(),
                };
                listener.filter(self)?;
                Some(SaveHook {
                    label: format!(
                        "{}/{}/{}",
                        record.release.manifest.name, key.instance.module, id
                    ),
                    listener,
                    order: *order,
                    timeout: Duration::from_millis(u64::from(*timeout_ms)),
                    read_document: record.grants.contains(&Permission::ReadDocument),
                })
            })
            .collect();
        hooks.sort_by_key(|hook| hook.order);
        hooks
    }
}

impl Session {
    /// Capture public IDs only. Don't even fetch a document identity if no subscriber matches.
    pub fn command_observer(
        &self,
        view: &View,
        project: u64,
        definition: &Definition,
        call: &Call,
        opening: impl FnOnce() -> Option<u64>,
    ) -> Option<CommandObserver> {
        if definition.visibility != Visibility::Public
            || definition.result.is_sensitive()
            || definition.parameters.iter().any(|p| p.kind.is_sensitive())
            || call
                .target()
                .project
                .is_some_and(|target| target != project)
        {
            return None;
        }
        let listeners: Vec<_> = view
            .listeners(project)
            .filter_map(|(key, id, serial, generation, filter)| {
                let Filter::Completed { command, status } = filter else {
                    return None;
                };
                if *command != definition.id {
                    return None;
                }
                let caller = call.chain().any(
                    |origin| matches!(origin, Origin::Plugin(source) if source == &key.namespace),
                );
                if caller {
                    return None;
                }
                if let Owner::Plugin(owner) = &definition.owner
                    && (key.namespace == *owner
                        || !view.installed.iter().any(|record| {
                            record.release.manifest.identity().namespace() == key.namespace
                                && record.grants.contains(&Permission::Collaborate)
                        }))
                {
                    return None;
                }
                let listener = Listener {
                    key: key.clone(),
                    id: id.into(),
                    serial,
                    generation,
                    lost: view.command_instances[key].lost.clone(),
                };
                Some((listener, *status))
            })
            .collect();
        if listeners.is_empty() {
            return None;
        }
        Some(CommandObserver {
            actions: Arc::downgrade(&self.actions),
            file: definition.target == crate::commands::TargetKind::File,
            wake: self.wake.clone(),
            listeners,
            command: definition.id.clone(),
            opening: opening(),
        })
    }
}

/// A host-issued ticket, valid only for this registration of this module.
pub struct SaveHook {
    listener: Listener,
    label: String,
    order: i16,
    timeout: Duration,
    read_document: bool,
}

pub struct SaveRequest {
    pub(super) listener: Listener,
    pub(super) document: Option<Arc<DocumentSnapshot>>,
    pub(super) reply: async_channel::Sender<Result<CallResult, String>>,
    pub(super) deadline: Instant,
    pub(super) cancellation: crate::commands::Cancellation,
}

impl SaveHook {
    pub fn label(&self) -> &str {
        &self.label
    }
    pub fn timeout(&self) -> Duration {
        self.timeout
    }
    pub fn reads_document(&self) -> bool {
        self.read_document
    }
    pub fn current(&self, view: &View) -> bool {
        self.listener.filter(view).is_some()
            && view.save_hook_enabled(&self.listener.key, &self.listener.id)
    }

    pub fn request(
        &self,
        document: Option<Arc<DocumentSnapshot>>,
        deadline: Instant,
        cancellation: crate::commands::Cancellation,
        reply: async_channel::Sender<Result<CallResult, String>>,
    ) -> Action {
        Action::BeforeSave(Box::new(SaveRequest {
            listener: self.listener.clone(),
            document: document.filter(|_| self.read_document),
            reply,
            deadline: deadline.min(Instant::now() + self.timeout),
            cancellation,
        }))
    }
}
