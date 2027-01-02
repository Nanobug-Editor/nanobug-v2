//! Common validation for archive declarations and instance-owned commands.
use super::{CommandDecl, Manifest, valid_id};
use crate::commands::Type;
use anyhow::{Result, ensure};
use nanobug_plugin_sdk::commands::{Access, CONTRACT, Kind};
use std::collections::BTreeSet;

/// Stable for the same canonical plugin name and ID, across projects and installations.
pub fn command_id(namespace: &str, local: &str) -> String {
    format!("{namespace}.{local}")
}

/// Identify a package-qualified command without looking up a live registration.
pub fn command_namespace(id: &str) -> Option<&str> {
    let (owner, local) = id.split_once('.')?;
    (owner.len() == 64
        && owner.bytes().all(|byte| byte.is_ascii_hexdigit())
        && super::valid_id(local))
    .then_some(owner)
}

pub(crate) fn command_type(kind: Kind) -> Type {
    match kind {
        Kind::Unit => Type::Unit,
        Kind::Bool => Type::Bool,
        Kind::String => Type::String,
        Kind::Integer => Type::Integer,
        Kind::Unsigned => Type::Unsigned,
        Kind::Number => Type::Number,
        Kind::Json => Type::Json,
    }
}

impl CommandDecl {
    pub fn aliases(&self) -> impl Iterator<Item = &String> {
        self.api.iter().flat_map(|api| &api.aliases)
    }
}

impl Manifest {
    pub fn command_contract(&self) -> bool {
        self.experiments
            .get("commands")
            .is_some_and(|v| v == CONTRACT)
    }

    /// The old format explicitly contributed user actions, never a public peer service.
    pub fn command_access(&self, command: &CommandDecl) -> Access {
        if command.preview.is_some() {
            Access::User
        } else if self.command_contract() {
            command
                .api
                .as_ref()
                .map_or(Access::Internal, |api| api.access)
        } else {
            Access::User
        }
    }

    pub(crate) fn validate_command(&self, command: &CommandDecl) -> Result<()> {
        if let Some(preview) = &command.preview {
            ensure!(
                self.commands.len() <= 256
                    && command.id.len() <= 96
                    && command.module.len() <= 96
                    && !command.title.trim().is_empty()
                    && command.title.len() <= 512
                    && !command.title.chars().any(char::is_control)
                    && command.contexts.is_empty()
                    && command.key.is_none()
                    && command.api.is_none()
                    && !command.context_menu
                    && command.activity_icon.is_none()
                    && preview.keys.len() <= 16
                    && preview
                        .keys
                        .iter()
                        .all(|k| k.len() <= 128 && !k.chars().any(char::is_control))
                    && self.modules.iter().any(|m| m.id == command.module
                        && m.provides.contains(&super::Provider::Preview)),
                "Invalid preview command or missing preview provider"
            );
            return Ok(());
        }
        if !self.command_contract() {
            ensure!(
                command.api.is_none(),
                "Command metadata requires commands-1"
            );
            return Ok(());
        }
        let local = |name: &str| name.len() <= 96 && valid_id(name);
        ensure!(
            local(&command.id)
                && !command.title.trim().is_empty()
                && command.title.len() <= 512
                && !command.title.chars().any(char::is_control)
                && command
                    .key
                    .as_ref()
                    .is_none_or(|key| key.len() <= 64 && key.is_ascii()),
            "Invalid command declaration"
        );
        if self.command_access(command) == Access::Internal {
            ensure!(
                command.key.is_none()
                    && !command.context_menu
                    && command.activity_icon.is_none()
                    && !command.api.as_ref().is_some_and(|api| api.public),
                "An internal command cannot be exported"
            );
        }
        if let Some(api) = &command.api {
            let mut names = BTreeSet::new();
            ensure!(
                api.aliases.len() <= 16
                    && api.aliases.iter().all(|a| local(a))
                    && api.parameters.len() <= 32
                    && serde_json::to_vec(api)?.len() <= 16 * 1024,
                "Invalid command metadata"
            );
            for parameter in &api.parameters {
                let name = &parameter.name;
                ensure!(
                    !name.is_empty()
                        && name.len() <= 64
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                        && !matches!(
                            name.as_str(),
                            "context" | "origin" | "permissions" | "grants" | "target"
                        )
                        && names.insert(name)
                        && parameter.kind != Kind::Unit
                        && parameter
                            .default
                            .as_ref()
                            .is_none_or(|v| command_type(parameter.kind).accepts(v)),
                    "Invalid command parameter"
                );
            }
        }
        Ok(())
    }
}
