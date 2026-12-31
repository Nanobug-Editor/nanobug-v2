//! Resolve current global mappings without stealing the editor's normal keys.

mod contributions;
mod repair;

use super::Workspace;
use crate::grid::workspace::{
    keyboard::conflicts_with_builtin_leader, layout::Focus, tabs::ProjectShortcut,
};
use gpui::{Keystroke, OperatingSystem};
use nanobug::{
    plugins::package::{CommandContext, CommandDecl},
    vim::Mode,
};

pub(super) fn parse(value: &str) -> Option<Keystroke> {
    let os = if cfg!(windows) {
        OperatingSystem::Windows
    } else if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Linux
    };
    let stroke = Keystroke::parse_with_os(&value.trim().to_ascii_lowercase(), os).ok()?;
    let mods = stroke.modifiers;
    let function = stroke
        .key
        .strip_prefix('f')
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number));
    let modifier_chord = mods.control
        && mods.alt
        && stroke.key.len() == 1
        && stroke.key.as_bytes()[0].is_ascii_alphanumeric();
    let reserved = nanobug::shortcuts::global::function_key(&stroke.key, mods.shift).is_some()
        || cfg!(feature = "plugin-probe") && matches!(stroke.key.as_str(), "f8" | "f9")
        || ProjectShortcut::resolve(&stroke).is_some();
    (stroke.key_char.is_none() && (function || modifier_chord) && !reserved).then_some(stroke)
}

pub(in crate::grid::workspace) use nanobug::plugins::package::legacy_leader_keys as leader_sequence;

