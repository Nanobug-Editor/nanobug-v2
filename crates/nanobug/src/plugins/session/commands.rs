//! Host-side registrations are immutable snapshots. No guest-supplied identity crosses this API.
use super::{CallResult, Key, State, View};
use crate::commands::{
    Alias, Call, Definition, History, OriginKind, Owner, Parameter, Risk, TargetKind, Type,
    Visibility,
};
use crate::plugins::package::{CommandDecl, Installed, command_id, command_type};
use nanobug_plugin_sdk::{Instance, Permission, commands::Access};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone)]
pub struct InstanceCommands {
    pub(super) generation: u64,
    pub(super) opened: u64,
    pub(super) digest: String,
    pub(super) manifest_shortcuts: Arc<BTreeMap<String, u64>>,
    pub(super) dynamic: BTreeMap<String, (u64, CommandDecl)>,
    pub(super) context: BTreeMap<String, bool>,
    pub(super) subscriptions: BTreeMap<String, (u64, nanobug_plugin_sdk::commands::Filter)>,
    pub(super) lost: Arc<std::sync::atomic::AtomicU64>,
}

impl InstanceCommands {
    /// A command picker may outlive a worker restart or an unregister/register pair.
    pub fn same_registration(&self, previous: &Self, id: &str) -> bool {
        self.opened == previous.opened
            && self.generation == previous.generation
            && self.dynamic.get(id) == previous.dynamic.get(id)
    }

    fn same_bindings(&self, previous: &Self) -> bool {
        self.opened == previous.opened
            && self.generation == previous.generation
            && self.digest == previous.digest
            && self.dynamic == previous.dynamic
            && self.context == previous.context
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct RegisteredCommand {
    pub(super) key: Key,
    pub(super) declaration: CommandDecl,
    pub(super) generation: u64,
    pub(super) digest: String,
    pub(super) grants: BTreeSet<Permission>,
    pub(super) access: Access,
    opened: u64,
    registered: u64,
    shortcut_order: Option<u64>,
    title: String,
    contract: bool,
}

pub struct CommandInvocation {
    pub(super) command: RegisteredCommand,
    pub(super) call: Call,
    pub(super) argument: Value,
    pub(super) reply: async_channel::Sender<Result<CallResult, String>>,
}

impl View {
    /// The same lifetime as dynamic commands, including instances with no commands.
    /// Read only after an instance event or a project switch, never per keystroke.
    pub fn command_context(&self, project: u64) -> impl Iterator<Item = (&Key, &str, bool)> {
        self.command_instances
            .iter()
            .filter(move |(key, owner)| {
                key.instance.project == project
                    && !owner.context.is_empty()
                    && self.modules.get(*key) == Some(&State::Ready)
                    && self
                        .runtime_status
                        .get(&key.namespace)
                        .is_some_and(|status| status.generation == owner.generation)
                    && self.installed.iter().any(|record| {
                        record.enabled
                            && record.release.digest == owner.digest
                            && record.release.manifest.identity().namespace() == key.namespace
                    })
            })
            .flat_map(|(key, owner)| {
                owner
                    .context
                    .iter()
                    .map(move |(name, value)| (key, name.as_str(), *value))
            })
    }

    /// Include unbound actions. Routing and availability are independent of their keys.
    pub fn commands<'a>(
        &'a self,
        project: u64,
        namespace: &'a str,
    ) -> impl Iterator<Item = &'a CommandDecl> {
        self.installed
            .iter()
            .filter(move |record| record.release.manifest.identity().namespace() == namespace)
            .flat_map(|record| &record.release.manifest.commands)
            .chain(
                self.dynamic_commands(project, namespace.to_owned())
                    .map(|(_, command)| command),
            )
    }

