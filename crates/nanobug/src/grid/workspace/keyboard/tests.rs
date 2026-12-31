//! Native shortcut routing regressions.

use super::*;

/// Directional shortcuts follow the two-pane layout and can restore the right editor pane.
#[test]
fn normal_window_keys_focus_the_directional_pane() {
    for owner in ["editor", "explorer"] {
        let mode = if owner == "editor" {
            "normal"
        } else {
            "browse"
        };
        for key in ["ctrl-h", "ctrl-j", "ctrl-k", "ctrl-l"] {
            assert_eq!(
                resolved_shell_action(owner, mode, &[key]).as_deref(),
                Some("workspace.focus")
            );
        }
        for key in ["tab", "h", "ctrl-shift-h"] {
            assert_ne!(
                resolved_shell_action(owner, mode, &[key]).as_deref(),
                Some("workspace.focus")
            );
        }
    }
}

/// The default leader is plain Space, with e toggling Explorer from command surfaces.
#[test]
fn explorer_toggle_requires_the_normal_mode_leader() {
    for focus in ["editor", "explorer"] {
        let mode = if focus == "editor" {
            "normal"
        } else {
            "browse"
        };
        assert_eq!(
            resolved_shell_action(focus, mode, &["space", "e"]).as_deref(),
            Some("explorer.toggle")
        );
        for keys in [
            &["e"][..],
            &["ctrl-space", "e"],
            &["shift-space", "e"],
            &["space", "ctrl-e"],
            &["space", "ctrl-shift-e"],
        ] {
            assert_ne!(
                resolved_shell_action(focus, mode, keys).as_deref(),
                Some("explorer.toggle")
            );
        }
    }
    for mode in [
        "insert",
        "visual",
        "visual_line",
        "visual_block",
        "command",
        "search",
    ] {
        assert_ne!(
            resolved_shell_action("editor", mode, &["space", "e"]).as_deref(),
            Some("explorer.toggle")
        );
        assert_ne!(
            resolved_shell_action("editor", mode, &["ctrl-h"]).as_deref(),
            Some("workspace.focus")
        );
    }
}

#[test]
fn plugin_manager_requires_space_then_shift_p_outside_text_input() {
    for focus in ["editor", "explorer"] {
        let mode = if focus == "editor" {
            "normal"
        } else {
            "browse"
        };
        let resolved = |keys: &[&'static str]| {
            resolved_shell_action(focus, mode, keys).as_deref() == Some("plugins.open_manager")
        };
        assert!(resolved(&["space", "shift-p"]));
        assert!(!resolved(&["shift-p"]));
        assert!(!resolved(&["space", "p"]));
        assert!(!resolved(&["space", "ctrl-shift-p"]));
    }
    assert_ne!(
        resolved_shell_action("editor", "insert", &["space", "shift-p"]).as_deref(),
        Some("plugins.open_manager")
    );
}

/// Letter bindings follow Shift even when the native text has the opposite case.
#[test]
fn leader_letter_case_requires_shift() {
    use nanobug::shortcuts::bindings::{Context, Keymap, Sequence};
    let map = Keymap::new(super::super::keymap::defaults());
    let mut owner = Context {
        focus: "editor",
        mode: "normal",
        ..Default::default()
    };
    owner.variables.set_host("window_keys", true).unwrap();
    owner.variables.set_host("has_explorer", true).unwrap();
    let resolve = |base: &'static str, text: &str, shift| {
        let mut key = Keystroke::parse(base).unwrap();
        key.key_char = Some(text.into());
        key.modifiers.shift = shift;
        let stroke = crate::ui::keys::stroke(&key).unwrap();
        let sequence: Sequence = format!("Space {stroke}").parse().unwrap();
        map.resolve(&sequence, &owner)
            .and_then(|b| b.command.as_deref())
    };
    assert_ne!(resolve("l", "L", false), Some("ui.language"));
    assert_eq!(resolve("l", "l", true), Some("ui.language"));
    assert_eq!(resolve("e", "E", false), Some("explorer.toggle"));
    assert_ne!(resolve("e", "e", true), Some("explorer.toggle"));
}

