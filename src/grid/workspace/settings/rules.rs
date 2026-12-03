//! Map module activation overrides to scoped settings pages and reversible writes.

use super::plugins::WriteIntent;
use crate::grid::{
    windows::settings::{Choice, Field, Kind, Page},
    workspace::plugins::settings_data::{Data, Source, StoredRule},
};
use anyhow::{Context, Result, ensure};
use nanobug::{
    i18n,
    plugins::session::{ConfigScope, Rule, RulePatch, SettingsCatalog, SettingsWrite},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Resolve the two supported rule scopes to stable localization keys.
fn scope_label(scope: &str) -> &'static str {
    i18n::text(if scope == "global" {
        "settings_plugins.global"
    } else {
        "settings_plugins.project"
    })
}

/// Choices mirror the existing rule representation, with absence retaining inheritance.
fn modes() -> Kind {
    Kind::Select(
        [
            ("inherit", "settings_plugins.rule_inherit"),
            ("always", "settings_plugins.rule_always"),
            ("never", "settings_plugins.rule_never"),
            ("script", "settings_plugins.rule_script"),
        ]
        .into_iter()
        .map(|(id, label)| Choice {
            id: id.into(),
            label: i18n::text(label).into(),
        })
        .collect(),
    )
}

/// Return the selector value for the stored override without resolving inheritance.
fn mode(rule: &Option<Rule>) -> &'static str {
    match rule {
        None => "inherit",
        Some(Rule::Always) => "always",
        Some(Rule::Never) => "never",
        Some(Rule::Script(_)) => "script",
    }
}

/// Provide an editable function body for every existing boolean or script representation.
fn script(rule: Option<&Rule>, fallback: &str) -> String {
    match rule {
        Some(Rule::Always) => "return true;".into(),
        Some(Rule::Never) => "return false;".into(),
        Some(Rule::Script(source)) => source.clone(),
        None => fallback.into(),
    }
}

/// Build global and shared-project pages for each declared module, preserving opening snapshots.
pub(super) fn pages(
    project: Option<u64>,
    catalog: &SettingsCatalog,
    sources: &mut BTreeMap<String, Source>,
) -> Vec<Page> {
    let mut pages = Vec::new();
    for installed in catalog.installed.iter() {
        let manifest = &installed.release.manifest;
        let namespace = manifest.identity().namespace();
        let name = if catalog
            .installed
            .iter()
            .filter(|item| item.release.manifest.name == manifest.name)
            .count()
            > 1
        {
            format!("{} ({})", manifest.name, manifest.id)
        } else {
            manifest.name.clone()
        };
        let mut scopes = vec![("global", ConfigScope::AllProjects)];
        if let Some(project) = project {
            scopes.push(("project", ConfigScope::Project(project)));
        }
        for (scope_name, scope) in scopes {
            let owner = catalog
                .scopes
                .get(&scope)
                .and_then(|config| config.plugin(&namespace));
            for module in &manifest.modules {
                let id = format!("plugin.{namespace}.rules.{scope_name}.{}", module.id);
                let path = vec![
                    i18n::text("settings_plugins.root").into(),
                    name.clone(),
                    i18n::text("settings_plugins.rules").into(),
                    scope_label(scope_name).into(),
                    module.id.clone(),
                ];
                let bundled = catalog
                    .rule_sources
                    .get(&namespace)
                    .and_then(|modules| modules.get(&module.id));
                let bundled = match bundled {
                    Some(Ok(source)) => source.as_str(),
                    Some(Err(error)) => {
                        pages.push(Page {
                            id,
                            path,
                            fields: vec![Field {
                                id: "error".into(),
                                label: String::new(),
                                kind: Kind::Notice,
                                value: json!(error),
                                default: json!(error),
                            }],
                        });
                        continue;
                    }
                    None => "return true;",
                };
                let global = (scope != ConfigScope::AllProjects)
                    .then(|| {
                        catalog
                            .scopes
                            .get(&ConfigScope::AllProjects)?
                            .plugin(&namespace)?
                            .rules
                            .get(&module.id)
                    })
                    .flatten();
                let template = script(global, bundled);
                let opening = owner.and_then(|owner| owner.rules.get(&module.id)).cloned();
                let code = script(opening.as_ref(), &template);
                let fields = vec![
                    Field {
                        id: "mode".into(),
                        label: i18n::text("settings_plugins.rule_mode").into(),
                        kind: modes(),
                        value: json!(mode(&opening)),
                        default: json!("inherit"),
                    },
                    Field {
                        id: "script".into(),
                        label: i18n::text("settings_plugins.rule_source").into(),
                        kind: Kind::Code,
                        value: json!(code),
                        default: json!(template),
                    },
                ];
                sources.insert(
                    id.clone(),
                    Source {
                        namespace: namespace.clone(),
                        digest: installed.release.digest.clone(),
                        data: Data::Rule(StoredRule {
                            scope,
                            module: module.id.clone(),
                            owner_was_absent: owner.is_none(),
                            previous: opening.clone(),
                            applied: opening.clone(),
                            opening,
                            script: code,
                            template,
                            bundled: bundled.into(),
                        }),
                    },
                );
                pages.push(Page { id, path, fields });
            }
        }
    }
    pages
}

