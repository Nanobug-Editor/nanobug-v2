use nanobug_commands::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Serialize, Deserialize)]
struct Case {
    text: String,
    upper: bool,
}

const CONVERT: Command<Case, String> = Command::new("text.convert");

fn register(registry: &mut Registry<()>) -> CommandResult<()> {
    register_as(
        registry,
        CONVERT,
        Alias::new("text.lower", json!({"upper":false})),
    )
}

fn register_as(
    registry: &mut Registry<()>,
    command: Command<Case, String>,
    alias: Alias,
) -> CommandResult<()> {
    registry.register(
        command,
        Definition::new("case.title", TargetKind::Global)
            .risk(Risk::Low)
            .parameter(Parameter::new("text", Type::String))
            .parameter(Parameter::new("upper", Type::Bool).default_value(true))
            .returns(Type::String)
            .alias(alias),
        |_, _, _| Ok(()),
        |_, _, _, args| {
            Execution::success(if args.upper {
                args.text.to_uppercase()
            } else {
                args.text.to_lowercase()
            })
        },
    )
}

#[test]
fn typed_and_serialized_calls_run_the_same_operation_with_declared_defaults() {
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    let typed = registry.invoke(
        CONVERT,
        Case {
            text: "Straße".into(),
            upper: true,
        },
        Call::user(Source::Direct),
        &mut (),
        Ui::new(&mut (), &mut ()),
    );
    assert_eq!(typed.into_ready().unwrap().unwrap(), "STRASSE");
    let serialized = registry.execute(
        "text.convert",
        json!({"text":"Straße"}),
        Call::user(Source::Keyboard),
        &mut (),
        Ui::new(&mut (), &mut ()),
    );
    assert_eq!(serialized.into_ready().unwrap().unwrap(), json!("STRASSE"));
}

#[test]
fn rejects_unknown_arguments_types_and_mismatched_typed_ids_before_running() {
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    for (args, code) in [
        (json!({"text":"ok","ignored":true}), "unknown_parameter"),
        (json!({"text":"ok","upper":"true"}), "invalid_parameter"),
        (json!({}), "missing_parameter"),
        (json!([]), "invalid_arguments"),
    ] {
        let result = registry.execute(
            CONVERT.id,
            args,
            Call::user(Source::Menu),
            &mut (),
            Ui::new(&mut (), &mut ()),
        );
        let error = result.into_ready().unwrap().unwrap_err();
        assert_eq!(error.code, code);
    }
    let duplicate = Command::<Case, bool>::new("text.convert");
    let result = registry.invoke(
        duplicate,
        Case {
            text: "test".into(),
            upper: false,
        },
        Call::user(Source::Direct),
        &mut (),
        Ui::new(&mut (), &mut ()),
    );
    assert_eq!(
        result.into_ready().unwrap().unwrap_err().code,
        "signature_mismatch"
    );
}

#[test]
fn registering_a_collision_keeps_the_existing_command_and_all_prior_aliases() {
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    let Err(error) = register(&mut registry) else {
        panic!("duplicate accepted")
    };
    assert_eq!(error.code, "duplicate_id");
    let converted = registry.execute(
        CONVERT.id,
        json!({"text":"word"}),
        Call::user(Source::Menu),
        &mut (),
        Ui::new(&mut (), &mut ()),
    );
    assert_eq!(converted.into_ready().unwrap().unwrap(), json!("WORD"));
    for (alias, args, code) in [
        ("file.overwrite", json!({}), "alias_namespace"),
        ("text.lower", json!({}), "duplicate_id"),
        ("text.convert", json!({}), "duplicate_id"),
        ("text.change", json!({"extra":1}), "unknown_parameter"),
        ("text.change", json!({"upper":"no"}), "invalid_parameter"),
        ("text..invalid", json!({}), "invalid_id"),
    ] {
        let error = register_as(
            &mut registry,
            Command::new("text.other"),
            Alias::new(alias, args),
        )
        .unwrap_err();
        assert_eq!(error.code, code);
        assert!(registry.definition("text.other").is_none());
    }
    assert_eq!(registry.definitions().count(), 1);
    assert_eq!(
        registry.definition("text.lower").unwrap().id,
        "text.convert"
    );
    let lower = |args| {
        registry
            .execute(
                "text.lower",
                args,
                Call::user(Source::Menu),
                &mut (),
                Ui::new(&mut (), &mut ()),
            )
            .into_ready()
            .unwrap()
    };
    assert_eq!(lower(json!({"text":"WORD"})).unwrap(), "word");
    assert_eq!(
        lower(json!({"text":"WORD","upper":true})).unwrap_err().code,
        "preset_conflict"
    );
    assert_eq!(
        lower(json!({"text":8})).unwrap_err().code,
        "invalid_parameter"
    );
}

