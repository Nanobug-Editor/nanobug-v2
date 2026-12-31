use nanobug_commands::*;
use serde_json::{Value, json};

#[test]
fn native_operands_preserve_long_text_and_do_not_expand_credential_entry() {
    let text = "long-program".repeat(200);
    assert!(GuardedValue::credential(text.clone().into(), "shell.run").is_err());
    let operand = GuardedValue::protected_text(text.clone().into(), "shell.run").unwrap();
    let caller = Origin::User(Source::Keyboard);
    let allowed = Call::restricted(caller.clone(), ["shell.run"]);
    let denied = Call::restricted(caller, ["terminal.open"]);
    assert!(operand.redacted().is_null());
    assert!(!format!("{operand:?}").contains("long-program"));
    assert!(operand.expose(&denied, &()).is_err());
    assert_eq!(operand.expose(&allowed, &()).unwrap(), &json!(text));
}

#[test]
fn command_line_syntax_is_per_invocation_including_reentry_consent_and_cancellation() {
    #[derive(Default)]
    struct Workspace {
        commands: Registry<Workspace>,
        prompts: usize,
        approve: bool,
        cache: Confirmations,
        seen: Vec<bool>,
    }
    impl Host for Workspace {
        type Surface = ();
        type Context<'cx> = ();
        fn resolve(&self, kind: TargetKind, target: &Target) -> CommandResult<Target> {
            ().resolve(kind, target)
        }
        fn confirmations(&mut self) -> Option<&mut Confirmations> {
            Some(&mut self.cache)
        }
        fn interact(&mut self, request: Interaction, ui: Ui<'_, '_, Self>) -> Execution {
            self.prompts += 1;
            if self.approve {
                request.approve(&self.commands.clone(), self, ui)
            } else {
                request.cancellation().cancel();
                Execution::failure(Failure::cancelled())
            }
        }
    }
    let mut ws = Workspace::default();
    for (id, risk) in [("test.command", Risk::Low), ("test.confirm", Risk::High)] {
        ws.commands
            .register_named::<NoArgs, ()>(
                id,
                Definition::new(id, TargetKind::Global)
                    .permission("read")
                    .risk(risk),
                |_, _, _| Ok(()),
                |ws, ui, request, _| {
                    ws.seen.push(request.is_command_line());
                    if request.is_command_line() && request.id == "test.command" {
                        let nested = ws.commands.clone().execute(
                            &request.id,
                            json!({}),
                            request.call.clone(),
                            ws,
                            ui,
                        );
                        assert_eq!(nested.status(), Status::Success);
                    }
                    Execution::success(())
                },
            )
            .unwrap();
    }
    let user = || Call::restricted(Origin::User(Source::Keyboard), ["read"]);
    let run = |ws: &mut Workspace, id, call| {
        ws.commands
            .clone()
            .execute(id, json!({}), call, ws, Ui::new(&mut (), &mut ()))
            .status()
    };
    let call = user().with_command_line("test.command");
    let captured = ws
        .commands
        .capture("test.command", &json!({}), &call, &ws)
        .unwrap();
    assert_eq!(run(&mut ws, "test.command", captured), Status::Success);
    assert_eq!(ws.seen, [true, false]);
    assert_eq!(run(&mut ws, "test.command", call), Status::Success);
    assert_eq!(
        run(
            &mut ws,
            "test.command",
            user().with_command_line("test.confirm")
        ),
        Status::Success
    );
    assert_eq!(
        run(
            &mut ws,
            "test.command",
            user().with_command_line("test.command").macro_playback()
        ),
        Status::Success
    );
    assert_eq!(ws.seen, [true, false, false, false, false]);
    assert_eq!(
        run(
            &mut ws,
            "test.command",
            Call::restricted(Origin::User(Source::Vim), ["other"])
                .with_command_line("test.command")
        ),
        Status::Denied
    );
    assert_eq!(
        run(
            &mut ws,
            "test.confirm",
            user().with_command_line("test.confirm")
        ),
        Status::Cancelled
    );
    ws.approve = true;
    assert_eq!(run(&mut ws, "test.confirm", user()), Status::Success);
    assert_eq!(ws.seen.last(), Some(&false));
    assert_eq!(
        run(
            &mut ws,
            "test.confirm",
            user().with_command_line("test.confirm")
        ),
        Status::Success
    );
    assert_eq!(ws.seen.last(), Some(&true));
    assert_eq!(
        ws.prompts, 3,
        "literal approval must not authorize command-line syntax"
    );
}