pub(in crate::grid::workspace) fn legacy_keys(value: &str) -> Option<String> {
    if let Some(suffix) = leader_sequence(value) {
        return Some(format!(
            "<Leader> {}",
            suffix
                .chars()
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    crate::ui::keys::stroke(&parse(value)?)
        .ok()
        .map(|key| key.to_string())
}

/// Accept function/chord mappings or a Leader path outside the built-in reserved leaves.
pub(super) fn valid(value: &str) -> bool {
    parse(value).is_some()
        || leader_sequence(value).is_some_and(|keys| !conflicts_with_builtin_leader(&keys))
}

/// Prefix collisions are ambiguous for Leader commands, just like equal function chords.
#[cfg(test)]
fn conflicts(left: &str, right: &str) -> bool {
    if let (Some(left), Some(right)) = (leader_sequence(left), leader_sequence(right)) {
        return left.starts_with(&right) || right.starts_with(&left);
    }
    parse(left)
        .zip(parse(right))
        .is_some_and(|(left, right)| left == right)
}

impl Workspace {
    pub(in crate::grid::workspace) fn activity_command_applies(&self, id: &str) -> bool {
        let Some(command) = self.plugins.registrations.get(id) else {
            return false;
        };
        self.plugin_command_context()
            .is_some_and(|context| command.declaration().applies(context))
    }

    pub(super) fn plain_command_context(&self) -> bool {
        !self.keymap.vim_enabled
            && !self.has_active_composition()
            && self.shortcut_context().focus == "editor"
            && self.projects.active_project().is_some_and(|project| {
                project.editor.vim().mode == Mode::Plain
                    && project.editor.vim().accepts_text()
                    && project.editor.markdown_view_mode()
                        != Some(crate::grid::windows::editor::MarkdownViewMode::Preview)
            })
    }

    pub(super) fn plugin_command_context(&self) -> Option<CommandContext> {
        let project = self.projects.active_project()?;
        match (project.focus, project.editor.vim().mode) {
            (Focus::Manager, _) => Some(CommandContext::Explorer),
            (Focus::Editor, Mode::Normal) => Some(CommandContext::EditorNormal),
            (Focus::Editor, Mode::Plain) if self.plain_command_context() => {
                Some(CommandContext::EditorNormal)
            }
            (Focus::Editor, Mode::Visual | Mode::VisualLine) => Some(CommandContext::EditorVisual),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug::plugins::package::Installed;
    use serde_json::json;
    #[cfg(windows)]
    use std::sync::Arc;

    fn plugin(name: &str, context: &str, order: u64) -> Installed {
        serde_json::from_value(json!({
            "release": {
                "manifest": {
                    "name": name, "id": "keys", "version": "1.0.0",
                    "engines": {"nanobug": "*"},
                    "commands": [{
                        "id": "choose", "title": "Choose", "module": "main",
                        "key": "F10", "contexts": [context]
                    }]
                },
                "digest": "fixture", "source": "fixture.zip", "files": {}
            },
            "grants": [], "enabled": true, "shortcut_order": {"choose": order}
        }))
        .unwrap()
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires the native Windows renderer"]
    fn native_manager_menu_plugin_command_captures_authorized_paths_only() -> anyhow::Result<()> {
        use crate::grid::workspace::native_test;
        use anyhow::{Context as _, ensure};
        use nanobug::plugins::session::{Key, Options, State, View};
        use nanobug_plugin_sdk::Instance;
        use nanobug_plugin_sdk::Permission;
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let path = root.join("sample.txt");
        std::fs::write(&path, "sample")?;
        let options = Options::take(&mut vec!["--no-plugins".into()], &root)?;
        native_test::run_async(
            root,
            options,
            |_| {},
            async move |handle, app| {
                let _temp = temp;
                handle.update(app, |ws, w, cx| -> anyhow::Result<()> {
                    let project = ws.projects.active_mut();
                    project.focus_pane(Focus::Manager);
                    ensure!(project.manager.as_mut().unwrap().select_path(&path));
                    let mut record = plugin("Sample", "explorer", 1);
                    record.release.manifest.commands[0].context_menu = true;
                    let owner = Key {
                        namespace: record.release.manifest.identity().namespace(),
                        instance: Instance {
                            project: project.plugin_scope,
                            module: "main".into(),
                        },
                    };
                    let mut view = View {
                        installed: Arc::new(vec![record.clone()]),
                        ..View::default()
                    };
                    ws.plugins.view = Arc::new(view.clone());
                    ensure!(ws.plugin_context_commands().is_empty());
                    view.modules.insert(owner.clone(), State::Ready);
                    ws.plugins.view = Arc::new(view.clone());
                    ensure!(ws.plugin_context_commands()[0].argument.is_null());
                    record.grants.insert(Permission::ReadProject);
                    view.installed = Arc::new(vec![record]);
                    ws.plugins.view = Arc::new(view);
                    ws.open_manager_menu(None, w, cx);
                    ws.projects
                        .active_mut()
                        .manager
                        .as_mut()
                        .unwrap()
                        .move_edge(false);
                    let menu = ws.vim_menu.as_mut().context("Explorer menu")?;
                    menu.menu.move_selection(isize::MAX);
                    let command = menu.selected_command().context("plugin action")?;
                    ensure!(command.key == owner && command.id == "choose");
                    let context = &command.argument["context"];
                    ensure!(context["source"] == "explorer" && context["single_file"] == true);
                    ensure!(context["paths"] == json!([path.to_string_lossy().replace('\\', "/")]));
                    Ok(())
                })?
            },
        )
    }

    #[test]
    fn editor_and_project_shortcuts_remain_reserved() {
        for key in ["F5", "F6", "F7", "ctrl-alt-h", "ctrl-alt-l"] {
            assert!(parse(key).is_none(), "{key}");
        }
        for key in ["F1", "F10", "F24", "ctrl-alt-a"] {
            assert!(parse(key).is_some(), "{key}");
        }
    }

    /// Settings and runtime agree on aliases, case-sensitive paths and prefix conflicts.
    #[test]
    fn leader_shortcuts_share_validation_and_collision_rules() {
        for key in [
            "<leader>gg",
            "leader g g",
            "<leader>g g",
            "<leader>g!",
            "<leader>cZ",
        ] {
            assert!(valid(key), "{key}");
        }
        for key in [
            "<leader>e",
            "<leader>ex",
            "<leader>c",
            "<leader>cd",
            "<leader>\\g",
        ] {
            assert!(!valid(key), "{key}");
        }
        assert!(conflicts("<leader>g", "leader g g"));
        assert!(conflicts("<leader>gg", "<leader>ggx"));
        assert!(!conflicts("<leader>gg", "<leader>gG"));
        assert!(!conflicts("F10", "<leader>gg"));
    }

    /// Apply the exact same normalized package keys, contexts and priorities as a live owner.
    fn default_binding(record: &Installed) -> nanobug::shortcuts::bindings::Binding {
        let manifest = &record.release.manifest;
        contributions::default_key(
            record,
            &manifest.identity().namespace(),
            &manifest.commands[0],
            record.shortcut_order[&manifest.commands[0].id],
        )
        .unwrap()
    }

    #[test]
    fn leader_conflicts_use_install_priority_then_user_overrides() {
        use nanobug::shortcuts::bindings::{Binding, Context, Keymap, Layer, Reason};
        let mut older = plugin("Earlier", "editor_normal", 1);
        let mut later = plugin("Later", "editor_normal", 2);
        older.release.manifest.commands[0].key = Some("<leader>g".into());
        later.release.manifest.commands[0].key = Some("<leader>gg".into());
        let old = default_binding(&older);
        let new = default_binding(&later);
        let cx = Context {
            focus: "editor",
            mode: "normal",
            ..Default::default()
        };
        let root = "Space g".parse().unwrap();
        let leaf = "Space g g".parse().unwrap();
        let map = Keymap::new([new.clone(), old.clone()]);
        assert_eq!(map.resolve(&root, &cx).unwrap().command, old.command);
        assert!(map.resolve(&leaf, &cx).is_none());
        assert_eq!(map.explain(&leaf, &cx)[0].reason, Reason::Conflict);
        let explicit =
            Binding::new(Layer::User, "<Leader> g g", new.command.as_deref().unwrap()).unwrap();
        for active in [true, false] {
            let mut keys = vec![old.clone(), explicit.clone()];
            if active {
                keys.push(new.clone())
            }
            let map = Keymap::new(keys);
            assert!(map.resolve(&root, &cx).is_none());
            assert_eq!(map.resolve(&leaf, &cx).unwrap().layer, Layer::User);
            assert_eq!(map.explain(&root, &cx)[0].reason, Reason::LowerPriority);
        }
        let mut earlier = new.clone();
        earlier.install_order = Some(0);
        let map = Keymap::new([old, earlier]);
        assert!(map.resolve(&root, &cx).is_none());
        assert!(map.resolve(&leaf, &cx).is_some());
    }

    #[test]
    fn contexts_and_availability_share_the_keyboard_and_help_mapping() {
        use nanobug::shortcuts::bindings::{Context, Keymap, Reason};
        let old = default_binding(&plugin("Earlier", "editor_normal", 1));
        let later = default_binding(&plugin("Later", "editor_normal", 3));
        let visual = default_binding(&plugin("Visual", "editor_visual", 2));
        let map = Keymap::new([later, visual.clone(), old.clone()]);
        let keys = "F10".parse().unwrap();
        for (focus, mode, id) in [
            ("editor", "normal", old.command.as_deref()),
            ("editor", "visual", visual.command.as_deref()),
            ("editor", "visual_line", visual.command.as_deref()),
            ("editor", "insert", None),
            ("explorer", "browse", None),
        ] {
            let cx = Context {
                focus,
                mode,
                text: mode == "insert",
                ..Default::default()
            };
            assert_eq!(
                map.resolve(&keys, &cx).and_then(|b| b.command.as_deref()),
                id
            );
            assert_eq!(
                map.effective(&cx)
                    .next()
                    .and_then(|(_, b)| b.command.as_deref()),
                id
            );
            if mode == "normal" {
                assert!(
                    map.explain(&keys, &cx)
                        .iter()
                        .any(|row| row.reason == Reason::Conflict)
                );
            }
        }
    }
}
