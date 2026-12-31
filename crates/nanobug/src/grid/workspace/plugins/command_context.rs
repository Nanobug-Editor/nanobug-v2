//! Capture a command's file identity at invocation, independently of later focus changes.
use super::Workspace;
use crate::grid::workspace::activity::{Action as Activity, Button};
use crate::grid::{windows::vim_menu::PluginCommand, workspace::layout::Focus};
use gpui::{Context, Window};
use nanobug::commands::{Completion, Execution, Failure, Host, Invocation, Target, TargetKind};
use nanobug::plugins::session::{Key, State};
use nanobug_plugin_sdk::Permission;
use serde_json::{Value, json};

pub(super) struct OpeningActivity {
    request: u64,
    key: Key,
    command: String,
    followers: async_channel::Sender<Completion<Value>>,
}

impl Workspace {
    fn pending_activity_command(&self, key: &Key) -> Option<&str> {
        self.plugins
            .opening_activity
            .as_ref()
            .filter(|a| a.request == self.plugins.request_id && &a.key == key)
            .map(|a| a.command.as_str())
    }

    pub(in crate::grid::workspace) fn plugin_activity_pending(&self, key: &Key, id: &str) -> bool {
        self.pending_activity_command(key) == Some(id)
    }

    pub(in crate::grid::workspace) fn plugin_activity_selected(&self, key: &Key, id: &str) -> bool {
        !self.plugins.open
            && self.plugins.surface.key.as_ref() == Some(key)
            && self
                .pending_activity_command(key)
                .or_else(|| {
                    self.plugins
                        .surface
                        .native()?
                        .frame()
                        .activity_command
                        .as_deref()
                })
                .is_none_or(|active| active == id)
    }

    pub(in crate::grid::workspace) fn open_plugin_activity(
        &mut self,
        key: Key,
        id: String,
        invocation: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        let previous = self.plugins.request_id;
        let pending = self.pending_activity_command(&key);
        if pending == Some(id.as_str()) {
            let (task, finish) = invocation.pending();
            let activity = self
                .plugins
                .opening_activity
                .as_ref()
                .expect("pending activity");
            if activity.followers.try_send(finish).is_err() {
                return Execution::failure(Failure::unavailable("plugin_busy"));
            }
            // A trip through another activity may have detached the pending panel.
            self.plugins.pending_native_open =
                Some((key, super::native_panel::Opening::AwaitingReply));
            return task;
        }
        if pending.is_none() && self.resume_plugin_activity(&key, &id) {
            return Execution::success(Value::Null);
        }
        let guest = self.execute_plugin_action(
            key.clone(),
            id.clone(),
            invocation.call.clone(),
            window,
            cx,
        );
        let request = self.plugins.request_id;
        if request == previous {
            return guest;
        }
        // Only the first press starts the guest. A second press can observe its
        // outcome, but has no claim on its output or its cancellation token.
        let (task, finish) = invocation.pending();
        let (followers, receivers) = async_channel::bounded(16);
        self.plugins.opening_activity = Some(OpeningActivity {
            request,
            key,
            command: id,
            followers,
        });
        cx.spawn(async move |_, _| {
            let result = guest.wait_guarded().await;
            receivers.close();
            while let Ok(follower) = receivers.try_recv() {
                follower.finish(result.as_ref().map(|_| Value::Null).map_err(Clone::clone));
            }
            finish.finish_guarded(result);
        })
        .detach();
        task
    }

    pub(super) fn finish_activity_request(&mut self, request: u64) {
        if self
            .plugins
            .opening_activity
            .as_ref()
            .is_some_and(|a| a.request == request)
        {
            self.plugins.opening_activity = None;
        }
    }

    /// Leaving an activity detaches its view without closing the guest's native panel.
    /// Reattach the current publication instead of toggling that panel closed.
    fn resume_plugin_activity(&mut self, key: &Key, id: &str) -> bool {
        let ui = &mut self.plugins;
        if ui.active != Some(key.instance.project)
            || ui.view.modules.get(key) != Some(&State::Ready)
        {
            return false;
        }
        let Some(surface) = ui.view.surfaces.get(key).filter(|surface| {
            surface.frame.panel.as_ref().is_some_and(|panel| {
                !panel.closed
                    && panel
                        .activity_command
                        .as_deref()
                        .is_none_or(|active| active == id)
            })
        }) else {
            return false;
        };
        ui.pending_native_open = None;
        ui.surface.attach(key.clone(), surface, true);
        true
    }

    pub(in crate::grid::workspace) fn dismiss_activity_surface(&mut self) {
        self.plugins.pending_native_open = None;
        self.close_plugin_surface();
    }

