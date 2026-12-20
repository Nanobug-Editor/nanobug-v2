//! Apply host-authorized navigation independently from pending UI publications.
use super::*;

impl Workspace {
    pub(in crate::grid::workspace) fn flush_plugin_open_files(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = self.plugins.view.open_files.clone();
        self.plugins.handled_open_files.retain(|key| {
            pending.iter().any(|request| {
                (&request.key, request.generation, request.token) == (&key.0, key.1, key.2)
            })
        });
        for request in pending {
            let identity = (request.key.clone(), request.generation, request.token);
            if self.plugins.handled_open_files.contains(&identity) {
                continue;
            }
            let live = self
                .plugins
                .view
                .runtime_status
                .get(&request.key.namespace)
                .is_some_and(|runtime| runtime.generation == request.generation)
                && self.plugins.view.modules.get(&request.key)
                    == Some(&nanobug::plugins::session::State::Ready)
                && self.plugins.view.installed.iter().any(|record| {
                    record.enabled
                        && record.release.manifest.identity().namespace() == request.key.namespace
                        && record.grants.contains(&Permission::ReadProject)
                });
            if live
                && self
                    .projects
                    .active_project()
                    .is_none_or(|project| project.plugin_scope != request.key.instance.project)
            {
                continue;
            }
            if !self.plugins.send(Action::OpenFileHandled {
                key: request.key.clone(),
                generation: request.generation,
                token: request.token,
            }) {
                continue;
            }
            self.plugins.handled_open_files.insert(identity);
            if !live {
                continue;
            }
            let root = &self.projects.active().root;
            let path = nanobug::plugins::project_path(root, &request.path.to_string_lossy());
            match path {
                Ok(path) if path.is_file() => {
                    self.close_plugin_surface();
                    self.open(path, window, cx);
                }
                _ => {
                    let message = "文件不存在，无法打开当前工作区文件".to_string();
                    if self.plugins.surface.key.as_ref() == Some(&request.key) {
                        self.warn_native_panel(request.key, message);
                    } else {
                        self.warn_file_change(message, window, cx);
                    }
                }
            }
        }
    }
}
