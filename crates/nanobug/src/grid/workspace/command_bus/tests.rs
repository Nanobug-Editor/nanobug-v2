//! An externally registered command with an actual delayed document edit and native UI events.
use super::super::{Workspace, layout::Focus, native_test};
use anyhow::{Result, ensure};
use gpui::{Context, KeyDownEvent, Keystroke, Window};
use nanobug::{
    commands::{
        Call, Completion, Definition, Failure, NoArgs, Selection, Source, Status, TargetKind,
    },
    plugins::session::Options,
    shortcuts::bindings::{Binding, Keymap, Layer},
    vim::Action,
};
use serde_json::json;
use std::{
    fs,
    sync::{Arc, mpsc},
};

fn press(
    ws: &mut Workspace,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(key)?,
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
    Ok(())
}

fn complete(ws: &mut Workspace, worker: Completion<()>) {
    worker.commit(ws, |ws, invocation| {
        let target = &invocation.target;
        let editor = ws
            .projects
            .project_by_scope_mut(target.project.unwrap())
            .unwrap()
            .editor_by_id_mut(target.pane.unwrap())
            .unwrap();
        let index = editor.buffer_index(target.buffer.unwrap()).unwrap();
        let range = match target.selection.as_ref().unwrap() {
            Selection::Text { range, .. } => range.clone(),
            Selection::Caret(cursor) => *cursor..*cursor,
            _ => return Err(Failure::unavailable("unsupported_selection")),
        };
        editor.edit_buffer(index, |vim, _| {
            vim.doc.replace(range, "X", true);
            Action::None
        });
        Ok(())
    });
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_commands_keep_original_selection_and_reject_late_edits() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("original");
    let other = temp.path().join("other");
    fs::create_dir_all(&root)?;
    fs::create_dir_all(&other)?;
    fs::write(root.join("README.md"), "abcd")?;
    fs::write(other.join("README.md"), "second")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    let (send, receive) = mpsc::channel();
    native_test::run_async(
        root,
        options,
        move |ws| {
            ws.projects.active_mut().focus_pane(Focus::Editor);
            Arc::make_mut(&mut ws.command_registry)
                .register_named::<NoArgs, ()>(
                    "extension.replace",
                    Definition::new("replace", TargetKind::Document)
                        .risk(nanobug::commands::Risk::Low),
                    |_, _, _| Ok(()),
                    move |_, _, invocation, _| {
                        let (task, worker) = invocation.pending();
                        send.send(worker).unwrap();
                        task
                    },
                )
                .unwrap();
        },
        async move |handle, app| {
            let _temp = temp;
            native_test::prepare_project_layout(handle, app).await?;
            let (captured, pending) = handle.update(app, |ws, window, cx| -> Result<_> {
                press(ws, "v", window, cx)?;
                press(ws, "l", window, cx)?;
                let call = Call::user(Source::Direct);
                let captured = ws.command_registry().capture("buffer.pin", &json!({}), &call, ws)?;
                ensure!(matches!(captured.target().selection.as_ref(), Some(Selection::Text { range, .. }) if range == &(0..2)));
                let pending = ws.execute_command("extension.replace", json!({}), call, window, cx);
                ensure!(pending.status() == Status::Running);
                press(ws, "escape", window, cx)?;
                let (index, _) = ws.projects.add(other, None);
                ensure!(ws.select_tab(index, window, cx));
                Ok((captured, pending))
            })??;
            let worker = receive.try_recv()?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                ensure!(ws.projects.active().editor.vim().doc.text == "second");
                let pinned =
                    ws.execute_command("buffer.pin", json!({}), captured.clone(), window, cx);
                ensure!(pinned.into_ready().unwrap()? == true);
                ensure!(ws.projects.project(0).editor.buffer().pinned());
                ensure!(!ws.projects.active().editor.buffer().pinned());
                complete(ws, worker);
                ensure!(ws.projects.project(0).editor.vim().doc.text == "Xcd");
                ensure!(ws.projects.active().editor.vim().doc.text == "second");
                let stale = ws.execute_command("buffer.unpin", json!({}), captured, window, cx);
                ensure!(stale.into_ready() == Some(Err(Failure::unavailable("stale_document"))));
                ensure!(ws.projects.project(0).editor.buffer().pinned());
                Ok(())
            })??;
            pending.wait().await?;
            let (late, cancelled, closed) =
                handle.update(app, |ws, window, cx| -> Result<_> {
                    let start =
                        |ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
                            ws.execute_command(
                                "extension.replace",
                                json!({}),
                                Call::user(Source::Direct),
                                window,
                                cx,
                            )
                        };
                    let closed = start(ws, window, cx);
                    let project = ws.projects.active();
                    ws.close_editor_title(
                        project.active_editor_id(),
                        project.editor.buffer().id,
                        window,
                        cx,
                    );
                    complete(ws, receive.try_recv()?);
                    ensure!(ws.select_tab(0, window, cx) || ws.projects.selected == 0);
                    let cancelled = start(ws, window, cx);
                    ensure!(cancelled.cancel());
                    complete(ws, receive.try_recv()?);
                    ensure!(ws.projects.active().editor.vim().doc.text == "Xcd");
                    let late = start(ws, window, cx);
                    ws.projects.active_mut().editor.edit(|vim, _| {
                        vim.doc.replace(0..1, "Y", true);
                        Action::None
                    });
                    complete(ws, receive.try_recv()?);
                    ensure!(ws.projects.active().editor.vim().doc.text == "Ycd");
                    Ok((late, cancelled, closed))
                })??;
            ensure!(late.wait().await == Err(Failure::unavailable("stale_document")));
            ensure!(cancelled.wait().await == Err(Failure::cancelled()));
            ensure!(
                closed
                    .wait()
                    .await
                    .is_err_and(|error| error.status == Status::Unavailable)
            );
            handle.update(app, |ws, window, cx| -> Result<()> {
                ws.projects.active_mut().focus_pane(Focus::Editor);
                ws.sync(window, cx);
                ensure!(
                    ws.open_active_tab_menu(window, cx),
                    "expected an ordinary editor before simulating a stale view"
                );
                press(ws, "escape", window, cx)?;
                // A sibling view can publish an edit before this view consumes the notification.
                let call = ws.command_registry().capture(
                    "buffer.pin",
                    &json!({}),
                    &Call::user(Source::Direct),
                    ws,
                )?;
                let mut peer = ws.projects.active().editor.vim().doc.shared_view();
                peer.replace(0..1, "other view", true);
                let result = ws.execute_command("buffer.unpin", json!({}), call, window, cx);
                ensure!(result.into_ready() == Some(Err(Failure::unavailable("stale_document"))));
                ensure!(ws.projects.active().editor.buffer().pinned());
                ensure!(
                    ws.open_active_tab_menu(window, cx),
                    "one stale action hid the entire menu"
                );
                press(ws, "i", window, cx)?;
                ensure!(
                    ws.cursor_menu().is_some(),
                    "disabled pin action dismissed the menu"
                );
                press(ws, "escape", window, cx)?;
                Ok(())
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_command_risk_requires_a_human_for_each_changed_target_or_option() -> Result<()> {
    use nanobug::commands::{Alias, Origin, Parameter, Risk, Type};
    use serde_json::Value;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir_all(&root)?;
    fs::write(root.join("README.md"), "unchanged")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root,
        options,
        move |ws| {
            ws.projects.active_mut().focus_pane(Focus::Editor);
            Arc::make_mut(&mut ws.command_registry)
                .register_named::<Value, ()>(
                    "files.write",
                    Definition::new("write", TargetKind::Project)
                        .permission("files.write")
                        .parameter(Parameter::new("path", Type::String))
                        .parameter(
                            Parameter::new("caption", Type::String)
                                .default_value("original")
                                .display_only(),
                        )
                        .parameter(
                            Parameter::new("force", Type::Bool)
                                .default_value(false)
                                .risk_when(true, Risk::High),
                        )
                        .alias(Alias::new("files.replace", json!({"force":true})))
                        .risk(Risk::Low),
                    |_, _, _| Ok(()),
                    |ws, _, request, args| {
                        let Some(folder) = request
                            .target
                            .project
                            .and_then(|scope| ws.projects.project_by_scope_mut(scope))
                        else {
                            return nanobug::commands::Execution::failure(Failure::unavailable(
                                "project_unavailable",
                            ));
                        };
                        let path = folder.root.join(args["path"].as_str().unwrap());
                        nanobug::commands::Execution::ready(
                            fs::write(path, "changed").map_err(|_| Failure::failed("write")),
                        )
                    },
                )
                .unwrap();
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let file = temp.path().join("project/README.md");
            let other = temp.path().join("project/other.txt");
            let approved = handle.update(app, |ws, w, cx| -> Result<_> {
                let run = |ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>| {
                    ws.execute_command(
                        "files.replace",
                        json!({"path":"README.md"}),
                        Call::user(Source::Keyboard),
                        w,
                        cx,
                    )
                };
                let cancelled = run(ws, w, cx);
                ensure!(cancelled.status() == Status::Running);
                ensure!(ws.modal_open() && !ws.accepts_native_text());
                press(ws, "escape", w, cx)?;
                ensure!(cancelled.status() == Status::Cancelled && !ws.modal_open());
                ensure!(fs::read_to_string(&file)? == "unchanged");
                let pending = run(ws, w, cx);
                ensure!(pending.status() == Status::Running);
                press(ws, "y", w, cx)?;
                ensure!(!ws.modal_open());
                Ok(pending)
            })??;
            approved.wait().await?;
            ensure!(fs::read_to_string(&file)? == "changed");
            handle.update(app, |ws, w, cx| -> Result<()> {
                let again = ws.execute_command(
                    "files.write",
                    json!({"path":"README.md","force":true,"caption":"renamed"}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                ensure!(again.status() == Status::Success && !ws.modal_open());
                for (key, stroke) in [("F8", "f8"), ("F9", "f9")] {
                    let binding = Binding::new(Layer::User, key, "files.replace")?
                        .args(json!({"path":"README.md"}));
                    ws.replace_keymap(Keymap::new(vec![binding]), cx);
                    fs::write(&file, "reset")?;
                    press(ws, stroke, w, cx)?;
                    ensure!(!ws.modal_open() && fs::read_to_string(&file)? == "changed");
                }
                let denied = ws.execute_command(
                    "files.replace",
                    json!({"path":"README.md"}),
                    Call::restricted(Origin::Macro, ["unrelated"]),
                    w,
                    cx,
                );
                ensure!(denied.status() == Status::Denied && !ws.modal_open());
                let changed = ws.execute_command(
                    "files.replace",
                    json!({"path":"other.txt"}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                ensure!(changed.status() == Status::Running && ws.modal_open());
                let area = ws.command_prompt_area().unwrap();
                ws.mouse_down(
                    &gpui::MouseDownEvent {
                        button: gpui::MouseButton::Left,
                        position: ws.metrics.at(
                            (area.x + area.w / 2) as f32 + 2.5,
                            (area.y + area.h) as f32 - 1.5,
                        ),
                        click_count: 1,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                ensure!(changed.status() == Status::Cancelled && !other.exists());
                let preview = ws.execute_command(
                    "files.replace",
                    json!({"path":"other.txt","caption":"文".repeat(640)}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                press(ws, "y", w, cx)?;
                ensure!(preview.status() == Status::Running && ws.modal_open() && !other.exists());
                for key in ["pagedown", "pageup", "pagedown", "escape"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(preview.status() == Status::Cancelled);
                Ok(())
            })??;
            let stopped = handle.update(app, |ws, w, cx| {
                ws.execute_command(
                    "files.replace",
                    json!({"path":"other.txt"}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
            })?;
            ensure!(stopped.cancel());
            for _ in 0..50 {
                if stopped.status() != Status::Running {
                    break;
                }
                app.background_executor()
                    .timer(std::time::Duration::from_millis(10))
                    .await;
            }
            ensure!(stopped.status() == Status::Cancelled && !other.exists());
            ensure!(handle.update(app, |ws, _, _| !ws.modal_open())?);
            let stale = handle.update(app, |ws, w, cx| -> Result<_> {
                let stale = ws.execute_command(
                    "files.replace",
                    json!({"path":"other.txt"}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                ensure!(stale.status() == Status::Running);
                let registry = Arc::make_mut(&mut ws.command_registry);
                let definition = registry.unregister("files.write").unwrap();
                registry.register_named::<Value, ()>(
                    "files.write",
                    definition,
                    |_, _, _| Ok(()),
                    |_, _, _, _| nanobug::commands::Execution::success(()),
                )?;
                press(ws, "y", w, cx)?;
                Ok(stale)
            })??;
            ensure!(
                stale
                    .wait()
                    .await
                    .is_err_and(|error| error.code == "changed_command")
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_command_macro_waits_for_masked_human_input_without_recording_the_answer() -> Result<()> {
    use gpui::EntityInputHandler;
    use nanobug::commands::{Execution, Origin, OriginKind, Parameter, Risk, Type, Visibility};
    use serde_json::Value;
    const MARKER: &str = "临时凭据-A1";
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("masked");
    fs::create_dir_all(&root)?;
    fs::write(root.join("README.md"), "original")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root,
        options,
        move |ws| {
            ws.projects.active_mut().focus_pane(Focus::Editor);
            Arc::make_mut(&mut ws.command_registry)
                .register_named::<Value, bool>(
                    "account.login",
                    Definition::new("login", TargetKind::Document)
                        .sources([OriginKind::User, OriginKind::Macro, OriginKind::Background])
                        .visibility(Visibility::Public)
                        .parameter(Parameter::new("user", Type::String))
                        .parameter(
                            Parameter::new("password", Type::String).sensitive("account.read"),
                        )
                        .risk(Risk::High)
                        .returns(Type::Bool),
                    |_, _, _| Ok(()),
                    |ws, _, request, args| {
                        let input = request.guarded_inputs().unwrap();
                        let payload = input.expose(&request.call, ws).unwrap();
                        Execution::success(
                            args["user"] == "ada"
                                && args["password"].is_null()
                                && payload["password"] == MARKER,
                        )
                    },
                )
                .unwrap();
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                ws.replace_keymap(
                    Keymap::new(vec![
                        Binding::new(Layer::User, "Enter", "buffer.pin")?.modal("dialog"),
                        Binding::new(Layer::User, "y", "buffer.pin")?.modal("dialog"),
                    ]),
                    cx,
                );
                let editor = &ws.projects.active().editor;
                let history = editor.vim().command_window_text(':', editor.register());
                let labels = |ws: &Workspace, cx: &Context<Workspace>| {
                    let area = ws.command_prompt_area().unwrap();
                    (0..area.h)
                        .flat_map(|row| ws.popup_panel.read(cx).row_labels(row))
                        .collect::<String>()
                };
                let missing = ws.execute_command(
                    "account.login",
                    json!({}),
                    Call::background(["account.read"]),
                    w,
                    cx,
                );
                ensure!(
                    missing.into_ready().unwrap().unwrap_err().code == "missing_parameter"
                        && !ws.modal_open()
                );
                let denied = ws.execute_command(
                    "account.login",
                    json!({"user":"ada"}),
                    Call::restricted(Origin::Macro, ["other"]),
                    w,
                    cx,
                );
                ensure!(denied.status() == Status::Denied && !ws.modal_open());
                let entered = |ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>| {
                    ws.execute_command(
                        "account.login",
                        json!({"user":"ada"}),
                        Call::user(Source::Palette),
                        w,
                        cx,
                    )
                };
                let cancelled = entered(ws, w, cx);
                ensure!(cancelled.status() == Status::Running && ws.accepts_native_text());
                ws.replace_text_in_range(None, MARKER, w, cx);
                press(ws, "backspace", w, cx)?;
                ensure!(
                    labels(ws, cx).contains("•••••••"),
                    "a masked prompt edited without a binding"
                );
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("甲".into()));
                press(ws, "ctrl-v", w, cx)?;
                ensure!(
                    !labels(ws, cx).contains("••••••••"),
                    "a masked prompt pasted without a binding"
                );
                press(ws, "escape", w, cx)?;
                ensure!(cancelled.status() == Status::Cancelled && !ws.modal_open());
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","bindings":[
                        {"keys":"Backspace","modal":"command_prompt","unbind":true},
                        {"keys":"Ctrl+v","modal":"command_prompt","unbind":true},
                        {"keys":"F7","modal":"command_prompt","command":"prompt.text",
                         "args":{"action":"backspace"}},
                        {"keys":"F8","modal":"command_prompt","command":"prompt.paste"},
                        {"keys":"F9","modal":"command_prompt","command":"buffer.pin"},
                        {"keys":"x","text":true,"modal":"command_prompt","command":"prompt.text",
                         "args":{"action":"backspace"}},
                        {"keys":"y","modal":"command_prompt","command":"buffer.pin"},
                        {"keys":"Enter","modal":"command_prompt","command":"buffer.pin"}
                    ]}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                press(ws, "q", w, cx)?;
                press(ws, "a", w, cx)?;
                ensure!(ws.projects.active().editor.register().is_recording_macro());
                press(ws, "0", w, cx)?;
                let pending = ws.execute_command(
                    "account.login",
                    json!({}),
                    Call::restricted(Origin::Macro, ["account.read"]),
                    w,
                    cx,
                );
                ensure!(pending.status() == Status::Running && ws.accepts_native_text());
                ws.replace_text_in_range(None, "甲👩‍💻", w, cx);
                for key in ["backspace", "ctrl-v", "f9", "x"] {
                    press(ws, key, w, cx)?;
                }
                ensure!(
                    labels(ws, cx).contains("甲👩‍💻")
                        && !ws.projects.active().editor.buffer().pinned()
                );
                press(ws, "f7", w, cx)?;
                press(ws, "f8", w, cx)?;
                ensure!(labels(ws, cx).contains("甲甲") && !labels(ws, cx).contains("👩"));
                press(ws, "ctrl-a", w, cx)?;
                ws.replace_text_in_range(None, "ada", w, cx);
                ensure!(labels(ws, cx).contains("ada"));
                press(ws, "enter", w, cx)?;
                ensure!(ws.accepts_native_text() && !labels(ws, cx).contains("•"));
                ws.key_down(
                    &KeyDownEvent {
                        keystroke: Keystroke::parse("ctrl-alt-c")?,
                        is_held: false,
                        prefer_character_input: true,
                    },
                    w,
                    cx,
                );
                ensure!(
                    ws.accepts_native_text() && pending.status() == Status::Running,
                    "AltGr+C cancelled a protected field"
                );
                ensure!(
                    ws.execute_command("edit.undo", json!({}), Call::user(Source::Menu), w, cx)
                        .into_ready()
                        .unwrap()
                        .is_err()
                );
                for call in [
                    Call::restricted(Origin::User(Source::Keyboard), ["prompt.paste"]),
                    Call::restricted(Origin::Macro, ["prompt.paste", "clipboard.read"]),
                    Call::user(Source::Direct),
                ] {
                    ensure!(
                        ws.execute_command("prompt.paste", json!({}), call, w, cx)
                            .into_ready()
                            .unwrap()
                            .is_err()
                    );
                }
                press(ws, "f8", w, cx)?;
                ws.replace_text_in_range(None, "👩‍💻", w, cx);
                for key in ["backspace", "ctrl-v", "f9", "x"] {
                    press(ws, key, w, cx)?;
                }
                let masked = labels(ws, cx);
                ensure!(
                    masked.contains("••")
                        && !masked.contains("•••")
                        && !masked.contains(['甲', '👩'])
                        && !ws.projects.active().editor.buffer().pinned()
                );
                press(ws, "shift-left", w, cx)?;
                press(ws, "delete", w, cx)?;
                ensure!(labels(ws, cx).contains("•") && !labels(ws, cx).contains("••"));
                press(ws, "ctrl-a", w, cx)?;
                ws.replace_and_mark_text_in_range(None, "临时", Some(2..2), w, cx);
                press(ws, "f7", w, cx)?;
                press(ws, "f8", w, cx)?;
                ensure!(
                    ws.marked_text_range(w, cx) == Some(0..2) && !labels(ws, cx).contains("临时")
                );
                ws.replace_text_in_range(None, MARKER, w, cx);
                let text = labels(ws, cx);
                ensure!(text.contains("•••••••") && !text.contains(MARKER));
                press(ws, "enter", w, cx)?;
                ensure!(
                    pending.status() == Status::Running
                        && !ws.accepts_native_text()
                        && !labels(ws, cx).contains(MARKER)
                );
                ensure!(
                    labels(ws, cx).contains("README.md"),
                    "the review must identify the actual document"
                );
                press(ws, "y", w, cx)?;
                ensure!(!ws.modal_open());
                press(ws, "q", w, cx)?;
                let editor = &ws.projects.active().editor;
                ensure!(
                    !editor.register().is_recording_macro() && editor.vim().doc.text == "original"
                );
                ensure!(editor.vim().command_window_text(':', editor.register()) == history);
                let read = ws
                    .projects
                    .active_mut()
                    .editor
                    .edit(|vim, register| vim.execute_ex_line("registers a", register));
                let Action::ShowListing(listing) = read.action else {
                    anyhow::bail!("macro register missing")
                };
                let recorded = listing.lines().skip(1).collect::<Vec<_>>();
                ensure!(
                    recorded == ["   c  \"a   0"],
                    "the macro should only contain the explicit motion"
                );
                ensure!(!ws.projects.active().editor.buffer().pinned());
                Ok(pending)
            })??;
            ensure!(pending.wait().await? == true);
            let mut folders = vec![temp.path().to_path_buf()];
            while let Some(folder) = folders.pop() {
                for entry in fs::read_dir(folder)? {
                    let path = entry?.path();
                    if path.is_dir() {
                        folders.push(path);
                    } else if path.is_file() {
                        ensure!(!String::from_utf8_lossy(&fs::read(path)?).contains(MARKER));
                    }
                }
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "opens an isolated offscreen Windows workspace"]
fn native_command_fills_a_nested_list_field_at_its_bound_path_and_preserves_scope() -> Result<()> {
    use gpui::EntityInputHandler;
    use nanobug::commands::{Execution, Parameter, Risk, Type};
    use serde_json::Value;
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("nested");
    fs::create_dir_all(&root)?;
    fs::write(root.join("README.md"), "example")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root,
        options,
        move |ws| {
            ws.projects.active_mut().focus_pane(Focus::Editor);
            let account = Type::Object(vec![
                Parameter::new("name", Type::String),
                Parameter::new(
                    "details",
                    Type::Object(vec![
                        Parameter::new("api.token", Type::String).sensitive("read"),
                    ]),
                )
                .optional(),
                Parameter::new("port", Type::Unsigned).default_value(443),
            ]);
            Arc::make_mut(&mut ws.command_registry)
                .register_named::<Value, bool>(
                    "account.check",
                    Definition::new("check", TargetKind::Document)
                        .parameter(Parameter::new("accounts", Type::List(Box::new(account))))
                        .risk(Risk::High)
                        .returns(Type::Bool),
                    |_, _, _| Ok(()),
                    |ws, _, request, args| {
                        let payload = request
                            .guarded_inputs()
                            .unwrap()
                            .expose(&request.call, ws)
                            .unwrap();
                        let masked = json!({"accounts":[
                            {"name":"first","port":443},
                            {"name":"second","port":443,"details":{"api.token":null}},
                        ]});
                        Execution::success(
                            args == masked
                                && payload["accounts"][1]["details"]["api.token"] == "test-secret",
                        )
                    },
                )
                .unwrap();
        },
        async move |handle, app| {
            let _keep = temp;
            native_test::prepare_project_layout(handle, app).await?;
            let pending = handle.update(app, |ws, w, cx| -> Result<_> {
                let pending = ws.execute_command(
                    "account.check",
                    json!({"accounts":[{"name":"first"},{"details":{}}]}),
                    Call::user(Source::Palette),
                    w,
                    cx,
                );
                ensure!(ws.accepts_native_text());
                ws.replace_text_in_range(None, "second", w, cx);
                press(ws, "enter", w, cx)?;
                ensure!(ws.accepts_native_text());
                ws.replace_text_in_range(None, "test-secret", w, cx);
                press(ws, "enter", w, cx)?;
                ensure!(
                    !ws.accepts_native_text() && ws.modal_open(),
                    "the nested field should lead to risk review"
                );
                press(ws, "y", w, cx)?;
                Ok(pending)
            })??;
            ensure!(pending.wait().await? == true);
            handle.update(app, |ws, w, cx| -> Result<()> {
                press(ws, "l", w, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.cursor == 1);
                let again = ws.execute_command(
                    "account.check",
                    json!({"accounts":[{"name":"first"},{"name":"second","details":{}}]}),
                    Call::user(Source::Keyboard),
                    w,
                    cx,
                );
                ensure!(again.status() == Status::Running && ws.accepts_native_text());
                ws.replace_text_in_range(None, "test-secret", w, cx);
                press(ws, "enter", w, cx)?;
                ensure!(
                    !ws.modal_open(),
                    "moving the caret does not change the confirmed destination"
                );
                press(ws, "v", w, cx)?;
                let changed = ws.execute_command(
                    "account.check",
                    json!({"accounts":[{"name":"first"},{"name":"second","details":{}}]}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                ws.replace_text_in_range(None, "test-secret", w, cx);
                press(ws, "enter", w, cx)?;
                ensure!(
                    changed.status() == Status::Running
                        && ws.modal_open()
                        && !ws.accepts_native_text()
                );
                press(ws, "escape", w, cx)?;
                press(ws, "escape", w, cx)?;
                let registry = Arc::make_mut(&mut ws.command_registry);
                let mut replacement = registry.unregister("account.check").unwrap();
                let Type::List(item) = &mut replacement.parameters[0].kind else {
                    anyhow::bail!("expected a list")
                };
                let Type::Object(fields) = item.as_mut() else {
                    anyhow::bail!("expected nested fields")
                };
                fields[1] = Parameter::new(
                    "details",
                    Type::Object(vec![
                        Parameter::new("api.token", Type::String).sensitive("other.read"),
                    ]),
                )
                .optional();
                registry.register_named::<Value, bool>(
                    "account.check",
                    replacement,
                    |_, _, _| Ok(()),
                    |_, _, _, _| Execution::success(true),
                )?;
                let changed = ws.execute_command(
                    "account.check",
                    json!({"accounts":[{"name":"first"},{"name":"second","details":{}}]}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                ws.replace_text_in_range(None, "test-secret", w, cx);
                press(ws, "enter", w, cx)?;
                ensure!(
                    changed.status() == Status::Running && ws.modal_open(),
                    "a different credential slot must require review"
                );
                press(ws, "escape", w, cx)?;
                Ok(())
            })??;
            Ok(())
        },
    )
}