/// The quit group needs both continuations, including in Visual mode.
#[test]
fn leader_close_resolves_grid_and_tab_actions() {
    for (focus, mode) in [
        ("editor", "normal"),
        ("editor", "visual"),
        ("editor", "visual_line"),
        ("editor", "visual_block"),
        ("explorer", "browse"),
    ] {
        let quits = |keys: &[&'static str]| {
            resolved_shell_action(focus, mode, keys).as_deref() == Some("app.quit")
        };
        assert!(quits(&["space", "q", "q"]));
        assert!(quits(&["\\", "q", "q"]));
        for key in ["x", "q", "a", "shift-x", "ctrl-x", "escape"] {
            assert!(!quits(&[key]));
            assert!(!quits(&["space", key]));
        }
    }
    for mode in ["insert", "command", "search"] {
        assert_ne!(
            resolved_shell_action("editor", mode, &["space", "q", "q"]).as_deref(),
            Some("app.quit")
        );
    }
}

/// A modal popup suppresses the application quit group.
#[test]
fn popup_leader_only_closes_the_popup() {
    use nanobug::shortcuts::bindings::{Context, Keymap};
    let map = Keymap::new(super::super::keymap::defaults());
    for modal in ["menu", "settings", "help", "language"] {
        let owner = Context {
            focus: "editor",
            mode: "normal",
            modal: Some(modal),
            ..Default::default()
        };
        for keys in ["Space q q", "Space x", "Space X"] {
            assert!(
                map.resolve(&keys.parse().unwrap(), &owner).is_none(),
                "{modal}: {keys}"
            );
        }
    }
}

/// Start pages and panes offer the project and quit groups through the leader.
#[test]
fn project_and_close_actions_resolve_in_panes_and_on_the_start_page() {
    for (owner, mode) in [
        ("editor", "normal"),
        ("explorer", "browse"),
        ("start", "browse"),
    ] {
        for (group, key, id) in [
            ("p", "a", "project.new_start"),
            ("p", "r", "project.recent"),
            ("q", "q", "app.quit"),
        ] {
            assert_eq!(
                resolved_shell_action(owner, mode, &["space", group, key]).as_deref(),
                Some(id)
            );
        }
        assert!(resolved_shell_action(owner, mode, &["space", "p", "q"]).is_none());
    }
}

/// An editor-only tab shares file and close shortcuts without offering Explorer.
#[test]
fn standalone_editor_omits_explorer_bindings() {
    use nanobug::shortcuts::bindings::{Context, Keymap};
    let map = Keymap::new(super::super::keymap::defaults());
    let mut owner = Context {
        focus: "editor",
        mode: "normal",
        ..Default::default()
    };
    owner.variables.set_host("window_keys", true).unwrap();
    owner.variables.set_host("has_explorer", false).unwrap();
    for key in ["Space e", "\\ e"] {
        assert!(map.resolve(&key.parse().unwrap(), &owner).is_none());
    }
    assert_eq!(
        map.resolve(&"Space q q".parse().unwrap(), &owner)
            .and_then(|b| b.command.as_deref()),
        Some("app.quit")
    );
}

/// Backspace goes up one group, or dismisses the root, while a leader hint is open.
#[test]
fn backspace_returns_to_the_parent_leader_group() {
    let map = nanobug::shortcuts::bindings::Keymap::new(super::super::keymap::defaults());
    let context = nanobug::shortcuts::bindings::Context {
        modal: Some("sequence"),
        focus: "sequence",
        mode: "leader",
        ..Default::default()
    };
    for (key, id) in [
        ("Backspace", "sequence.back"),
        ("Escape", "sequence.cancel"),
    ] {
        let seq = key.parse().unwrap();
        assert_eq!(
            map.resolve(&seq, &context)
                .and_then(|b| b.command.as_deref()),
            Some(id)
        );
        assert!(
            map.resolve(&seq, &Default::default())
                .is_none_or(|b| b.command.as_deref() != Some(id))
        );
    }
}

/// Titles use the current binding's group description, including the Tab group.
#[test]
fn leader_group_title_uses_the_binding_description() {
    for (prefix, description) in [
        ("", None),
        ("b", Some("leader.buffer_group")),
        ("w", Some("leader.window_group")),
        ("Tab", Some("leader.tabpage_group")),
    ] {
        assert_eq!(leader_group_caption(prefix), description);
    }
}

