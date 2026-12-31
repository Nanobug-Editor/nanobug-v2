//! End-to-end composite calls through the same registry used by bindings and the palette.
mod guards;

use super::*;
use gpui::EntityInputHandler;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_is_available_to_palette_and_bound_keys_at_startup() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    fs::create_dir_all(data.join("commands"))?;
    fs::create_dir_all(data.join("keymaps"))?;
    fs::write(
        data.join("commands/user.toml"),
        r#"
[[commands]]
id = "user.protect"
name = "Protect this tab"
steps = [{ command = "buffer.pin" }]

[[commands]]
id = "user.release"
name = "Release this tab"
steps = [{ command = "buffer.unpin" }]
"#,
    )?;
    fs::write(
        data.join("keymaps/user.toml"),
        "[[bindings]]\nkeys = 'F8'\ncommand = 'user.release'\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "ctrl-shift-p", false, window, cx)?;
            ws.replace_text_in_range(None, "Protect this tab", window, cx);
            key(ws, "enter", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.buffer().pinned(),
                "palette did not run user.protect"
            );
            key(ws, "f8", false, window, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            let result = ws.execute_command(
                "user.protect",
                json!({}),
                Call::user(Source::Direct),
                window,
                cx,
            );
            ensure!(
                result.into_ready().unwrap()?.is_null(),
                "default output leaked a step result"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_nested_results_observe_context_and_guarded_source_authority() -> Result<()> {
    use nanobug::commands::{Origin, Status, composites::Catalog};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let catalog: Catalog = toml::from_str(r#"
[[commands]]
id = "user.control"
name = "Tab control"
inputs = [{name = "lock", kind = "bool", required = true}]
output = { actual = { from = "steps.copy" }, fallback = { from = "steps.skipped", fallback = { from = "steps.nested.flag" } } }
[[commands.steps]]
command = "user.child"
name = "nested"
args = { enabled = { from = "input.lock" } }
[[commands.steps]]
command = "buffer.unpin"
name = "skipped"
when = 'mode == "insert"'
[[commands.steps]]
command = "buffer.pin"
name = "copy"
args = { pinned = { from = "steps.skipped", fallback = { from = "steps.nested.flag" } } }

[[commands]]
id = "user.child"
name = "Update pin"
inputs = [{name = "enabled", kind = "bool", required = true}]
steps = [{ name = "change", command = "buffer.pin", args = { pinned = { from = "input.enabled" } } }]
output = { flag = { from = "steps.change" } }
"#)?;
            ws.replace_composites(&catalog)?;
            let mut run = |ws: &mut Workspace, args, call| ws.execute_command("user.control", args, call, window, cx)
                .into_ready().expect("immediate steps must complete inline");
            let guest = Call::plugin("example", ["buffer.pin"]);
            ensure!(run(ws, json!({"lock":true}), guest.child(Origin::Macro, ["unused"])).unwrap_err().status == Status::Denied);
            ensure!(!ws.projects.active().editor.buffer().pinned());
            ensure!(run(ws, json!({}), guest.clone()).unwrap_err().code == "missing_parameter");
            ensure!(run(ws, json!({"lock":true}), guest.clone())? == json!({"actual":true,"fallback":true}));
            ensure!(ws.projects.active().editor.buffer().pinned());
            ensure!(run(ws, json!({"lock":false}), guest)? == json!({"actual":false,"fallback":false}));
            ensure!(!ws.projects.active().editor.buffer().pinned());
            key(ws, "i", false, window, cx)?;
            let result = ws.execute_command("user.control", json!({"lock":true}), Call::user(Source::Direct), window, cx);
            ensure!(result.into_ready().unwrap()? == json!({"actual":false,"fallback":false}));
            ensure!(!ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_text_steps_share_one_undo_across_nested_steps() -> Result<()> {
    use nanobug::commands::composites::Catalog;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let catalog: Catalog = toml::from_str(
                r#"
[[commands]]
id = "user.insert"
name = "Insert"
steps = [
    {command = "edit.replace_selection", args = {text = {value = "中"}}},
    {command = "user.more", when = 'mode == "normal"'},
    {command = "edit.replace_selection", args = {text = {value = "!"}}}
]
[[commands]]
id = "user.more"
name = "More"
steps = [{command = "edit.replace_selection", args = {text = {value = "文"}}}]
"#,
            )?;
            ws.replace_composites(&catalog)?;
            key(ws, "v", false, window, cx)?;
            key(ws, "l", false, window, cx)?;
            ws.execute_command(
                "user.insert",
                json!({}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ensure!(ws.projects.active().editor.vim().doc.text == "中文!cd");
            key(ws, "u", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            key(ws, "ctrl-r", false, window, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "中文!cd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_reviews_actual_nested_risk_once_and_never_lends_confirmation() -> Result<()> {
    use nanobug::commands::{Risk, Status, composites::Catalog};
    let temp = tempfile::tempdir()?;
    let doc = temp.path().join("project/README.md");
    run_config_test(temp.path(), async move |handle, app| {
        let task = handle.update(app, |ws, window, cx| -> Result<_> {
            let catalog: Catalog = toml::from_str(
                r#"
[[commands]]
id = "user.write"
name = "Write"
inputs = [{name = "override", kind = "bool", default = false, required = false}]
steps = [{command = "file.save", args = { force = { from = "input.override" } }}]
[[commands]]
id = "user.overwrite"
name = "Overwrite"
steps = [{command = "user.write", args = { override = { value = true } }}, {command = "buffer.pin"}]
"#,
            )?;
            ws.replace_composites(&catalog)?;
            let call = Call::user(Source::Palette);
            let preview = |id, args| {
                ws.command_registry()
                    .review(id, &args, &call, ws)
                    .map(|r| r.risk)
            };
            ensure!(preview("user.write", json!({}))? == Risk::Medium);
            ensure!(preview("user.write", json!({"override":true}))? == Risk::High);
            ensure!(preview("user.overwrite", json!({}))? == Risk::High);
            key(ws, "x", false, window, cx)?;
            let denied = ws.execute_command(
                "user.overwrite",
                json!({}),
                Call::user(Source::Direct),
                window,
                cx,
            );
            ensure!(denied.status() == Status::Denied && !ws.modal_open());
            let task = ws.execute_command("user.overwrite", json!({}), call, window, cx);
            ensure!(task.status() == Status::Running && ws.modal_open());
            ensure!(fs::read_to_string(&doc)? == "abcd");
            key(ws, "y", false, window, cx)?;
            ensure!(
                !ws.modal_open(),
                "the same operation requested a second approval"
            );
            Ok(task)
        })??;
        task.wait().await?;
        ensure!(fs::read_to_string(&doc)? == "bcd");
        handle.update(app, |ws, window, cx| -> Result<()> {
            ensure!(ws.projects.active().editor.buffer().pinned());
            key(ws, "x", false, window, cx)?;
            let denied = ws.execute_command(
                "user.overwrite",
                json!({}),
                Call::user(Source::Direct),
                window,
                cx,
            );
            ensure!(denied.status() == Status::Denied);
            ensure!(fs::read_to_string(&doc)? == "bcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_independent_steps_split_uninterrupted_history() -> Result<()> {
    use nanobug::commands::composites::Catalog;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let catalog: Catalog = toml::from_str(
                r#"
[[commands]]
id = "user.insert"
name = "Insert"
steps = [
    {command = "edit.replace_selection", args = {text = {value = "A"}}},
    {command = "edit.replace_selection", args = {text = {value = "B"}}, independent = true},
    {command = "edit.replace_selection", args = {text = {value = "C"}}},
    {command = "edit.replace_selection", args = {text = {value = "D"}}}
]
"#,
            )?;
            ws.replace_composites(&catalog)?;
            ws.execute_command(
                "user.insert",
                json!({}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            for expected in ["ABCDabcd", "ABabcd", "Aabcd"] {
                ensure!(
                    ws.projects.active().editor.vim().doc.text == expected,
                    "expected {expected}"
                );
                key(ws, "u", false, window, cx)?;
            }
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_failed_optional_operation_stops_and_rollback_is_explicit() -> Result<()> {
    use nanobug::commands::{Status, composites::Catalog};
    run_key_test(async move |handle, app| {
        handle.update(app,|ws,window,cx|->Result<()>{
            let mut catalog: Catalog = toml::from_str(r#"
[[commands]]
id = "user.edit"
name = "Edit"
steps = [
    {command = "edit.replace_selection", args = {text = {value = "A"}}},
    {command = "user.read"},
    {command = "edit.replace_selection", args = {text = {value = "late"}}}
]
[[commands]]
id = "user.read"
name = "Read"
steps = [{command = "file.read", args = {path = {value = "missing/does-not-exist.txt"}}, optional = true}]
"#)?;
            for rollback in [false,true] {
                catalog.commands[0].rollback=rollback;
                ws.replace_composites(&catalog)?;
                let failure=ws.execute_command("user.edit",json!({}),Call::user(Source::Menu),window,cx)
                    .into_ready().unwrap().unwrap_err();
                ensure!(failure.status==Status::Failed,"{failure:?}");
                if !rollback {
                    ensure!(ws.projects.active().editor.vim().doc.text=="Aabcd");
                    key(ws,"u",false,window,cx)?;
                }
                ensure!(ws.projects.active().editor.vim().doc.text=="abcd","failed to restore original document");
            }
            catalog.commands[1].steps[0].command="file.save".into();
            ensure!(ws.replace_composites(&catalog).unwrap_err().code=="unsafe_rollback");
            ensure!(ws.command_registry().definition("user.edit").is_some());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_prompt_acknowledges_only_its_own_edit_and_never_reverses_manual_input()
-> Result<()> {
    use nanobug::commands::{Status, composites::Catalog};
    for (answer, intervention, cancel) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (false, true, true),
    ] {
        run_key_test(async move |handle, app| {
            let task = handle.update(app, |ws, window, cx| -> Result<_> {
                let catalog: Catalog = toml::from_str(
                    r#"
[[commands]]
id = "user.edit"
name = "Edit"
rollback = true
steps = [
    {command = "edit.replace_selection", args = {text = {value = "A"}}},
    {command = "edit.replace_selection", optional = true},
    {command = "edit.replace_selection", args = {text = {value = "C"}}}
]
"#,
                )?;
                ws.replace_composites(&catalog)?;
                let task = ws.execute_command(
                    "user.edit",
                    json!({}),
                    Call::user(Source::Palette),
                    window,
                    cx,
                );
                ensure!(task.status() == Status::Running && ws.modal_open());
                ensure!(ws.projects.active().editor.vim().doc.text == "Aabcd");
                if intervention {
                    ws.projects.active_mut().editor.edit(|vim, _| {
                        vim.doc.replace(0..0, "manual ", true);
                        nanobug::vim::Action::None
                    });
                }
                if cancel {
                    ensure!(task.cancel());
                } else if answer {
                    ws.replace_text_in_range(None, "B", window, cx);
                    key(ws, "enter", false, window, cx)?;
                } else {
                    key(ws, "escape", false, window, cx)?;
                }
                Ok(task)
            })??;
            let result = task.wait().await;
            handle.update(app, |ws, window, cx| -> Result<()> {
                ensure!(!ws.modal_open());
                let text = &ws.projects.active().editor.vim().doc.text;
                if intervention {
                    ensure!(text == "manual Aabcd");
                    ensure!(result.unwrap_err().code == "rollback_conflict");
                } else if answer {
                    result?;
                    ensure!(text == "ABCabcd");
                    key(ws, "u", false, window, cx)?;
                    ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                } else {
                    ensure!(result.unwrap_err().status == Status::Cancelled);
                    ensure!(text == "abcd");
                }
                Ok(())
            })?
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_sensitive_fields_keep_authority_through_fallback_projection_and_output()
-> Result<()> {
    use nanobug::commands::{
        Definition, Execution, NoArgs, Origin, Parameter, Risk, Status, TargetKind, Type,
        composites::Catalog,
    };
    use std::sync::Arc;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws,window,cx| -> Result<()> {
            let grant = "credentials/sample/token";
            Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, serde_json::Value>(
                "sample.read",
                Definition::new("Read session",TargetKind::Document).risk(Risk::Low)
                    .returns(Type::Object(vec![
                        Parameter::new("token", Type::String).sensitive(grant),
                        Parameter::new("label", Type::String),
                    ])),
                |_,_,_| Ok(()),
                |_,_,_,_| Execution::success(json!({"token":"session-only","label":"sample"}))
            )?;
            let mut catalog: Catalog=toml::from_str(r#"
[[commands]]
id = "user.read"
name = "Read"
steps = [
    {name = "first", command = "sample.read"},
    {name = "missing", command = "sample.read", when = "false"},
    {name = "nested", command = "user.forward", args = { token = {from = "steps.missing.token", fallback = {from = "steps.first.token"}} }}
]
output = { token = {from = "steps.nested.token"}, label = {from = "steps.first.label"} }
[[commands]]
id = "user.forward"
name = "Forward"
inputs = [{name = "token", kind = {sensitive = {inner = "string",permission = "credentials/sample/token"}}, required = true}]
steps = [{command = "sample.read", when = "false"}]
output = { token = {from = "input.token"} }
[[commands]]
id = "user.direct"
name = "Direct"
steps = [{command = "sample.read",name = "value"}]
output = {token = {from = "steps.value.token"}}
"#)?;
            ws.replace_composites(&catalog)?;
            let call=Call::restricted(Origin::Macro,[grant]);
            let result=ws.execute_command("user.read",json!({}),call.clone(),window,cx).into_guarded().unwrap()?;
            let reduced=call.child(Origin::Macro,["unrelated"]);
            ensure!(result.redacted()==json!({"token":null,"label":"sample"}));
            ensure!(result.field("label").unwrap().expose(&reduced,ws)?=="sample");
            let token=result.field("token").unwrap();
            ensure!(token.expose(&call,ws)?=="session-only");
            ensure!(token.expose(&reduced,ws).unwrap_err().status==Status::Denied);
            for id in ["user.read","user.direct"] {
                let blocked=ws.execute_command(id,json!({}),reduced.clone(),window,cx);
                ensure!(blocked.status()==Status::Denied,"delivered guarded result for {id} without checking receiver");
            }
            catalog.commands[0].steps[2].args.insert("token".into(),toml::from_str("from = 'steps.missing.token'\nfallback = { value = 'literal' }")?);
            ensure!(ws.replace_composites(&catalog).unwrap_err().code=="sensitive_literal");
            catalog.commands[0].steps[2].args.clear();
            catalog.commands[0].steps[2].when=Some(r#"steps.first.token == "value""#.into());
            ensure!(ws.replace_composites(&catalog).unwrap_err().code=="sensitive_condition");
            catalog.commands[0].steps[2].when=None;
            catalog.commands[0].steps[2].command="edit.replace_selection".into();
            catalog.commands[0].steps[2].args.insert("text".into(),toml::from_str("from = 'steps.first.token'")?);
            ensure!(ws.replace_composites(&catalog).unwrap_err().code=="incompatible_type");
            ensure!(ws.projects.active().editor.vim().doc.text=="abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_rechecks_dynamic_dependencies_and_stops_on_lost_permissions_or_unknown_facts()
-> Result<()> {
    use nanobug::commands::{
        Definition, Execution, NoArgs, Origin, Risk, Status, TargetKind, composites::Catalog,
    };
    use std::sync::Arc;
    run_key_test(async move |handle, app| {
        for scenario in ["global", "missing", "denied", "unknown_fact", "replaced"] {
            let task = handle.update(app, |ws, window, cx| -> Result<_> {
                let registry = Arc::make_mut(&mut ws.command_registry);
                registry.unregister("sample.pin");
                registry.register_named::<NoArgs, bool>(
                    "sample.pin",
                    Definition::new("Pinned", TargetKind::Global)
                        .returns(nanobug::commands::Type::Bool)
                        .risk(Risk::Low),
                    |_, _, _| Ok(()),
                    |ws, _, _, _| Execution::success(ws.projects.active().editor.buffer().pinned()),
                )?;
                let mut catalog: Catalog = toml::from_str(
                    r#"
[[commands]]
id = "user.dynamic"
name = "Dynamic"
steps = [
    {command = "edit.replace_selection"},
    {command = "sample.pin", optional = true, name = "probe"},
    {command = "edit.replace_selection", args = {text = {value = "B"}}}
]
output = { pinned = { from = "steps.probe", fallback = { value = false } } }
"#,
                )?;
                if scenario == "unknown_fact" {
                    catalog.commands[0].steps[1].when = Some("!host.missing".into());
                }
                if scenario == "global" {
                    catalog.commands[0].steps[1].optional = false;
                }
                ws.replace_composites(&catalog)?;
                let call = Call::restricted(Origin::Macro, ["edit.replace_selection"]);
                let task = ws.execute_command("user.dynamic", json!({}), call, window, cx);
                ensure!(task.status() == Status::Running && ws.modal_open());
                let registry = Arc::make_mut(&mut ws.command_registry);
                if !matches!(scenario, "unknown_fact" | "global") {
                    registry.unregister("sample.pin");
                }
                if matches!(scenario, "denied" | "replaced") {
                    let mut definition = Definition::new("New registration", TargetKind::Document)
                        .returns(nanobug::commands::Type::Bool)
                        .risk(Risk::Medium);
                    if scenario == "denied" {
                        definition = definition.permission("new.permission");
                    }
                    registry.register_named::<NoArgs, bool>(
                        "sample.pin",
                        definition,
                        |_, _, _| Ok(()),
                        |ws, _, _, _| {
                            Execution::success(!ws.projects.active().editor.buffer().pinned())
                        },
                    )?;
                }
                ws.replace_text_in_range(None, "A", window, cx);
                key(ws, "enter", false, window, cx)?;
                Ok(task)
            })??;
            let result = task.wait().await;
            handle.update(app, |ws, window, cx| -> Result<()> {
                let text = &ws.projects.active().editor.vim().doc.text;
                match scenario {
                    "global" | "missing" => {
                        ensure!(result? == json!({"pinned":false}) && text == "ABabcd")
                    }
                    "denied" => {
                        ensure!(result.unwrap_err().status == Status::Denied && text == "Aabcd")
                    }
                    "unknown_fact" => ensure!(
                        result.unwrap_err().code == "condition_unavailable" && text == "Aabcd"
                    ),
                    "replaced" => ensure!(
                        result.is_err_and(|e| e.code == "changed_command") && text == "Aabcd",
                        "a replacement took over a pending invocation"
                    ),
                    _ => unreachable!(),
                }
                key(ws, "u", false, window, cx)?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_document_navigation_links_group_and_rejects_partial_undo() -> Result<()> {
    use nanobug::commands::{Status, composites::Catalog};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let original = ws.projects.active().editor.vim().doc.path.clone().unwrap();
            let second = original.with_file_name("other.txt");
            fs::write(&second, "second")?;
            let mut catalog: Catalog = toml::from_str(
                r#"
[[commands]]
id = "user.two"
name = "Edit two buffers"
inputs = [{ name = "path", kind = "string", required = true }]
steps = [
    {command = "edit.replace_selection", args = {text = {value = "A"}}},
    {command = "file.open", args = {path = {from = "input.path"}, mode = {value = "jump"}}},
    {command = "edit.replace_selection", args = {text = {value = "B"}}}
]
"#,
            )?;
            catalog.commands[0].inputs[0].required = false;
            catalog.commands[0].inputs[0].default = Some(json!(second));
            ws.replace_composites(&catalog)?;
            key(ws, "ctrl-shift-p", false, window, cx)?;
            ws.replace_text_in_range(None, "Edit two buffers", window, cx);
            key(ws, "enter", false, window, cx)?;
            let mut execute = |ws: &mut Workspace, id: &str, args| {
                ws.execute_command(id, args, Call::user(Source::Direct), window, cx)
                    .into_ready()
                    .unwrap()
            };
            let matches = |ws: &Workspace, first: &str, second: &str| {
                let editor = &ws.projects.active().editor;
                editor.buffers()[0].vim.doc.text == first && editor.vim().doc.text == second
            };
            ensure!(
                matches(ws, "Aabcd", "Bsecond"),
                "the second edit did not follow the successful file.open"
            );
            execute(ws, "workspace.undo_group", json!({}))?;
            ensure!(matches(ws, "abcd", "second"));
            execute(ws, "workspace.redo_group", json!({}))?;
            ensure!(matches(ws, "Aabcd", "Bsecond"));
            ws.projects.active_mut().editor.edit_buffer(0, |vim, _| {
                vim.doc.replace(0..0, "manual ", true);
                nanobug::vim::Action::None
            });
            ensure!(
                execute(ws, "workspace.undo_group", json!({}))
                    .unwrap_err()
                    .status
                    == Status::Unavailable
            );
            ensure!(matches(ws, "manual Aabcd", "Bsecond"));
            ensure!(
                fs::read_to_string(original)? == "abcd" && fs::read_to_string(second)? == "second"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_startup_diagnoses_nested_invalid_reference_without_echoing_values() -> Result<()>
{
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("profile/data/commands");
    fs::create_dir_all(&root)?;
    fs::write(
        root.join("user.toml"),
        r#"[[commands]]
id = "user.incomplete"
name = "Broken"
[[commands.steps]]
command = "edit.replace_selection"
args = { text = { from = "steps.private_value.name" } }
"#,
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(
                ws.command_registry()
                    .definition("user.incomplete")
                    .is_none()
            );
            let message = ws
                .notifications
                .latest()
                .map(|toast| {
                    toast
                        .layout(
                            crate::grid::render::Rect {
                                x: 0,
                                y: 0,
                                w: 120,
                                h: 40,
                            },
                            100,
                            &ws.spacing,
                        )
                        .1
                        .join("")
                })
                .unwrap_or_default();
            ensure!(
                message.contains("user.toml:6:") && !message.contains("private_value"),
                "missing safe field location"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_explicit_selection_survives_nonediting_steps_and_navigation() -> Result<()> {
    use nanobug::commands::{Selection, Target, composites::Catalog};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let original = ws.projects.active().editor.vim().doc.path.clone().unwrap();
            let second = original.with_file_name("unrelated.txt");
            fs::write(&second, "other")?;
            let catalog: Catalog = toml::from_str(
                r#"
[[commands]]
id = "user.targeted"
name = "Targeted"
inputs = [{ name = "path", kind = "string", required = true }]
steps = [
    {command = "buffer.pin"},
    {command = "file.open", args = {path = {from = "input.path"}, mode = {value = "jump"}}},
    {command = "edit.replace_selection", args = {text = {value = "Z"}}}
]
"#,
            )?;
            ws.replace_composites(&catalog)?;
            let target = Target {
                selection: Some(Selection::Text {
                    cursor: 2,
                    range: 1..3,
                }),
                ..Target::default()
            };
            ws.execute_command(
                "user.targeted",
                json!({"path":second}),
                Call::user(Source::Direct).with_target(target),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.buffers()[0].vim.doc.text == "aZd",
                "lost original explicit range"
            );
            ensure!(editor.vim().doc.text == "other");
            Ok(())
        })?
    })
}
