//! Resolve declarations on publication, never during keyboard dispatch.
use super::{CommandContext, CommandDecl, Mode, Workspace, legacy_keys, valid};
use nanobug::{
    commands::{Owner, Visibility},
    plugins::{
        keymaps::Contribution,
        package::{Installed, command_id},
    },
    shortcuts::bindings::{Binding, Layer, When},
};
use std::collections::BTreeSet;

/// Keep the old command-mode contexts, including for an explicit binding whose
/// provider is currently absent. Unknown commands still occupy their assigned path.
fn legacy_scope(command: Option<&CommandDecl>, binding: &Binding) -> When {
    use crate::grid::workspace::keyboard::allows_plugin_leader;
    use CommandContext::*;
    let (prefix, rest) = binding.keys.strokes().split_first().expect("nonempty key");
    let path = (prefix.as_str() == "<Leader>")
        .then(|| rest.iter().map(|key| key.as_str()).collect::<String>());
    let mut condition = [
        (EditorNormal, r#"(focus == "editor" && mode == "normal")"#),
        (
            EditorVisual,
            r#"(focus == "editor" && (mode == "visual" || mode == "visual_line"))"#,
        ),
        (Explorer, r#"focus == "explorer""#),
    ]
    .into_iter()
    .filter(|(context, _)| command.is_none_or(|command| command.applies(*context)))
    .filter(|(context, _)| {
        path.as_deref().is_none_or(|path| {
            allows_plugin_leader(
                path,
                *context == EditorNormal,
                *context == EditorVisual,
                *context == EditorNormal,
            )
        })
    })
    .map(|(_, condition)| condition)
    .collect::<Vec<_>>()
    .join(" || ");
    if condition.is_empty() {
        condition = "false".into();
    } else if path
        .as_deref()
        .is_some_and(|path| !allows_plugin_leader(path, true, false, false))
    {
        condition = format!("({condition}) && host.markdown");
    }
    condition.parse().expect("host command contexts")
}

pub(super) fn default_key(
    record: &Installed,
    namespace: &str,
    command: &CommandDecl,
    order: u64,
) -> Option<Binding> {
    let raw = record.release.command_key(command)?;
    if !valid(raw) {
        return None;
    }
    let id = command_id(namespace, &command.id);
    let mut key = Binding::new(Layer::Plugin, &legacy_keys(raw)?, &id).ok()?;
    key.when = Some(legacy_scope(Some(command), &key));
    key.text = Some(false);
    key.install_order = Some(order);
    Some(key)
}

impl super::super::PluginCoordinator {
    pub(in crate::grid::workspace) fn preview_binding_scope(&self, id: &str) -> Option<When> {
        use nanobug_plugin_sdk::preview::Scope;
        let entry = self.registrations.get(id)?;
        let preview = entry.declaration().preview.as_ref()?;
        let key = entry.key();
        let focus = match preview.scope {
            Scope::Editor => r#"focus == "editor""#,
            Scope::Embedded => r#"focus == "native""#,
            Scope::Both => r#"(focus == "editor" || focus == "native")"#,
        };
        Some(
            format!(
                "host.preview.{}.{} && {focus}",
                key.namespace, key.instance.module
            )
            .parse()
            .expect("validated namespace and preview module"),
        )
    }

    pub(in crate::grid::workspace) fn legacy_binding_scope(&self, id: &str, key: &Binding) -> When {
        legacy_scope(
            self.registrations.get(id).map(|entry| entry.declaration()),
            key,
        )
    }
}

impl Workspace {
    /// Group names describe effective resolver continuations. They never add a shortcut.
    pub(in crate::grid::workspace) fn plugin_leader_caption(
        &self,
        id: &str,
        path: &str,
    ) -> Option<String> {
        let namespace = &self.plugins.registrations.get(id)?.key().namespace;
        let release = &self
            .plugins
            .view
            .installed
            .iter()
            .find(|record| record.release.manifest.identity().namespace() == *namespace)?
            .release;
        let locale = nanobug::i18n::locale().tag();
        let caption = release
            .keymaps
            .groups
            .iter()
            .find(|group| super::leader_sequence(&group.keys).as_deref() == Some(path))
            .map_or_else(
                || release.manifest.display(locale).0,
                |group| group.title(locale),
            );
        Some(caption.to_owned())
    }

    pub(in crate::grid::workspace) fn refresh_plugin_shortcut_labels(&mut self) {
        if self.plugins.open && (self.plugins.manager.help || self.plugins.manager.detail.is_some())
        {
            self.plugins.manager.command_keys = self.plugin_command_keys();
        }
    }

    /// The manager displays the underlying editor/explorer context, not its own search field.
    fn plugin_command_keys(&self) -> std::collections::BTreeMap<String, String> {
        let mut context = self.shortcut_context();
        let Some(mode) = self.plugin_command_context() else {
            return Default::default();
        };
        context.modal = None;
        // A legacy command may be invoked explicitly in plain editing. Its old
        // command-mode key must still agree with the underlying editor's mode.
        let editor_mode = self.projects.active().editor.vim().mode;
        (context.focus, context.mode) = match mode {
            CommandContext::EditorNormal if editor_mode == Mode::Plain => ("editor", "plain"),
            CommandContext::EditorNormal => ("editor", "normal"),
            CommandContext::EditorVisual if editor_mode == Mode::VisualLine => {
                ("editor", "visual_line")
            }
            CommandContext::EditorVisual => ("editor", "visual"),
            CommandContext::Explorer => ("explorer", "browse"),
        };
        context.text = context.mode == "plain";
        let hints = self.command_hints_for(&context);
        self.plugins
            .registrations
            .keys()
            .filter_map(|id| {
                let list = hints.keys(id, &serde_json::json!({}));
                (!list.is_empty()).then(|| (id.clone(), list.join(" / ")))
            })
            .collect()
    }

    pub(in crate::grid::workspace::plugins) fn plugin_key_help(&self) -> Vec<String> {
        let view = &self.plugins.view;
        let locale = nanobug::i18n::locale().tag();
        let keys = self.plugin_command_keys();
        let mut rows = Vec::new();
        for record in view.installed.iter() {
            let release = &record.release;
            let label = release.manifest.display(locale).0;
            let namespace = release.manifest.identity().namespace();
            for command in view.user_commands(self.plugins.active.unwrap_or_default(), record) {
                let id = command_id(&namespace, &command.id);
                let assigned = keys.get(&id);
                let title = release.command_title(command, locale);
                let note = if !record.enabled {
                    Some("plugin_feedback.shortcut_disabled")
                } else if !self.plugins.registrations.contains_key(&id) {
                    Some("plugin_feedback.shortcut_module")
                } else if self
                    .plugin_command_context()
                    .is_none_or(|mode| !command.applies(mode))
                {
                    Some("plugin_feedback.shortcut_context")
                } else if assigned.is_none() {
                    Some("plugin_feedback.shortcut_unassigned")
                } else {
                    None
                };
                let suffix = note.map_or_else(String::new, |key| {
                    format!(" · {}", nanobug::i18n::text(key))
                });
                rows.push((
                    note.is_some(),
                    format!(
                        "{:<15}{label} · {title}{suffix}",
                        assigned.map_or("", String::as_str)
                    ),
                ));
            }
        }
        rows.sort_by_key(|row| row.0);
        rows.into_iter().map(|(_, label)| label).collect()
    }

    pub(in crate::grid::workspace::plugins) fn update_plugin_bindings(&mut self) {
        let view = &self.plugins.view;
        let project = self.plugins.active;
        let registry = &self.command_registry;
        let mut retired: BTreeSet<_> = self
            .keymap
            .contributions
            .owners()
            .map(str::to_owned)
            .collect();
        for record in view.installed.iter().filter(|record| record.enabled) {
            let release = &record.release;
            let namespace = release.manifest.identity().namespace();
            let owner = Owner::Plugin(namespace.clone());
            let mut contribution = Contribution::default();
            if let Some(scope) = project {
                for command in view.user_commands(scope, record) {
                    let id = command_id(&namespace, &command.id);
                    let Some(order) = self
                        .plugins
                        .registrations
                        .get(&id)
                        .and_then(|entry| entry.shortcut_order())
                    else {
                        continue;
                    };
                    if registry
                        .validate_preset(&id, &serde_json::json!({}))
                        .is_err()
                    {
                        continue;
                    }
                    if let Some(preview) = &command.preview {
                        for raw in &preview.keys {
                            let mut binding = Binding::new(Layer::Plugin, raw, &id)
                                .expect("validated preview shortcut");
                            binding.install_order = Some(order);
                            binding.text = Some(false);
                            contribution.defaults.push(binding.project(scope));
                        }
                    } else if let Some(binding) = default_key(record, &namespace, command, order) {
                        contribution.defaults.push(binding.project(scope));
                    }
                }
            }
            for profile in &release.keymaps.profiles {
                let bindings: Option<Vec<_>> = profile
                    .bindings
                    .iter()
                    .map(|row| {
                        let binding = row.compile(&namespace).ok()?;
                        let id = binding.command.as_deref()?;
                        let def = registry.definition(id)?;
                        if def.visibility == Visibility::Internal
                            || (def.owner != owner && def.visibility != Visibility::Public)
                        {
                            return None;
                        }
                        registry.validate_preset(id, &binding.args).ok()?;
                        Some(binding)
                    })
                    .collect();
                // The package still declares the profile even if this project lacks
                // a ready command. Never publish a partial or stale set of keys.
                contribution
                    .profiles
                    .insert(profile.name.clone(), bindings.unwrap_or_default());
            }
            if self
                .keymap
                .contributions
                .publish(&namespace, contribution, registry)
                .is_ok()
            {
                retired.remove(&namespace);
            }
        }
        for namespace in retired {
            self.keymap.contributions.remove(&namespace);
        }
    }
}
