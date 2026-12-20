//! Resolve current global mappings without stealing the editor's normal keys.

use super::Workspace;
use crate::grid::workspace::{
    keyboard::conflicts_with_builtin_leader, layout::Focus, tabs::ProjectShortcut,
};
use gpui::{Context, KeyDownEvent, Keystroke, OperatingSystem, Window};
use nanobug::{
    plugins::{
        package::{CommandContext, CommandDecl, parse_leader_keys},
        session::{ConfigScope, Key, State, View},
    },
    vim::Mode,
};
use nanobug_plugin_sdk::Instance;

/// Effective command mapping, shared by shortcut help and keyboard dispatch.
pub(in crate::grid::workspace) struct Binding {
    pub label: String,
    pub shortcut: String,
    pub command: String,
    pub key: Key,
    pub issue: Option<&'static str>,
    /// Localized command caption without the plugin name prefix.
    pub title: String,
    /// Localized group captions plus fallback name for user-created prefix paths.
    pub groups: Vec<(String, String)>,
    pub plugin_title: String,
    stroke: Option<Keystroke>,
    custom: bool,
    order: u64,
}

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

/// A bounded ASCII suffix for plugin-owned Leader continuations.
pub(in crate::grid::workspace) fn leader_sequence(value: &str) -> Option<String> {
    let value = value.trim();
    parse_leader_keys(value).or_else(|| {
        // Legacy commands.key accepted spacing after either Leader spelling.
        // Package mapping files are validated strictly before reaching this compatibility path.
        let suffix: String = value
            .strip_prefix("leader ")
            .or_else(|| value.strip_prefix("<leader>"))?
            .split_whitespace()
            .collect();
        parse_leader_keys(&format!("<leader>{suffix}"))
    })
}

/// Accept function/chord mappings or a Leader path outside the built-in reserved leaves.
pub(super) fn valid(value: &str) -> bool {
    parse(value).is_some()
        || leader_sequence(value).is_some_and(|keys| !conflicts_with_builtin_leader(&keys))
}

/// Prefix collisions are ambiguous for Leader commands, just like equal function chords.
pub(super) fn conflicts(left: &str, right: &str) -> bool {
    if let (Some(left), Some(right)) = (leader_sequence(left), leader_sequence(right)) {
        return left.starts_with(&right) || right.starts_with(&left);
    }
    parse(left)
        .zip(parse(right))
        .is_some_and(|(left, right)| left == right)
}

pub(super) fn declaration<'a>(
    view: &'a View,
    namespace: &str,
    id: &str,
) -> Option<&'a CommandDecl> {
    view.installed
        .iter()
        .map(|record| &record.release.manifest)
        .find(|manifest| manifest.identity().namespace() == namespace)
        .or_else(|| {
            view.retained
                .get(namespace)
                .map(|release| &release.manifest)
        })?
        .commands
        .iter()
        .find(|command| command.id == id)
}

