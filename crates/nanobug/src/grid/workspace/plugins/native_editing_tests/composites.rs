use super::*;
use nanobug::commands::{Call, Source as Ingress, Status, composites::Catalog};

#[test]
#[ignore = "uses a native Windows workspace with an isolated formatter"]
fn native_composite_waits_for_real_save_and_stops_after_cancellation_or_format_failure()
-> Result<()> {
    verify_formatter(false)
}

#[test]
#[ignore = "uses a native Windows workspace with an isolated formatter"]
fn native_macro_recorded_ex_write_observes_the_real_formatter_result() -> Result<()> {
    verify_formatter(true)
}

fn verify_formatter(as_macro: bool) -> Result<()> {
    for fail in [false, true] {
        let temp = tempfile::tempdir()?;
        let profile = temp.path().join("profile");
        let project = temp.path().join("workspace");
        fs::create_dir(&project)?;
        let document = project.join("README.md");
        fs::write(&document, "ab cd\n")?;
        let provider = install(
            temp.path(),
            &profile,
            Fixture {
                id: "formatter",
                event: "format",
                selected: None,
                iterations: 0,
                active: true,
                change_files: false,
                reply: Some(if fail {
                    json!({"format_error":"rejected"})
                } else {
                    json!({"edits":[{"start":0,"end":2,"text":"AB"}]})
                }),
            },
        )?;
        let editor = Session::start(options(temp.path(), &profile)?).0;
        native_test::run_async(
            project,
            options(temp.path(), &profile)?,
            move |workspace| use_session(workspace, editor),
            async move |window, app| {
                native_test::prepare_project_layout(window, app).await?;
                until(app, window, "formatter", |ws| {
                    Ok(ws.plugins.view.modules.values().any(|s| *s == State::Ready))
                })
                .await?;
                let (scope, baseline) = step(app, window, |ws, native, cx| {
                    if as_macro {
                        use nanobug::shortcuts::bindings::{Binding, Keymap, Layer};
                        let mut bindings = crate::grid::workspace::keymap::defaults();
                        bindings.push(Binding::new(Layer::User, "F8", "buffer.pin")?);
                        ws.replace_keymap(Keymap::new(bindings), cx);
                        for name in ["q", "a", "shift-;", "enter", "f8", "q"] {
                            ws.key_down(
                                &KeyDownEvent {
                                    keystroke: Keystroke::parse(name)?,
                                    is_held: false,
                                    prefer_character_input: false,
                                },
                                native,
                                cx,
                            );
                            if name == "shift-;" {
                                ws.commit_text("write", native, cx);
                            }
                        }
                        ensure!(ws.projects.active().editor.buffer().pinned());
                        ws.execute_command(
                            "buffer.unpin",
                            json!({}),
                            Call::user(Ingress::Menu),
                            native,
                            cx,
                        )
                        .into_ready()
                        .unwrap()?;
                    }
                    let scope = ConfigScope::Project(ws.projects.active().plugin_scope);
                    set_formatting(ws, scope, Some(provider))?;
                    let catalog: Catalog = toml::from_str(
                        r#"
[[commands]]
id = "user.format"
name = "Save"
steps = [{command = "file.save", optional = true}]
[[commands]]
id = "user.publish"
name = "Save and pin"
steps = [{command = "user.format"}, {command = "buffer.pin"}]
"#,
                    )?;
                    ws.replace_composites(&catalog)?;
                    Ok((
                        scope,
                        ws.projects.active().editor.vim().doc.save_generation(),
                    ))
                })?;
                until(app, window, "on-save formatting", |ws| {
                    Ok(ws
                        .plugins
                        .view
                        .configurations
                        .get(&scope)
                        .and_then(|v| v.applied.formatters.get("md"))
                        .is_some_and(|f| f.on_save == Some(true)))
                })
                .await?;
                for cancel in [true, false] {
                    let task = step(app, window, |ws, native, cx| {
                        let editor = &mut ws.projects.active_mut().editor;
                        editor.edit(|vim, _| {
                            vim.doc.replace(3..5, "xy", true);
                            nanobug::vim::Action::None
                        });
                        let task = ws.execute_command(
                            if as_macro {
                                "vim.macro.play"
                            } else {
                                "user.publish"
                            },
                            if as_macro {
                                json!({"register":"a"})
                            } else {
                                json!({})
                            },
                            Call::user(Ingress::Palette),
                            native,
                            cx,
                        );
                        ensure!(
                            task.status() == Status::Running,
                            "did not await the formatter: {:?}",
                            task.status()
                        );
                        ensure!(!ws.projects.active().editor.buffer().pinned());
                        ensure!(fs::read_to_string(&document)? == "ab cd\n");
                        if cancel {
                            ensure!(task.cancel());
                        }
                        Ok(task)
                    })?;
                    let result = task.wait().await;
                    if cancel {
                        ensure!(result.unwrap_err().status == Status::Cancelled);
                    } else if fail {
                        ensure!(result.unwrap_err().code == "written_without_format");
                    } else {
                        result?;
                    }
                    step(app, window, |ws, _, _| {
                        let buffer = ws.projects.active().editor.buffer();
                        ensure!(buffer.pinned() == (!fail && !cancel));
                        ensure!(buffer.vim.doc.save_generation() == baseline + u64::from(!cancel));
                        ensure!(
                            fs::read_to_string(&document)?
                                == if cancel {
                                    "ab cd\n"
                                } else if fail {
                                    "ab xy\n"
                                } else {
                                    "AB xy\n"
                                }
                        );
                        Ok(())
                    })?;
                }
                Ok(())
            },
        )?;
    }
    Ok(())
}
