//! Only the live instance may edit its dynamic declarations. A serial fences delayed UI snapshots.
use super::*;
use crate::plugins::{package::CommandDecl, session::commands::InstanceCommands};
use nanobug_plugin_sdk::commands::{Filter, Request};

impl Engine {
    /// Seed the session in persisted install order. New manifest defaults and
    /// dynamic registrations then share the same clock, independent of worker
    /// startup order. An unchanged default survives an upgrade or index reload.
    pub(in crate::plugins::session::engine) fn refresh_manifest_shortcuts(
        &mut self,
        list: &[Installed],
    ) {
        // Indexes from before shortcut ordering have no persisted slot.
        let installed_order = |record: &Installed, id: &str| {
            record.shortcut_order.get(id).copied().unwrap_or(u64::MAX)
        };
        let mut defaults = Vec::new();
        for record in list.iter().filter(|record| record.enabled) {
            let ns = record.release.manifest.identity().namespace();
            for command in &record.release.manifest.commands {
                if record.release.command_key(command).is_some()
                    || command.preview.as_ref().is_some_and(|p| !p.keys.is_empty())
                {
                    let order = installed_order(record, &command.id);
                    defaults.push((order, ns.clone(), command.id.clone()));
                }
            }
        }
        defaults.sort_unstable();
        let mut next = BTreeMap::<String, Arc<BTreeMap<String, u64>>>::new();
        for (order, ns, id) in defaults {
            let prior = self
                .records
                .get(&ns)
                .filter(|record| installed_order(record, &id) == order)
                .and_then(|_| self.manifest_shortcuts.get(&ns)?.get(&id))
                .copied();
            let serial = prior.unwrap_or_else(|| self.next());
            Arc::make_mut(next.entry(ns).or_default()).insert(id, serial);
        }
        self.manifest_shortcuts = next;
    }

    pub(in crate::plugins::session::engine) fn open_command_instance(
        &mut self,
        key: &Key,
        generation: u64,
        opened: u64,
    ) {
        let Some(record) = self.records.get(&key.namespace) else {
            return;
        };
        let manifest = &record.release.manifest;
        if !manifest.command_contract()
            && !manifest
                .commands
                .iter()
                .any(|item| item.module == key.instance.module)
        {
            return;
        }
        Arc::make_mut(&mut self.view.command_instances).insert(
            key.clone(),
            Arc::new(InstanceCommands {
                opened,
                generation,
                digest: record.release.digest.clone(),
                manifest_shortcuts: self
                    .manifest_shortcuts
                    .get(&key.namespace)
                    .cloned()
                    .unwrap_or_default(),
                dynamic: BTreeMap::new(),
                context: BTreeMap::new(),
                subscriptions: BTreeMap::new(),
                lost: Default::default(),
            }),
        );
        self.changed = true;
    }