/// The help view and the keyboard use the same resolved mapping and availability.
pub(in crate::grid::workspace) fn bindings(
    view: &View,
    project: Option<u64>,
    context: Option<CommandContext>,
) -> Vec<Binding> {
    let configured = view
        .configurations
        .get(&ConfigScope::AllProjects)
        .map(|config| &config.applied.shortcuts);
    let user_keys = configured
        .into_iter()
        .flatten()
        .flat_map(|(owner, mappings)| {
            mappings.iter().filter_map(|(id, mapped)| {
                context
                    .is_some_and(|context| {
                        declaration(view, owner, id).is_none_or(|cmd| cmd.applies(context))
                    })
                    .then_some(mapped.as_str())
                    .filter(|mapped| valid(mapped))
            })
        })
        .collect::<Vec<_>>();
    let mut candidates = Vec::new();
    for record in view.installed.iter() {
        let manifest = &record.release.manifest;
        let namespace = manifest.identity().namespace();
        for command in &manifest.commands {
            let override_key = configured.and_then(|keys| keys.get(&namespace)?.get(&command.id));
            let shortcut = override_key
                .map(String::as_str)
                .or_else(|| record.release.command_key(command))
                .unwrap_or_default();
            let title = record
                .release
                .command_title(command, nanobug::i18n::locale().tag());
            let stroke = parse(&shortcut);
            let key = Key {
                namespace: namespace.clone(),
                instance: Instance {
                    project: project.unwrap_or_default(),
                    module: command.module.clone(),
                },
            };
            let issue = if shortcut.is_empty() {
                Some(nanobug::i18n::text("plugin_feedback.shortcut_unassigned"))
            } else if !valid(shortcut) {
                Some(nanobug::i18n::text("plugin_feedback.shortcut_invalid"))
            } else if !record.enabled {
                Some(nanobug::i18n::text("plugin_feedback.shortcut_disabled"))
            } else if context.is_none_or(|context| !command.applies(context)) {
                Some(nanobug::i18n::text("plugin_feedback.shortcut_context"))
            } else if project.is_none() || view.modules.get(&key) != Some(&State::Ready) {
                Some(nanobug::i18n::text("plugin_feedback.shortcut_module"))
            } else {
                None
            };
            candidates.push(Binding {
                label: format!(
                    "{} · {}",
                    manifest.display(nanobug::i18n::locale().tag()).0,
                    title
                ),
                title: title.into(),
                plugin_title: manifest.display(nanobug::i18n::locale().tag()).0.into(),
                groups: record
                    .release
                    .keymaps
                    .groups
                    .iter()
                    .filter_map(|group| {
                        Some((
                            leader_sequence(&group.keys)?,
                            group.title(nanobug::i18n::locale().tag()).into(),
                        ))
                    })
                    .collect(),
                shortcut: shortcut.into(),
                command: command.id.clone(),
                key,
                issue,
                stroke,
                custom: override_key.is_some(),
                order: record.shortcut_order.get(&command.id).copied().unwrap_or(0),
            });
        }
    }
    let mut occupied = Vec::new();
    candidates.sort_by_key(|binding| (!binding.custom, binding.order));
    for binding in &mut candidates {
        if binding.issue.is_none() {
            if occupied
                .iter()
                .any(|other: &&str| conflicts(other, &binding.shortcut))
                || !binding.custom
                    && user_keys
                        .iter()
                        .any(|other| conflicts(other, &binding.shortcut))
            {
                binding.issue = Some(nanobug::i18n::text("plugin_feedback.shortcut_conflict"));
            } else {
                occupied.push(binding.shortcut.as_str());
            }
        }
    }
    candidates.sort_by_key(|binding| binding.issue.is_some());
    candidates
}

impl Workspace {
    /// Publish the current command mappings without exposing plugin coordinator state.
    pub(in crate::grid::workspace) fn plugin_bindings(&self) -> Vec<Binding> {
        bindings(
            &self.plugins.view,
            self.plugins.active,
            self.plugin_command_context(),
        )
    }

    pub(super) fn plugin_command_context(&self) -> Option<CommandContext> {
        let project = self.projects.active_project()?;
        match (project.focus, project.editor.vim().mode) {
            (Focus::Manager, _) => Some(CommandContext::Explorer),
            (Focus::Editor, Mode::Normal) => Some(CommandContext::EditorNormal),
            (Focus::Editor, Mode::Visual | Mode::VisualLine) => Some(CommandContext::EditorVisual),
            _ => None,
        }
    }