    /// Resolve contributions against the active project, never by unqualified command ID.
    pub(in crate::grid::workspace) fn append_plugin_activities(&self, buttons: &mut Vec<Button>) {
        let Some(project) = self.projects.active_project() else {
            return;
        };
        let context = self.plugin_command_context();
        for record in self.plugins.view.installed.iter().filter(|r| r.enabled) {
            let release = &record.release;
            for command in &release.manifest.commands {
                let Some(icon) = command.activity_icon else {
                    continue;
                };
                let key = Key {
                    namespace: release.manifest.identity().namespace(),
                    instance: nanobug_plugin_sdk::Instance {
                        project: project.plugin_scope,
                        module: command.module.clone(),
                    },
                };
                if self.plugins.view.modules.get(&key) == Some(&State::Ready) {
                    buttons.push(Button {
                        action: Activity::Command(key, command.id.clone(), icon),
                        title: release
                            .command_title(command, nanobug::i18n::locale().tag())
                            .into(),
                        enabled: context.is_some_and(|context| command.applies(context)),
                    });
                }
            }
        }
    }

    /// Expose captured absolute literal paths only to a plugin granted project access.
    pub(in crate::grid::workspace) fn plugin_command_argument(&self, key: &Key) -> Value {
        let Some(project) = self
            .projects
            .active_project()
            .filter(|project| project.plugin_scope == key.instance.project)
        else {
            return Value::Null;
        };
        let Some(record) = self.plugins.view.installed.iter().find(|record| {
            record.release.manifest.identity().namespace() == key.namespace
                && record.grants.contains(&Permission::ReadProject)
        }) else {
            return Value::Null;
        };
        let document = &project.editor.vim().doc;
        let paths = if project.focus == Focus::Manager {
            project
                .manager
                .as_ref()
                .map(|manager| {
                    let tree = manager.tree();
                    if tree.marked.is_empty() {
                        tree.entries
                            .get(tree.selected)
                            .map(|entry| vec![entry.path.clone()])
                            .unwrap_or_default()
                    } else {
                        let mut paths: Vec<_> = tree.marked.iter().cloned().collect();
                        paths.sort();
                        paths
                    }
                })
                .unwrap_or_default()
        } else {
            document.path.iter().cloned().collect()
        };
        let single_file = paths.len() == 1 && !paths[0].is_dir();
        // Providers may operate on an ancestor directory. Preserve absolute file identities.
        let paths: Vec<_> = paths
            .iter()
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .collect();
        let mut argument = json!({"context":{"project":project.root,"source":if project.focus==Focus::Manager{"explorer"}else{"editor"},"paths":paths}});
        argument["context"]["single_file"] = json!(single_file);
        if project.focus == Focus::Editor && record.grants.contains(&Permission::ReadDocument) {
            argument["context"]["document"] =
                json!({"opening":document.opening,"revision":document.revision});
            let range = project
                .editor
                .vim()
                .selection()
                .unwrap_or(document.cursor..document.cursor.saturating_add(1));
            argument["context"]["lines"] = json!([
                document.location(range.start).0,
                document
                    .location(range.end.saturating_sub(1).max(range.start))
                    .0
                    + 1
            ]);
        }
        argument
    }

    /// Resolve only ready, opted-in commands; menu targets retain their captured argument.
    pub(in crate::grid::workspace) fn plugin_context_commands(&self) -> Vec<PluginCommand> {
        let Some(project) = self.projects.active_project() else {
            return vec![];
        };
        let Some(context) = self.plugin_command_context() else {
            return vec![];
        };
        let Ok(target) = self.resolve(TargetKind::Document, &Target::default()) else {
            return vec![];
        };
        self.plugins
            .view
            .installed
            .iter()
            .filter(|record| record.enabled)
            .flat_map(|record| {
                record
                    .release
                    .manifest
                    .commands
                    .iter()
                    .filter(move |command| command.context_menu && command.applies(context))
                    .filter_map(|command| {
                        let key = Key {
                            namespace: record.release.manifest.identity().namespace(),
                            instance: nanobug_plugin_sdk::Instance {
                                project: project.plugin_scope,
                                module: command.module.clone(),
                            },
                        };
                        (self.plugins.view.modules.get(&key) == Some(&State::Ready)).then(|| {
                            PluginCommand {
                                argument: self.plugin_command_argument(&key),
                                registration: self
                                    .plugins
                                    .registrations
                                    .get(&nanobug::plugins::package::command_id(
                                        &key.namespace,
                                        &command.id,
                                    ))
                                    .cloned(),
                                target: target.clone(),
                                key,
                                id: command.id.clone(),
                                title: record
                                    .release
                                    .command_title(command, nanobug::i18n::locale().tag())
                                    .into(),
                            }
                        })
                    })
            })
            .take(64)
            .collect()
    }
}
