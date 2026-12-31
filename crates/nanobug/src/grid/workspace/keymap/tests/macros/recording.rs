use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_rechecks_the_text_receipt_before_a_mismatching_edit() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut map = defaults();
            map.push(Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert"));
            ws.replace_keymap(Keymap::new(map.clone()), cx);
            keys(ws, w, cx, "q a i j right escape q u 0")?;
            map.push(Binding::new(Layer::User, "Right", "vim.insert.delete")?.mode("insert"));
            ws.replace_keymap(Keymap::new(map), cx);
            for (grants, status, text) in [
                (vec!["edit.vim"], Status::Denied, "abcd"),
                (vec!["edit.vim", "edit.input"], Status::Success, "jbcd"),
            ] {
                let job = ws.execute_command(
                    "vim.macro.play",
                    json!({"register":"a"}),
                    Call::restricted(Origin::User(Source::Keyboard), grants),
                    w,
                    cx,
                );
                let editor = &ws.projects.active().editor;
                ensure!(
                    job.status() == status && editor.vim().doc.text == text,
                    "expected {status:?} and {text:?}, got {:?} and {:?}",
                    job.status(),
                    editor.vim().doc.text
                );
            }
            keys(ws, w, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_drops_only_the_vim_input_discarded_by_a_stop() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut map = defaults();
            map.extend([
                Binding::new(Layer::User, "F6", "execution.cancel")?,
                Binding::new(Layer::User, "F7", "execution.cancel")?,
                Binding::new(Layer::User, "F7 F10", "buffer.pin")?,
                Binding::new(Layer::User, "F8 F9", "execution.cancel")?,
                Binding::new(Layer::User, "Ctrl+F8 F9", "execution.cancel")?,
                Binding::new(Layer::User, "Ctrl+F8 F10", "workspace.split_vertical")?,
                Binding::new(Layer::User, "Ctrl+F7", "execution.cancel")?,
                Binding::new(Layer::User, "Ctrl+F7 F10", "workspace.split_vertical")?,
            ]);
            ws.replace_keymap(Keymap::new(map), cx);
            for (gesture, cancelled, expected, deleted) in [
                ("2 f6", true, "bcd", "a"),
                ("l 2 f8 f9", true, "acd", "b"),
                ("2 0 delete f7", true, "bcd", "a"),
                ("2 f8 x", false, "bcd", "a"),
                ("2 f8", false, "bcd", "a"),
                ("2 l 2 f6", true, "abd", "c"),
                ("shift-' b 2 f8 x", false, "bcd", "a"),
                ("d 2 f8 x", false, "bcd", "a"),
                // A window-command alternative permits editable counts inside this chord.
                ("l ctrl-f8 2 0 delete f9", true, "acd", "b"),
                ("l ctrl-f8 2 x", false, "acd", "b"),
                ("l ctrl-f8 2", false, "acd", "b"),
                ("l ctrl-f7 2", true, "acd", "b"),
                // Dismissing only the shortcut or stopping via the emergency key
                // leaves the editor's count available to the following x.
                ("2 f8 escape", false, "cd", "ab"),
                ("2 ctrl-c", true, "cd", "ab"),
                ("2 ctrl-break", true, "cd", "ab"),
            ] {
                let job = super::super::background_job(ws);
                keys(ws, w, cx, "q a")?;
                keys(ws, w, cx, gesture)?;
                ws.expire_registered_prefix(Instant::now() + Duration::from_secs(30), w, cx);
                keys(ws, w, cx, "x q")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    job.is_cancelled() == cancelled
                        && editor.vim().doc.text == expected
                        && editor.register().text == deleted,
                    "live {gesture} left {:?} with {:?}",
                    editor.vim().doc.text,
                    editor.register().text
                );
                ws.running_shells.clear();
                keys(ws, w, cx, "u 0 shift-2 a")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    editor.vim().doc.text == expected && editor.register().text == deleted,
                    "replaying {gesture} left {:?} with {:?}",
                    editor.vim().doc.text,
                    editor.register().text
                );
                keys(ws, w, cx, "u 0")?;
                ensure!(
                    ws.projects.active().editor.vim().doc.text == "abcd",
                    "{gesture}"
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_a_rebindable_mismatch_when_an_unrelated_job_finishes() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut map = defaults();
            map.push(Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert"));
            ws.replace_keymap(Keymap::new(map), cx);
            let job = super::super::background_job(ws);
            keys(ws, w, cx, "q a i j")?;
            ws.retire_background_prefix(w, cx);
            ws.running_shells.retain(|token| !token.same_request(&job));
            ws.sync(w, cx);
            ensure!(!job.is_cancelled() && ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, w, cx, "right escape q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "jabcd");
            let mut after = defaults();
            after.push(Binding::new(Layer::User, "j Right", "buffer.pin")?.mode("insert"));
            ws.replace_keymap(Keymap::new(after), cx);
            keys(ws, w, cx, "u 0 shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_text_release_belongs_to_the_original_recording() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mapping = || -> Result<Keymap> {
                let mut map = defaults();
                map.push(Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert"));
                Ok(Keymap::new(map))
            };
            ws.replace_keymap(mapping()?, cx);
            for reason in ["menu", "pane", "keymap", "deadline after focus change"] {
                keys(ws, w, cx, "q a i j")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                match reason {
                    "menu" => ws
                        .execute_command(
                            "buffer.pin",
                            json!({"pinned":false}),
                            Call::user(Source::Menu),
                            w,
                            cx,
                        )
                        .into_ready()
                        .unwrap()
                        .map(drop)?,
                    "pane" | "deadline after focus change" => {
                        ws.select_pane(Focus::Manager);
                        if reason != "pane" {
                            ws.expire_registered_prefix(
                                Instant::now() + Duration::from_secs(30),
                                w,
                                cx,
                            );
                        }
                        ws.sync(w, cx);
                        ws.select_pane(Focus::Editor);
                        ws.sync(w, cx);
                    }
                    _ => ws.replace_keymap(mapping()?, cx),
                }
                ensure!(
                    ws.projects.active().editor.vim().doc.text == "jabcd",
                    "{reason}"
                );
                keys(ws, w, cx, "j escape q")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "jjabcd");
                keys(ws, w, cx, "u 0 shift-2 a")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    !editor.buffer().pinned() && editor.vim().doc.text == "jjabcd",
                    "{reason} lost the original editor's boundary, got {:?}",
                    editor.vim().doc.text
                );
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_omits_real_background_stops_and_discarded_interrupts() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        for gesture in ["f6", "f8 f9", "f7", "f8 x", "f8 escape", "f8"] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                let mut map = defaults();
                for (keys, id) in [
                    ("F6", "execution.cancel"),
                    ("F7", "execution.cancel"),
                    ("F7 F10", "buffer.pin"),
                    ("F8 F9", "execution.cancel"),
                ] {
                    let mut binding = Binding::new(Layer::User, keys, id)?;
                    binding.timeout = Some(Duration::from_millis(60));
                    map.push(binding);
                }
                ws.replace_keymap(Keymap::new(map), cx);
                let first = super::super::background_job(ws);
                keys(ws, w, cx, "q a l")?;
                keys(ws, w, cx, gesture)?;
                if matches!(gesture, "f7" | "f8") {
                    std::thread::sleep(Duration::from_millis(80));
                    ws.expire_registered_prefix(Instant::now(), w, cx);
                }
                let stop = matches!(gesture, "f6" | "f7" | "f8 f9");
                ensure!(first.is_cancelled() == stop, "first job, {gesture}");
                let next = super::super::background_job(ws);
                if stop {
                    key(
                        ws,
                        gesture.split_ascii_whitespace().next_back().unwrap(),
                        true,
                        w,
                        cx,
                    )?;
                }
                keys(ws, w, cx, "x q")?;
                ensure!(
                    !next.is_cancelled() && ws.projects.active().editor.vim().doc.text == "acd",
                    "held or recording, {gesture}"
                );
                ws.running_shells.clear();
                let mut after = defaults();
                for keys in ["F6", "F7", "F8", "F9"] {
                    after.push(Binding::new(Layer::User, keys, "buffer.pin")?);
                }
                ws.replace_keymap(Keymap::new(after), cx);
                keys(ws, w, cx, "u 0 shift-2 a")?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    !editor.buffer().pinned() && editor.vim().doc.text == "acd",
                    "recorded {gesture}"
                );
                keys(ws, w, cx, "u 0")?;
                Ok(())
            })??;
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "q b l x q u 0")?;
            let mut map = defaults();
            map.push(Binding::new(Layer::User, "l", "execution.cancel")?);
            ws.replace_keymap(Keymap::new(map), cx);
            let idle = ws.execute_command(
                "execution.cancel",
                json!({}),
                Call::user(Source::Keyboard),
                w,
                cx,
            );
            ensure!(idle.status() == Status::Unavailable);
            let next = super::super::background_job(ws);
            let replay = ws.execute_command(
                "vim.macro.play",
                json!({"register":"b"}),
                Call::user(Source::Menu),
                w,
                cx,
            );
            ensure!(!next.is_cancelled() && replay.status() != Status::Success);
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_replays_timed_out_background_interrupt_text_exactly_once() -> Result<()> {
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, w, cx| -> Result<_> {
            let job = super::super::background_job(ws);
            let mut map = defaults();
            let mut stop = Binding::new(Layer::User, "j j", "execution.cancel")?.mode("insert");
            stop.timeout = Some(Duration::from_millis(70));
            map.push(stop);
            ws.replace_keymap(Keymap::new(map), cx);
            keys(ws, w, cx, "q a i j")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(job)
        })??;
        let deadline = Instant::now() + Duration::from_secs(2);
        while handle.update(app, |ws, _, _| {
            ws.projects.active().editor.vim().doc.text == "abcd"
        })? {
            ensure!(Instant::now() < deadline, "missing typed j");
            app.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "escape q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "jabcd" && !job.is_cancelled());
            ws.running_shells.retain(|token| !token.same_request(&job));
            keys(ws, w, cx, "u 0 shift-2 a")?;
            let vim = ws.projects.active().editor.vim();
            ensure!(
                vim.doc.text == "jabcd" && vim.mode == Mode::Normal,
                "replayed {:?}",
                vim.doc.text
            );
            // The timeout must survive rebinding. Otherwise Escape would be read as a suffix.
            let mut map = defaults();
            map.push(Binding::new(Layer::User, "j Escape", "buffer.pin")?.mode("insert"));
            ws.replace_keymap(Keymap::new(map), cx);
            keys(ws, w, cx, "u 0 shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(!editor.buffer().pinned() && editor.vim().doc.text == "jabcd");
            ensure!(editor.vim().mode == Mode::Normal);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_replays_pending_text_before_a_chosen_command() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut map = defaults();
            map.push(Binding::new(Layer::User, "j j", "vim.leave_mode")?.mode("insert"));
            ws.replace_keymap(Keymap::new(map), cx);
            for source in [Source::Menu, Source::Pointer, Source::Palette] {
                for (id, args, expected) in [
                    ("vim.insert.backspace", json!({}), "尾abcd"),
                    ("text.commit", json!({"text":"甲jj"}), "j甲jj尾abcd"),
                ] {
                    keys(ws, w, cx, "q b i j")?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                    ws.run_user_command(id, args, Call::user(source), w, cx);
                    ws.replace_text_in_range(None, "尾", w, cx);
                    keys(ws, w, cx, "escape q")?;
                    let vim = ws.projects.active().editor.vim();
                    ensure!(
                        vim.doc.text == expected,
                        "{source:?} {id} left {:?}",
                        vim.doc.text
                    );
                    keys(ws, w, cx, "u 0 shift-2 b")?;
                    let vim = ws.projects.active().editor.vim();
                    ensure!(
                        vim.mode == Mode::Normal && vim.doc.text == expected,
                        "{source:?} {id} replayed as {:?} in {:?}",
                        vim.doc.text,
                        vim.mode
                    );
                    keys(ws, w, cx, "u 0")?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                }
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_menu_pointer_and_palette_distinguish_bare_and_preset_commands() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            for source in [Source::Menu, Source::Pointer, Source::Palette] {
                keys(ws, window, cx, "q a")?;
                ws.run_user_command("buffer.pin", json!({}), Call::user(source), window, cx);
                keys(ws, window, cx, "q q b")?;
                ensure!(ws.projects.active().editor.buffer().pinned());
                ws.run_user_command(
                    "buffer.pin",
                    json!({"pinned":false}),
                    Call::user(source),
                    window,
                    cx,
                );
                keys(ws, window, cx, "q")?;
                ensure!(!ws.projects.active().editor.buffer().pinned());
                keys(ws, window, cx, "shift-2 a")?;
                ensure!(ws.projects.active().editor.buffer().pinned(), "{source:?}");
                keys(ws, window, cx, "shift-2 b")?;
                ensure!(!ws.projects.active().editor.buffer().pinned(), "{source:?}");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_pointer_tab_target_never_retargets_the_following_edit() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let project = ws.projects.active();
            let pane = project.active_editor_id();
            let buffer = project.editor.buffer().id;
            let second = project.root.join("other.txt");
            std::fs::write(&second, "other")?;
            keys(ws, window, cx, "q a")?;
            ws.pointer_tab_command(pane, buffer, "buffer.select", json!({}), window, cx);
            keys(ws, window, cx, "x q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            ws.projects.active_mut().open_editor_file(second, 0.)?;
            ws.sync(window, cx);
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Menu),
                window,
                cx,
            );
            ensure!(
                job.status() == nanobug::commands::Status::Unavailable
                    && ws.projects.active().editor.vim().doc.text == "other",
                "replayed a captured tab against another document: {:?}",
                ws.projects.active().editor.vim().doc.text
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_palette_copy_preserves_the_preset_and_never_writes_the_original() -> Result<()> {
    use std::fs;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let file = ws.projects.active().root.join("README.md").canonicalize()?;
            let copy = file.with_file_name("copy.md");
            let mut map = defaults();
            map.push(
                Binding::new(Layer::User, "F8", "file.save")?
                    .args(json!({"mode":"copy","path":"copy.md"})),
            );
            ws.replace_keymap(Keymap::new(map), cx);
            keys(ws, window, cx, "x q a ctrl-shift-p")?;
            ws.replace_text_in_range(None, "F8", window, cx);
            keys(ws, window, cx, "enter l q")?;
            ensure!(fs::read_to_string(&copy)? == "bcd" && fs::read_to_string(&file)? == "abcd");
            fs::remove_file(&copy)?;
            ws.replace_keymap(Keymap::new(defaults()), cx);
            keys(ws, window, cx, "0 x shift-2 a")?;
            ensure!(
                fs::read_to_string(&file)? == "abcd",
                "replayed copy overwrote the source"
            );
            ensure!(fs::read_to_string(&copy)? == "cd");
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.path.as_ref() == Some(&file) && doc.modified() && doc.cursor == 1);
            // The destination now exists. Failure must not fall back to ordinary save
            // or move the cursor via the remaining recorded key.
            keys(ws, window, cx, "0 shift-2 a")?;
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.cursor == 0 && doc.modified() && fs::read_to_string(&file)? == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_held_motion_obeys_repeat_policy_after_rebinding() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "q a l")?;
            for _ in 0..2 {
                key(ws, "l", true, window, cx)?;
            }
            keys(ws, window, cx, "q")?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 3);
            keys(ws, window, cx, "0 shift-2 a")?;
            ensure!(ws.projects.active().editor.vim().doc.cursor == 3);
            let mut map = defaults();
            map.push(Binding::new(Layer::User, "l", "file.save")?);
            ws.replace_keymap(Keymap::new(map), cx);
            let before = ws.projects.active().editor.vim().doc.save_generation();
            keys(ws, window, cx, "0 x shift-2 a")?;
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(std::fs::read_to_string(ws.projects.active().root.join("README.md"))? == "bcd");
            ensure!(
                doc.save_generation() == before + 1,
                "held motion became {} separate saves",
                doc.save_generation() - before
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_held_save_writes_once_per_playback() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let file = ws.projects.active().root.join("README.md");
            let mut map = defaults();
            map.push(Binding::new(Layer::User, "F8", "file.save")?);
            ws.replace_keymap(Keymap::new(map), cx);
            let before = ws.projects.active().editor.vim().doc.save_generation();
            keys(ws, window, cx, "q a x f8")?;
            for _ in 0..2 {
                key(ws, "f8", true, window, cx)?;
            }
            keys(ws, window, cx, "q")?;
            ensure!(std::fs::read_to_string(&file)? == "bcd");
            ensure!(ws.projects.active().editor.vim().doc.save_generation() == before + 1);
            keys(ws, window, cx, "2 shift-2 a")?;
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(std::fs::read_to_string(&file)? == "d" && doc.text == "d");
            ensure!(
                doc.save_generation() == before + 3,
                "recording and two playbacks saved {} times",
                doc.save_generation() - before
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_committed_text_requires_the_real_callers_input_grant() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "q a i")?;
            ws.replace_text_in_range(None, "中文", window, cx);
            keys(ws, window, cx, "escape q u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]),
                window,
                cx,
            );
            ensure!(
                job.status() == Status::Denied,
                "replay without edit.input: {:?}",
                job.status()
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, window, cx, "escape")?;
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::restricted(Origin::User(Source::Keyboard), ["edit.vim", "edit.input"]),
                window,
                cx,
            );
            ensure!(job.status() == Status::Success);
            ensure!(ws.projects.active().editor.vim().doc.text == "中文abcd");
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_failing_ex_stops_before_the_following_edit() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "q a shift-;")?;
            ws.replace_text_in_range(None, "s/a/A/", window, cx);
            keys(ws, window, cx, "enter x q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(
                job.status() == nanobug::commands::Status::Failed,
                "missing Ex match must fail"
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_password_and_risk_review_are_requested_anew_and_never_recorded() -> Result<()> {
    use nanobug::commands::{Definition, Execution, Parameter, Risk, Status, TargetKind, Type};
    use nanobug::vim::Action;
    use std::sync::Arc;
    run_key_test(async move |handle, app| {
        let job = handle.update(app, |ws, window, cx| -> Result<_> {
            Arc::make_mut(&mut ws.command_registry).register_named::<serde_json::Value, ()>(
                "example.access",
                Definition::new("Review credential", TargetKind::Document)
                    .parameter(Parameter::new("password", Type::String).sensitive("example.read"))
                    .risk(Risk::High),
                |_, _, _| Ok(()),
                |ws, _, invocation, args| {
                    let values = invocation
                        .guarded_inputs()
                        .unwrap()
                        .expose(&invocation.call, ws)
                        .unwrap();
                    let expected = if invocation.call.user_macro() {
                        "new-value"
                    } else {
                        "first-value"
                    };
                    if args["password"].is_null() && values["password"] == expected {
                        Execution::success(())
                    } else {
                        Execution::failure(nanobug::commands::Failure::failed("unexpected_input"))
                    }
                },
            )?;
            let mut map = defaults();
            map.push(Binding::new(Layer::User, "F8", "example.access")?);
            ws.replace_keymap(Keymap::new(map), cx);
            keys(ws, window, cx, "q a f8")?;
            ensure!(ws.command_prompt.is_some());
            ws.replace_text_in_range(None, "first-value", window, cx);
            keys(ws, window, cx, "enter y x q u 0")?;
            let listing = ws
                .projects
                .active_mut()
                .editor
                .edit(|vim, reg| vim.execute_ex_line("registers a", reg));
            let Action::ShowListing(listing) = listing.action else {
                anyhow::bail!("missing register listing")
            };
            ensure!(
                listing
                    .lines()
                    .last()
                    .is_some_and(|line| line.ends_with("\"a   F8x")),
                "unexpected recorded event"
            );
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(job.status() == Status::Running && ws.command_prompt.is_some());
            ws.replace_text_in_range(None, "new-value", window, cx);
            keys(ws, window, cx, "enter")?;
            ensure!(
                job.status() == Status::Running
                    && ws.command_prompt.is_some()
                    && !ws.accepts_native_text()
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            keys(ws, window, cx, "y")?;
            Ok(job)
        })??;
        job.wait_guarded().await?;
        ensure!(
            handle.update(app, |ws, _, _| ws.projects.active().editor.vim().doc.text
                == "bcd")?
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_resolves_a_new_ambiguous_last_key_before_returning_to_the_user() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "q a x q u 0")?;
            let mut map = defaults();
            map.push(Binding::new(Layer::User, "x y", "vim.delete_line")?);
            ws.replace_keymap(Keymap::new(map), cx);
            keys(ws, window, cx, "shift-2 a")?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "bcd"
                    && ws.keymap.resolver.prefix().is_none()
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace with an isolated clipboard"]
fn native_macro_replays_pending_text_before_a_native_paste() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut map = defaults();
            map.push(Binding::new(Layer::User, "j j", "vim.leave_mode")?.mode("insert"));
            ws.replace_keymap(Keymap::new(map), cx);
            keys(ws, w, cx, "q b i j")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            ws.paste(ClipboardItem::new_string("甲".into()), w, cx);
            keys(ws, w, cx, "escape q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "j甲abcd");

            cx.write_to_clipboard(ClipboardItem::new_string("乙".into()));
            keys(ws, w, cx, "u 0")?;
            let denied = ws.execute_command(
                "vim.macro.play",
                json!({"register":"b"}),
                Call::restricted(Origin::User(Source::Keyboard), ["edit.vim", "edit.input"]),
                w,
                cx,
            );
            let vim = ws.projects.active().editor.vim();
            ensure!(
                denied.status() == Status::Denied && vim.doc.text == "jabcd",
                "paste without clipboard.read left {:?} with {:?}",
                vim.doc.text,
                denied.status()
            );
            keys(ws, w, cx, "escape u 0 shift-2 b")?;
            let vim = ws.projects.active().editor.vim();
            ensure!(
                vim.mode == Mode::Normal && vim.doc.text == "j乙abcd",
                "native paste replayed as {:?} in {:?}",
                vim.doc.text,
                vim.mode
            );
            keys(ws, w, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace with an isolated clipboard"]
fn native_macro_keeps_pending_text_in_order_across_completion_preedit_and_paste() -> Result<()> {
    run_key_test(async move |handle, app| {
        let replay = handle.update(app, |ws, w, cx| -> Result<_> {
            std::fs::write(ws.projects.active().root.join("jj-example.txt"), "")?;
            let mut map = defaults();
            map.push(Binding::new(Layer::User, "j j", "vim.leave_mode")?.mode("insert"));
            ws.replace_keymap(Keymap::new(map), cx);
            keys(ws, w, cx, "q b o j ctrl-x ctrl-f ctrl-y j")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd\njj-example.txt");
            ws.replace_and_mark_text_in_range(None, "候选", Some(2..2), w, cx);
            ws.replace_text_in_range(None, "中jj", w, cx);
            keys(ws, w, cx, "j")?;
            ws.paste(ClipboardItem::new_string("甲".into()), w, cx);
            keys(ws, w, cx, "escape q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd\njj-example.txtj中jjj甲");

            cx.write_to_clipboard(ClipboardItem::new_string("乙".into()));
            keys(ws, w, cx, "u 0")?;
            Ok(ws.execute_command(
                "vim.macro.play",
                json!({"register":"b"}),
                Call::user(Source::Keyboard),
                w,
                cx,
            ))
        })??;
        replay.wait_guarded().await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let vim = ws.projects.active().editor.vim();
            ensure!(
                vim.mode == Mode::Normal && vim.doc.text == "abcd\njj-example.txtj中jjj乙",
                "mixed text replayed as {:?} in {:?}",
                vim.doc.text,
                vim.mode
            );
            keys(ws, w, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace with an isolated clipboard"]
fn native_macro_keeps_ime_and_timeouts_but_reads_the_current_clipboard() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.push(
                Binding::new(Layer::User, "j j", "vim.leave_mode")?
                    .focus("editor")
                    .mode("insert"),
            );
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, window, cx, "q a i")?;
            ws.replace_and_mark_text_in_range(None, "候选", Some(2..2), window, cx);
            ws.replace_text_in_range(None, "中jj", window, cx);
            cx.write_to_clipboard(ClipboardItem::new_string("旧".into()));
            keys(ws, window, cx, "ctrl-shift-v j")?;
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(5), window, cx);
            keys(ws, window, cx, "j j q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "中jj旧jabcd");
            cx.write_to_clipboard(ClipboardItem::new_string("新jj".into()));
            keys(ws, window, cx, "u shift-2 a")?;
            let vim = ws.projects.active().editor.vim();
            ensure!(
                vim.mode == Mode::Normal && vim.doc.text == "中jj新jjjabcd",
                "macro: {:?} {:?}",
                vim.mode,
                vim.doc.text
            );
            cx.write_to_clipboard(ClipboardItem::new_string("另".into()));
            keys(ws, window, cx, "u .")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "中jj新jjjabcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_only_submits_its_own_recorded_ex_and_keeps_ctrl_c_as_input() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "q a shift-;")?;
            ws.replace_text_in_range(None, "s/a/A/", window, cx);
            keys(ws, window, cx, "enter q u 0")?;
            let play = |ws: &mut Workspace,
                        name: &str,
                        call: Call,
                        w: &mut Window,
                        c: &mut Context<Workspace>| {
                ws.execute_command("vim.macro.play", json!({"register":name}), call, w, c)
            };
            for call in [
                Call::restricted(Origin::Macro, ["edit.vim"]),
                Call::user(Source::Menu)
                    .child(Origin::Composite("user.external".into()), ["edit.vim"]),
            ] {
                let denied = play(ws, "a", call, window, cx);
                ensure!(denied.status() == Status::Denied);
                ensure!(
                    ws.projects.active().editor.vim().mode == Mode::Normal
                        && ws.projects.active().editor.vim().doc.text == "abcd",
                    "denied delegation left a draft behind"
                );
            }
            keys(ws, window, cx, "q b i")?;
            ws.replace_text_in_range(None, "!", window, cx);
            keys(ws, window, cx, "ctrl-c x q u u 0")?;
            let job = play(ws, "b", Call::user(Source::Keyboard), window, cx);
            ensure!(
                job.status() == Status::Success
                    && ws.projects.active().editor.vim().doc.text == "abcd",
                "recorded Ctrl+C stopped playback"
            );
            // Yank a command including the newline. It is ordinary register data,
            // without an author who recorded an Ex prompt and submitted it.
            keys(ws, window, cx, "i")?;
            ws.replace_text_in_range(None, ":s/a/A/\n", window, cx);
            keys(ws, window, cx, "escape g g 0 shift-' c y y j 0")?;
            ensure!(
                ws.projects
                    .active()
                    .editor
                    .register()
                    .text
                    .starts_with(":s/a/A/"),
                "command was not yanked"
            );
            let denied = play(ws, "c", Call::user(Source::Keyboard), window, cx);
            ensure!(
                denied.status() == Status::Denied
                    && ws.projects.active().editor.vim().doc.text.ends_with("abcd"),
                "yanked text returned {:?} with {:?}",
                denied.status(),
                ws.projects.active().editor.vim().doc.text
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "posts ordinary letters only to the isolated offscreen workspace"]
fn native_macro_physical_insert_keys_rebind_while_ime_commits_stay_literal() -> Result<()> {
    use gpui::AppContext;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP};
    run_key_test(async move |handle, app| {
        let hwnd = handle.update(app, |ws, window, cx| -> Result<_> {
            keys(ws, window, cx, "q a i")?;
            ws.replace_and_mark_text_in_range(None, "j", Some(1..1), window, cx);
            ws.replace_text_in_range(None, "jj", window, cx);
            text::hwnd(window)
        })??;
        app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        for _ in 0..2 {
            for (msg, flags) in [(WM_KEYDOWN, 1isize), (WM_KEYUP, 0xc0000001u32 as isize)] {
                ensure!(unsafe { PostMessageW(hwnd as _, msg, b'J' as usize, flags) } != 0);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while !handle.update(app, |ws, _, _| {
            ws.projects
                .active()
                .editor
                .vim()
                .doc
                .text
                .eq_ignore_ascii_case("jjjjabcd")
        })? {
            ensure!(Instant::now() < deadline, "WM_CHAR did not arrive");
            app.background_executor()
                .timer(Duration::from_millis(10))
                .await;
        }
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "escape q u")?;
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "j j", "buffer.pin")?.mode("insert"));
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, window, cx, "shift-2 a")?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "physical typing did not use the new chord"
            );
            ensure!(ws.projects.active().editor.vim().doc.text == "jjabcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_can_rebind_record_and_select_without_capturing_stop() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut bindings = defaults();
            bindings.push(Binding::new(Layer::User, "F7 F8", "vim.macro.record")?);
            bindings.push(Binding::new(Layer::User, "F9", "vim.macro.select")?);
            bindings.push(Binding::new(Layer::User, "q", "vim.delete_char")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            keys(ws, window, cx, "f7 f8 a q f7 f8")?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "bcd"
                    && !ws.projects.active().editor.register().is_recording_macro()
            );
            keys(ws, window, cx, "2 f9 a")?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == "d"
                    && ws.keymap.resolver.prefix().is_none()
            );
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_palette_references_composite_by_id_not_caption_or_answer() -> Result<()> {
    use nanobug::commands::composites::Catalog;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let install = |ws: &mut Workspace, caption: &str| -> Result<()> {
                let catalog: Catalog = toml::from_str(&format!(
                    r#"
[[commands]]
id = "user.type"
name = "{caption}"
inputs = [{{name = "phrase", kind = "string", required = true}}]
steps = [{{command = "edit.replace_selection", args = {{text = {{from = "input.phrase"}}}}}}]
"#
                ))?;
                ws.replace_composites(&catalog)?;
                Ok(())
            };
            install(ws, "Type a phrase")?;
            keys(ws, window, cx, "q a ctrl-shift-p")?;
            ws.replace_text_in_range(None, "Type a phrase", window, cx);
            keys(ws, window, cx, "enter")?;
            ensure!(ws.command_prompt.is_some());
            ws.replace_text_in_range(None, "before", window, cx);
            keys(ws, window, cx, "enter q u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            install(ws, "Renamed action")?;
            keys(ws, window, cx, "shift-2 a")?;
            ensure!(
                ws.command_prompt.is_some() && ws.palette.is_none(),
                "macro lost the composite ID"
            );
            ws.replace_text_in_range(None, "after", window, cx);
            keys(ws, window, cx, "enter")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "afterabcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_rebound_to_a_mask_stops_instead_of_running_the_tail() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            keys(ws, window, cx, "q a x l x q u u 0")?;
            let mut bindings = defaults();
            bindings.push(Binding::unbind(Layer::User, "l")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            let job = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::user(Source::Keyboard),
                window,
                cx,
            );
            ensure!(job.status() == nanobug::commands::Status::Unavailable);
            ensure!(ws.projects.active().editor.vim().doc.text == "bcd");
            keys(ws, window, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}
