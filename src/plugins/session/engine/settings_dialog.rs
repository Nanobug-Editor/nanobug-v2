//! Commit native settings through the supervisor that owns package and runtime state.

use super::{Engine, ResultEvent, check_scripts};
use crate::plugins::session::{
    ConfigScope, Rule, ScanOverride, SettingsCatalog, SettingsWrite, declared_server,
};
use anyhow::{Context, Result, ensure};

impl Engine {
    /// Read project TOML on the supervisor, including the legacy Rust fallback.
    pub(super) fn settings_catalog(&self, project: Option<u64>) -> Result<SettingsCatalog> {
        let mut scans = std::collections::BTreeMap::new();
        let mut rule_sources = std::collections::BTreeMap::new();
        for (namespace, installed) in &self.records {
            let sources = installed
                .release
                .manifest
                .modules
                .iter()
                .map(|module| {
                    let source = match &module.rule {
                        Some(path) => self
                            .store
                            .verified_asset_bytes(&installed.release, path, 128 * 1024)
                            .and_then(|bytes| {
                                String::from_utf8(bytes).context("Rule source is not UTF-8")
                            })
                            .map_err(|error| format!("{error:#}")),
                        None => Ok("return true;".to_owned()),
                    };
                    (module.id.clone(), source)
                })
                .collect();
            rule_sources.insert(namespace.clone(), sources);
        }
        if let Some(id) = project {
            let project = self.projects.get(&id).context("Project is closed")?;
            for (namespace, installed) in &self.records {
                let manifest = &installed.release.manifest;
                if manifest
                    .modules
                    .iter()
                    .any(|m| declared_server(m).is_some())
                {
                    scans.insert(
                        namespace.clone(),
                        ScanOverride::read(&project.root, &manifest.id)
                            .map_err(|error| format!("{error:#}")),
                    );
                }
            }
        }
        Ok(SettingsCatalog {
            installed: self.view.installed.clone(),
            scopes: self.config.committed_settings(),
            scans,
            rule_sources,
        })
    }