    /// Host mappings are active in command mode only and preserve native text input.
    pub(in crate::grid::workspace) fn plugin_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.modal_open() || self.accepts_native_text() || event.is_held || self.prefix.is_some()
        {
            return false;
        }
        let pressed = &event.keystroke;
        if !pressed.modifiers.alt && !pressed.key.starts_with('f') {
            return false;
        }
        let Some(context) = self.plugin_command_context() else {
            return false;
        };
        let Some(binding) = bindings(&self.plugins.view, self.plugins.active, Some(context))
            .into_iter()
            .find(|binding| {
                binding.issue.is_none()
                    && binding.stroke.as_ref().is_some_and(|stroke| {
                        pressed.key == stroke.key && pressed.modifiers == stroke.modifiers
                    })
            })
        else {
            return false;
        };
        self.plugin_command(binding.key, binding.command, window, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug::plugins::{package::Installed, session::ConfigView};
    use serde_json::json;
    use std::{collections::BTreeMap, sync::Arc};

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
        use nanobug::plugins::session::Options;
        use nanobug_plugin_sdk::Permission;
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let path = root.join("sample.txt");
        std::fs::write(&path, "sample")?;
        let options = Options::take(&mut vec!["--no-plugins".into()], &root)?;
        native_test::run_async(root, options, |_| {}, async move |handle, app| {
            let _temp = temp;
            handle.update(app, |ws, w, cx| -> anyhow::Result<()> {
                let project = ws.projects.active_mut();
                project.focus_pane(Focus::Manager);
                ensure!(project.manager.as_mut().unwrap().select_path(&path));
                let mut record = plugin("Sample", "explorer", 1);
                record.release.manifest.commands[0].context_menu = true;
                let owner = Key {
                    namespace: record.release.manifest.identity().namespace(),
                    instance: Instance { project: project.plugin_scope, module: "main".into() },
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
                ws.projects.active_mut().manager.as_mut().unwrap().key("home", None);
                let menu = ws.vim_menu.as_mut().context("Explorer menu")?;
                menu.menu.move_selection(isize::MAX);
                let command = menu.selected_command().context("plugin action")?;
                ensure!(command.key == owner && command.id == "choose");
                let context = &command.argument["context"];
                ensure!(context["source"] == "explorer" && context["single_file"] == true);
                ensure!(context["paths"] == json!([path.to_string_lossy().replace('\\', "/")]));
                Ok(())
            })?
        })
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

    /// Explicit user mappings reserve their entire path even while their module is unavailable.
    #[test]
    fn leader_conflicts_use_install_priority_then_user_overrides() {
        let mut older = plugin("Earlier", "editor_normal", 1);
        let mut newer = plugin("Later", "editor_normal", 2);
        older.release.manifest.commands[0].key = Some("<leader>g".into());
        newer.release.manifest.commands[0].key = Some("<leader>gg".into());
        let old = older.release.manifest.identity().namespace();
        let new = newer.release.manifest.identity().namespace();
        let mut view = View {
            installed: Arc::new(vec![newer, older]),
            ..Default::default()
        };
        for namespace in [&old, &new] {
            view.modules.insert(
                Key {
                    namespace: namespace.clone(),
                    instance: Instance {
                        project: 1,
                        module: "main".into(),
                    },
                },
                State::Ready,
            );
        }
        let winners = |view: &View| {
            bindings(view, Some(1), Some(CommandContext::EditorNormal))
                .into_iter()
                .filter(|binding| binding.issue.is_none())
                .map(|binding| binding.key.namespace)
                .collect::<Vec<_>>()
        };
        assert_eq!(winners(&view), vec![old.clone()]);
        let mut config = ConfigView::default();
        config.applied.shortcuts.insert(
            new.clone(),
            BTreeMap::from([("choose".into(), "<leader>gg".into())]),
        );
        view.configurations = Arc::new(BTreeMap::from([(ConfigScope::AllProjects, config)]));
        assert_eq!(winners(&view), vec![new.clone()]);
        view.modules.retain(|key, _| key.namespace != new);
        assert!(winners(&view).is_empty());
        assert!(
            bindings(&view, Some(1), Some(CommandContext::Explorer))
                .iter()
                .all(|binding| binding.issue.is_some())
        );
    }

    #[test]
    fn contexts_and_availability_share_the_keyboard_and_help_mapping() {
        let older = plugin("Earlier", "editor_normal", 1);
        let newer = plugin("Later", "editor_normal", 3);
        let visual = plugin("Visual", "editor_visual", 2);
        let namespace = |record: &Installed| record.release.manifest.identity().namespace();
        let (old, new, visual_id) = (namespace(&older), namespace(&newer), namespace(&visual));
        let mut view = View {
            installed: Arc::new(vec![newer, visual, older]),
            ..View::default()
        };
        for project in [1, 2] {
            for owner in [&old, &new, &visual_id] {
                view.modules.insert(
                    Key {
                        namespace: owner.clone(),
                        instance: Instance {
                            project,
                            module: "main".into(),
                        },
                    },
                    State::Ready,
                );
            }
        }
        let winner = |view: &View, project, mode| {
            bindings(view, Some(project), mode)
                .into_iter()
                .find(|entry| entry.issue.is_none() && entry.shortcut == "F10")
                .map(|entry| entry.key.namespace)
        };
        assert_eq!(
            winner(&view, 1, Some(CommandContext::EditorNormal)),
            Some(old.clone())
        );
        assert_eq!(
            winner(&view, 1, Some(CommandContext::EditorVisual)),
            Some(visual_id.clone())
        );
        assert_eq!(winner(&view, 1, Some(CommandContext::Explorer)), None);
        assert_eq!(winner(&view, 1, None), None);
        assert!(
            bindings(&view, Some(1), Some(CommandContext::EditorNormal))
                .iter()
                .any(|binding| binding.key.namespace == new
                    && binding.issue
                        == Some(nanobug::i18n::text("plugin_feedback.shortcut_conflict")))
        );

        let normal = declaration(&view, &new, "choose").unwrap();
        let visual_command = declaration(&view, &visual_id, "choose").unwrap();
        assert!(!normal.shares_context(visual_command));
        let mappings = BTreeMap::from([("choose".into(), "F10".into())]);
        let mut config = ConfigView::default();
        config
            .applied
            .shortcuts
            .insert(new.clone(), mappings.clone());
        config.applied.shortcuts.insert(visual_id.clone(), mappings);
        view.configurations = Arc::new(BTreeMap::from([(ConfigScope::AllProjects, config)]));
        for project in [1, 2] {
            assert_eq!(
                winner(&view, project, Some(CommandContext::EditorNormal)),
                Some(new.clone())
            );
            assert_eq!(
                winner(&view, project, Some(CommandContext::EditorVisual)),
                Some(visual_id.clone())
            );
        }
        view.modules
            .retain(|key, _| key.namespace != new || key.instance.project != 2);
        assert_eq!(winner(&view, 2, Some(CommandContext::EditorNormal)), None);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires the Windows DirectWrite and DirectX renderer"]
    fn native_shortcut_matches_help_and_yields_to_text_input() -> anyhow::Result<()> {
        use crate::{
            grid::{
                render::{Frame, Rect},
                workspace::{native_test, plugins::rows},
            },
            ui::theme::TEXT,
        };
        use anyhow::{Context as _, ensure};
        use nanobug::plugins::session::Options;
        use std::fs;

        let fixture = tempfile::tempdir()?;
        let first = fixture.path().join("first");
        let second = fixture.path().join("second");
        fs::create_dir(&first)?;
        fs::create_dir(&second)?;
        let options = Options::take(
            &mut vec![
                "--plugin-profile".into(),
                fixture.path().join("profile").into_os_string(),
            ],
            fixture.path(),
        )?;
        native_test::run_async(
            first,
            options,
            |workspace| workspace.plugins.options = None,
            async move |handle, cx| {
                cx.update(|app| {
                    handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                        let (second, _) = workspace.projects.add(second, None);
                        let record = plugin("Keys Fixture", "editor_normal", 1);
                        let namespace = record.release.manifest.identity().namespace();
                        let mut config = ConfigView::default();
                        config.applied.shortcuts.insert(
                            namespace.clone(),
                            BTreeMap::from([("choose".into(), "F11".into())]),
                        );
                        let view = View {
                            installed: Arc::new(vec![record]),
                            configurations: Arc::new(BTreeMap::from([(
                                ConfigScope::AllProjects,
                                config,
                            )])),
                            modules: workspace
                                .projects
                                .ordered()
                                .map(|project| {
                                    (
                                        Key {
                                            namespace: namespace.clone(),
                                            instance: Instance {
                                                project: project.plugin_scope,
                                                module: "main".into(),
                                            },
                                        },
                                        State::Ready,
                                    )
                                })
                                .collect(),
                            ..View::default()
                        };
                        workspace.plugins.view = Arc::new(view);
                        let event = |key| -> anyhow::Result<KeyDownEvent> {
                            Ok(KeyDownEvent {
                                keystroke: Keystroke::parse(key)?,
                                is_held: false,
                                prefer_character_input: false,
                            })
                        };
                        let overridden = event("f11")?;
                        let default = event("f10")?;
                        for tab in [0, second] {
                            workspace.projects.select(tab);
                            let project = workspace
                                .projects
                                .active_project_mut()
                                .context("active project")?;
                            project.focus = Focus::Editor;
                            workspace.plugins.active = Some(project.plugin_scope);
                            ensure!(workspace.plugin_shortcut(&overridden, window, cx));
                            ensure!(!workspace.plugin_shortcut(&default, window, cx));

                            let area = Rect {
                                w: 60,
                                h: 18,
                                ..Rect::default()
                            };
                            let mut expected = Frame::new(area.w, area.h);
                            expected.border(
                                nanobug::i18n::text("plugin_manager.shortcuts"),
                                true,
                                false,
                                &workspace.spacing,
                            );
                            for (index, line) in rows::HELP.iter().enumerate() {
                                expected.label(
                                    index + 1,
                                    2..58,
                                    nanobug::i18n::text(line),
                                    TEXT,
                                    &workspace.spacing,
                                );
                            }
                            expected.label(
                                rows::HELP.len() + 1,
                                2..58,
                                &format!("{:<15}{}", "F11", "Keys Fixture · Choose"),
                                TEXT,
                                &workspace.spacing,
                            );
                            workspace.plugins.manager.help = true;
                            ensure!(
                                workspace.plugin_manager_view().manager_frame(area)
                                    == (expected, None)
                            );
                            workspace.plugins.manager.help = false;

                            let editor = &mut workspace.projects.active_mut().editor;
                            editor.buffer_mut().vim.mode = Mode::Insert;
                            ensure!(workspace.accepts_native_text());
                            ensure!(!workspace.plugin_shortcut(&overridden, window, cx));
                            let editor = &mut workspace.projects.active_mut().editor;
                            editor.buffer_mut().vim.mode = Mode::Visual;
                            ensure!(!workspace.accepts_native_text());
                            ensure!(!workspace.plugin_shortcut(&overridden, window, cx));
                        }
                        Ok(())
                    })
                })?
            },
        )
    }
}
