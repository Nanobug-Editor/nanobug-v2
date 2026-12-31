//! Exercise shortcuts on plugin results and pending file edits through the live workspace.

use super::super::cursor_tests::{press, result_hints};
use super::*;
use nanobug::commands::{Call, Source as CommandSource};

fn check_file_hints(
    ws: &mut Workspace,
    keys: &str,
    w: &Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    use nanobug::i18n;

    let area = ws.plugin_manager_area();
    let _ = ws.plugin_manager_element(area, w, cx);
    let list = ws.plugins.list_panel.read(cx);
    ensure!(list.row_labels(0).concat() == i18n::text("plugin_manager.checking_files"));
    let panel = ws.plugins.panel.read(cx);
    let footer = area.h - 2;
    // The former hard-coded key was in the two-line description above the shortcut row.
    let shown = (footer - 2..=footer)
        .map(|y| panel.row_labels(y).concat())
        .collect::<String>();
    let expected = if keys.is_empty() {
        String::new()
    } else {
        format!("{}: {keys}", i18n::text("picker.hint_cancel"))
    };
    ensure!(
        shown == expected,
        "file check shows {shown:?}, expected {expected:?}"
    );
    ensure!(keys.is_empty() || matches!(panel.first_label_ink(footer), Some((_, true))));
    Ok(())
}