/// The Markdown submenu and dispatch share the registered editor context.
#[test]
fn markdown_view_bindings_require_a_markdown_editor() {
    use nanobug::shortcuts::bindings::{Context, Keymap};
    let mut owner = Context {
        focus: "editor",
        mode: "normal",
        ..Default::default()
    };
    let map = Keymap::new(super::super::keymap::defaults());
    for prefix in ["Space", "\\"] {
        for (key, view) in [("a", "split"), ("e", "edit"), ("p", "preview")] {
            let sequence = format!("{prefix} m {key}").parse().unwrap();
            let resolves = |ctx: &Context| {
                map.resolve(&sequence, ctx)
                    .filter(|b| b.command.as_deref() == Some("markdown.view"))
            };
            assert!(resolves(&owner).is_none());
            owner.variables.set_host("markdown_editor", true).unwrap();
            assert_eq!(resolves(&owner).unwrap().args["view"], view);
            for (focus, mode) in [
                ("editor", "visual"),
                ("editor", "command"),
                ("editor", "insert"),
                ("picker", "normal"),
                ("explorer", "normal"),
            ] {
                assert!(
                    resolves(&Context {
                        focus,
                        mode,
                        ..owner.clone()
                    })
                    .is_none()
                );
            }
            assert!(
                resolves(&Context {
                    vim_pending: true,
                    ..owner.clone()
                })
                .is_none()
            );
            owner.variables.set_host("markdown_editor", false).unwrap();
        }
    }
}

/// Preview navigation maps to wheel and endpoint requests without reaching Vim.
#[test]
fn markdown_preview_uses_row_and_page_scroll_requests() {
    use nanobug::shortcuts::bindings::{Context, Keymap};
    let mut owner = Context {
        focus: "editor",
        mode: "normal",
        ..Default::default()
    };
    owner.variables.set_host("markdown_preview", true).unwrap();
    let map = Keymap::new(super::super::keymap::defaults());
    let scroll = |key: &'static str| {
        let stroke = crate::ui::keys::stroke(&Keystroke::parse(key).unwrap()).unwrap();
        let (binding, _) = map.longest_match(&[stroke], &owner)?;
        if binding.command.as_deref() != Some("markdown.scroll") {
            return None;
        }
        let args: super::super::preview_scroll::Scroll =
            serde_json::from_value(binding.args.clone()).unwrap();
        Some(args.to.input(9))
    };
    for (key, rows) in [
        ("j", 1),
        ("down", 1),
        ("k", -1),
        ("up", -1),
        ("pageup", -9),
        ("pagedown", 9),
        ("ctrl-b", -9),
        ("ctrl-f", 9),
        ("ctrl-u", -4),
        ("ctrl-d", 4),
    ] {
        assert!(matches!(
            scroll(key),
            Some(ScrollInput::Wheel(delta)) if delta == rows
        ));
    }
    assert!(matches!(scroll("home"), Some(ScrollInput::Position(0))));
    for key in ["end", "shift-g"] {
        assert!(matches!(
            scroll(key),
            Some(ScrollInput::Position(usize::MAX))
        ));
    }
    for key in ["i", "x", "ctrl-shift-d", "shift-down"] {
        assert!(scroll(key).is_none());
    }
}

/// Preview prefixes preserve file and tab navigation without dispatching source edits.
#[test]
fn markdown_preview_preserves_buffer_and_tab_navigation() {
    use nanobug::shortcuts::bindings::{Context, Keymap};
    let mut owner = Context {
        focus: "editor",
        mode: "normal",
        ..Default::default()
    };
    owner.variables.set_host("markdown_preview", true).unwrap();
    let map = Keymap::new(super::super::keymap::defaults());
    for (keys, direction) in [
        ("g t", "next"),
        ("g T", "previous"),
        ("g Tab", "last_used"),
        ("g Ctrl+i", "last_used"),
    ] {
        let binding = map.resolve(&keys.parse().unwrap(), &owner).unwrap();
        assert_eq!(binding.command.as_deref(), Some("tabpage.navigate"));
        assert_eq!(binding.args["direction"], direction);
    }
    let top = map.resolve(&"g g".parse().unwrap(), &owner).unwrap();
    assert_eq!(top.command.as_deref(), Some("markdown.preview_top"));
    for (prefix, step, edge) in [("[", "previous", "first"), ("]", "next", "last")] {
        for (key, id, direction) in [
            ("a", "arguments.navigate", step),
            ("A", "arguments.navigate", edge),
            ("b", "buffer.navigate", step),
            ("B", "buffer.navigate", edge),
        ] {
            let binding = map
                .resolve(&format!("{prefix} {key}").parse().unwrap(), &owner)
                .unwrap();
            assert_eq!(binding.command.as_deref(), Some(id));
            assert_eq!(binding.args["direction"], direction);
        }
    }
    assert!(map.resolve(&"] p".parse().unwrap(), &owner).is_none());
}