#[test]
fn invalid_defaults_and_result_schemas_fail_at_the_boundary() {
    let mut registry = Registry::new();
    let declare = |default| {
        Definition::new("case.title", TargetKind::Global)
            .risk(Risk::Low)
            .parameter(Parameter::new("text", Type::String))
            .parameter(Parameter::new("upper", Type::Bool).default_value(default))
            .returns(Type::Bool)
    };
    let mut add = |definition| {
        registry.register(
            CONVERT,
            definition,
            |_, _, _| Ok(()),
            |_, _, _, args| Execution::success(args.text),
        )
    };
    assert_eq!(
        add(declare(json!("no"))).unwrap_err().code,
        "invalid_default"
    );
    assert_eq!(
        add(declare(json!(true)).parameter(Parameter::new("text", Type::String)))
            .unwrap_err()
            .code,
        "duplicate_parameter"
    );
    add(declare(json!(true))).unwrap();
    let result = registry.execute(
        CONVERT.id,
        json!({"text":"ok"}),
        Call::user(Source::Direct),
        &mut (),
        Ui::new(&mut (), &mut ()),
    );
    assert_eq!(
        result.into_ready().unwrap().unwrap_err().code,
        "invalid_result"
    );
}

#[test]
fn dynamic_commands_validate_nested_inputs_and_can_be_removed_with_aliases() {
    let mut registry: Registry<()> = Registry::new();
    let id = ["module", "batch"].join(".");
    let record = Type::Object(vec![
        Parameter::new("count", Type::Unsigned),
        Parameter::new("offset", Type::Integer).optional(),
        Parameter::new("weight", Type::Number).optional(),
        Parameter::new("mode", Type::choices(["file", "selection"])).default_value("file"),
    ]);
    let list = Type::List(Box::new(record));
    registry
        .register_named::<serde_json::Value, serde_json::Value>(
            &id,
            Definition::new("batch.title", TargetKind::Global)
                .risk(Risk::Low)
                .parameter(Parameter::new("rows", list.clone()))
                .returns(list)
                .alias(Alias::new("module.legacy", json!({}))),
            |_, _, _| Ok(()),
            |_, _, _, args| Execution::success(args["rows"].clone()),
        )
        .unwrap();
    drop(id);
    let run = |row| {
        registry
            .execute(
                "module.legacy",
                json!({"rows":[row]}),
                Call::user(Source::Direct),
                &mut (),
                Ui::new(&mut (), &mut ()),
            )
            .into_ready()
            .unwrap()
    };
    assert_eq!(
        run(json!({"count":5,"offset":-1,"weight":2.5})).unwrap(),
        json!([{"count":5,"offset":-1,"weight":2.5,"mode":"file"}])
    );
    for bad in [
        json!({"count":-1}),
        json!({"count":1.1}),
        json!({"count":1,"mode":"never"}),
        json!({"count":1,"extra":true}),
    ] {
        assert!(run(bad).is_err());
    }
    registry.unregister("module.batch").unwrap();
    assert!(registry.definition("module.legacy").is_none());
    let gone = registry
        .execute(
            "module.batch",
            json!({}),
            Call::user(Source::Menu),
            &mut (),
            Ui::new(&mut (), &mut ()),
        )
        .into_ready()
        .unwrap();
    assert_eq!(gone.unwrap_err(), Failure::unavailable("unknown_command"));
}