#[test]
#[ignore = "requires offscreen Windows GPUI and the bundled plugin runtime"]
fn native_file_version_check_shows_only_live_cancellation_keys() -> Result<()> {
    use crate::grid::workspace::layout::Focus;
    use nanobug::{commands::Status, plugins::edits::read_project_text};

    let temp = tempfile::tempdir()?;
    let project = temp.path().join("workspace");
    let profile = temp.path().join("profile");
    fs::create_dir(&project)?;
    fs::write(project.join("README.md"), "open")?;
    let closed = project.join("closed.txt");
    fs::write(&closed, "original")?;
    let snapshot = read_project_text(&project, "closed.txt".into())?;
    install(
        temp.path(),
        &profile,
        Fixture {
            id: "check-files",
            event: "command",
            reply: Some(json!({"project_file_edits":[{
                "path": snapshot.path, "version": snapshot.version,
                "edits":[{"start":0, "end":8, "text":"changed"}]
            }]})),
            selected: None,
            iterations: 0,
            active: true,
            change_files: false,
        },
    )?;
    let session = Session::start(options(temp.path(), &profile)?).0;
    native_test::run_async(
        project,
        options(temp.path(), &profile)?,
        move |ws| {
            ws.projects.active_mut().focus_pane(Focus::Editor);
            use_session(ws, session);
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            until(app, handle, "edit provider", |ws| {
                Ok(ws.plugins.view.modules.values().any(|s| *s == State::Ready))
            })
            .await?;
            let esc = json!({"modal":"plugins","mode":"browse","keys":"Escape","unbind":true});
            let q = json!({"modal":"plugins","mode":"browse","keys":"q","unbind":true});
            let back =
                json!({"modal":"plugins","mode":"browse","keys":"F8","command":"plugins.back"});
            let escape =
                json!({"modal":"plugins","mode":"browse","keys":"F9","command":"plugins.escape"});
            for (bindings, keys, inactive, cancel) in [
                (
                    json!([q, esc, back, escape]),
                    "F8/F9",
                    &["q", "escape"][..],
                    Some("f9"),
                ),
                (
                    json!([q, esc, back]),
                    "F8",
                    &["q", "escape", "f9"],
                    Some("f8"),
                ),
                (json!([esc]), "q", &["escape", "f8"], Some("q")),
                (json!([q]), "Esc", &["q"], Some("escape")),
                (json!([]), "q/Esc", &["f8", "f9"], Some("escape")),
                (json!([q, esc]), "", &["q", "escape", "f8", "f9"], None),
            ] {
                step(app, handle, |ws, w, cx| {
                    if ws.plugins.open {
                        press(ws, "escape", w, cx)?;
                    }
                    ws.execute_ex_input("plugin propose", "test", 1, false, w, cx);
                    Ok(())
                })?;
                until(app, handle, "file edit preview", |ws| {
                    Ok(ws.plugins.edit_plan.is_some())
                })
                .await?;
                // Stay in one UI turn so even a fast disk check cannot commit before cancellation.
                let task = step(app, handle, |ws, w, cx| {
                    let mut activate = || {
                        ws.execute_command(
                            "plugins.activate",
                            json!({}),
                            Call::user(CommandSource::Keyboard),
                            w,
                            cx,
                        )
                    };
                    let task = activate();
                    ensure!(task.status() == Status::Running);
                    ensure!(activate().status() == Status::Unavailable);
                    ws.execute_command(
                        "keymap.edit",
                        json!({"scope":"session","bindings":bindings}),
                        Call::user(CommandSource::Menu),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    check_file_hints(ws, keys, w, cx)?;
                    press(ws, "enter", w, cx)?;
                    for key in inactive {
                        press(ws, key, w, cx)?;
                    }
                    check_file_hints(ws, keys, w, cx)?;
                    if let Some(cancel) = cancel {
                        press(ws, cancel, w, cx)?;
                        ensure!(ws.docked_plugins(), "{cancel} did not leave the check");
                    }
                    Ok(task)
                })?;
                let result = task.wait().await;
                if cancel.is_some() {
                    ensure!(result.is_err_and(|e| e.status == Status::Cancelled));
                } else {
                    result?;
                }
                step(app, handle, |ws, _, _| {
                    let buffers = ws.projects.active().editor.buffers();
                    ensure!(buffers[0].vim.doc.text == "open");
                    if cancel.is_some() {
                        ensure!(buffers.len() == 1);
                    } else {
                        ensure!(buffers.len() == 2 && buffers[1].vim.doc.text == "changed");
                    }
                    ensure!(fs::read_to_string(&closed)? == "original");
                    Ok(())
                })?;
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires offscreen Windows GPUI and the bundled plugin runtime"]
fn native_completion_result_hints_use_only_live_bindings() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("workspace");
    let profile = temp.path().join("profile");
    fs::create_dir(&project)?;
    fs::write(project.join("README.md"), "文档\n")?;
    install(
        temp.path(),
        &profile,
        Fixture {
            id: "completion-hints",
            event: "complete",
            reply: Some(json!({"completions":["alpha", "zeta"]})),
            selected: None,
            iterations: 0,
            active: true,
            change_files: false,
        },
    )?;
    let session = Session::start(options(temp.path(), &profile)?).0;
    native_test::run_async(
        project,
        options(temp.path(), &profile)?,
        move |ws| use_session(ws, session),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            until(app, handle, "ready completion provider", |ws| {
                Ok(ws
                    .plugins
                    .view
                    .modules
                    .values()
                    .any(|state| *state == State::Ready))
            })
            .await?;
            let request = step(app, handle, |ws, w, cx| {
                Ok(ws.execute_command(
                    "completion.request",
                    json!({}),
                    Call::user(CommandSource::Menu),
                    w,
                    cx,
                ))
            })?;
            request.wait().await?;
            step(app, handle, |ws, w, cx| {
                ensure!(ws.plugins.open && ws.plugins.rows().len() == 2);
                super::super::cursor_tests::check_list_wheel(ws, "completion", w, cx)?;
                let defaults = result_hints(ws, cx)?.to_ascii_lowercase();
                ensure!(
                    ["ctrl+y", "enter", "ctrl+e", "esc", "ctrl+n", "ctrl+p"]
                        .iter()
                        .all(|key| defaults.contains(key)),
                    "missing default completion bindings: {defaults}"
                );
                let mut area = ws.plugin_manager_area();
                area.w = 48;
                let (compact, _) = ws.plugin_manager_view().manager_frame(area);
                let movement = format!("{}: j/k", nanobug::i18n::text("picker.hint_move"));
                ensure!(
                    matches!(compact.label_ink(&movement), Some((_, true))),
                    "narrow completion list lost its primary movement keys"
                );
                area.h = 1;
                let (initial, _) = ws.plugin_manager_view().manager_frame(area);
                ensure!(initial.label_ink(&movement).is_none());
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","bindings":[
                        {"modal":"plugins","mode":"completion","keys":"Enter","unbind":true},
                        {"modal":"plugins","mode":"completion","keys":"Tab","unbind":true},
                        {"modal":"plugins","mode":"completion","keys":"Ctrl+y","unbind":true},
                        {"modal":"plugins","mode":"completion","keys":"Ctrl+e","unbind":true},
                        {"modal":"plugins","mode":"completion","keys":"Escape","unbind":true},
                        {"modal":"plugins","mode":"completion","keys":"j","unbind":true},
                        {"modal":"plugins","mode":"completion","keys":"Ctrl+n","unbind":true},
                        {"modal":"plugins","mode":"completion","keys":"F8","command":"plugins.activate"},
                        {"modal":"plugins","mode":"completion","keys":"F9","command":"plugins.escape"},
                        {"modal":"plugins","mode":"completion","keys":"F10","command":"plugins.move","args":{"to":"next"}}
                    ]}),
                    Call::user(CommandSource::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                let labels = result_hints(ws, cx)?.to_ascii_lowercase();
                ensure!(
                    ["f8", "f9", "f10"].iter().all(|key| labels.contains(key))
                        && !["enter", "esc", "ctrl+y", "ctrl+e", "ctrl+n"]
                            .iter()
                            .any(|key| labels.contains(key)),
                    "stale completion shortcuts: {labels}"
                );
                for key in ["escape", "enter", "j"] {
                    press(ws, key, w, cx)?;
                    ensure!(ws.plugins.open && ws.plugins.manager.selection == 0);
                }
                press(ws, "f10", w, cx)?;
                ensure!(ws.plugins.manager.selection == 1);
                press(ws, "f8", w, cx)?;
                ensure!(!ws.plugins.open);
                ensure!(ws.projects.active().editor.vim().doc.text.contains("zeta"));
                Ok(())
            })
        },
    )
}
