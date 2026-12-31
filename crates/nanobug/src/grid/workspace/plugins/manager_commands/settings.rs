//! Only the displayed release and draft can receive a setting from this prompt.
use super::*;
use crate::grid::workspace::plugins::{Action, ConfigEdit, ConfigScope, Rule, Target};
use nanobug::plugins::session::{ConfigTarget, CredentialTarget};

type SettingCommand = Command<NoArgs, ()>;
const EDIT_SETTING: SettingCommand = Command::new("plugins.edit_setting");
const EDIT_RULE: SettingCommand = Command::new("plugins.edit_rule");
const EDIT_SOURCE: SettingCommand = Command::new("plugins.edit_source");
const TOGGLE_BUILD: SettingCommand = Command::new("plugins.toggle_build");
const BUILD: SettingCommand = Command::new("plugins.build_development");
const INSPECT_DEVELOPMENT: SettingCommand = Command::new("plugins.inspect_development");
const DELETE: SettingCommand = Command::new("plugins.delete_credential");
const APPLY: SettingCommand = Command::new("plugins.apply");
const FORMATTER: SettingCommand = Command::new("plugins.choose_formatter");
const FORMAT_ON_SAVE: SettingCommand = Command::new("plugins.toggle_format_on_save");
const SAVE_CHECK: SettingCommand = Command::new("plugins.toggle_save_check");
const CONVERT: SettingCommand = Command::new("plugins.convert_setting");
const RESTORE: SettingCommand = Command::new("plugins.restore_values");
const USE_EXTERNAL: SettingCommand = Command::new("plugins.use_external_config");
const KEEP_LOCAL: SettingCommand = Command::new("plugins.keep_local_config");

pub(super) fn register(registry: &mut HostRegistry) -> CommandResult<()> {
    for (cmd, title) in [
        (EDIT_SETTING, "edit_setting"),
        (EDIT_RULE, "edit_rule"),
        (EDIT_SOURCE, "edit_source"),
        (INSPECT_DEVELOPMENT, "inspect_development"),
    ] {
        registry.register(
            cmd,
            definition(cmd.id, format!("plugin_controls.{title}"))
                .sources([OriginKind::User])
                .risk(Risk::Medium)
                .history(History::Irreversible),
            move |ws, req, _| {
                if !genuine(req) {
                    return Err(Failure::denied("user_confirmation_required"));
                }
                check(
                    ws.manager_ready()
                        && ws.plugins.composition.is_empty()
                        && ws
                            .setting_prompt_command()
                            .is_some_and(|actual| actual.id == cmd.id),
                )
            },
            |ws, ui, req, _| ws.save_setting_prompt(req, ui),
        )?;
    }
    for (cmd, title) in [
        (APPLY, "plugin_manager.apply"),
        (FORMATTER, "plugin_controls.choose_formatter"),
        (FORMAT_ON_SAVE, "plugin_controls.toggle_format_on_save"),
        (SAVE_CHECK, "plugin_controls.toggle_save_check"),
        (CONVERT, "plugin_controls.convert_setting"),
        (RESTORE, "plugin_manager.restore_values"),
        (USE_EXTERNAL, "plugin_manager.compare_use_external"),
        (KEEP_LOCAL, "plugin_manager.compare_keep_draft"),
        (BUILD, "plugin_manager.build_reload"),
        (TOGGLE_BUILD, "plugin_controls.toggle_build"),
        (DELETE, "plugin_manager.remove_credential"),
    ] {
        let def = definition(cmd.id, title)
            .sources([OriginKind::User])
            .history(History::Irreversible);
        let def = if cmd.id == DELETE.id {
            def.risk(Risk::High).confirm_each_time()
        } else {
            def.risk(Risk::Medium)
        };
        registry.register(
            cmd,
            def,
            move |ws, req, _| {
                if !genuine(req) {
                    return Err(Failure::denied("user_confirmation_required"));
                }
                check(
                    ws.manager_ready()
                        && ws
                            .setting_row_command()
                            .is_some_and(|actual| actual.id == cmd.id)
                        && (cmd.id != DELETE.id || ws.selected_credential().is_some()),
                )
            },
            |ws, ui, req, _| ws.run_setting_row(req, ui),
        )?;
    }
    Ok(())
}