#[test]
fn aliases_and_children_cannot_expand_the_original_capabilities_or_repeat_policy() {
    let mut registry = Registry::<()>::new();
    let cmd = Command::<NoArgs, bool>::new("view.pinned");
    let mut definition = Definition::new("view.pinned", TargetKind::Global)
        .permission("view.read")
        .alias(Alias::new("view.check", json!({})))
        .returns(Type::Bool);
    definition.visibility = Visibility::Public;
    definition.sources = vec![OriginKind::User, OriginKind::Plugin, OriginKind::Composite];
    definition.history = History::Conditional("layout".into());
    definition.risk = Risk::Low;
    registry
        .register(
            cmd,
            definition,
            |_, _, _| Ok(()),
            |_, _, invocation, _| {
                Execution::success(matches!(invocation.call.origin(), Origin::Plugin(_)))
            },
        )
        .unwrap();
    let available = |call: &Call| registry.available("view.check", &json!({}), call, &());
    let allowed = Call::plugin("demo", ["view.read"]);
    available(&allowed).unwrap();
    let denied =
        Call::plugin("demo", ["other"]).child(Origin::Composite("public".into()), ["view.read"]);
    assert_eq!(
        available(&denied),
        Err(Failure::denied("permission_denied"))
    );
    assert_eq!(
        available(&Call::background(["view.read"])),
        Err(Failure::denied("source_denied"))
    );
    assert_eq!(
        available(&Call::user(Source::Keyboard).held()),
        Err(Failure::unavailable("repeat_disabled"))
    );
    let execute = |call| {
        registry
            .execute(
                "view.check",
                json!({}),
                call,
                &mut (),
                Ui::new(&mut (), &mut ()),
            )
            .into_ready()
            .unwrap()
    };
    assert_eq!(execute(denied), Err(Failure::denied("permission_denied")));
    assert_eq!(
        execute(allowed.child(Origin::Composite("public".into()), ["view.read"])).unwrap(),
        true
    );
    let mut private = Definition::new("private", TargetKind::Global).risk(Risk::Low);
    private.owner = Owner::Plugin("demo".into());
    private.visibility = Visibility::Internal;
    private.sources = vec![OriginKind::Plugin];
    let add = |registry: &mut Registry<()>, id| {
        registry.register_named::<NoArgs, ()>(
            id,
            private.clone(),
            |_, _, _| Ok(()),
            |_, _, _, _| Execution::success(()),
        )
    };
    assert_eq!(
        add(&mut registry, "host.erase"),
        Err(Failure::denied("owner_namespace"))
    );
    add(&mut registry, "demo.erase").unwrap();
    let check = |plugin| {
        registry.available(
            "demo.erase",
            &json!({}),
            &Call::plugin(plugin, ["other"]),
            &(),
        )
    };
    assert_eq!(check("another"), Err(Failure::denied("not_visible")));
    check("demo").unwrap();
}

#[test]
fn internal_plugin_helpers_keep_the_host_origin_without_becoming_user_or_peer_actions() {
    let mut registry = Registry::<()>::new();
    registry
        .register_named::<NoArgs, ()>(
            "owner.helper",
            Definition::new("helper", TargetKind::Global)
                .owner(Owner::Plugin("owner".into()))
                .risk(Risk::Low)
                .visibility(Visibility::Internal)
                .sources([OriginKind::User, OriginKind::Plugin, OriginKind::Background]),
            |_, _, _| Ok(()),
            |_, _, _, _| Execution::success(()),
        )
        .unwrap();
    let check = |call: &Call| registry.available("owner.helper", &json!({}), call, &());
    let user = Call::user(Source::Menu);
    let background = Call::background(["execute_commands"]);
    let delegate = |call: &Call| call.child(Origin::Plugin("owner".into()), ["execute_commands"]);
    for root in [user, background] {
        assert_eq!(check(&root), Err(Failure::denied("not_visible")));
        check(&delegate(&root)).unwrap();
        let peer = root.child(Origin::Plugin("another".into()), ["execute_commands"]);
        assert_eq!(check(&delegate(&peer)), Err(Failure::denied("not_visible")));
    }
}

#[test]
fn observers_receive_the_final_status_even_if_a_pending_result_is_detached() {
    let mut registry = Registry::<()>::new();
    let (tx, rx) = std::sync::mpsc::channel();
    let cmd = Command::<NoArgs, String>::new("text.observe");
    registry
        .register(
            cmd,
            Definition::new("observe", TargetKind::Global)
                .risk(Risk::Low)
                .returns(Type::String),
            |_, _, _| Ok(()),
            move |_, _, invocation, _| {
                let (job, worker) = invocation.pending();
                tx.send(worker).unwrap();
                job
            },
        )
        .unwrap();
    let start = || {
        registry.invoke(
            cmd,
            NoArgs {},
            Call::user(Source::Direct),
            &mut (),
            Ui::new(&mut (), &mut ()),
        )
    };
    let (done, received) = std::sync::mpsc::channel();
    let observe = || {
        let done = done.clone();
        move |status| done.send(status).unwrap()
    };
    let task = start();
    task.on_finish(observe());
    task.on_finish(observe());
    task.cancel();
    drop(task);
    assert!(received.try_recv().is_err());
    rx.recv().unwrap().finish(Ok("late".into()));
    let task = start();
    rx.recv().unwrap().finish(Ok("read".into()));
    task.on_finish(observe());
    assert_eq!(task.into_ready().unwrap().unwrap(), "read");
    Execution::<()>::failure(Failure::denied("permission_denied")).on_finish(observe());
    assert_eq!(
        received.try_iter().collect::<Vec<_>>(),
        [
            Status::Cancelled,
            Status::Cancelled,
            Status::Success,
            Status::Denied
        ]
    );
}

