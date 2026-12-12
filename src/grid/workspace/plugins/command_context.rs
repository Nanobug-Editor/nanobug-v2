//! Capture a command's file identity at invocation, independently of later focus changes.
use super::Workspace;
use crate::grid::{windows::vim_menu::PluginCommand, workspace::layout::Focus};
use nanobug::plugins::session::{Key, State};
use nanobug_plugin_sdk::Permission;
use serde_json::{Value, json};

impl Workspace {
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
                                key,
                                id: command.id.clone(),
                                title: command.title.clone(),
                            }
                        })
                    })
            })
            .take(64)
            .collect()
    }
}