impl Workspace {
    pub(super) fn selected_credential(&self) -> Option<CredentialTarget> {
        let Target::Action(Action::DeleteCredential {
            namespace,
            slot: Some(slot),
        }) = self.selected_manager_action()?
        else {
            return None;
        };
        let session = self.plugins.session.as_ref()?.view();
        let current = session
            .installed
            .iter()
            .find(|r| r.release.manifest.identity().namespace() == namespace)?;
        let target = CredentialTarget {
            namespace,
            digest: current.release.digest.clone(),
            slot,
        };
        (target.allows(current)
            && self
                .plugins
                .view
                .installed
                .iter()
                .any(|record| target.allows(record)))
        .then_some(target)
    }

    pub(super) fn setting_row_command(&self) -> Option<SettingCommand> {
        if !matches!(self.plugin_manager_mode(), "detail" | "browse") {
            return None;
        }
        match self.selected_manager_action()? {
            Target::Action(Action::EditConfig(_, edit)) => match edit {
                ConfigEdit::Formatter { .. } => Some(FORMATTER),
                ConfigEdit::ToggleFormatOnSave(_) => Some(FORMAT_ON_SAVE),
                ConfigEdit::SetSaveHook { .. } => Some(SAVE_CHECK),
                ConfigEdit::Setting { .. } => Some(CONVERT),
                ConfigEdit::Restore { .. } => Some(RESTORE),
                _ => None,
            },
            Target::Action(Action::ResolveConfig(_, _, external)) => {
                Some(if external { USE_EXTERNAL } else { KEEP_LOCAL })
            }
            Target::Action(Action::ApplyConfig(_)) => Some(APPLY),
            Target::Action(Action::BuildDevelopment(_)) => Some(BUILD),
            Target::Action(Action::SetDeveloperSettings(..)) => Some(TOGGLE_BUILD),
            Target::Action(Action::DeleteCredential { .. }) => Some(DELETE),
            _ => None,
        }
    }

    pub(in crate::grid::workspace::plugins) fn selected_config_target(
        &self,
        scope: ConfigScope,
    ) -> Option<ConfigTarget> {
        let plugins = &self.plugins;
        let namespace = plugins.manager.detail.as_deref()?;
        let record = plugins
            .view
            .installed
            .iter()
            .find(|record| record.release.manifest.identity().namespace() == namespace)?;
        let revision = plugins.view.configurations.get(&scope)?.revision;
        Some(ConfigTarget {
            namespace: namespace.into(),
            digest: record.release.digest.clone(),
            scope,
            revision,
        })
    }

    fn run_setting_row(&mut self, req: &Invocation, ui: Ui<'_, '_, Self>) -> Execution<()> {
        let operation = match self.selected_manager_action() {
            Some(Target::Action(Action::EditConfig(scope, edit))) => self
                .selected_config_target(scope)
                .map(|target| PackageOperation::EditConfig(target, Box::new(edit))),
            Some(Target::Action(Action::ResolveConfig(scope, revision, external))) => self
                .plugins
                .manager
                .comparison
                .as_ref()
                .map(|comparison| &comparison.target)
                .filter(|target| {
                    target.scope == scope
                        && target.revision == revision
                        && self.plugins.manager.detail.as_ref() == Some(&target.namespace)
                })
                .map(|target| PackageOperation::ResolveConfig(target.clone(), external)),
            Some(Target::Action(Action::BuildDevelopment(namespace))) => self
                .selected_config_target(ConfigScope::AllProjects)
                .filter(|target| target.namespace == namespace)
                .and_then(|target| {
                    let settings = self
                        .plugins
                        .view
                        .developer_settings
                        .get(&namespace)?
                        .clone();
                    Some(PackageOperation::BuildDevelopment(target, settings))
                }),
            Some(Target::Action(Action::SetDeveloperSettings(namespace, settings))) => self
                .selected_config_target(ConfigScope::AllProjects)
                .filter(|target| target.namespace == namespace)
                .map(|target| {
                    let original = self
                        .plugins
                        .view
                        .developer_settings
                        .get(&namespace)
                        .cloned()
                        .unwrap_or_default();
                    PackageOperation::DeveloperSettings {
                        target,
                        original,
                        settings,
                    }
                }),
            Some(Target::Action(Action::ApplyConfig(scope))) => self
                .selected_config_target(scope)
                .map(PackageOperation::ApplyConfig),
            Some(Target::Action(Action::DeleteCredential { .. })) => self
                .selected_credential()
                .map(PackageOperation::DeleteCredential),
            _ => None,
        };
        let Some(operation) = operation else {
            return Execution::failure(Failure::unavailable("configuration_changed"));
        };
        let task = self.request_package(operation, req);
        self.plugin_refresh(ui.window, ui.cx);
        task
    }

