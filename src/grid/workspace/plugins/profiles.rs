//! Apply a plugin's registered profile command at project or buffer scope.
use super::{Action, Workspace};

#[cfg(all(test, windows))]
mod tests;
use crate::grid::render::MessageLevel;
use gpui::{Context, Window};
use nanobug::i18n;

impl Workspace {
    pub(in crate::grid::workspace) fn set_language_profile(
        &mut self,
        command: String,
        buffer_only: bool,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((owner, definition)) = self
            .plugins
            .view
            .profile_definitions
            .iter()
            .find(|(_, definition)| definition.command == command)
        else {
            return;
        };
        let owner = owner.clone();
        let definition = definition.clone();
        let messages = definition.localized(i18n::locale().tag());
        let profile = (name != definition.reset).then(|| name.clone());
        if profile.is_some() && !definition.choices.contains_key(&name) {
            self.warn_file_change(messages.usage.clone(), window, cx);
            return;
        }
        let Some(project) = self.projects.active_project() else {
            return;
        };
        if buffer_only {
            if !project
                .editor
                .vim()
                .doc
                .path
                .as_deref()
                .is_some_and(|path| definition.shared_path(path))
            {
                self.warn_file_change(messages.file.clone(), window, cx);
                return;
            }
            self.projects
                .active_mut()
                .editor
                .set_language_profile(profile);
            self.sync_plugin_projects();
            self.show_notice(
                MessageLevel::Info,
                messages.buffer_set.replace("{name}", &name),
                window,
                cx,
            );
            return;
        }
        let scope = project.plugin_scope;
        self.sync_plugin_projects();
        let (reply, result) = async_channel::bounded(1);
        if !self.plugins.send(Action::SetProjectProfile {
            owner,
            project: scope,
            profile,
            reply,
        }) {
            self.warn_file_change(
                self.plugins.manager.feedback.clone().unwrap_or_default(),
                window,
                cx,
            );
            return;
        }
        cx.spawn_in(window, async move |workspace, cx| {
            let result = result
                .recv()
                .await
                .unwrap_or_else(|_| Err("Plugin session closed".into()));
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    if !workspace
                        .projects
                        .active_project()
                        .is_some_and(|p| p.plugin_scope == scope)
                    {
                        return;
                    }
                    let messages = definition.localized(i18n::locale().tag());
                    let (level, text) = match result {
                        Ok(()) => (
                            MessageLevel::Info,
                            messages.project_set.replace("{name}", &name),
                        ),
                        Err(error) => (
                            MessageLevel::Error,
                            messages.save_error.replace("{error}", &error),
                        ),
                    };
                    workspace.show_notice(level, text, window, cx);
                    workspace.sync(window, cx);
                })
            });
        })
        .detach();
    }
}