    /// For menus and key hints. The caller checks whether the project and module are ready.
    pub fn user_commands<'a>(
        &'a self,
        project: u64,
        owner: &'a Installed,
    ) -> impl Iterator<Item = &'a CommandDecl> {
        let manifest = &owner.release.manifest;
        manifest
            .commands
            .iter()
            .chain(
                self.dynamic_commands(project, manifest.identity().namespace())
                    .map(|(_, declaration)| declaration),
            )
            .filter(move |declaration| manifest.command_access(declaration) != Access::Internal)
    }

    fn dynamic_commands(
        &self,
        project: u64,
        namespace: String,
    ) -> impl Iterator<Item = (u64, &CommandDecl)> {
        self.command_instances
            .iter()
            .filter(move |(key, _)| key.namespace == namespace && key.instance.project == project)
            .flat_map(|(_, instance)| {
                instance
                    .dynamic
                    .values()
                    .map(|(id, command)| (*id, command))
            })
    }

    /// Status counters, frames and subscriptions do not change commands or key bindings.
    pub fn commands_changed(&self, previous: &Self) -> bool {
        !Arc::ptr_eq(&self.installed, &previous.installed)
            || self.bindings_changed(previous)
            || self.modules != previous.modules
            || self.runtime_status.len() != previous.runtime_status.len()
            || self.runtime_status.iter().any(|(id, old)| {
                previous
                    .runtime_status
                    .get(id)
                    .is_none_or(|new| old.generation != new.generation)
            })
    }

    fn bindings_changed(&self, previous: &Self) -> bool {
        let next = &self.command_instances;
        let old = &previous.command_instances;
        if Arc::ptr_eq(next, old) {
            return false;
        }
        next.len() != old.len()
            || next.iter().any(|(key, instance)| {
                old.get(key).is_none_or(|prior| {
                    !Arc::ptr_eq(instance, prior) && !instance.same_bindings(prior)
                })
            })
    }

    pub fn registered_commands(
        &self,
        project: u64,
    ) -> impl Iterator<Item = RegisteredCommand> + '_ {
        self.installed
            .iter()
            .filter(|record| record.enabled)
            .flat_map(move |record| {
                let namespace = record.release.manifest.identity().namespace();
                let dynamic_owner = namespace.clone();
                record
                    .release
                    .manifest
                    .commands
                    .iter()
                    .map(|command| (0, command))
                    .chain(self.dynamic_commands(project, dynamic_owner))
                    .filter_map(move |(registered, declaration)| {
                        let key = Key {
                            namespace: namespace.clone(),
                            instance: Instance {
                                project,
                                module: declaration.module.clone(),
                            },
                        };
                        if self.modules.get(&key) != Some(&State::Ready) {
                            return None;
                        }
                        let generation = self.runtime_status.get(&namespace)?.generation;
                        let instance = self.command_instances.get(&key)?;
                        if instance.generation != generation
                            || record.release.digest != instance.digest
                        {
                            return None;
                        }
                        Some(RegisteredCommand::new(
                            key,
                            record,
                            declaration,
                            generation,
                            instance,
                            registered,
                        ))
                    })
            })
    }
}

impl RegisteredCommand {
    fn new(
        key: Key,
        record: &Installed,
        declaration: &CommandDecl,
        generation: u64,
        instance: &InstanceCommands,
        registered: u64,
    ) -> Self {
        let release = &record.release;
        Self {
            key,
            generation,
            declaration: declaration.clone(),
            digest: release.digest.clone(),
            opened: instance.opened,
            registered,
            shortcut_order: if registered == 0 {
                instance.manifest_shortcuts.get(&declaration.id).copied()
            } else {
                Some(registered)
            },
            title: release
                .command_title(declaration, crate::i18n::locale().tag())
                .into(),
            grants: record.grants.clone(),
            access: release.manifest.command_access(declaration),
            contract: release.manifest.command_contract(),
        }
    }

    pub fn id(&self) -> String {
        command_id(&self.key.namespace, &self.declaration.id)
    }