/// The editor's close gesture leaves plain Escape and macro keys to the modal editor.
#[test]
fn editor_close_keys_leave_normal_commands_to_vim() {
    for (binding, editor) in [
        ("q", false),
        ("alt-escape", true),
        ("escape", false),
        ("shift-x", false),
        ("shift-q", false),
        ("ctrl-q", false),
        ("ctrl-alt-escape", false),
        ("alt-shift-escape", false),
    ] {
        assert_eq!(
            resolved_shell_action("editor", "normal", &[binding]).as_deref()
                == Some("workspace.close_window"),
            editor,
            "{binding}"
        );
    }
}

/// Time synchronous workspace dispatch only. Check each move outside the measured interval.
#[cfg(windows)]
#[test]
#[ignore = "reports Windows native workspace input latency"]
fn native_editor_key_dispatch_latency() -> anyhow::Result<()> {
    use crate::grid::workspace::native_test;
    use anyhow::{Result, ensure};
    use nanobug::plugins::session::Options;
    use std::time::Instant;

    const WARM_UP: usize = 50;
    const ROUNDS: usize = 500;
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let path = project.join("moves.txt");
    std::fs::write(&path, "first\nsecond\n")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                ws.open(path, window, cx);
                ws.sync(window, cx);
                let stroke = |key| -> Result<_> {
                    Ok(KeyDownEvent {
                        keystroke: Keystroke::parse(key)?,
                        is_held: false,
                        prefer_character_input: false,
                    })
                };
                let moves = [(stroke("j")?, 1), (stroke("k")?, 0)];
                let mut samples = Vec::with_capacity(ROUNDS * moves.len());
                for round in 0..WARM_UP + ROUNDS {
                    for (event, row) in &moves {
                        let start = Instant::now();
                        ws.key_down(event, window, cx);
                        let nanos = start.elapsed().as_nanos();
                        let doc = &ws.projects.active().editor.vim().doc;
                        ensure!(
                            doc.location(doc.cursor) == (*row, 0),
                            "round {round}: {} missed row {row}",
                            event.keystroke.key
                        );
                        if round >= WARM_UP {
                            samples.push(nanos);
                        }
                    }
                }
                let doc = &ws.projects.active().editor.vim().doc;
                ensure!(doc.text == "first\nsecond\n" && !doc.modified());
                samples.sort_unstable();
                let percentile = |p: usize| samples[(samples.len() * p).div_ceil(100) - 1];
                eprintln!(
                    "EDITOR_KEY_DISPATCH n={} total_ns={} p50_ns={} p95_ns={} p99_ns={}",
                    samples.len(),
                    samples.iter().sum::<u128>(),
                    percentile(50),
                    percentile(95),
                    percentile(99)
                );
                Ok(())
            })?
        },
    )
}

