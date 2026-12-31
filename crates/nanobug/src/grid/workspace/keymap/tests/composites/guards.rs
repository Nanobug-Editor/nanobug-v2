//! Real workspace calls with host fixture commands for otherwise unavailable contracts.
use super::*;
use nanobug::commands::{
    Definition, Execution, NoArgs, Risk, Status, TargetKind, Type, composites::Catalog,
};
use std::sync::{Arc, Mutex};

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_auto_rollback_reverses_all_documents_or_none() -> Result<()> {
    use crate::grid::windows::editor::{TextChange, TextTarget};
    use nanobug::commands::{Failure, History};
    for intervene in [false, true] {
        run_key_test(async move |handle, app| {
            let (task, first, second) = handle.update(app, |ws, w, cx| -> Result<_> {
                let first = ws.projects.active().editor.vim().doc.path.clone().unwrap();
                let second = first.with_file_name("other.txt");
                fs::write(&second, "second")?;
                ws.projects.active_mut().editor.open(second.clone(), 0.)?;
                // The public navigation, save and plugin commands do not qualify for
                // rollback. Expose the editor's real multi-document transaction here.
                Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, ()>(
                    "sample.batch",
                    Definition::new("Batch", TargetKind::Document)
                        .risk(Risk::Medium)
                        .history(History::Undoable("document".into())),
                    |_, _, _| Ok(()),
                    |ws, _, _, _| {
                        let editor = &mut ws.projects.active_mut().editor;
                        let changes = editor
                            .buffers()
                            .iter()
                            .map(|buffer| {
                                let doc = &buffer.vim.doc;
                                TextChange {
                                    target: TextTarget::Open {
                                        opening: doc.opening,
                                        revision: doc.revision,
                                    },
                                    text: format!("batch {}", doc.text),
                                }
                            })
                            .collect();
                        Execution::ready(
                            editor
                                .apply_text_changes(changes)
                                .map(|_| ())
                                .map_err(|_| Failure::failed("batch_failed")),
                        )
                    },
                )?;
                let catalog: Catalog = toml::from_str(
                    r#"
[[commands]]
id="user.batch"
name="Batch and edit"
rollback=true
steps=[{command="sample.batch"},{command="edit.replace_selection"}]
"#,
                )?;
                for unsafe_step in ["file.open", "file.save", "plugins.apply_edits"] {
                    let mut invalid = catalog.clone();
                    invalid.commands[0].steps[1].command = unsafe_step.into();
                    ensure!(
                        ws.replace_composites(&invalid).unwrap_err().code == "unsafe_rollback",
                        "{unsafe_step}"
                    );
                }
                ws.replace_composites(&catalog)?;
                let task =
                    ws.execute_command("user.batch", json!({}), Call::user(Source::Menu), w, cx);
                ensure!(task.status() == Status::Running && ws.command_prompt.is_some());
                let editor = &mut ws.projects.active_mut().editor;
                ensure!(
                    editor.buffers().len() == 2
                        && editor.buffers()[0].vim.doc.text == "batch abcd"
                        && editor.buffers()[1].vim.doc.text == "batch second"
                );
                if intervene {
                    editor.edit_buffer(1, |vim, _| {
                        vim.doc.replace(0..0, "manual ", true);
                        nanobug::vim::Action::None
                    });
                }
                key(ws, "escape", false, w, cx)?;
                Ok((task, first, second))
            })??;
            let result = task.wait().await;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let contents = |ws: &Workspace, a: &str, b: &str| {
                    let docs = ws.projects.active().editor.buffers();
                    docs.len() == 2 && docs[0].vim.doc.text == a && docs[1].vim.doc.text == b
                };
                ensure!(!ws.modal_open());
                if intervene {
                    ensure!(result == Err(Failure::failed("rollback_conflict")));
                    ensure!(contents(ws, "batch abcd", "manual batch second"));
                } else {
                    ensure!(result == Err(Failure::cancelled()));
                    ensure!(contents(ws, "abcd", "second"));
                    ws.execute_command(
                        "workspace.redo_group",
                        json!({}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    ensure!(contents(ws, "batch abcd", "batch second"));
                }
                ensure!(
                    fs::read_to_string(first)? == "abcd" && fs::read_to_string(second)? == "second"
                );
                Ok(())
            })?
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_composite_pending_guarded_step_must_still_be_the_registered_child() -> Result<()> {
    use nanobug::commands::Parameter;
    run_key_test(async move |handle, app| {
        let catalog: Catalog = toml::from_str(
            r#"
[[commands]]
id="user.defer"
name="Read then pin"
steps=[{name="read",command="sample.defer"},{command="buffer.pin"}]
output={token={from="steps.read.token"}}
"#,
        )?;
        for case in ["cancel", "retire", "replace", "unrelated"] {
            let request = Call::user(Source::Menu);
            let marker = format!("synthetic-{case}");
            let task = handle.update(app, |ws, w, cx| -> Result<_> {
                let registry = Arc::make_mut(&mut ws.command_registry);
                registry.unregister("sample.defer");
                let definition = Definition::new("Deferred input", TargetKind::Document)
                    .returns(Type::Object(vec![
                        Parameter::new("token", Type::String).sensitive("fixture.read"),
                    ]))
                    .risk(Risk::Low);
                let pending = Arc::new(Mutex::new(None));
                let slot = pending.clone();
                registry.register_named::<NoArgs, serde_json::Value>(
                    "sample.defer",
                    definition.clone(),
                    |_, _, _| Ok(()),
                    move |_, _, invocation, _| {
                        let (task, done) = invocation.pending();
                        *slot.lock().unwrap() = Some(done);
                        task
                    },
                )?;
                ws.replace_composites(&catalog)?;
                let task = ws.execute_command("user.defer", json!({}), request.clone(), w, cx);
                ensure!(
                    task.status() == Status::Running
                        && !ws.projects.active().editor.buffer().pinned()
                );
                let registry = Arc::make_mut(&mut ws.command_registry);
                if matches!(case, "retire" | "replace") {
                    registry.unregister("sample.defer");
                }
                if matches!(case, "replace" | "unrelated") {
                    registry.register_named::<NoArgs, serde_json::Value>(
                        if case == "replace" {
                            "sample.defer"
                        } else {
                            "sample.other"
                        },
                        definition,
                        |_, _, _| Ok(()),
                        |_, _, _, _| Execution::success(json!({"token":"other"})),
                    )?;
                }
                if case == "cancel" {
                    ensure!(task.cancel());
                }
                let done = pending.lock().unwrap().take().unwrap();
                done.finish(Ok(json!({"token":marker})));
                Ok(task)
            })??;
            let result = task.wait_guarded().await;
            handle.update(app, |ws, _, _| -> Result<()> {
                let success = case == "unrelated";
                ensure!(
                    ws.projects.active().editor.buffer().pinned() == success,
                    "{case} ran the wrong tail"
                );
                if success {
                    let output = result?;
                    let correct = output.redacted() == json!({"token":null})
                        && output.expose(&request, ws)?["token"] == marker;
                    ensure!(correct, "protected result");
                } else {
                    let expected = if case == "cancel" {
                        Status::Cancelled
                    } else {
                        Status::Unavailable
                    };
                    ensure!(
                        result.is_err_and(|error| error.status == expected),
                        "{case} response"
                    );
                }
                Ok(())
            })??;
        }
        Ok(())
    })
}
