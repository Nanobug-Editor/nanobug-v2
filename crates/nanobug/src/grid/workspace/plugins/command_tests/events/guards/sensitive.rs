//! Exercise both the ordinary guest IPC path and guarded local delivery.
use super::*;
use nanobug::commands::{
    Definition, Execution, NoArgs, Origin, OriginKind, Parameter, Risk, TargetKind, Type,
    Visibility, composites::Catalog,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

const PERMISSION: &str = "fixture.read";
const READ: &str = "sample.read";
const RECEIVE: &str = "sample.receive";

fn public(name: &str) -> Definition {
    Definition::new(name, TargetKind::Document)
        .risk(Risk::Low)
        .visibility(Visibility::Public)
        .sources([OriginKind::User, OriginKind::Plugin, OriginKind::Composite])
}

fn read_value(marker: &str) -> Value {
    json!({"token":marker,"label":"sample"})
}

fn read_definition() -> Definition {
    public("Read").returns(Type::Object(vec![
        Parameter::new("token", Type::String).sensitive(PERMISSION),
        Parameter::new("label", Type::String),
    ]))
}

fn catalog(echo: &str) -> Result<Catalog> {
    Ok(toml::from_str(&format!(
        r#"
[[commands]]
id="user.public"
name="Forward label"
steps=[
  {{name="source",command="sample.read"}},
  {{name="echo",command="{echo}",args={{label={{from="steps.source.label"}}}}}}
]
output={{reply={{from="steps.echo"}}}}
[[commands]]
id="user.receive"
name="Deliver locally"
steps=[
  {{name="source",command="sample.read"}},
  {{name="accepted",command="sample.receive",args={{token={{from="steps.source.token"}}}}}}
]
output={{accepted={{from="steps.accepted"}}}}
"#
    ))?)
}

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_guarded_fields_only_reach_live_local_recipients() -> Result<()> {
    let (folder, options) = fixture()?;
    let profile = folder.path().join("plugins");
    let root = folder.path().join("project");
    fs::write(root.join("README.md"), "before")?;
    let marker = format!(
        "synthetic-{}",
        folder.path().file_name().unwrap().to_string_lossy()
    );
    let owner = install(
        &profile,
        "Reader",
        "permissions=['read_document','execute_commands']\nexperiments.commands='commands-1'",
        &format!(
            "{RELAY}\n[[commands]]\nid='echo'\ntitle='Echo'\nmodule='main'\napi={{access='user',parameters=[{{name='label',kind='json'}}],result='json'}}"
        ),
    )?;
    let observer = install(
        &profile,
        "Observer",
        "permissions=['observe_commands']\nexperiments.commands='commands-1'",
        COMMANDS,
    )?;
    native_test::run_async_visible(
        root,
        options,
        |ws| {
            ws.projects
                .active_mut()
                .focus_pane(crate::grid::workspace::layout::Focus::Editor)
        },
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            let echo = command_id(&owner, "echo");
            let relay = command_id(&owner, "relay");
            wait(handle, app, |ws| {
                ws.command_registry().definition(&echo).is_some()
                    && ws
                        .command_registry()
                        .definition(&command_id(&observer, "listen"))
                        .is_some()
            })
            .await?;
            let calls = Arc::new(AtomicUsize::new(0));
            let recipient = Arc::new(Mutex::new(None));
            let mut catalog = catalog(&echo)?;
            handle.update(app, |ws, _, _| -> Result<()> {
                let registry = Arc::make_mut(&mut ws.command_registry);
                let read = calls.clone();
                let value = read_value(&marker);
                registry.register_named::<NoArgs, Value>(
                    READ,
                    read_definition(),
                    |_, _, _| Ok(()),
                    move |_, _, _, _| {
                        read.fetch_add(1, Ordering::Relaxed);
                        Execution::success(value.clone())
                    },
                )?;
                let receive = calls.clone();
                let receiver = recipient.clone();
                let expected = marker.clone();
                registry.register_named::<Value, bool>(
                    RECEIVE,
                    public("Receive")
                        .parameter(Parameter::new("token", Type::String).sensitive(PERMISSION))
                        .returns(Type::Bool),
                    |_, _, _| Ok(()),
                    move |ws, _, invocation, args| {
                        receive.fetch_add(1, Ordering::Relaxed);
                        let valid = args["token"].is_null()
                            && invocation
                                .guarded_inputs()
                                .and_then(|input| input.expose(&invocation.call, ws).ok())
                                .is_some_and(|v| v["token"] == expected);
                        *receiver.lock().unwrap() = Some(invocation.call.clone());
                        Execution::success(valid)
                    },
                )?;
                ws.replace_composites(&catalog)?;
                Ok(())
            })??;
            for (id, command) in [("read", READ), ("receive", RECEIVE), ("pin", "buffer.pin")] {
                let subscription = json!({"kind":"subscribe","id":id,"filter":{"event":"completed","command":command}});
                ensure!(listen(handle, app, &observer, subscription).await?["status"] == "success");
            }
            for target in [READ, RECEIVE] {
                let args = json!({"destination":{"scope":"host","id":target},"args":{}});
                let reply = run(handle, app, &relay, args).await??;
                let rejected = reply["status"] == "denied"
                    && reply["code"] == "sensitive_command_denied"
                    && !reply.to_string().contains(&marker);
                ensure!(rejected, "guest rejection");
            }
            ensure!(calls.load(Ordering::Relaxed) == 0);
            let projected = run(handle, app, "user.public", json!({})).await??;
            let label_only =
                projected == json!({"reply":{"id":"echo","argument":{"label":"sample"}}});
            ensure!(label_only, "guest field projection");
            let denied = run(handle, app, READ, json!({})).await?;
            ensure!(denied.is_err_and(|error| error == Failure::denied("sensitive_result")));
            let accepted = run(handle, app, "user.receive", json!({})).await??;
            ensure!(accepted["accepted"].as_bool() == Some(true));
            ensure!(calls.load(Ordering::Relaxed) == 4);
            run(handle, app, "buffer.pin", json!({})).await??;
            let observed = notices(handle, app, &observer).await?;
            let only_pin = observed
                == json!([{"notice":{"event":"command_completed","subscription":"pin","command":"buffer.pin","status":"success"},"document":null,"other":[]}]);
            ensure!(only_pin, "public completion only");
            let request = Call::user(Source::Menu);
            let execution = handle.update(app, |ws, w, cx| {
                ws.execute_command(READ, json!({}), request.clone(), w, cx)
            })?;
            let guarded = execution.wait_guarded().await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let redacted = guarded.redacted() == json!({"token":null,"label":"sample"});
                ensure!(redacted && !format!("{guarded:?}").contains(&marker));
                let reduced = request.child(Origin::Macro, ["other"]);
                ensure!(
                    guarded
                        .expose(&reduced, ws)
                        .is_err_and(|e| e.status == Status::Denied)
                );
                ensure!(request.cancellation().cancel());
                ensure!(
                    guarded
                        .expose(&request, ws)
                        .is_err_and(|e| e.status == Status::Cancelled)
                );
                let parent = recipient
                    .lock()
                    .unwrap()
                    .clone()
                    .context("local recipient")?;
                let readable = guarded.expose(&parent, ws)?["token"] == marker;
                ensure!(readable, "authorized receiver");
                let mut invalid = catalog.clone();
                invalid.commands[0].steps[1]
                    .args
                    .insert("label".into(), toml::from_str("from='steps.source'")?);
                ensure!(ws.replace_composites(&invalid).unwrap_err().code == "incompatible_type");
                invalid = catalog.clone();
                invalid.commands[0].steps[1].when = Some("steps.source.token == \"sample\"".into());
                ensure!(ws.replace_composites(&invalid).unwrap_err().code == "sensitive_condition");
                ensure!(ws.command_prompt.is_none());
                ensure!(!ws.projects.active().editor.vim().message.contains(&marker));
                ensure!(!ws.plugins.view.message.contains(&marker));
                ensure!(!format!("{:?}", ws.plugins.view.logs).contains(&marker));
                ensure!(!toml::to_string(&catalog)?.contains(&marker));
                let removed = catalog.commands.pop().unwrap();
                ws.replace_composites(&catalog)?;
                let retired = guarded
                    .expose(&parent, ws)
                    .is_err_and(|e| e.status == Status::Unavailable);
                ensure!(retired, "retired parent retained guarded access");
                catalog.commands.push(removed);
                ws.replace_composites(&catalog)?;
                let delivered = ws
                    .execute_command("user.receive", json!({}), Call::user(Source::Menu), w, cx)
                    .into_ready()
                    .unwrap()?;
                ensure!(delivered["accepted"].as_bool() == Some(true));
                let current = recipient.lock().unwrap().take().unwrap();
                ensure!(guarded.expose(&current, ws).is_ok());
                let registry = Arc::make_mut(&mut ws.command_registry);
                let definition = registry.unregister(RECEIVE).unwrap();
                registry.register_named::<Value, bool>(
                    RECEIVE,
                    definition,
                    |_, _, _| Ok(()),
                    |_, _, _, _| Execution::success(false),
                )?;
                let retired = guarded
                    .expose(&current, ws)
                    .is_err_and(|e| e.status == Status::Unavailable);
                ensure!(retired, "retired recipient retained guarded access");
                Ok(())
            })?
        },
    )
}