fn resolved_shell_action(
    focus: &'static str,
    mode: &'static str,
    keys: &[&'static str],
) -> Option<String> {
    use nanobug::shortcuts::bindings::{Context as KeyContext, Decision, Keymap, Resolver};
    let mut context = KeyContext {
        focus,
        mode,
        text: matches!(mode, "insert" | "search" | "command" | "input"),
        vim: focus == "editor",
        modal: (focus == "picker").then_some("picker"),
        ..Default::default()
    };
    if matches!((focus, mode), ("editor", "normal") | ("explorer", "browse")) {
        for var in ["window_keys", "window_controls", "has_explorer"] {
            context.variables.set_host(var, true).unwrap();
        }
    }
    let mut resolver = Resolver::new(Keymap::new(super::super::keymap::defaults()));
    let now = std::time::Instant::now();
    for (index, key) in keys.iter().enumerate() {
        let stroke = crate::ui::keys::stroke(&Keystroke::parse(key).unwrap()).unwrap();
        match resolver.press(stroke, false, &context, now) {
            Decision::Pending => {}
            Decision::Invoke(b) if index + 1 == keys.len() => return b.command.clone(),
            _ => return None,
        }
    }
    None
}

#[test]
fn leader_language_picker_requires_uppercase_l() {
    for leader in ["space", "\\"] {
        for (focus, mode) in [
            ("editor", "normal"),
            ("explorer", "browse"),
            ("picker", "browse"),
        ] {
            let matches = |keys: &[&'static str]| {
                resolved_shell_action(focus, mode, keys).as_deref() == Some("ui.language")
            };
            assert!(matches(&[leader, "shift-l"]), "{focus} {leader}");
            assert!(!matches(&[leader, "l"]));
            assert!(!matches(&[leader, "ctrl-shift-l"]));
            assert!(!matches(&["shift-l"]));
            assert!(!matches(&[leader, "p", "shift-l"]));
        }
        for mode in ["insert", "command", "search"] {
            assert_ne!(
                resolved_shell_action("editor", mode, &[leader, "shift-l"]).as_deref(),
                Some("ui.language")
            );
        }
    }
}

#[test]
fn question_mark_requires_the_leader_and_a_help_target() {
    for leader in ["space", "\\"] {
        for key in ["?", "shift-/"] {
            for (focus, mode, available) in [
                ("editor", "normal", true),
                ("explorer", "browse", true),
                ("picker", "browse", true),
                ("picker", "input", false),
                ("start", "browse", false),
                ("editor", "insert", false),
                ("editor", "command", false),
                ("editor", "search", false),
            ] {
                let matches = |keys: &[&'static str]| {
                    resolved_shell_action(focus, mode, keys).as_deref() == Some("shortcuts.open")
                };
                assert!(!matches(&[key]));
                assert_eq!(
                    matches(&[leader, key]),
                    available,
                    "{focus} {mode} {leader} {key}"
                );
                assert!(!matches(&[leader, "p", key]));
            }
        }
    }
}

/// Apply batch Ex edits through native input and keep substitution choices in the editor.
#[cfg(windows)]
#[test]
#[ignore = "opens a native Windows workspace"]
fn native_batch_edit_and_confirm_substitution() -> anyhow::Result<()> {
    use crate::grid::workspace::native_test;
    use anyhow::{Result, ensure};
    use gpui::EntityInputHandler;
    use nanobug::plugins::session::Options;

    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    let original = "foo one\nkeep foo\nfoo two\n";
    std::fs::create_dir(&project)?;
    std::fs::write(project.join("README.md"), original)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |workspace| workspace.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _keep_temp = temp;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.sync(window, cx);
                let press = |workspace: &mut Workspace,
                             key: &'static str,
                             window: &mut Window,
                             cx: &mut Context<Workspace>|
                 -> Result<()> {
                    workspace.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse(key)?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    Ok(())
                };
                let ex = |workspace: &mut Workspace,
                          command: &str,
                          window: &mut Window,
                          cx: &mut Context<Workspace>|
                 -> Result<()> {
                    press(workspace, ":", window, cx)?;
                    workspace.replace_text_in_range(None, command, window, cx);
                    press(workspace, "enter", window, cx)
                };
                ex(workspace, "g/^foo/s/foo/bar/", window, cx)?;
                ensure!(
                    workspace.projects.active().editor.vim().doc.text
                        == "bar one\nkeep foo\nbar two\n"
                );
                press(workspace, "u", window, cx)?;
                ensure!(workspace.projects.active().editor.vim().doc.text == original);

                use nanobug::shortcuts::bindings::{Binding, Keymap, Layer};
                let mut bindings = crate::grid::workspace::keymap::defaults();
                bindings.push(
                    Binding::new(Layer::User, "y", "vim.delete_char")?
                        .focus("editor")
                        .mode("normal"),
                );
                workspace.replace_keymap(Keymap::new(bindings), cx);
                ex(workspace, "%s/foo/bar/gc", window, cx)?;
                ensure!(!workspace.accepts_text_input(window, cx));
                ensure!(
                    workspace
                        .projects
                        .active()
                        .editor
                        .vim()
                        .substitution_match()
                        == Some(0..3)
                );
                press(workspace, "n", window, cx)?;
                press(workspace, "y", window, cx)?;
                press(workspace, "l", window, cx)?;
                let vim = workspace.projects.active().editor.vim();
                ensure!(vim.substitution_match().is_none());
                ensure!(vim.doc.text == "foo one\nkeep bar\nbar two\n");
                press(workspace, "u", window, cx)?;
                ensure!(workspace.projects.active().editor.vim().doc.text == original);

                ex(workspace, "%s/foo/bar/gc", window, cx)?;
                press(workspace, "escape", window, cx)?;
                let vim = workspace.projects.active().editor.vim();
                ensure!(vim.substitution_match().is_none());
                ensure!(vim.doc.text == original);
                Ok(())
            })?
        },
    )
}
