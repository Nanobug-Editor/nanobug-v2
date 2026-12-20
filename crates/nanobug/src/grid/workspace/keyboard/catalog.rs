//! Collect command bindings while the opening pane still owns its plugin context.
use super::Workspace;
use crate::grid::workspace::{plugins::shortcuts::leader_sequence, window_keys};
use nanobug::i18n;

fn window_commands() -> Vec<(String, String)> {
    let mut commands = window_keys::help_bindings().collect::<Vec<_>>();
    let mut rows = Vec::new();
    while let Some(&(prefix, keys, _)) = commands.first() {
        let first = keys[0];
        let groups: &[&[&str]] = if prefix == "Ctrl+w" {
            &[
                &["h", "j", "k", "l"],
                &["H", "J", "K", "L"],
                &["s", "v"],
                &["f", "F"],
                &["w", "W"],
                &["t", "b"],
                &["r", "R"],
                &["+", "-"],
                &[">", "<"],
                &["_", "|"],
            ]
        } else {
            &[&["t", "T", "tab"], &["f", "F"]]
        };
        let group = groups.iter().find(|group| group.contains(&first));
        let mut actions = Vec::new();
        let mut labels = Vec::new();
        commands.retain(|&(root, aliases, caption)| {
            if root != prefix
                || !group.map_or(aliases[0] == first, |group| group.contains(&aliases[0]))
            {
                return true;
            }
            actions.push(i18n::text(caption));
            let mut variants = Vec::new();
            for &alias in aliases {
                let label = match alias {
                    "ctrl-d" => "Ctrl+d",
                    "tab" => "Tab",
                    "backspace" => "Backspace",
                    "left" => "←",
                    "right" => "→",
                    "up" => "↑",
                    "down" => "↓",
                    other => other,
                };
                variants.push(label.to_owned());
                if window_keys::CONTROL_ALIASES.contains(&alias) {
                    variants.push(format!("Ctrl+{label}"));
                } else if alias == "^" {
                    variants.extend(["Ctrl+6".to_owned(), "Ctrl+^".to_owned()]);
                } else if alias == "_" {
                    variants.push("Ctrl+Shift+-".to_owned());
                }
            }
            labels.push(format!("{prefix} {}", variants[0]));
            if variants.len() > 1 {
                let alternatives = variants[1..].join(" / ");
                let primary = labels.last_mut().unwrap();
                primary.push_str(&format!(" ({alternatives})"));
            }
            false
        });
        let action = actions.join(" / ");
        let desc = i18n::format(
            if prefix == "Ctrl+w" {
                "help.window_prefix"
            } else {
                "help.window_g"
            },
            &[("action", &action)],
        );
        rows.push((labels.join(" / "), desc));
    }
    rows
}

impl Workspace {
    pub(in crate::grid::workspace) fn populate_shortcut_help(&mut self) {
        let plugins = self
            .plugin_bindings()
            .into_iter()
            .filter(|b| {
                b.issue.is_none()
                    && !b.shortcut.is_empty()
                    && leader_sequence(&b.shortcut).is_none()
            })
            .map(|b| {
                (
                    b.shortcut,
                    i18n::format(
                        "help.plugin_command",
                        &[("plugin", &b.plugin_title), ("action", &b.title)],
                    ),
                )
            })
            .collect();
        let mut vim = window_commands();
        let mut editor = Vec::new();
        if let Some(project) = self.projects.active_project() {
            let pane = &project.editor;
            for (mode, keys, rhs) in pane.vim().shortcut_mappings(pane.register()) {
                let mode = i18n::text(mode);
                vim.push((
                    keys,
                    i18n::format("help.mapping", &[("mode", &mode), ("rhs", &rhs)]),
                ));
            }
        }
        for prefix in ['g', '[', ']'] {
            if let Some(hint) = super::markdown_navigation_hint(prefix) {
                for (suffix, caption, _) in hint.continuations {
                    let action = i18n::text(caption);
                    editor.push((
                        format!("{prefix}{suffix}"),
                        i18n::format("help.preview_action", &[("action", &action)]),
                    ));
                }
            }
        }
        self.help.add_commands(vim, editor, plugins);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_help_covers_both_tables_without_leader() {
        let rows = window_commands();
        assert!(rows.len() < window_keys::help_bindings().count());
        for (_, _, caption) in window_keys::help_bindings() {
            assert!(
                rows.iter().any(|(_, d)| d.contains(i18n::text(caption))),
                "{caption}"
            );
        }
        for key in ["Ctrl+w h", "Ctrl+w l", "Ctrl+w g t", "Ctrl+w d"] {
            assert!(
                rows.iter()
                    .any(|(k, _)| k.split(" / ").any(|s| s.split(" (").next() == Some(key))),
                "{key}"
            );
        }
    }
}
