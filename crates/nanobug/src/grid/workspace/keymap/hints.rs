//! A reverse index of the effective assignments in ONE input context. Never infer a
//! shortcut from default labels, and never show a lower-ranked alternative as live.
use super::super::{
    Workspace, command_bus::HostRegistry, macros::StopKeys, vim_commands::vim_groups,
};
use nanobug::{
    commands::{Definition, Owner, Visibility},
    i18n,
    shortcuts::bindings::{Binding, Context, Keymap, Sequence},
};
use serde_json::{Value, json};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, HashMap},
};

type Route<'a> = (&'a Sequence, &'a Binding);
pub(in crate::grid::workspace) struct Hints<'a> {
    registry: &'a HostRegistry,
    keymap: &'a Keymap,
    context: Context,
    stop_keys: StopKeys,
    index: HashMap<&'a str, Vec<Route<'a>>>,
    vim: OnceCell<BTreeMap<&'static str, Vec<String>>>,
}

pub(in crate::grid::workspace) use crate::grid::keymap::key_label;

impl Workspace {
    pub(in crate::grid::workspace) fn command_hints(&self) -> Hints<'_> {
        self.command_hints_for(&self.shortcut_context())
    }

    pub(in crate::grid::workspace) fn command_hints_for(&self, context: &Context) -> Hints<'_> {
        let protected = matches!(context.modal, Some("command_prompt" | "credential"));
        Hints::collect(
            self.command_registry(),
            if protected {
                self.keymap.protected.map()
            } else {
                self.keymap.resolver.map()
            },
            context,
            self.stop_keys(),
            |def| self.discoverable(def),
        )
    }

    pub(in crate::grid::workspace) fn discoverable(&self, def: &Definition) -> bool {
        def.visibility != Visibility::Internal && !self.vim_command_disabled(&def.id)
    }

    pub(in crate::grid::workspace) fn vim_command_disabled(&self, id: &str) -> bool {
        !self.keymap.vim_enabled
            && self.command_registry().definition(id).is_some_and(|def| {
                def.owner == Owner::Host
                    && (def.id.starts_with("vim.")
                        || def.id.starts_with("panel.vim.")
                        || def.id.starts_with("command_history.")
                        || matches!(def.id.as_str(), "terminal.open_ex" | "terminal.search"))
            })
    }

    pub(in crate::grid::workspace) fn command_title(&self, id: &str) -> Option<&str> {
        self.command_title_for(id, &json!({}))
    }

    pub(in crate::grid::workspace) fn command_title_for(
        &self,
        id: &str,
        args: &Value,
    ) -> Option<&str> {
        let def = self.command_registry().definition(id)?;
        self.discoverable(def).then(|| match &def.owner {
            Owner::Host => {
                let name = def.name_for(id, args);
                i18n::lookup(name).unwrap_or(name)
            }
            _ => &def.name,
        })
    }
}

impl<'a> Hints<'a> {
    #[cfg(test)]
    pub(in crate::grid::workspace) fn for_keys(
        registry: &'a HostRegistry,
        keymap: &'a Keymap,
        context: &Context,
    ) -> Self {
        Self::collect(registry, keymap, context, StopKeys::default(), |_| true)
    }
    fn collect(
        registry: &'a HostRegistry,
        keymap: &'a Keymap,
        context: &Context,
        stop_keys: StopKeys,
        discoverable: impl Fn(&Definition) -> bool,
    ) -> Self {
        let mut index = HashMap::<_, Vec<_>>::new();
        for (keys, binding) in keymap.effective(context) {
            let Some(def) = binding
                .command
                .as_deref()
                .and_then(|id| registry.definition(id))
            else {
                continue;
            };
            // The palette still offers a configured preset when its physical keys
            // are temporarily reserved. Only the displayed shortcuts are filtered.
            if discoverable(def) {
                index
                    .entry(def.id.as_str())
                    .or_default()
                    .push((keys, binding));
            }
        }
        for values in index.values_mut() {
            // Match Keymap::primary, including the tie break on physical sequence.
            values.sort_by_key(|(keys, binding)| {
                std::cmp::Reverse((
                    binding.primary,
                    binding.layer,
                    binding.profile.is_some(),
                    *keys,
                ))
            });
        }
        Hints {
            registry,
            index,
            keymap,
            context: context.clone(),
            stop_keys,
            vim: OnceCell::new(),
        }
    }

    /// Menus and buttons asking only about host actions need no Vim traversal.
    pub(in crate::grid::workspace) fn vim_keys(&self) -> &BTreeMap<&'static str, Vec<String>> {
        self.vim
            .get_or_init(|| vim_groups(self.keymap, &self.context, &self.stop_keys))
    }

    pub(in crate::grid::workspace) fn routes(&self, id: &str) -> &[Route<'_>] {
        self.registry
            .definition(id)
            .and_then(|def| self.index.get(def.id.as_str()))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Preserve the ranked alternatives when another input owner claims a shortcut.
    pub(in crate::grid::workspace) fn retain_routes(&mut self, allow: impl Fn(&Sequence) -> bool) {
        for routes in self.index.values_mut() {
            routes.retain(|(keys, _)| allow(keys));
        }
    }

    pub(in crate::grid::workspace) fn keys(&self, id: &str, args: &Value) -> Vec<String> {
        let Some(def) = self.registry.definition(id) else {
            return Vec::new();
        };
        if id.starts_with("vim.")
            && args.as_object().is_some_and(|args| args.is_empty())
            && let Some(keys) = self.vim_keys().get(id)
        {
            return keys.clone();
        }
        self.routes(id)
            .iter()
            .filter(|(keys, _)| self.stop_keys.reachable(keys.strokes()))
            .filter_map(|(keys, binding)| {
                let other = binding.command.as_deref()?;
                def.same_preset(id, args, other, &binding.args)
                    .then(|| key_label(keys))
            })
            .collect()
    }

    pub(in crate::grid::workspace) fn primary_for(&self, id: &str, args: &Value) -> Option<String> {
        self.keys(id, args).into_iter().next()
    }

    /// Legacy controls remain visible only until their command is registered or the
    /// physical sequence is claimed by another assignment, including an explicit unbind.
    pub(in crate::grid::workspace) fn legacy(&self, label: &str) -> Option<String> {
        let sequence = label.parse::<Sequence>().ok()?;
        let mut prefix = String::new();
        for key in sequence.strokes() {
            if !prefix.is_empty() {
                prefix.push(' ');
            }
            prefix.push_str(key.as_str());
            if let Some(binding) = self.keymap.resolve(&prefix.parse().ok()?, &self.context)
                && (binding.immediate
                    || binding.command.is_none()
                    || prefix == sequence.to_string())
            {
                return None;
            }
        }
        Some(key_label(&sequence))
    }

    pub(in crate::grid::workspace) fn primary(&self, id: &str) -> Option<String> {
        self.primary_for(id, &json!({}))
    }
}
