//! Project the live table and the stored rows. An origin is an opaque display
//! label, never a path or an authority to edit a file.
use super::*;
use nanobug::{commands::Visibility, shortcuts::bindings::Sequence};
use std::collections::HashSet;

impl Workspace {
    pub(super) fn binding_catalog(&self, active: Scope) -> Catalog {
        let mut items = vec![];
        let mut bound = HashSet::new();
        let mut stored = HashSet::new();
        for scope in [Scope::Global, Scope::Project, Scope::Session] {
            let Ok(entries) = self.keymap_bindings(scope) else {
                continue;
            };
            if entries.is_empty() {
                continue;
            }
            let Some(source) = self.keymap_source(scope) else {
                continue;
            };
            for (index, entry) in entries.iter().enumerate() {
                let origin = format!("{source}#{}", index + 1);
                stored.insert(origin.clone());
                if scope.layer() > active.layer() {
                    continue;
                }
                let assignment = Assignment {
                    layer: Some(scope.layer()),
                    index: Some(index),
                    origin: Some(origin),
                    entry: entry.clone(),
                };
                if let Some(row) = self.assignment_row(assignment) {
                    bound.insert(row.0.id.clone());
                    items.push(row);
                }
            }
        }
        for binding in self.keymap.resolver.map().bindings() {
            if binding.origin.as_ref().is_some_and(|o| stored.contains(o)) {
                continue;
            }
            let entry = Entry {
                keys: binding.keys.to_string(),
                import_review: None,
                command: binding.command.clone(),
                unbind: binding.command.is_none(),
                replace_default: false,
                focus: binding.focus.clone(),
                mode: binding.mode.clone(),
                modal: binding.modal.clone(),
                profile: binding.profile.clone(),
                text: binding.text,
                when: binding.when.as_ref().map(|w| w.source().to_owned()),
                args: binding.args.as_object().cloned().unwrap_or_default(),
                primary: binding.primary,
                immediate: binding.immediate,
                enabled: (!binding.enabled).then_some(false),
                timeout_ms: binding.timeout.map(|t| t.as_millis() as u32),
            };
            let assignment = Assignment {
                entry,
                layer: Some(binding.layer),
                index: None,
                origin: binding.origin.clone(),
            };
            if let Some(row) = self.assignment_row(assignment) {
                bound.insert(row.0.id.clone());
                items.push(row);
            }
        }
        for def in self.command_registry().definitions() {
            if def.visibility == Visibility::Internal {
                continue;
            }
            for id in std::iter::once(&def.id).chain(def.aliases.iter().map(|a| &a.id)) {
                if !bound.contains(id)
                    && let Some(row) = self.assignment_row(Assignment {
                        entry: Entry {
                            command: Some(id.clone()),
                            ..Default::default()
                        },
                        layer: None,
                        index: None,
                        origin: None,
                    })
                {
                    items.push(row);
                }
            }
        }
        items.sort_by(|(a, x), (b, y)| {
            a.id.cmp(&b.id)
                .then(y.layer.cmp(&x.layer))
                .then(y.entry.primary.cmp(&x.entry.primary))
        });
        let (profile, vim, enabled) = self.keymap_preferences(active);
        let prefs = Preferences {
            project: self
                .projects
                .active_project()
                .filter(|_| self.keymap_source(Scope::Project).is_some())
                .map(|p| {
                    p.root
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                }),
            profile: profile.map(str::to_owned),
            vim,
            enabled,
            active_profile: self.keymap.profile.to_string(),
            active_vim: self.keymap.vim_enabled,
            profiles: self.keymap_profiles().map(str::to_owned).collect(),
        };
        Catalog { items, prefs }
    }

    fn assignment_row(&self, source: Assignment) -> Option<(Row, Assignment)> {
        let entry = &source.entry;
        let id = entry.command.as_deref().unwrap_or_default();
        let args = serde_json::Value::Object(entry.args.clone());
        let definition = self.command_registry().definition(id);
        if definition.is_some_and(|d| d.visibility == Visibility::Internal) {
            return None;
        }
        let missing = self.missing_plugin_binding(id).map(i18n::text);
        let title = if let Some(reason) = missing {
            reason
        } else if entry.unbind && entry.command.is_none() {
            i18n::text("diagnosis.unbound")
        } else {
            self.command_title_for(id, &args)
                .or_else(|| definition.map(|d| i18n::lookup(&d.name).unwrap_or(&d.name)))
                .unwrap_or_else(|| i18n::text("shortcut_feedback.unavailable"))
        };
        let row = Row {
            id: id.into(),
            title: title.into(),
            args: json!({"origin":source.origin,"keys":entry.keys}),
            disabled: missing.map(str::to_owned),
            keys: entry
                .keys
                .parse::<Sequence>()
                .map(|keys| vec![key_label(&keys)])
                .unwrap_or_default(),
            registration: self.command_registry().registration(id),
            target: None,
        };
        Some((row, source))
    }
}
