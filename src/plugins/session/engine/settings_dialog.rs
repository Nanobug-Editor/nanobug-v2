//! Commit native settings through the supervisor that owns package and runtime state.

use super::{Engine, ResultEvent};
use crate::plugins::session::{
    ConfigScope, ScanOverride, SettingsCatalog, SettingsWrite, declared_server,
};
use anyhow::{Context, Result, ensure};

impl Engine {
    /// Read project TOML on the supervisor, including the legacy Rust fallback.
    pub(super) fn settings_catalog(&self, project: Option<u64>) -> Result<SettingsCatalog> {
        let mut scans = std::collections::BTreeMap::new();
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
        })
    }

    /// Validate executable fields away from the supervisor, then commit the exact settings request.
    pub(super) fn request_settings_write(
        &mut self,
        request: SettingsWrite,
        reply: async_channel::Sender<Result<SettingsWrite, String>>,
    ) {
        let probes = match self.executable_setting_checks(&request) {
            Ok(probes) => probes,
            Err(error) => {
                let _ = reply.try_send(Err(format!("{error:#}")));
                return;
            }
        };
        if probes.is_empty() {
            self.finish_settings_write(request, reply, Ok(()));
            return;
        }
        let finish = self.finish.clone();
        let answer = reply.clone();
        if !self.install.submit(move || {
            let checked = probes
                .into_iter()
                .try_for_each(|(declaration, path)| declaration.validate(&path).map(|_| ()));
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
                namespace,
                scope,
                fields,
                owner_was_absent,
                ..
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
                self.config
                    .patch_settings(*scope, manifest, *owner_was_absent, fields)?;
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
