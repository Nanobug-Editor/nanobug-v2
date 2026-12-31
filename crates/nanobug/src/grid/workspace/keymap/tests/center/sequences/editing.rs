use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_create_from_real_commands_bind_run_and_restart() -> Result<()> {
    let temp = tempfile::tempdir()?;
    for first in [true, false] {
        let data = temp.path().join("profile/data");
        run_config_test(temp.path(), async move |handle, app| {
            handle.update(app, |ws, w, cx| -> Result<()> {
                if first {
                    open(ws, json!({}), w, cx)?;
                    input(ws, "tab c n", w, cx)?;
                    ensure!(
                        ws.accepts_native_text(),
                        "could not create from the shortcut center"
                    );
                    ws.replace_text_in_range(None, "user.protect", w, cx);
                    input(ws, "enter down enter", w, cx)?;
                    ws.replace_and_mark_text_in_range(None, "固定", Some(0..2), w, cx);
                    ensure!(ws.has_active_composition());
                    ws.replace_text_in_range(None, "固定当前标签", w, cx);
                    input(ws, "enter a", w, cx)?;
                    ensure!(ws.accepts_native_text(), "missing command search");
                    ws.replace_text_in_range(None, "buffer.pin", w, cx);
                    ensure!(visible_palette(ws, cx).contains("buffer.pin"));
                    input(ws, "enter", w, cx)?;
                    let restricted = Call::restricted(
                        nanobug::commands::Origin::User(Source::Keyboard),
                        ["keymap.control"],
                    );
                    for call in [restricted, Call::user(Source::Direct)] {
                        let job = ws.execute_command(
                            "keymap.control",
                            json!({"action":"save"}),
                            call,
                            w,
                            cx,
                        );
                        ensure!(
                            job.status() == nanobug::commands::Status::Denied
                                && !data.join("commands/user.toml").exists(),
                            "unauthorized draft save: {:?}",
                            job.status()
                        );
                    }
                    input(ws, "ctrl-s", w, cx)?;
                    ensure!(
                        data.join("commands/user.toml").exists(),
                        "save failed: {}",
                        last_notice(ws)
                    );
                    ensure!(
                        !data.join("keymaps/user.toml").exists(),
                        "saving a command also changed bindings"
                    );
                    ensure!(
                        !ws.projects.active().editor.buffer().pinned(),
                        "editing ran the command"
                    );
                    input(ws, "b enter r f8", w, cx)?;
                    click(ws, 3, 2, w, cx)?;
                    input(ws, "ctrl-s escape", w, cx)?;
                    ensure!(!ws.modal_open(), "binding editor did not close");
                }
                input(ws, "f8", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                ws.execute_command("buffer.unpin", json!({}), Call::user(Source::Menu), w, cx)
                    .into_ready()
                    .unwrap()?;
                input(ws, "ctrl-shift-p", w, cx)?;
                ws.replace_text_in_range(None, "固定当前标签", w, cx);
                ensure!(visible_palette(ws, cx).contains("user.protect"));
                input(ws, "enter", w, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                Ok(())
            })?
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_run_control_forwards_the_result_and_waits_for_arguments() -> Result<()> {
    use nanobug::commands::{Failure, Status};
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::write(data.join("commands/user.toml"), GRAPH)?;
    run_config_test(temp.path(), async move |handle, app| {
        let task = handle.update(app, |ws, w, cx| -> Result<_> {
            open(ws, json!({"command":"user.old"}), w, cx)?;
            input(ws, "tab c", w, cx)?;
            let task = ws.execute_command(
                "keymap.control",
                json!({"action":"execute"}),
                Call::user(Source::Keyboard),
                w,
                cx,
            );
            ensure!(
                task.status() == Status::Running && ws.command_prompt.is_some(),
                "reported {:?} before the required input",
                task.status()
            );
            input(ws, "escape", w, cx)?;
            Ok(task)
        })??;
        ensure!(task.wait().await == Err(Failure::cancelled()));
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(!ws.projects.active().editor.buffer().pinned());
            open(ws, json!({"command":"user.old"}), w, cx)?;
            input(ws, "tab c", w, cx)?;
            let failed = ws.execute_command(
                "keymap.control",
                json!({"action":"execute"}),
                Call::user(Source::Direct),
                w,
                cx,
            );
            ensure!(failed.into_ready().unwrap().unwrap_err().code == "missing_parameter");
            ensure!(ws.command_prompt.is_none() && !ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_copy_rename_override_run_and_promote_keep_stable_ids() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    let other = temp.path().join("second");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir(&other)?;
    fs::write(
        data.join("commands/user.toml"),
        "# custom\n[[commands]]\nid='user.original'\nname='Original'\nsteps=[{command='buffer.pin'}]\n",
    )?;
    fs::create_dir_all(data.join("keymaps"))?;
    fs::write(
        data.join("keymaps/user.toml"),
        "[[bindings]]\nkeys='F8'\ncommand='user.original'\n",
    )?;
    for first in [true, false] {
        let data = data.clone();
        let other = other.clone();
        run_config_test(temp.path(), async move |handle, app| {
            if first {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    open(ws, json!({"command":"user.original"}), w, cx)?;
                    input(ws, "tab c enter down enter", w, cx)?;
                    ws.replace_text_in_range(None, "Renamed", w, cx);
                    input(ws, "ctrl-s", w, cx)?;
                    ensure!(
                        ws.command_registry()
                            .definition("user.original")
                            .unwrap()
                            .name
                            == "Renamed"
                    );
                    input(ws, "q", w, cx)?;
                    ensure!(
                        ws.accepts_native_text(),
                        "copy did not request an independent ID"
                    );
                    ws.replace_text_in_range(None, "copy", w, cx);
                    input(ws, "ctrl-s z", w, cx)?;
                    ensure!(ws.accepts_native_text(), "local override draft is missing");
                    input(ws, "enter down down down enter enter", w, cx)?;
                    ws.replace_text_in_range(None, "buffer.unpin", w, cx);
                    input(ws, "enter ctrl-s", w, cx)?;
                    ensure!(visible_palette(ws, cx).contains("user.copy"));
                    input(ws, "q", w, cx)?;
                    ws.replace_text_in_range(None, "move", w, cx);
                    input(ws, "ctrl-s h", w, cx)?;
                    ensure!(
                        ws.command_registry().definition("user.move").is_some(),
                        "{}",
                        last_notice(ws)
                    );
                    Ok(())
                })??;
                capture(handle, app, "library").await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(visible_palette(ws, cx).contains("commands/user.toml"));
                    input(ws, "j enter a", w, cx)?;
                    ws.replace_text_in_range(None, "buffer.pin", w, cx);
                    input(ws, "enter escape d ctrl-s e", w, cx)?;
                    ensure!(
                        !ws.modal_open(),
                        "direct execution from project library did not close the center"
                    );
                    ensure!(!ws.projects.active().editor.buffer().pinned());
                    Ok(())
                })??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                input(ws, "f8", w, cx)?;
                ensure!(
                    ws.projects.active().editor.buffer().pinned(),
                    "renaming broke F8"
                );
                let run =
                    |ws: &mut Workspace, id: &str, w: &mut Window, cx: &mut Context<Workspace>| {
                        ws.execute_command(id, json!({}), Call::user(Source::Menu), w, cx)
                            .into_ready()
                            .unwrap()
                    };
                run(ws, "user.copy", w, cx)?;
                ensure!(
                    !ws.projects.active().editor.buffer().pinned(),
                    "project override lost"
                );
                ws.open_project(&other, w, cx);
                ws.projects.active_mut().focus_pane(Focus::Editor);
                run(ws, "user.copy", w, cx)?;
                ensure!(
                    ws.projects.active().editor.buffer().pinned(),
                    "project override leaked"
                );
                run(ws, "user.move", w, cx)?;
                ensure!(
                    !ws.projects.active().editor.buffer().pinned(),
                    "promoted copy missing"
                );
                let docs = fs::read_to_string(data.join("commands/user.toml"))?;
                ensure!(docs.starts_with("# custom"), "existing comments lost");
                Ok(())
            })?
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_annotate_uses_typed_inputs_reordered_steps_and_optional_results() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    for first in [true, false] {
        let data = temp.path().join("profile/data");
        run_config_test(temp.path(), async move |handle, app| {
            if first {
                handle.update(app, |ws, w, cx| -> Result<()> {
                    open(ws, json!({}), w, cx)?;
                    input(ws, "tab c n", w, cx)?;
                    ws.replace_text_in_range(None, "annotate", w, cx);
                    input(ws, "enter down enter", w, cx)?;
                    ws.replace_text_in_range(None, "Annotate", w, cx);
                    input(ws, "enter i", w, cx)?;
                    ensure!(ws.accepts_native_text(), "new input did not focus the name");
                    ws.replace_text_in_range(None, "text", w, cx);
                    input(ws, "enter escape i", w, cx)?;
                    ws.replace_text_in_range(None, "keep", w, cx);
                    input(
                        ws,
                        "enter down enter down enter down enter down enter escape a",
                        w,
                        cx,
                    )?;
                    ws.replace_text_in_range(None, "buffer.pin", w, cx);
                    input(ws, "enter down enter", w, cx)?;
                    ws.replace_text_in_range(None, "protect", w, cx);
                    input(ws, "enter down enter", w, cx)?;
                    ws.replace_text_in_range(None, "input.keep", w, cx);
                    input(ws, "enter down enter", w, cx)?;
                    ensure!(visible_palette(ws, cx).contains("input.keep"));
                    Ok(())
                })??;
                capture(handle, app, "step").await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    input(ws, "escape a", w, cx)?;
                    ws.replace_text_in_range(None, "edit.replace_selection", w, cx);
                    input(ws, "enter down down down down down enter", w, cx)?;
                    ensure!(visible_palette(ws, cx).contains("input.text"));
                    input(ws, "enter escape k a", w, cx)?;
                    ws.replace_text_in_range(None, "buffer.unpin", w, cx);
                    input(ws, "enter escape d o", w, cx)?;
                    ws.replace_text_in_range(None, "pinned", w, cx);
                    input(ws, "enter down enter", w, cx)?;
                    ws.replace_text_in_range(None, "steps.protect", w, cx);
                    input(ws, "enter down enter", w, cx)?;
                    ws.replace_text_in_range(None, "false", w, cx);
                    input(ws, "enter escape", w, cx)?;
                    Ok(())
                })??;
                capture(handle, app, "editor").await?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    input(ws, "ctrl-s", w, cx)?;
                    ensure!(
                        data.join("commands/user.toml").is_file(),
                        "{} · {}",
                        last_notice(ws),
                        visible_palette(ws, cx)
                    );
                    let file = toml::from_str::<toml::Table>(&fs::read_to_string(
                        data.join("commands/user.toml"),
                    )?)?;
                    let item = &file["commands"][0];
                    ensure!(item["steps"].as_array().unwrap().len() == 2);
                    ensure!(item["steps"][0]["command"].as_str() == Some("edit.replace_selection"));
                    ensure!(item["steps"][1]["optional"].as_bool() == Some(true));
                    input(ws, "b enter r f8", w, cx)?;
                    click(ws, 3, 2, w, cx)?;
                    input(ws, "down down enter", w, cx)?;
                    ws.replace_text_in_range(None, "TODO ", w, cx);
                    input(ws, "enter down enter ctrl-s escape", w, cx)?;
                    Ok(())
                })??;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                input(ws, "f8", w, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.text == "TODO abcd");
                ensure!(ws.projects.active().editor.buffer().pinned());
                input(ws, "u", w, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                let output = ws
                    .execute_command(
                        "user.annotate",
                        json!({"text":"?"}),
                        Call::user(Source::Direct),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                ensure!(output == json!({"pinned":false}));
                ensure!(ws.projects.active().editor.vim().doc.text == "?abcd");
                Ok(())
            })?
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_small_window_searches_name_id_and_scoped_shortcut_and_supports_clicks()
-> Result<()> {
    use gpui::{AppContext, px, size};
    use nanobug::i18n::text;
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    fs::write(data.join("commands/user.toml"), GRAPH)?;
    fs::write(
        data.join("keymaps/user.toml"),
        format!("{DIRECT}focus='editor'\n"),
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        app.update_window(handle.into(), |_, w, _| w.resize(size(px(570.), px(365.))))?;
        app.background_executor()
            .timer(Duration::from_millis(145))
            .await;
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"user.old"}), w, cx)?;
            input(ws, "tab c", w, cx)?;
            ensure!(visible_palette(ws, cx).contains(text("composites.title")));
            Ok(())
        })??;
        capture(handle, app, "library-small").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (query, expected) in [
                ("parent", "user.caller"),
                ("user.new", "user.new"),
                ("F8", "user.old"),
            ] {
                input(ws, "tab", w, cx)?;
                ws.replace_text_in_range(None, query, w, cx);
                let screen = visible_palette(ws, cx);
                ensure!(
                    screen.contains(expected) && !screen.contains("user.cycle"),
                    "search {query}: {screen}"
                );
                input(ws, "tab", w, cx)?;
            }
            let y = ws.palette_area().unwrap().h - 3;
            let button = crate::ui::components::grid_shortcut::GridShortcut::localized_button(
                text("palette.back"),
            );
            click(ws, 4 + button.columns(&ws.spacing), y, w, cx)?;
            ensure!(
                visible_palette(ws, cx).contains(text("composites.editor")),
                "{}",
                visible_palette(ws, cx)
            );
            Ok(())
        })??;
        capture(handle, app, "editor-small").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            click(ws, 3, 2, w, cx)?;
            ensure!(ws.accepts_native_text(), "add input by mouse");
            ws.replace_text_in_range(None, "additional", w, cx);
            input(ws, "enter escape escape d", w, cx)?;
            ensure!(
                visible_palette(ws, cx).contains(text("composites.removal")),
                "{}",
                visible_palette(ws, cx)
            );
            Ok(())
        })??;
        capture(handle, app, "dependencies-small").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let y = ws.palette_area().unwrap().h - 3;
            click(ws, 3, y, w, cx)?;
            ensure!(fs::read_to_string(data.join("commands/user.toml"))? == GRAPH);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_sequences_undo_policy_rejects_incompatible_steps_and_rolls_back_runtime_failure()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    let file = data.join("commands/user.toml");
    let source = r#"
[[commands]]
id="user.edits"
name="Inline edits"
steps=[
    {command="edit.replace_selection",args={text={value="A"}}},
    {command="user.read"},
    {command="edit.replace_selection",args={text={value="late"}}},
]
[[commands]]
id="user.read"
name="Read"
steps=[{command="file.read",args={path={value="missing/does-not-exist.txt"}},optional=true}]
"#;
    fs::write(&file, source)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            open(ws, json!({"command":"user.edits"}), w, cx)?;
            input(
                ws,
                "tab c enter down down enter down enter down down down down enter ctrl-s",
                w,
                cx,
            )?;
            ensure!(
                last_notice(ws).contains("unsafe_rollback"),
                "{} · {}",
                last_notice(ws),
                visible_palette(ws, cx)
            );
            ensure!(fs::read_to_string(&file)? == source);
            input(ws, "enter ctrl-s e", w, cx)?;
            ensure!(!ws.modal_open());
            ensure!(fs::read_to_string(&file)?.contains("rollback = true"));
            ensure!(
                ws.projects.active().editor.vim().doc.text == "abcd",
                "the first edit was not rolled back"
            );
            open(ws, json!({"command":"user.edits"}), w, cx)?;
            input(
                ws,
                "tab c enter down down enter down enter down down down down enter ctrl-s e",
                w,
                cx,
            )?;
            ensure!(fs::read_to_string(&file)?.contains("independent = true"));
            ensure!(
                ws.projects.active().editor.vim().doc.text == "Aabcd",
                "ran tail after failure or rolled back without permission"
            );
            input(ws, "u", w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}
