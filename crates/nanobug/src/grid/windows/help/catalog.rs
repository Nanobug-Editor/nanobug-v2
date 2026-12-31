//! Build localized, searchable rows from the same keys the editor accepts.
use nanobug::shortcuts::{Group, editor, global, picker, vim};
use nanobug::{
    i18n::{self, text},
    vim::shortcuts as vim_keys,
};

type Rows = Vec<(String, String)>;

/// Convert machine tokens to display notation only after selecting a context.
fn display_key(key: &str) -> String {
    match key {
        editor::SHIFT_WHEEL => text("keys.editor_scroll_horizontal").into(),
        "Escape" | "escape" => "Esc".into(),
        "enter" => "Enter".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "g " => "g Space".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "Ctrl+space" => "Ctrl+Space".into(),
        _ => {
            let (prefix, leaf) = key
                .rsplit_once('+')
                .map_or(("", key), |(p, k)| (&key[..p.len() + 1], k));
            let label = match leaf {
                "Left" => "←",
                "Right" => "→",
                "Up" => "↑",
                "Down" => "↓",
                other => other,
            };
            format!("{prefix}{label}")
        }
    }
}

/// Match compact Vim guide notation (e.g. [B and g↓) against physical keys.
pub(super) fn compact_key(keys: &nanobug::shortcuts::bindings::Sequence) -> Option<String> {
    let [first, second] = keys.strokes() else {
        return None;
    };
    let first = display_key(first.as_str());
    let second = display_key(second.as_str());
    (first.chars().count() == 1 && second.chars().count() == 1).then(|| first + &second)
}

fn localized(groups: &[Group]) -> Rows {
    groups
        .iter()
        .map(|group| {
            let keys = group
                .keys
                .iter()
                .map(|key| display_key(key))
                .collect::<Vec<_>>()
                .join(" / ");
            (keys, text(group.description).into())
        })
        .collect()
}

pub(super) fn editor_commands() -> Rows {
    editor::TABLES
        .iter()
        .flat_map(|groups| localized(groups))
        .collect()
}

pub(super) fn explorer() -> Rows {
    localized(nanobug::shortcuts::manager::GROUPS)
}

pub(super) fn files(preview: bool, choosing: bool) -> Rows {
    let mut rows = localized(if preview {
        picker::preview::GROUPS
    } else {
        picker::GROUPS
    });
    if preview {
        rows.extend(
            vim::normal::GROUPS
                .iter()
                .filter(|group| {
                    [
                        "editor_shortcuts.move",
                        "editor_shortcuts.word_motion",
                        "editor_shortcuts.line_position",
                        "editor_shortcuts.line_jump",
                        "editor_shortcuts.page",
                        "editor_shortcuts.align",
                        "shortcut_guide.half",
                    ]
                    .contains(&group.description)
                })
                .flat_map(|group| localized(std::slice::from_ref(group))),
        );
    }
    if choosing {
        let (command, desc) = if preview {
            (picker::preview::EDIT, "picker.preview_locate_help")
        } else {
            (picker::ACCEPT, "picker.choose_help")
        };
        if let Some((_, description)) = rows
            .iter_mut()
            .find(|(key, _)| *key == display_key(command))
        {
            *description = text(desc).into();
        }
    }
    rows
}

pub(super) fn global(manager: bool) -> Rows {
    let mut rows = localized(global::GROUPS);
    rows.extend(localized(global::terminal::GROUPS));
    if !manager {
        rows.retain(|(keys, _)| keys != global::REFRESH);
    }
    rows
}

/// Related default actions with a shared explanation in the grouped beginner guide.
/// Keys not in a group automatically inherit their registered description and example.
fn covered(key: &str, rows: &Rows) -> bool {
    matches!(
        key,
        editor::SAVE
            | global::FOCUS_LEFT
            | global::FOCUS_DOWN
            | global::FOCUS_UP
            | global::FOCUS_RIGHT
            | "\\"
            | vim::normal::ARROW_LEFT
            | vim::normal::ARROW_RIGHT
            | vim::normal::ARROW_UP
            | vim::normal::ARROW_DOWN
    ) || rows
        .iter()
        .any(|(keys, _)| keys.split(" / ").any(|s| s == key))
}

