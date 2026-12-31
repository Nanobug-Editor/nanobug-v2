//! Apply a plugin's registered profile command at project or buffer scope.
use super::{Action, Workspace};
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::commands::{
    CommandResult, Definition, Execution, Failure, History, Invocation, Parameter, Risk,
    TargetKind, Type,
};
use serde::Deserialize;

#[cfg(all(test, windows))]
mod tests;
use crate::grid::render::MessageLevel;
use gpui::{Context, Window};
use nanobug::i18n;

#[derive(Deserialize)]
struct Profile {
    command: String,
    buffer_only: bool,
    name: String,
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<Profile, ()>(
        "language.profile",
        Definition::new("commands.language_profile", TargetKind::Focused)
            .permission("language.profile")
            .risk(Risk::Medium)
            .history(History::Irreversible)
            .parameter(Parameter::new("command", Type::String))
            .parameter(Parameter::new("buffer_only", Type::Bool).default_value(false))
            .parameter(Parameter::new("name", Type::String)),
        |ws, r, _| ws.language_editor(r),
        |ws, ui, r, args| ws.set_language_profile(r, args, ui.window, ui.cx),
    )
}

impl Workspace {
    fn set_language_profile(
        &mut self,
        request: &Invocation,
        Profile {
            command,
            buffer_only,
            name,
        }: Profile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let Some((owner, definition)) = self
            .plugins
            .view
            .profile_definitions
            .iter()
            .find(|(_, definition)| definition.command == command)
        else {
            return Execution::failure(Failure::unavailable("no_profile_provider"));
        };
        let owner = owner.clone();
        let definition = definition.clone();
        let messages = definition.localized(i18n::locale().tag());
        let profile = (name != definition.reset).then(|| name.clone());
        if profile.is_some() && !definition.choices.contains_key(&name) {
            self.warn_file_change(messages.usage.clone(), window, cx);
            return Execution::failure(Failure::unavailable("unknown_language_profile"));
        }
        let project = self.projects.active();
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
                return Execution::failure(Failure::unavailable("unsupported_profile_file"));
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
            return Execution::success(());
        }
        let scope = project.plugin_scope;
        self.sync_plugin_projects();
        let (reply, result) = async_channel::bounded(1);
        if let Err(error) = self.plugins.try_send(Action::SetProjectProfile {
            owner,
            project: scope,
            profile,
            reply,
        }) {
            self.warn_file_change(error.to_string(), window, cx);
            return Execution::failure(Failure::failed("profile_queue_unavailable"));
        }
        let (pending, done) = request.pending();
        cx.spawn_in(window, async move |workspace, cx| {
            let result = result
                .recv()
                .await
                .unwrap_or_else(|_| Err("Plugin session closed".into()));
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    if let Err(error) = done.invocation().revalidate(workspace) {
                        done.finish(Err(error));
                        return;
                    }
                    let messages = definition.localized(i18n::locale().tag());
                    let outcome = result
                        .as_ref()
                        .map(|_| ())
                        .map_err(|_| Failure::failed("profile_update_failed"));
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
                    done.finish(outcome);
                    workspace.show_notice(level, text, window, cx);
                    workspace.sync(window, cx);
                })
            });
        })
        .detach();
        pending
    }
}