#[test]
fn unverified_and_high_risk_operations_cannot_run_unattended_or_using_a_forged_confirmation() {
    let mut registry = Registry::<()>::new();
    for (id, risk, code) in [
        ("file.unverified", Risk::Unknown, "risk_unverified"),
        ("file.remove", Risk::High, "confirmation_required"),
    ] {
        registry
            .register_named::<NoArgs, ()>(
                id,
                Definition::new(id, TargetKind::Global)
                    .visibility(Visibility::Public)
                    .sources([
                        OriginKind::User,
                        OriginKind::Plugin,
                        OriginKind::Background,
                        OriginKind::Composite,
                    ])
                    .risk(risk),
                |_, _, _| Ok(()),
                |_, _, _, _| Execution::success(()),
            )
            .unwrap();
        let run = |call, args: Value| {
            registry
                .execute(id, args, call, &mut (), Ui::new(&mut (), &mut ()))
                .into_ready()
                .unwrap()
        };
        for call in [
            Call::background(["confirm"]),
            Call::plugin("untrusted", ["confirm"])
                .child(Origin::Composite("flow".into()), ["confirm"]),
            Call::user(Source::Direct),
        ] {
            assert_eq!(run(call.clone(), json!({})), Err(Failure::denied(code)));
            assert_eq!(
                run(call, json!({"confirmed": true})).unwrap_err().code,
                "unknown_parameter"
            );
        }
    }
}

#[test]
fn preview_and_dispatch_use_the_same_normalized_dangerous_options_including_aliases() {
    let mut registry = Registry::<()>::new();
    registry
        .register_named::<Value, bool>(
            "files.save",
            Definition::new("save", TargetKind::Global)
                .risk(Risk::Low)
                .parameter(Parameter::new("path", Type::String))
                .parameter(
                    Parameter::new("force", Type::Bool)
                        .default_value(false)
                        .risk_when(true, Risk::High),
                )
                .alias(Alias::new("files.overwrite", json!({"force":true})))
                .returns(Type::Bool),
            |_, _, _| Ok(()),
            |_, _, _, args| Execution::success(args["force"].as_bool().unwrap()),
        )
        .unwrap();
    let call = Call::user(Source::Keyboard);
    let review = registry
        .review("files.overwrite", &json!({}), &call, &())
        .unwrap();
    assert_eq!(review.id, "files.save");
    assert_eq!(review.risk, Risk::High);
    assert_eq!(review.causes, ["force"]);
    assert_eq!(review.missing[0].name, "path");
    let run = |id, args| {
        registry
            .execute(id, args, call.clone(), &mut (), Ui::new(&mut (), &mut ()))
            .into_ready()
            .unwrap()
    };
    assert_eq!(run("files.save", json!({"path":"x"})), Ok(json!(false)));
    for (id, args) in [
        ("files.save", json!({"path":"x","force":true})),
        ("files.overwrite", json!({"path":"x"})),
    ] {
        assert_eq!(run(id, args), Err(Failure::denied("confirmation_required")));
    }
    assert_eq!(
        Risk::Low.combine(Risk::Medium).combine(Risk::High),
        Risk::High
    );
    assert_eq!(Risk::High.combine(Risk::Unknown), Risk::Unknown);
}