/// Refresh host-owned labels without replacing the source being edited.
pub(super) fn relabel(page: &mut Page) -> bool {
    let Some((_, suffix)) = page.id.split_once(".rules.") else {
        return false;
    };
    let Some((scope, _)) = suffix.split_once('.') else {
        return false;
    };
    page.path[0] = i18n::text("settings_plugins.root").into();
    page.path[2] = i18n::text("settings_plugins.rules").into();
    page.path[3] = scope_label(scope).into();
    for field in &mut page.fields {
        match field.id.as_str() {
            "mode" => {
                field.label = i18n::text("settings_plugins.rule_mode").into();
                field.kind = modes();
            }
            "script" => field.label = i18n::text("settings_plugins.rule_source").into(),
            _ => (),
        }
    }
    true
}

impl StoredRule {
    /// Resolve the current effective source for an inherited child without re-reading a package.
    pub(super) fn effective_script(&self) -> String {
        script(self.applied.as_ref(), &self.bundled)
    }

    /// Resolve edited controls into one checked override, or restore the exact transaction baseline.
    pub(super) fn write(
        &self,
        namespace: String,
        digest: String,
        changes: &[(String, Value)],
        intent: WriteIntent,
    ) -> Result<SettingsWrite> {
        let after = match intent {
            WriteIntent::Cancel => self.opening.clone(),
            WriteIntent::Compensate => self.previous.clone(),
            WriteIntent::Edit => {
                let mut selected = mode(&self.applied);
                let mut source = self.script.as_str();
                for (id, value) in changes {
                    match id.as_str() {
                        "mode" => selected = value.as_str().context("Expected rule mode")?,
                        "script" => {
                            source = value.as_str().context("Expected JavaScript source")?
                        }
                        _ => anyhow::bail!("Unknown rule control"),
                    }
                }
                ensure!(
                    selected == "script" || source == self.script || source == self.template,
                    "{}",
                    i18n::text("settings_plugins.rule_choose_script")
                );
                match selected {
                    "inherit" => None,
                    "always" => Some(Rule::Always),
                    "never" => Some(Rule::Never),
                    "script" => Some(Rule::Script(source.into())),
                    _ => anyhow::bail!("Unknown rule mode"),
                }
            }
        };
        Ok(SettingsWrite::Rules {
            namespace,
            digest,
            scope: self.scope,
            owner_was_absent: self.owner_was_absent,
            fields: vec![RulePatch {
                module: self.module.clone(),
                before: self.applied.clone(),
                after,
            }],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_controls_restore_inheritance_and_preserve_multiline_source() -> Result<()> {
        let stored = StoredRule {
            scope: ConfigScope::AllProjects,
            module: "language".into(),
            owner_was_absent: true,
            opening: None,
            previous: Some(Rule::Always),
            applied: Some(Rule::Never),
            script: "return false;".into(),
            template: "return true;".into(),
            bundled: "return true;".into(),
        };
        let write = |changes: &[(String, Value)], intent| -> Result<Option<Rule>> {
            let SettingsWrite::Rules { fields, .. } =
                stored.write("owner".into(), "digest".into(), changes, intent)?
            else {
                unreachable!()
            };
            Ok(fields[0].after.clone())
        };
        let code = "// 中文\nreturn nb.exists('Cargo.toml');";
        let changes = [
            ("mode".into(), json!("script")),
            ("script".into(), json!(code)),
        ];
        assert_eq!(
            write(&changes, WriteIntent::Edit)?,
            Some(Rule::Script(code.into()))
        );
        assert_eq!(write(&changes, WriteIntent::Cancel)?, None);
        assert_eq!(
            write(&changes, WriteIntent::Compensate)?,
            Some(Rule::Always)
        );
        assert!(write(&changes[1..], WriteIntent::Edit).is_err());
        assert_eq!(
            write(&[("mode".into(), json!("inherit"))], WriteIntent::Edit)?,
            None
        );
        let mut parent = stored;
        assert_eq!(parent.effective_script(), "return false;");
        parent.applied = Some(Rule::Script("return nb.exists('Cargo.toml');".into()));
        assert_eq!(parent.effective_script(), "return nb.exists('Cargo.toml');");
        parent.applied = None;
        assert_eq!(parent.effective_script(), "return true;");
        Ok(())
    }
}