    /// Check JavaScript bodies off the supervisor before committing the requested page.
    pub(super) fn request_settings_write(
        &mut self,
        request: SettingsWrite,
        reply: async_channel::Sender<Result<SettingsWrite, String>>,
    ) {
        let scripts: Vec<_> = match &request {
            SettingsWrite::Rules { fields, .. } => fields
                .iter()
                .filter_map(|patch| match &patch.after {
                    Some(Rule::Script(source)) => Some(source.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        let probes = match self.executable_setting_checks(&request) {
            Ok(probes) => probes,
            Err(error) => {
                let _ = reply.try_send(Err(format!("{error:#}")));
                return;
            }
        };
        if scripts.iter().any(|source| source.len() > 128 * 1024) {
            let _ = reply.try_send(Err("Rule source is too large".into()));
            return;
        }
        if scripts.is_empty() && probes.is_empty() {
            self.finish_settings_write(request, reply, Ok(()));
            return;
        }
        let finish = self.finish.clone();
        let answer = reply.clone();
        if !self.install.submit(move || {
            let checked = check_scripts(scripts).and_then(|()| {
                for (declaration, path) in probes {
                    declaration.validate(&path)?;
                }
                Ok(())
            });
            let _ = finish.send(ResultEvent::SettingsChecked(request, answer, checked));
        }) {
            let _ = reply.try_send(Err("Plugin manager is busy. Retry Apply.".into()));
        }
    }

    /// 在设置提交前捕获当前包的探测声明；取消及事务回滚保留原始存储快照。
    fn executable_setting_checks(
        &self,
        request: &SettingsWrite,
    ) -> Result<
        Vec<(
            crate::plugins::executable_setting::ExecutableSetting,
            std::path::PathBuf,
        )>,
    > {
        let SettingsWrite::Manifest {
            namespace,
            digest,
            fields,
            ..
        } = request
        else {
            return Ok(Vec::new());
        };
        let installed = self
            .records
            .get(namespace)
            .context("Plugin is no longer installed")?;
        ensure!(
            &installed.release.digest == digest,
            "Plugin has been updated. Reopen settings."
        );
        let mut probes = Vec::new();
        for field in fields.iter().filter(|field| !field.restore_snapshot) {
            let Some(setting) = installed.release.manifest.settings.get(&field.id) else {
                continue;
            };
            let Some(declaration) = &setting.executable else {
                continue;
            };
            let value = field.after.get(&field.id).or_else(|| {
                setting
                    .renamed_from
                    .iter()
                    .find_map(|key| field.after.get(key))
            });
            let Some(path) = value
                .and_then(serde_json::Value::as_str)
                .filter(|path| !path.is_empty())
            else {
                continue;
            };
            ensure!(
                installed
                    .grants
                    .contains(&nanobug_plugin_sdk::Permission::RunTool),
                "Executable validation requires run_tool permission"
            );
            probes.push((declaration.clone(), std::path::PathBuf::from(path)));
        }
        Ok(probes)
    }

    /// Commit a validated page against current package and config state, then acknowledge it.
    pub(super) fn finish_settings_write(
        &mut self,
        request: SettingsWrite,
        reply: async_channel::Sender<Result<SettingsWrite, String>>,
        checked: Result<()>,
    ) {
        let result = checked.and_then(|()| self.write_settings_page(&request));
        let _ = reply.try_send(
            result
                .map(|()| request)
                .map_err(|error| format!("{error:#}")),
        );
    }

    /// Publish one checked page, rejecting stale versions and overlapping plugin writes.
    pub(super) fn write_settings_page(&mut self, write: &SettingsWrite) -> Result<()> {
        let (namespace, digest) = match write {
            SettingsWrite::Enabled {
                namespace, digest, ..
            }
            | SettingsWrite::Manifest {
                namespace, digest, ..
            }
            | SettingsWrite::Scan {
                namespace, digest, ..
            }
            | SettingsWrite::Rules {
                namespace, digest, ..
            } => (namespace, digest),
        };
        let installed = self
            .records
            .get(namespace)
            .context("Plugin is no longer installed")?;
        ensure!(
            &installed.release.digest == digest,
            "Plugin has been updated. Reopen settings."
        );
        let manifest = &installed.release.manifest;
        match write {
            SettingsWrite::Enabled {
                namespace,
                digest,
                before,
                after,
            } => {
                ensure!(
                    self.installation.mutating.is_none()
                        && self.installation.pending_change.is_none(),
                    "An installation is in progress"
                );
                self.store
                    .change_enabled(namespace, Some((digest, *before)), *after)?;
                self.reload();
            }
            SettingsWrite::Manifest {
                namespace, scope, ..
            }
            | SettingsWrite::Rules {
                namespace, scope, ..
            } => {
                // Runtime writes already authorized against the old settings must finish first.
                let owns = |key: &super::Key| {
                    &key.namespace == namespace
                        && match scope {
                            ConfigScope::AllProjects => true,
                            ConfigScope::Project(id) | ConfigScope::ProjectLocal(id) => {
                                key.instance.project == *id
                            }
                        }
                };
                ensure!(
                    !self
                        .requests
                        .file_writes
                        .iter()
                        .any(|write| owns(&write.owner))
                        && !self.tool_writes.keys().any(owns),
                    "Plugin is finishing a write. Retry Apply."
                );
                match write {
                    SettingsWrite::Manifest {
                        owner_was_absent,
                        fields,
                        ..
                    } => {
                        self.config
                            .patch_settings(*scope, manifest, *owner_was_absent, fields)?;
                    }
                    SettingsWrite::Rules {
                        owner_was_absent,
                        fields,
                        ..
                    } => {
                        self.config
                            .patch_rules(*scope, manifest, *owner_was_absent, fields)?;
                    }
                    _ => unreachable!("matched config page"),
                }
            }
            SettingsWrite::Scan {
                namespace,
                project,
                before,
                after,
                ..
            } => {
                ensure!(
                    manifest
                        .modules
                        .iter()
                        .any(|module| declared_server(module).is_some()),
                    "Plugin has no language server"
                );
                let root = &self
                    .projects
                    .get(project)
                    .context("Project is closed")?
                    .root;
                before.replace(root, &manifest.id, after)?;
                self.retire_project_servers(namespace, Some(*project));
            }
        }
        Ok(())
    }
}