    pub(in crate::plugins::session::engine) fn retire_command_instances(&mut self) {
        let stale: Vec<_> = self
            .view
            .command_instances
            .iter()
            .filter(|(key, instance)| {
                !self.lifecycle.wanted.contains_key(*key)
                    || !self
                        .lifecycle
                        .runtimes
                        .get(&key.namespace)
                        .is_some_and(|runtime| {
                            runtime.worker.is_some()
                                && runtime.generation == instance.generation
                                && runtime
                                    .instances
                                    .get(&key.instance)
                                    .is_some_and(|live| live.opened && live.failure.is_none())
                        })
                    || !self.records.get(&key.namespace).is_some_and(|record| {
                        record.enabled && record.release.digest == instance.digest
                    })
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in stale {
            Arc::make_mut(&mut self.view.command_instances).remove(&key);
            self.changed = true;
        }
        // A rule may make an already open, retained module eligible again without another Open.
        let restored: Vec<_> = self
            .lifecycle
            .wanted
            .keys()
            .filter(|key| !self.view.command_instances.contains_key(*key))
            .filter_map(|key| {
                let runtime = self.lifecycle.runtimes.get(&key.namespace)?;
                let live = runtime.instances.get(&key.instance)?;
                let manifest = &self.records.get(&key.namespace)?.release.manifest;
                (live.opened
                    && live.failure.is_none()
                    && runtime.worker.is_some()
                    && (manifest.command_contract()
                        || manifest
                            .commands
                            .iter()
                            .any(|entry| entry.module == key.instance.module)))
                .then_some((key.clone(), runtime.generation))
            })
            .collect();
        for (key, generation) in restored {
            let id = self.next();
            self.open_command_instance(&key, generation, id);
        }
    }

    pub(in crate::plugins::session::engine) fn change_registration(
        &mut self,
        key: &Key,
        generation: u64,
        request: Request,
    ) -> CommandResult<Value> {
        let serial = self.next();
        let Some(record) = self.records.get(&key.namespace) else {
            return Err(Failure::unavailable("stale_plugin_command"));
        };
        let manifest = &record.release.manifest;
        if !record.enabled
            || !manifest.command_contract()
            || !self.lifecycle.wanted.contains_key(key)
            || self.is_draining(key.instance.project)
            || !self
                .view
                .command_instances
                .get(key)
                .is_some_and(|instance| {
                    instance.generation == generation && instance.digest == record.release.digest
                })
        {
            return Err(Failure::denied("command_source"));
        }
        match request {
            Request::Subscribe { id, filter } => {
                if id.len() > 64 || !crate::plugins::package::valid_id(&id) {
                    return Err(Failure::failed("invalid_id"));
                }
                match &filter {
                    Filter::Completed { command, .. } => {
                        if !record.grants.contains(&Permission::ObserveCommands) {
                            return Err(Failure::denied("permission_denied"));
                        }
                        if command.len() > 256 || !crate::commands::Definition::valid_id(command) {
                            return Err(Failure::failed("invalid_id"));
                        }
                    }
                    Filter::BeforeSave { timeout_ms, .. } => {
                        if !record.grants.contains(&Permission::BeforeSave) {
                            return Err(Failure::denied("permission_denied"));
                        }
                        if !(1..=1000).contains(timeout_ms) {
                            return Err(Failure::failed("invalid_timeout"));
                        }
                    }
                }
                let owners = &self.view.command_instances;
                let current = &owners[key].subscriptions;
                if current.contains_key(&id) {
                    return Err(Failure::failed("duplicate_id"));
                }
                if current.len() >= 64
                    || owners
                        .values()
                        .map(|owner| owner.subscriptions.len())
                        .sum::<usize>()
                        >= 1024
                {
                    return Err(Failure::denied("registration_quota"));
                }
                let instance = Arc::make_mut(&mut self.view.command_instances)
                    .get_mut(key)
                    .expect("verified instance");
                Arc::make_mut(instance)
                    .subscriptions
                    .insert(id, (serial, filter));
            }
            Request::Unsubscribe { id } => {
                let instance = Arc::make_mut(&mut self.view.command_instances)
                    .get_mut(key)
                    .expect("verified instance");
                if Arc::make_mut(instance).subscriptions.remove(&id).is_none() {
                    return Err(Failure::unavailable("unknown_subscription"));
                }
            }
            Request::Execute { .. } => return Err(Failure::failed("command_requires_await")),
            Request::SetContext { name, value } => {
                if name.len() > 64 || !crate::plugins::package::valid_id(&name) {
                    return Err(Failure::failed("invalid_variable"));
                }
                let facts = &self.view.command_instances[key].context;
                if facts.get(&name).copied() == value {
                    return Ok(Value::Null);
                }
                if value.is_some()
                    && !facts.contains_key(&name)
                    && (facts.len() >= 64
                        || self
                            .view
                            .command_instances
                            .values()
                            .map(|owner| owner.context.len())
                            .sum::<usize>()
                            >= 1024)
                {
                    return Err(Failure::denied("registration_quota"));
                }
                let instance = Arc::make_mut(&mut self.view.command_instances)
                    .get_mut(key)
                    .expect("verified instance");
                let context = &mut Arc::make_mut(instance).context;
                if let Some(value) = value {
                    context.insert(name, value);
                } else {
                    context.remove(&name);
                }
            }
            Request::Register {
                id,
                title,
                key: binding,
                contexts,
                api,
            } => {
                let declaration = CommandDecl {
                    id,
                    title,
                    key: binding,
                    preview: None,
                    contexts,
                    module: key.instance.module.clone(),
                    api: Some(api),
                    context_menu: false,
                    activity_icon: None,
                };
                manifest
                    .validate_command(&declaration)
                    .map_err(|_| Failure::failed("invalid_declaration"))?;
                let mut names = BTreeSet::from([&declaration.id]);
                if declaration.aliases().any(|alias| !names.insert(alias))
                    || self
                        .view
                        .commands(key.instance.project, &key.namespace)
                        .any(|other| {
                            names.contains(&other.id)
                                || other.aliases().any(|alias| names.contains(alias))
                        })
                {
                    return Err(Failure::failed("duplicate_id"));
                }
                if self.view.command_instances[key].dynamic.len() >= 64
                    || self
                        .view
                        .command_instances
                        .values()
                        .map(|owner| owner.dynamic.len())
                        .sum::<usize>()
                        >= 1024
                {
                    return Err(Failure::denied("registration_quota"));
                }
                let instance = Arc::make_mut(&mut self.view.command_instances)
                    .get_mut(key)
                    .expect("verified instance");
                Arc::make_mut(instance)
                    .dynamic
                    .insert(declaration.id.clone(), (serial, declaration));
            }
            Request::Unregister { id } => {
                if !self.view.command_instances[key].dynamic.contains_key(&id) {
                    return Err(Failure::denied("not_dynamic"));
                }
                let instance = Arc::make_mut(&mut self.view.command_instances)
                    .get_mut(key)
                    .expect("verified instance");
                Arc::make_mut(instance).dynamic.remove(&id);
            }
        }
        self.changed = true;
        Ok(Value::Null)
    }
}