#[test]
fn nested_result_fields_keep_their_grants_through_projection_repackaging_and_final_output() {
    let mut registry = Registry::<()>::new();
    const SECRET: &str = "temporary-test-credential";
    registry
        .register_named::<NoArgs, Value>(
            "account.get",
            Definition::new("get", TargetKind::Global)
                .risk(Risk::Low)
                .returns(Type::Object(vec![
                    Parameter::new("name", Type::String),
                    Parameter::new(
                        "keys",
                        Type::List(Box::new(Type::Object(vec![
                            Parameter::new("token", Type::String).sensitive("account.read"),
                        ]))),
                    ),
                ])),
            |_, _, _| Ok(()),
            |_, _, _, _| Execution::success(json!({"name":"Ada","keys":[{"token":SECRET}]})),
        )
        .unwrap();
    let get = || {
        registry.execute(
            "account.get",
            json!({}),
            Call::user(Source::Menu),
            &mut (),
            Ui::new(&mut (), &mut ()),
        )
    };
    assert_eq!(
        get().into_ready().unwrap(),
        Err(Failure::denied("sensitive_result"))
    );
    let output = get().into_guarded().unwrap().unwrap();
    let denied = Call::plugin("untrusted", ["other"]);
    assert!(output.expose(&denied, &()).is_err());
    assert_eq!(
        output.field("name").unwrap().expose(&denied, &()).unwrap(),
        "Ada"
    );
    let key = output
        .field("keys")
        .unwrap()
        .item(0)
        .unwrap()
        .field("token")
        .unwrap();
    let repacked = GuardedValue::object([("fallback", key)]);
    assert!(!format!("{repacked:?}").contains(SECRET));
    assert_eq!(repacked.redacted(), json!({"fallback":null}));
    let authorized = Call::background(["account.read"]);
    assert_eq!(
        repacked.expose(&authorized, &()).unwrap()["fallback"],
        SECRET
    );
    let narrowed = authorized.child(Origin::Composite("flow".into()), ["other"]);
    assert_eq!(
        repacked.expose(&narrowed, &()),
        Err(Failure::denied("sensitive_access"))
    );
    let withheld = Execution::guarded(repacked);
    assert!(futures_lite::future::block_on(withheld.wait()).is_err());
}

#[test]
fn credential_arguments_reject_plaintext_defaults_aliases_and_unapproved_recipients() {
    use zeroize::Zeroizing;
    const SECRET: &str = "sentinel-test-only";
    let mut registry = Registry::<()>::new();
    let password = Parameter::new("password", Type::String).sensitive("key.read");
    let definition = |field| {
        Definition::new("login", TargetKind::Global)
            .risk(Risk::Low)
            .visibility(Visibility::Public)
            .sources([OriginKind::User, OriginKind::Background, OriginKind::Plugin])
            .parameter(field)
            .returns(Type::Bool)
    };
    let mut register = |id, def| {
        registry.register_named::<Value, bool>(
            id,
            def,
            |_, _, _| Ok(()),
            |host, _, request, args| {
                assert!(args["password"].is_null());
                assert!(!format!("{request:?}").contains(SECRET));
                let input = request.guarded_inputs().unwrap();
                Execution::success(input.expose(&request.call, host).unwrap()["password"] == SECRET)
            },
        )
    };
    let default = definition(password.clone().default_value(SECRET));
    let alias =
        definition(password.clone()).alias(Alias::new("account.alias", json!({"password":SECRET})));
    for invalid in [default, alias] {
        let error = register("account.login", invalid).unwrap_err();
        assert!(!format!("{error:?}").contains(SECRET));
    }
    register("account.login", definition(password.clone())).unwrap();
    register(
        "other.login",
        definition(password).owner(Owner::Plugin("other".into())),
    )
    .unwrap();
    let login = |id, args, call| {
        registry
            .execute_guarded(id, args, call, &mut (), Ui::new(&mut (), &mut ()))
            .into_ready()
            .unwrap()
    };
    let credential =
        GuardedValue::credential(Zeroizing::new(SECRET.to_owned()), "key.read").unwrap();
    let args = GuardedValue::object([("password", credential)]);
    let authorized = Call::background(["key.read"]);
    let raw = GuardedValue::public(json!({"password":SECRET}));
    assert_eq!(
        login("account.login", raw, authorized.clone()),
        Err(Failure::denied("sensitive_reference_required"))
    );
    assert_eq!(
        login("account.login", args.clone(), Call::background(["other"])),
        Err(Failure::denied("sensitive_access"))
    );
    assert_eq!(
        login("other.login", args.clone(), Call::user(Source::Menu)),
        Err(Failure::denied("sensitive_access"))
    );
    assert_eq!(login("account.login", args, authorized), Ok(json!(true)));
}