#[test]
fn pending_work_reports_progress_and_respects_chain_cancellation_without_blocking_dispatch() {
    let mut registry = Registry::<()>::new();
    register(&mut registry).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let cmd = Command::<NoArgs, String>::new("text.read");
    registry
        .register(
            cmd,
            Definition::new("read", TargetKind::Global)
                .risk(Risk::Low)
                .returns(Type::String),
            |_, _, _| Ok(()),
            move |_, _, invocation, _| {
                let (job, worker) = invocation.pending();
                tx.send(worker).unwrap();
                job
            },
        )
        .unwrap();
    let root = Call::user(Source::Direct);
    let read = |call| registry.invoke(cmd, NoArgs {}, call, &mut (), Ui::new(&mut (), &mut ()));
    let task = read(root.clone());
    let nested = read(root.child(Origin::Macro, ["text.read"]));
    let first = rx.try_recv().unwrap();
    let second = rx.try_recv().unwrap();
    first.report(Progress {
        completed: 1,
        total: Some(3),
    });
    assert_eq!(task.status(), Status::Running);
    assert_eq!(task.progress().unwrap().completed, 1);
    let quick = registry.execute(
        CONVERT.id,
        json!({"text":"next"}),
        Call::user(Source::Keyboard),
        &mut (),
        Ui::new(&mut (), &mut ()),
    );
    assert_eq!(quick.into_ready().unwrap().unwrap(), "NEXT");
    assert!(task.cancel());
    assert!(first.is_cancelled() && second.is_cancelled());
    first.finish(Ok("late".into()));
    second.finish(Ok("downstream".into()));
    assert_eq!(task.status(), Status::Cancelled);
    assert_eq!(
        futures_lite::future::block_on(task.wait()),
        Err(Failure::cancelled())
    );
    assert_eq!(
        futures_lite::future::block_on(nested.wait()),
        Err(Failure::cancelled())
    );
    let success = read(Call::user(Source::Direct));
    let worker = rx.try_recv().unwrap();
    std::thread::spawn(move || worker.finish(Ok("done".into())));
    assert_eq!(
        futures_lite::future::block_on(success.wait()).unwrap(),
        "done"
    );
    let abandoned = read(Call::user(Source::Direct));
    drop(rx.try_recv().unwrap());
    assert_eq!(
        futures_lite::future::block_on(abandoned.wait())
            .unwrap_err()
            .code,
        "handler_dropped"
    );
}

#[test]
fn a_global_operation_cannot_silently_ignore_a_requested_document() {
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    let call = Call::user(Source::Direct).with_target(Target {
        opening: Some(30),
        ..Target::default()
    });
    let args = json!({"text":"word"});
    let captured = registry.capture(CONVERT.id, &args, &call, &());
    assert_eq!(
        captured.unwrap_err(),
        Failure::unavailable("invalid_target")
    );
    let result = registry.execute(CONVERT.id, args, call, &mut (), Ui::new(&mut (), &mut ()));
    assert_eq!(
        result.into_ready().unwrap().unwrap_err(),
        Failure::unavailable("invalid_target")
    );
}

#[test]
fn a_domain_declares_multiple_typed_operations_and_registers_each_once() {
    declare_commands! {
        fn register_text(registry: &mut Registry<()>) {
            const EMPTY: Command<NoArgs, String> = "text.empty" {
                definition: Definition::new("text.empty", TargetKind::Global).risk(Risk::Low).returns(Type::String),
                available: |_, _, _| Ok(()),
                handler: |_, _, _, _| Execution::success(String::new()),
            }
            const LEN: Command<Case, u64> = "text.length" {
                definition: Definition::new("text.length", TargetKind::Global).risk(Risk::Low)
                    .parameter(Parameter::new("text", Type::String))
                    .parameter(Parameter::new("upper", Type::Bool).default_value(false))
                    .returns(Type::Unsigned),
                available: |_, _, args| if args.text.is_empty() { Err(Failure::unavailable("empty")) } else { Ok(()) },
                handler: |_, _, _, args| Execution::success(args.text.chars().count() as u64),
            }
        }
    }
    let mut registry = Registry::new();
    register_text(&mut registry).unwrap();
    assert_eq!(registry.definitions().count(), 2);
    let count = registry.invoke(
        LEN,
        Case {
            text: "a👋".into(),
            upper: false,
        },
        Call::user(Source::Direct),
        &mut (),
        Ui::new(&mut (), &mut ()),
    );
    assert_eq!(count.into_ready().unwrap(), Ok(2));
    assert_eq!(
        registry.available(
            "text.length",
            &json!({"text":""}),
            &Call::user(Source::Direct),
            &()
        ),
        Err(Failure::unavailable("empty"))
    );
    assert_eq!(
        register_text(&mut registry),
        Err(Failure::failed("duplicate_id"))
    );
}
