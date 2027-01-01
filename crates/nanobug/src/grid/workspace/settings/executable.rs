//! 连接本机程序路径字段与原生文件浏览器和后台版本检测。

use super::super::Workspace;
use crate::grid::windows::settings::{Action, ExecutableField};
use gpui::{Context, Window};
use nanobug::{commands::Failure, i18n};
use std::path::PathBuf;

impl Workspace {
    /// 用户明确发起浏览或识别；保留整个设置会话供文件浏览器返回后继续编辑。
    pub(super) fn executable_setting_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_writing {
            self.finish_settings_request(Err(Failure::unavailable("settings_busy")));
            return;
        }
        let Some(field) = self
            .settings
            .as_ref()
            .and_then(|settings| settings.executable_field())
        else {
            self.finish_settings_request(Err(Failure::unavailable("executable_field_missing")));
            return;
        };
        if action == Action::DetectExecutable {
            self.probe_executable_setting(field, None, window, cx);
            return;
        }
        if self
            .file_picker
            .as_ref()
            .is_some_and(|picker| picker.choosing_file() || picker.state.busy)
        {
            self.finish_settings_request(Err(Failure::unavailable("picker_busy")));
            return;
        }
        let settings = self
            .settings
            .take()
            .expect("field belongs to open settings");
        let generation = self.settings_generation;
        let parent = PathBuf::from(&field.path)
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .map(|path| path.to_path_buf());
        self.choose_file(
            parent,
            None,
            if cfg!(windows) { &["exe"] } else { &[] },
            move |workspace, path, window, cx| {
                if workspace.settings_generation != generation {
                    return;
                }
                workspace.settings = Some(settings);
                if let Some(path) = path {
                    workspace.probe_executable_setting(field, Some(path), window, cx);
                } else {
                    workspace.finish_settings_request(Err(Failure::cancelled()));
                    workspace.sync(window, cx);
                }
            },
            window,
            cx,
        );
    }

    /// 版本检查在后台运行，完成时只更新同一次设置会话的原字段草稿。
    fn probe_executable_setting(
        &mut self,
        field: ExecutableField,
        candidate: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let authorized = self
            .plugins
            .settings_sources
            .get(&field.page)
            .is_some_and(|source| {
                self.plugins.session.as_ref().is_some_and(|session| {
                    session.view().installed.iter().any(|installed| {
                        installed.release.manifest.identity().namespace() == source.namespace
                            && installed.release.digest == source.digest
                            && installed
                                .grants
                                .contains(&nanobug_plugin_sdk::Permission::RunTool)
                    })
                })
            });
        if !authorized {
            self.finish_settings_request(Err(Failure::denied("run_tool_required")));
            if let Some(settings) = self.settings.as_mut() {
                settings.set_error(
                    "Executable validation requires the current plugin's run_tool permission"
                        .into(),
                );
            }
            self.repaint_settings(window, cx);
            return;
        }
        self.settings_writing = true;
        if let Some(settings) = self.settings.as_mut() {
            settings.set_error(i18n::text("settings.executable_checking").into());
        }
        self.repaint_settings(window, cx);
        let generation = self.settings_generation;
        let mut declaration = field.declaration.clone();
        if declaration.windows_search.is_none()
            && let Some(source) = self.plugins.settings_sources.get(&field.page)
            && let Some(session) = self.plugins.session.as_ref()
            && let Some(record) = session.view().installed.iter().find(|r| {
                r.release.manifest.identity().namespace() == source.namespace
                    && r.release.digest == source.digest
            })
        {
            declaration.windows_search =
                record.release.manifest.executable_search(&declaration.name);
        }
        let check = cx.background_executor().spawn(async move {
            match candidate {
                Some(path) => declaration.validate(&path).map(|version| (path, version)),
                None => declaration.detect(),
            }
        });
        cx.spawn_in(window, async move |workspace, cx| {
            let result = check.await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    if workspace.settings_generation != generation {
                        return;
                    }
                    workspace.settings_writing = false;
                    if workspace
                        .settings_requests
                        .iter()
                        .any(|done| done.is_cancelled())
                    {
                        workspace.finish_settings_request(Err(Failure::cancelled()));
                        if let Some(form) = workspace.settings.as_mut() {
                            form.set_error(String::new());
                        }
                        workspace.sync(window, cx);
                        return;
                    }
                    let status = if result.is_ok() {
                        Ok(())
                    } else {
                        Err(Failure::failed("executable_check_failed"))
                    };
                    if let Some(settings) = workspace.settings.as_mut() {
                        match result {
                            Ok((path, version)) => settings.set_executable_draft(
                                &field,
                                path.to_string_lossy().into_owned(),
                                version,
                            ),
                            Err(error) => settings.set_error(format!("{error:#}")),
                        }
                    }
                    workspace.sync(window, cx);
                    workspace.finish_settings_request(status);
                })
            });
        })
        .detach();
    }
}