fn prefix_keys(prefix: &str, suffix: &str) -> String {
    suffix
        .split_whitespace()
        .map(|key| {
            if prefix == "i/a" {
                format!("i{key} / a{key}")
            } else if prefix.starts_with("Ctrl+")
                || key.starts_with("Ctrl+")
                || key.len() > 1 && key.is_ascii()
            {
                format!("{prefix} {key}")
            } else {
                format!("{prefix}{key}")
            }
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

pub(super) fn vim() -> Rows {
    let mut rows: Rows = vim::TABLES
        .iter()
        .flat_map(|groups| localized(groups))
        .collect();
    for (key, desc, example) in vim_keys::examples() {
        if covered(key, &rows) {
            continue;
        }
        let mut parts = text(desc).lines();
        let heading = parts.next().unwrap_or_default();
        let detail = parts.next().unwrap_or_default();
        let result = parts.next().unwrap_or_default();
        rows.push((
            key.into(),
            format!(
                "{heading} · {detail} {} {example}  {result}",
                text("help.example")
            ),
        ));
    }
    let mut commands = Vec::new();
    for (prefix, group) in vim_keys::groups() {
        for &(suffix, desc, _) in group {
            let keys = prefix_keys(prefix, suffix);
            if keys
                .split(" / ")
                .all(|key| rows.iter().any(|(k, _)| k.split(" / ").any(|s| s == key)))
            {
                continue;
            }
            commands.push((keys, prefix, text(desc)));
        }
    }
    // Pair inverse actions without duplicating the command labels or their translations.
    let mut remaining = commands.into_iter().map(Some).collect::<Vec<_>>();
    for index in 0..remaining.len() {
        let Some((mut keys, prefix, caption)) = remaining[index].take() else {
            continue;
        };
        let mut action = caption.to_owned();
        let mut template = match prefix {
            "i/a" => "help.object",
            "Ctrl+x" | "Ctrl+g" => "help.insert_prefix",
            "z#" => "help.height_prefix",
            "zu" => "help.undo_spell",
            _ => "help.prefix",
        };
        let partner = if prefix == "[" {
            Some(match keys.as_str() {
                "[[" => "]]".into(),
                "[]" => "][".into(),
                "[( / [{" => "]) / ]}".into(),
                _ => keys.replace('[', "]"),
            })
        } else {
            [
                ("ge", "gE"),
                ("gj / g↓", "gk / g↑"),
                ("gn", "gN"),
                ("gu", "gU"),
                ("gq", "gw"),
                ("gp", "gP"),
                ("g*", "g#"),
                ("g+", "g-"),
                ("g,", "g;"),
                ("gf", "gF"),
                ("gt", "gT"),
                ("gh", "gH"),
            ]
            .iter()
            .find(|(first, _)| *first == keys)
            .map(|(_, other)| other.to_string())
        };
        if let Some(other) = partner
            && let Some(slot) = remaining[index + 1..]
                .iter_mut()
                .find(|slot| slot.as_ref().is_some_and(|(key, _, _)| key == &other))
            && let Some((other, _, detail)) = slot.take()
        {
            keys.push_str(" / ");
            keys.push_str(&other);
            if caption != detail {
                action.push_str(" / ");
                action.push_str(detail);
            }
            template = "help.paired";
        }
        rows.push((
            keys,
            i18n::format(template, &[("action", &action), ("prefix", &prefix)]),
        ));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_registered(rows: &Rows, groups: &[Group]) {
        for group in groups {
            let description = text(group.description);
            assert!(
                !description.is_empty() && description != group.description,
                "{}",
                group.description
            );
            for key in group.keys {
                let label = display_key(key);
                assert!(
                    rows.iter()
                        .any(|(keys, desc)| desc == description
                            && keys.split(" / ").any(|k| k == label)),
                    "missing {label} in {}",
                    group.description
                );
            }
        }
    }

    #[test]
    fn every_registered_group_has_a_localized_help_row() {
        let modal = vim();
        for table in vim::TABLES {
            assert_registered(&modal, table);
        }
        let editing = editor_commands();
        for table in editor::TABLES {
            assert_registered(&editing, table);
        }
        let shared = global(true);
        assert_registered(&shared, global::GROUPS);
        assert_registered(&shared, global::terminal::GROUPS);
        assert_registered(&explorer(), nanobug::shortcuts::manager::GROUPS);
        assert_registered(&files(false, false), picker::GROUPS);
        assert_registered(&files(true, false), picker::preview::GROUPS);
    }

    #[test]
    fn every_parser_continuation_has_a_searchable_row() {
        let rows = vim();
        for (prefix, commands) in vim_keys::groups() {
            for &(suffix, _, _) in commands {
                let keys = prefix_keys(prefix, suffix);
                for key in keys.split(" / ") {
                    assert!(
                        rows.iter()
                            .any(|(k, d)| k.split(" / ").any(|s| s == key) && !d.is_empty()),
                        "missing {key}"
                    );
                }
            }
        }
    }
}