    pub(super) fn setting_prompt_command(&self) -> Option<SettingCommand> {
        match self.plugins.manager.prompt.as_ref()?.kind {
            Prompt::Setting { .. } => Some(EDIT_SETTING),
            Prompt::Development if self.plugins.view.development => Some(INSPECT_DEVELOPMENT),
            Prompt::DevSource { .. } if self.plugins.view.development => Some(EDIT_SOURCE),
            Prompt::Rule { .. } => Some(EDIT_RULE),
            _ => None,
        }
    }

    fn config_target_current(&self, target: &ConfigTarget) -> bool {
        let plugins = &self.plugins;
        plugins.manager.detail.as_deref() == Some(&target.namespace)
            && plugins.scope() == Some(target.scope)
            && plugins
                .view
                .configurations
                .get(&target.scope)
                .is_some_and(|view| view.revision == target.revision)
            && plugins.view.installed.iter().any(|record| {
                record.release.manifest.identity().namespace() == target.namespace
                    && record.release.digest == target.digest
            })
    }

    fn save_setting_prompt(&mut self, req: &Invocation, ui: Ui<'_, '_, Self>) -> Execution<()> {
        let Some(input) = self.plugins.manager.prompt.as_ref() else {
            return Execution::failure(Failure::unavailable("plugin_input_missing"));
        };
        if matches!(input.kind, Prompt::Development) {
            let path = std::path::PathBuf::from(input.value.trim().trim_matches('"'));
            self.plugins.manager.prompt = None;
            self.plugin_refresh(ui.window, ui.cx);
            return self.request_package(PackageOperation::InspectDevelopment(path), req);
        }
        if let Prompt::DevSource { target, settings } = &input.kind {
            if !self.config_target_current(target) {
                return Execution::failure(Failure::unavailable("configuration_changed"));
            }
            let mut next = settings.clone();
            let value = input.value.trim().trim_matches('"');
            next.source = (!value.is_empty()).then(|| std::path::PathBuf::from(value));
            if next.source.as_ref().is_some_and(|path| !path.is_absolute()) {
                return self.invalid_manager_input(req, "plugin_manager.invalid_cargo_path", ui);
            }
            if next.source.is_none() {
                next.automatic = false;
            }
            let op = PackageOperation::DeveloperSettings {
                target: target.clone(),
                original: settings.clone(),
                settings: next,
            };
            let task = self.request_package(op, req);
            self.plugin_refresh(ui.window, ui.cx);
            return task;
        }
        let (target, edit) = match &input.kind {
            Prompt::Rule {
                target,
                owner,
                module,
            } => {
                let value = match input.value.trim() {
                    "" | "inherit" => None,
                    "true" => Some(Rule::Always),
                    "false" => Some(Rule::Never),
                    _ => Some(Rule::Script(input.value.clone())),
                };
                (
                    target,
                    ConfigEdit::Rule {
                        owner: owner.clone(),
                        module: module.clone(),
                        value,
                    },
                )
            }
            Prompt::Setting {
                target,
                owner,
                id,
                renamed_from,
                original,
            } => {
                let value = if matches!(input.value.trim(), "inherit" | "") {
                    None
                } else if let Ok(parsed) = serde_json::from_str(&input.value) {
                    Some(parsed)
                } else {
                    return self.invalid_manager_input(req, "plugin_manager.invalid_json", ui);
                };
                (
                    target,
                    ConfigEdit::Setting {
                        owner: owner.clone(),
                        id: id.clone(),
                        renamed_from: renamed_from.clone(),
                        original: original.clone(),
                        value,
                    },
                )
            }
            _ => return Execution::failure(Failure::unavailable("plugin_input_missing")),
        };
        if !self.config_target_current(target) {
            return Execution::failure(Failure::unavailable("configuration_changed"));
        }
        let task = self.request_package(
            PackageOperation::EditConfig(target.clone(), Box::new(edit)),
            req,
        );
        self.plugin_refresh(ui.window, ui.cx);
        task
    }
}