#[test]
fn protected_handlers_cannot_leak_diagnostics_or_erase_result_labels_on_deferred_completion() {
    const TOKEN: &str = "temporary-marker-for-a-result";
    let mut registry = Registry::<()>::new();
    for mode in [
        "ready",
        "deferred",
        "unavailable",
        "failure",
        "late_failure",
    ] {
        let id = format!("record.{mode}");
        registry
            .register_named::<NoArgs, Value>(
                &id,
                Definition::new("read", TargetKind::Global)
                    .risk(Risk::Low)
                    .returns(Type::Object(vec![
                        Parameter::new("token", Type::String).sensitive("test.read"),
                    ])),
                move |_, _, _| {
                    if mode == "unavailable" {
                        Err(Failure::unavailable(TOKEN).field(TOKEN))
                    } else {
                        Ok(())
                    }
                },
                move |_, _, request, _| {
                    let result = if mode.contains("failure") {
                        Err(Failure::failed(TOKEN).field(TOKEN))
                    } else {
                        Ok(json!({"token":TOKEN}))
                    };
                    if matches!(mode, "deferred" | "late_failure") {
                        let (task, completion) = request.pending();
                        completion.finish(result);
                        task
                    } else {
                        Execution::ready(result)
                    }
                },
            )
            .unwrap();
        let call = Call::user(Source::Menu);
        if let Err(error) = registry.available(&id, &json!({}), &call, &()) {
            assert_eq!(error.status, Status::Unavailable);
            assert!(!error.to_string().contains(TOKEN));
        }
        let task = registry.execute(&id, json!({}), call, &mut (), Ui::new(&mut (), &mut ()));
        match futures_lite::future::block_on(task.wait_guarded()) {
            Ok(output) => {
                assert!(matches!(mode, "ready" | "deferred"));
                assert_eq!(output.redacted(), json!({"token":null}));
                assert!(output.expose(&Call::background(["other"]), &()).is_err());
            }
            Err(error) => {
                assert!(!matches!(mode, "ready" | "deferred"));
                assert!(!serde_json::to_string(&error).unwrap().contains(TOKEN));
                assert!(!format!("{error:?}").contains(TOKEN));
            }
        }
    }
}

#[test]
fn review_names_the_exact_incomplete_nested_field_and_preserves_list_defaults() {
    let mut registry = Registry::<()>::new();
    let row = Type::Object(vec![
        Parameter::new("path", Type::String),
        Parameter::new("force", Type::Bool)
            .default_value(true)
            .risk_when(true, Risk::High),
    ]);
    registry
        .register_named::<Value, ()>(
            "files.batch",
            Definition::new("batch", TargetKind::Global)
                .risk(Risk::Low)
                .parameter(Parameter::new("entries", Type::List(Box::new(row)))),
            |_, _, _| Ok(()),
            |_, _, _, _| Execution::success(()),
        )
        .unwrap();
    let args = json!({"entries":[{"path":"first","force":false},{}]});
    let review = registry
        .review("files.batch", &args, &Call::user(Source::Palette), &())
        .unwrap();
    assert_eq!(review.missing.len(), 1);
    assert_eq!(review.missing[0].name, "entries.1.path");
    assert_eq!(review.risk, Risk::High);
    assert_eq!(review.causes, ["entries.1.force"]);
    let result = registry.execute(
        "files.batch",
        args,
        Call::user(Source::Direct),
        &mut (),
        Ui::new(&mut (), &mut ()),
    );
    assert_eq!(
        result.into_ready().unwrap(),
        Err(Failure::failed("missing_parameter").field("entries.1.path"))
    );
}

