//! Localized group names and the compatibility rules for legacy plugin declarations.
//! A group never creates an input path. The active keymap supplies every continuation.

pub(in crate::grid::workspace) fn leader_group_caption(path: &str) -> Option<&'static str> {
    Some(match path {
        "p" => "leader.project_group",
        "b" => "leader.buffer_group",
        "c" => "leader.code_group",
        "x" => "leader.diagnostics_group",
        "u" => "leader.ui_group",
        "s" => "leader.search_group",
        "w" => "leader.window_group",
        "m" => "leader.markdown_group",
        "Tab" => "leader.tabpage_group",
        _ => return None,
    })
}

/// Reserve builtin groups and leaves, while permitting new descendants of builtin groups.
pub(in crate::grid::workspace) fn conflicts_with_builtin_leader(sequence: &str) -> bool {
    static RESERVED: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        let mut leaves = super::super::keymap::defaults()
            .into_iter()
            .filter_map(|binding| {
                let (prefix, suffix) = binding.keys.strokes().split_first()?;
                (prefix.as_str() == "<Leader>").then(|| {
                    suffix
                        .iter()
                        .map(|s| match s.as_str() {
                            "Tab" => "\t",
                            other => other,
                        })
                        .collect::<String>()
                })
            })
            .collect::<Vec<_>>();
        leaves.sort();
        leaves.dedup();
        leaves
    });
    sequence.contains('\\')
        || RESERVED
            .iter()
            .any(|suffix| suffix.starts_with(sequence) || sequence.starts_with(suffix))
}

/// A plugin can extend a built-in group only on surfaces that support it.
pub(in crate::grid::workspace) fn allows_plugin_leader(
    sequence: &str,
    normal: bool,
    visual: bool,
    markdown: bool,
) -> bool {
    match sequence.as_bytes().first() {
        Some(b'c' | b'x' | b'u' | b's' | b'b') => normal && !visual,
        Some(b'm') => markdown && !visual,
        Some(b'p' | b'w' | b'\t') => !visual,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_leaves_cannot_be_shadowed_and_groups_can_be_extended() {
        for key in ["e", "eg", "c", "cd", "cdg", "p", "\\g"] {
            assert!(conflicts_with_builtin_leader(key), "{key}");
        }
        assert!(!conflicts_with_builtin_leader("cZ"));
        assert!(allows_plugin_leader("gg", false, false, false));
        assert!(allows_plugin_leader("cZ", true, false, false));
        assert!(!allows_plugin_leader("cZ", false, false, false));
        assert!(!allows_plugin_leader("cZ", false, true, false));
        assert!(!allows_plugin_leader("mZ", true, false, false));
        assert!(allows_plugin_leader("mZ", true, false, true));
        assert!(allows_plugin_leader("pZ", false, false, false));
        assert!(!allows_plugin_leader("pZ", false, true, false));
        assert!(nanobug::plugins::package::legacy_leader_keys("<leader>abcdefghi").is_none());
    }
}