    pub fn key(&self) -> &Key {
        &self.key
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn requires_trust(&self) -> bool {
        self.grants.contains(&Permission::RunTool)
    }
    pub fn declaration(&self) -> &CommandDecl {
        &self.declaration
    }

    /// Session ordering for equal keys and overlapping Leader paths.
    pub fn shortcut_order(&self) -> Option<u64> {
        self.shortcut_order
    }

    pub fn is_current(&self, view: &View) -> bool {
        view.modules.get(&self.key) == Some(&State::Ready)
            && view
                .runtime_status
                .get(&self.key.namespace)
                .is_some_and(|status| status.generation == self.generation)
            && view
                .command_instances
                .get(&self.key)
                .is_some_and(|instance| {
                    instance.opened == self.opened
                        && instance.generation == self.generation
                        && (self.registered == 0
                            || instance
                                .dynamic
                                .get(&self.declaration.id)
                                .is_some_and(|(serial, _)| *serial == self.registered))
                })
            && view.installed.iter().any(|record| self.matches(record))
    }

    pub(super) fn matches(&self, record: &Installed) -> bool {
        record.enabled
            && record.release.digest == self.digest
            && record.grants == self.grants
            && record.release.manifest.identity().namespace() == self.key.namespace
            && (self.registered != 0
                || record.release.manifest.commands.contains(&self.declaration))
    }

    pub fn definition(&self) -> Definition {
        if let Some(preview) = &self.declaration.preview {
            let mut definition = Definition::new(&self.title, TargetKind::Document)
                .owner(Owner::Plugin(self.key.namespace.clone()))
                .visibility(Visibility::Workspace)
                .sources([OriginKind::User, OriginKind::Composite, OriginKind::Macro])
                .risk(Risk::Low)
                .returns(Type::Unit);
            if preview.repeat {
                definition = definition.repeat(crate::commands::Repeat::Allowed);
            }
            for grant in &self.grants {
                definition = definition.permission(permission_name(*grant));
            }
            return definition;
        }
        let mut definition = Definition::new(&self.title, TargetKind::Document)
            .owner(Owner::Plugin(self.key.namespace.clone()))
            .history(History::Conditional("document".into()))
            .risk(Risk::Medium);
        if self.contract {
            let public = self.declaration.api.as_ref().is_some_and(|api| api.public);
            let visibility = match self.access {
                Access::Internal => Visibility::Internal,
                _ if !public => Visibility::Workspace,
                _ => Visibility::Public,
            };
            let mut sources = vec![OriginKind::User, OriginKind::Composite, OriginKind::Plugin];
            if self.access != Access::User {
                sources.extend([OriginKind::Background, OriginKind::Macro]);
            }
            definition = definition.visibility(visibility).sources(sources);
            // Confirmation and delegated authorization both cover the real release grants.
            for grant in &self.grants {
                definition = definition.permission(permission_name(*grant));
            }
            if self.grants.iter().any(|grant| {
                matches!(
                    grant,
                    Permission::RunTool
                        | Permission::ChangeFiles
                        | Permission::Network
                        | Permission::Credentials
                )
            }) {
                definition = definition.risk(Risk::High);
            }
        }
        definition = definition.returns(if self.contract {
            self.declaration
                .api
                .as_ref()
                .map_or(Type::Unit, |api| command_type(api.result))
        } else {
            Type::Json
        });
        if let Some(api) = &self.declaration.api {
            for alias in &api.aliases {
                definition = definition.alias(Alias::new(
                    command_id(&self.key.namespace, alias),
                    json!({}),
                ));
            }
            for field in &api.parameters {
                let mut parameter = Parameter::new(&field.name, command_type(field.kind));
                if let Some(default) = &field.default {
                    parameter = parameter.default_value(default.clone());
                } else if field.optional {
                    parameter = parameter.optional();
                }
                definition = definition.parameter(parameter);
            }
        }
        definition
    }

    /// A guest may only expose an operation within the authority of its original caller.
    pub fn authorize(&self, call: &Call) -> CommandResult<()> {
        let mut guest = false;
        for origin in call.chain() {
            if let Origin::Plugin(owner) = origin {
                guest = true;
                if owner != &self.key.namespace
                    && (!self.declaration.api.as_ref().is_some_and(|api| api.public)
                        || !call.permits("collaborate"))
                {
                    return Err(Failure::denied("not_visible"));
                }
            }
        }
        if (guest && !call.permits("execute_commands"))
            || self
                .grants
                .iter()
                .any(|grant| !call.permits(&permission_name(*grant)))
        {
            return Err(Failure::denied("permission_denied"));
        }
        if self.declaration.preview.is_some() {
            if guest || !self.grants.contains(&Permission::ReadDocument) {
                return Err(Failure::denied("permission_denied"));
            }
        } else if self.contract
            && self.access == Access::User
            && !matches!(call.origin(), Origin::User(_))
        {
            return Err(Failure::denied("source_denied"));
        }
        Ok(())
    }

    pub fn invoke(
        &self,
        call: Call,
        mut arguments: Value,
        context: Value,
        reply: async_channel::Sender<Result<CallResult, String>>,
    ) -> super::Action {
        let argument = if self.contract {
            if let Some(context) = context.get("context") {
                arguments["context"] = context.clone();
            }
            arguments
        } else {
            context
        };
        super::Action::InvokeCommand(Box::new(CommandInvocation {
            command: self.clone(),
            call,
            argument,
            reply,
        }))
    }
}

use crate::commands::{CommandResult, Failure, Origin};
use nanobug_plugin_sdk::commands::Target;

fn permission_name(grant: Permission) -> String {
    serde_json::to_value(grant)
        .expect("permission enum")
        .as_str()
        .expect("permission name")
        .to_owned()
}

/// The guest identifies only its desired destination. The supervisor fills all authority.
pub struct CommandRequest {
    pub(super) caller: RegisteredCommand,
    pub(super) parent: Call,
    pub(super) target: Target,
    pub(super) arguments: Value,
    pub(super) deadline: std::time::Instant,
}

impl CommandRequest {
    /// Resolve names through installed records. The caller can neither choose another project
    /// nor promote a private action into a public command by knowing its canonical string.
    pub fn resolve(&self, view: &View) -> CommandResult<(String, Value, Call)> {
        if self.parent.cancellation().is_cancelled() {
            return Err(Failure::cancelled());
        }
        if self.deadline <= std::time::Instant::now() {
            return Err(Failure::failed("command_timeout"));
        }
        if !self.caller.is_current(view) {
            return Err(Failure::unavailable("stale_plugin_command"));
        }
        let grants = &self.caller.grants;
        if !grants.contains(&Permission::ExecuteCommands) {
            return Err(Failure::denied("permission_denied"));
        }
        let mut rights: Vec<String> = grants.iter().copied().map(permission_name).collect();
        if grants.contains(&Permission::ReadDocument) {
            rights.push("buffer.pin".into());
            if grants.contains(&Permission::EditDocument)
                && grants.contains(&Permission::ChangeFiles)
            {
                rights.push("file.save".into());
            }
        }
        let namespace = &self.caller.key.namespace;
        let call = self.parent.child(Origin::Plugin(namespace.clone()), rights);
        if !call.permits("execute_commands") {
            return Err(Failure::denied("permission_denied"));
        }
        if call.chain().count() > 16 {
            return Err(Failure::denied("command_depth"));
        }
        let id = match &self.target {
            Target::Host { id } => id.clone(),
            Target::Local { id } => command_id(namespace, id),
            Target::Peer { name, plugin, id } => {
                if !call.permits("collaborate") {
                    return Err(Failure::denied("permission_denied"));
                }
                let peer = super::Identity::new(name.clone(), plugin.clone())
                    .map_err(|_| Failure::failed("invalid_id"))?
                    .namespace();
                if namespace == &peer {
                    return Err(Failure::denied("command_cycle"));
                }
                command_id(&peer, id)
            }
        };
        if id.len() > 256 || !self.arguments.is_object() {
            return Err(Failure::failed("invalid_arguments"));
        }
        Ok((id, self.arguments.clone(), call))
    }

    pub fn accepts(&self, definition: &Definition) -> CommandResult<()> {
        if definition.result.is_sensitive()
            || definition.parameters.iter().any(|p| p.kind.is_sensitive())
        {
            return Err(Failure::denied("sensitive_command_denied"));
        }
        let permitted = match (&self.target, &definition.owner) {
            (Target::Host { .. }, Owner::Host) => definition.visibility == Visibility::Public,
            (Target::Local { .. }, Owner::Plugin(owner)) => owner == &self.caller.key.namespace,
            (Target::Peer { .. }, Owner::Plugin(_)) => definition.visibility == Visibility::Public,
            _ => false,
        };
        if !permitted {
            return Err(Failure::denied("not_visible"));
        }
        if definition.id==self.caller.id()
            || self.parent.chain().any(|origin|matches!((origin,&definition.owner),(Origin::Plugin(previous),Owner::Plugin(owner)) if previous==owner)) {
            return Err(Failure::denied("command_cycle"));
        }
        Ok(())
    }
}