#[test]
fn untrusted_metadata_cannot_hide_a_risk_option_or_sensitive_credential_as_a_caption() {
    let mut registry = Registry::<()>::new();
    let mut register = |name, field| {
        registry.register_named::<Value, ()>(
            name,
            Definition::new("remove", TargetKind::Global)
                .risk(Risk::High)
                .parameter(field),
            |_, _, _| Ok(()),
            |_, _, _, _| Execution::success(()),
        )
    };
    for field in [
        Parameter::new("mode", Type::String).risk_when("delete", Risk::High),
        Parameter::new("secret", Type::String).sensitive("read"),
        Parameter::new("flags", Type::Json),
    ] {
        assert_eq!(
            register("files.remove", field.display_only())
                .unwrap_err()
                .code,
            "invalid_display_parameter"
        );
    }
    let trusted = Parameter::new("title", Type::String).display_only();
    let mut json = serde_json::to_value(trusted).unwrap();
    json["display_only"] = json!(true);
    let decoded: Parameter = serde_json::from_value(json).unwrap();
    assert_eq!(decoded, Parameter::new("title", Type::String));
}

#[test]
fn imported_metadata_cannot_supply_the_hosts_risk_assessment() {
    let mut registry = Registry::<()>::new();
    let serialized =
        serde_json::to_value(Definition::new("import", TargetKind::Global).risk(Risk::Low))
            .unwrap();
    let unverified: Definition = serde_json::from_value(serialized).unwrap();
    registry
        .register_named::<NoArgs, ()>(
            "external.run",
            unverified,
            |_, _, _| Ok(()),
            |_, _, _, _| Execution::success(()),
        )
        .unwrap();
    let outcome = registry.execute(
        "external.run",
        json!({}),
        Call::user(Source::Menu),
        &mut (),
        Ui::new(&mut (), &mut ()),
    );
    assert_eq!(
        outcome.into_ready().unwrap(),
        Err(Failure::denied("risk_unverified"))
    );
}

#[test]
fn fresh_decisions_are_only_available_to_host_owned_high_risk_commands() {
    let mut registry = Registry::<()>::new();
    let narrow = Definition::new("Remove", TargetKind::Global)
        .risk(Risk::High)
        .confirm_each_time();
    let mut wire = serde_json::to_value(&narrow).unwrap();
    assert!(wire.get("confirm_each_time").is_none());
    wire["confirm_each_time"] = json!(true);
    let imported: Definition = serde_json::from_value(wire).unwrap();
    assert_eq!(imported, Definition::new("Remove", TargetKind::Global));
    for def in [
        narrow.clone().risk(Risk::Low),
        narrow.clone().owner(Owner::Plugin("outside".into())),
        narrow.clone().owner(Owner::Composite("workflow".into())),
    ] {
        let result = registry.register_named::<NoArgs, ()>(
            "files.remove",
            def,
            |_, _, _| Ok(()),
            |_, _, _, _| Execution::success(()),
        );
        assert_eq!(result.unwrap_err().code, "invalid_confirmation_policy");
    }
    registry
        .register_named::<NoArgs, ()>(
            "files.remove",
            narrow,
            |_, _, _| Ok(()),
            |_, _, _, _| Execution::success(()),
        )
        .unwrap();
    let result = registry.execute(
        "files.remove",
        json!({}),
        Call::user(Source::Direct),
        &mut (),
        Ui::new(&mut (), &mut ()),
    );
    assert_eq!(
        result.into_ready().unwrap(),
        Err(Failure::denied("confirmation_required"))
    );
}
