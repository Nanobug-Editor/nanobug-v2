//! Preference changes are explicit user commands. Selecting a profile never sets Vim.
use super::{
    Workspace,
    config::{Entry, Location},
    storage::Change,
};
use nanobug::commands::{
    Alias, CommandResult, Definition, Execution, Failure, OriginKind, Parameter, Risk, TargetKind,
    Type, Ui, declare_commands,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Scope {
    Global,
    Project,
}

impl Scope {
    fn available(self, ws: &Workspace) -> CommandResult<()> {
        if ws.keymap.config.writable(matches!(self, Self::Project)) {
            Ok(())
        } else {
            Err(Failure::unavailable("keymap_scope_unavailable"))
        }
    }

    fn save(
        self,
        ws: &mut Workspace,
        ui: Ui<'_, '_, Workspace>,
        field: &str,
        value: Option<toml_edit::Value>,
    ) -> Execution<()> {
        match ws.keymap.config.preference(
            ws.command_registry(),
            matches!(self, Self::Project),
            field,
            value,
        ) {
            Ok(()) => {
                let changed = match self {
                    Scope::Global => Change::SETTINGS,
                    Scope::Project => Change::PROJECT,
                };
                ws.refresh_keymap_part(changed, ui.window, ui.cx);
                Execution::success(())
            }
            Err(_) => Execution::failure(Failure::failed("keymap_write_failed")),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Select {
    scope: Scope,
    profile: String,
}

#[derive(Serialize, Deserialize)]
struct Reset {
    scope: Scope,
}

#[derive(Serialize, Deserialize)]
struct Vim {
    scope: Scope,
    #[serde(skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
}

#[derive(Serialize, Deserialize)]
struct Edit {
    scope: Location,
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    binding: Option<Entry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bindings: Option<Vec<Entry>>,
}

impl Edit {
    fn prepare(&self, ws: &Workspace) -> CommandResult<super::config::edit::PreparedKeymap> {
        let next = if let Some(entries) = &self.bindings {
            if self.index.is_some() || self.binding.is_some() {
                return Err(Failure::unavailable("ambiguous_binding_edit"));
            }
            entries.clone()
        } else {
            let mut entries = ws.keymap_bindings(self.scope)?.to_vec();
            match (self.index, self.binding.as_ref()) {
                (Some(i), Some(entry)) if i < entries.len() => entries[i] = entry.clone(),
                (Some(i), None) if i < entries.len() => {
                    entries.remove(i);
                }
                (None, Some(entry)) => entries.push(entry.clone()),
                _ => return Err(Failure::unavailable("invalid_binding_index")),
            }
            entries
        };
        ws.prepare_keymap_bindings(self.scope, next)
    }
}

fn setting(name: &str) -> Definition {
    Definition::new(name, TargetKind::Global)
        .sources([OriginKind::User])
        .parameter(
            Parameter::new("scope", Type::choices(["global", "project"])).default_value("global"),
        )
        .permission("keymap.write")
        .risk(Risk::Medium)
}

fn vim_setting() -> Definition {
    let mut definition =
        setting("commands.set_vim").parameter(Parameter::new("enabled", Type::Bool).optional());
    for (id, title, args) in [
        (
            "keymap.enable_vim",
            "commands.enable_vim",
            json!({"enabled":true}),
        ),
        (
            "keymap.disable_vim",
            "commands.disable_vim",
            json!({"enabled":false}),
        ),
        (
            "keymap.enable_project_vim",
            "commands.enable_project_vim",
            json!({"scope":"project","enabled":true}),
        ),
        (
            "keymap.disable_project_vim",
            "commands.disable_project_vim",
            json!({"scope":"project","enabled":false}),
        ),
        (
            "keymap.inherit_project_vim",
            "commands.inherit_project_vim",
            json!({"scope":"project"}),
        ),
    ] {
        definition = definition
            .alias(Alias::new(id, args.clone()))
            .preset_name(args, title);
    }
    definition
}

declare_commands! {
    pub(in crate::grid::workspace) fn register_commands(registry: &mut crate::grid::workspace::command_bus::HostRegistry) {
        const SELECT: Command<Select, ()> = "keymap.select_profile" {
            definition: setting("commands.select_profile").parameter(Parameter::new("profile", Type::String)),
            available: |ws, _, args| {
                args.scope.available(ws)?;
                if ws.keymap_profiles().any(|id| id == args.profile) {
                    Ok(())
                } else {
                    Err(Failure::unavailable("profile_unavailable"))
                }
            },
            handler: |ws, ui, _, args| args.scope.save(ws, ui, "profile", Some(args.profile.into())),
        }
        const SET_VIM: Command<Vim, ()> = "keymap.set_vim" {
            definition: vim_setting(),
            available: |ws, _, args| args.scope.available(ws),
            handler: |ws, ui, _, args| args.scope.save(ws, ui, "vim", args.enabled.map(Into::into)),
        }
        const RESET: Command<Reset, ()> = "keymap.reset_profile" {
            definition: setting("commands.reset_profile"),
            available: |ws, _, args| args.scope.available(ws),
            handler: |ws, ui, _, args| args.scope.save(ws, ui, "profile", None),
        }
        const EDIT: Command<Edit, ()> = "keymap.edit" {
            definition: Definition::new("commands.edit_keymap", TargetKind::Global)
                .sources([OriginKind::User])
                .parameter(Parameter::new("scope", Type::choices(["global","project","session"])).default_value("global"))
                .parameter(Parameter::new("index", Type::Unsigned).optional())
                .parameter(Parameter::new("binding", Type::Json).optional())
                .parameter(Parameter::new("bindings", Type::List(Box::new(Type::Json))).optional())
                .permission("keymap.write")
                .risk(Risk::Medium),
            available: |ws, _, args| args.prepare(ws).map(|_| ()),
            handler: |ws, ui, _, args| Execution::ready(args.prepare(ws).and_then(|plan| ws.commit_keymap(plan, ui.window, ui.cx))),
        }
    }
}
