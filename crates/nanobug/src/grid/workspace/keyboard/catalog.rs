//! Collect command bindings while the opening pane still owns its plugin context.
use super::Workspace;
use nanobug::{
    i18n,
    shortcuts::bindings::{Context as Owner, Keymap, Sequence},
};

impl Workspace {
    /// Recompute the word examples when opening help. A complete manual
    /// exception can make the primary motion different for each operator.
    pub(in crate::grid::workspace) fn vim_word_examples(&self) -> Vec<(String, String)> {
        let mut rows = Vec::new();
        for (operator, motion, object) in [
            (
                "vim.operator.delete",
                "keyboard.delete_word",
                "keyboard.delete_inner_word",
            ),
            (
                "vim.operator.change",
                "keyboard.change_word",
                "keyboard.inner_word",
            ),
            (
                "vim.operator.yank",
                "keyboard.yank_word",
                "keyboard.yank_inner_word",
            ),
        ] {
            for (keys, terminal) in self.vim_combinations(operator, true) {
                let name = match terminal {
                    "vim.motion.word_forward" => motion,
                    "vim.object.inner_word" => object,
                    _ => continue,
                };
                let title = i18n::text(name).lines().next().unwrap_or_default();
                rows.push((keys, title.to_owned()));
            }
        }
        rows
    }

    pub(in crate::grid::workspace) fn refresh_open_help(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(mut owner) = self.help.owner().cloned() else {
            return;
        };
        owner.profile = self.keymap.profile.clone();
        owner.vim = self.keymap.vim_enabled && owner.focus == "editor";
        owner.project_enabled = self.keymap.project_enabled;
        owner.variables = self.keymap.variables.clone();
        self.navigation_variables(&mut owner);
        self.populate_shortcut_help(owner);
        let width = self.help.body(self.help_layout()).w;
        if let Some(list) = &mut self.help.list {
            list.reflow(width, &self.spacing);
        }
        self.refresh_help_panels(cx);
    }

    pub(in crate::grid::workspace) fn populate_shortcut_help(&mut self, owner: Owner) {
        self.help_labels();
        let mut plugins = Vec::new();
        let mut vim = self.vim_word_examples();
        let mut editor = Vec::new();
        let hints = self.command_hints_for(&owner);
        let defaults = Keymap::new(super::super::keymap::defaults());
        let active = self.keymap.resolver.map();
        let mut replaced = std::collections::HashSet::new();
        let mut shown: Vec<(&str, &serde_json::Value)> = Vec::new();
        // Include defaults that were explicitly unbound, so the guide can say so.
        for (keys, binding) in active.effective(&owner).chain(defaults.effective(&owner)) {
            replaced.insert(keys.clone());
            let Some(id) = binding.command.as_deref() else {
                continue;
            };
            let Some(def) = self.command_registry().definition(id) else {
                continue;
            };
            if shown
                .iter()
                .any(|(other, args)| def.same_preset(id, &binding.args, other, args))
            {
                continue;
            }
            let Some(name) = self.command_title_for(id, &binding.args) else {
                continue;
            };
            shown.push((id, &binding.args));
            let keys = hints.keys(id, &binding.args);
            let label = if keys.is_empty() {
                i18n::text("palette.unbound").to_string()
            } else {
                keys.join(" / ")
            };
            let target = if id.starts_with("vim.") || id.starts_with("command_history.") {
                &mut vim
            } else if id.starts_with("workspace.")
                || id.starts_with("keymap.")
                || id.starts_with("palette.")
                || binding.focus.is_none()
            {
                &mut plugins
            } else {
                &mut editor
            };
            target.push((label, name.to_owned()));
        }
        for binding in active.bindings().filter(|b| b.command.is_none()) {
            if active.resolve(&binding.keys, &owner).is_some() {
                replaced.insert(binding.keys.clone());
            }
        }
        let default_groups =
            super::super::vim_commands::vim_groups(&defaults, &owner, &Default::default());
        let groups = hints.vim_keys();
        // Group terminals aren't part of the root slot's effective bindings.
        // Retire static examples even when the entire prefix was unbound.
        let mut terminals = std::collections::BTreeSet::new();
        for (&id, labels) in groups.iter().chain(&default_groups) {
            replaced.extend(
                labels
                    .iter()
                    .filter_map(|label| label.parse::<Sequence>().ok()),
            );
            terminals.insert(id);
        }
        for id in terminals {
            if shown.iter().any(|(other, _)| *other == id) {
                continue;
            }
            let Some(title) = self.command_title(id) else {
                continue;
            };
            let label = groups.get(id).map_or_else(
                || i18n::text("palette.unbound").to_owned(),
                |keys| keys.join(" / "),
            );
            vim.push((label, title.to_owned()));
        }
        self.help
            .add_commands(owner, &replaced, vim, editor, plugins);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_help_covers_both_tables_without_leader() {
        let mut owner = Owner::default();
        owner.variables.set_host("window_keys", true).unwrap();
        let map = Keymap::new(super::super::super::keymap::defaults());
        for (key, id) in [
            ("Ctrl+w h", "workspace.focus"),
            ("Ctrl+w l", "workspace.focus"),
            ("Ctrl+w g t", "tabpage.navigate"),
            ("Ctrl+w d", "workspace.line_diagnostics"),
        ] {
            assert!(
                map.effective(&owner)
                    .any(|(keys, b)| keys.to_string() == key && b.command.as_deref() == Some(id)),
                "{key}"
            );
        }
    }
}
