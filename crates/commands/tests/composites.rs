//! Compile real, serializable commands against the same registry used for dispatch.
use nanobug_commands::{composites::Catalog, *};
use serde_json::{Value, json};

fn registry() -> Registry<()> {
    let mut registry = Registry::new();
    registry
        .register_named::<Value, Value>(
            "text.describe",
            Definition::new("Describe", TargetKind::Global)
                .risk(Risk::Low)
                .parameter(Parameter::new("text", Type::String))
                .returns(Type::Object(vec![
                    Parameter::new("upper", Type::String),
                    Parameter::new("empty", Type::Bool),
                ])),
            |_, _, _| Ok(()),
            |_, _, _, args| {
                let text = args["text"].as_str().unwrap();
                Execution::success(json!({"upper":text.to_uppercase(), "empty":text.is_empty()}))
            },
        )
        .unwrap();
    registry
}

fn catalog(commands: Value) -> Catalog {
    serde_json::from_value(json!({"commands":commands})).unwrap()
}

#[test]
fn cycles_and_forward_result_references_are_rejected_at_the_offending_step() {
    let registry = registry();
    for (commands, reason, field) in [
        (
            json!([
                {"id":"user.left","name":"Left","steps":[{"command":"user.right"}]},
                {"id":"user.right","name":"Right","steps":[{"command":"user.left"}]}
            ]),
            "composite_cycle",
            "commands[1].steps[0].command",
        ),
        (
            json!([{"id":"user.wrong","name":"Wrong","steps":[
                {"command":"text.describe","args":{"text":{"from":"steps.later.upper"}}},
                {"name":"later","command":"text.describe"}
            ]}]),
            "invalid_reference",
            "commands[0].steps[0].args.text",
        ),
    ] {
        let error = catalog(commands)
            .compile(&registry)
            .err()
            .expect("invalid chain was accepted");
        assert_eq!(error.code, reason);
        assert_eq!(error.field.as_deref(), Some(field));
    }
}

#[test]
fn inputs_and_projected_results_determine_the_nested_signature_before_dispatch() {
    let registry = registry();
    let mut body = json!([
        {"id":"user.outer","name":"Outer","steps":[
            {"name":"v","command":"user.convert","args":{"source":{"value":"中文 Rust"}}},
            {"command":"text.describe","args":{"text":{"from":"steps.v.caption"}}}
        ],"output":{"flag":{"from":"steps.v.blank"}}},
        {"id":"user.convert","name":"Convert","inputs":[{"name":"source","kind":"string","required":true}],
          "steps":[{"name":"first","command":"text.describe","args":{"text":{"from":"input.source"}}}],
          "output":{"caption":{"from":"steps.first.upper"},"blank":{"from":"steps.first.empty"}}}
    ]);
    let plans = catalog(body.clone()).compile(&registry).unwrap();
    assert_eq!(
        plans[0].definition().result,
        Type::Object(vec![Parameter::new("flag", Type::Bool)])
    );
    assert_eq!(plans[0].definition().target, TargetKind::Global);

    for (operand, reason) in [
        (json!({"from":"steps.v.blank"}), "incompatible_type"),
        (json!({"from":"steps.v.missing"}), "invalid_reference"),
        (json!({"value":42}), "invalid_parameter"),
    ] {
        body[0]["steps"][1]["args"]["text"] = operand;
        let error = catalog(body.clone())
            .compile(&registry)
            .err()
            .expect("invalid operand");
        assert_eq!(error.code, reason);
        assert_eq!(
            error.field.as_deref(),
            Some("commands[0].steps[1].args.text")
        );
    }
}

#[test]
fn boolean_conditions_and_explicit_fallbacks_are_checked_even_in_skipped_branches() {
    let registry = registry();
    let mut body = json!([{"id":"user.test","name":"Test",
        "steps":[
            {"command":"text.describe","name":"probe","args":{"text":{"value":"a"}}},
            {"command":"text.describe","name":"maybe","when":"!steps.probe.empty && !host.locked","args":{"text":{"value":"b"}}},
            {"command":"text.describe","args":{"text":{"from":"steps.maybe.upper"}}}
        ]
    }]);
    let error = |value: &Value| {
        catalog(value.clone())
            .compile(&registry)
            .err()
            .expect("invalid expression")
    };
    assert_eq!(error(&body).code, "fallback_required");
    body[0]["steps"][2]["args"]["text"]["fallback"] = json!({"value":0});
    assert_eq!(error(&body).code, "invalid_parameter");
    body[0]["steps"][2]["args"]["text"]["fallback"] = json!({"from":"steps.probe.upper"});
    catalog(body.clone()).compile(&registry).unwrap();
    for (expression, code) in [
        ("steps.probe.upper", "condition_type"),
        ("steps.probe.empty == \"true\"", "condition_type"),
        ("steps.maybe.empty", "invalid_reference"),
        ("!steps.unknown.ok", "invalid_reference"),
        ("focus && true", "condition_type"),
        ("steps.probe.empty ||", "invalid_condition"),
    ] {
        body[0]["steps"][1]["when"] = json!(expression);
        let failure = error(&body);
        assert_eq!(failure.code, code);
        assert!(
            failure
                .field
                .unwrap()
                .starts_with("commands[0].steps[1].when")
        );
    }
    body[0]["steps"][1]["when"] = json!("true");
    body[0]["steps"][2]["when"] = json!("steps.maybe.empty");
    assert_eq!(error(&body).code, "fallback_required");
}

#[test]
fn nested_risk_includes_preset_literals_and_normalized_input_options() {
    let mut registry = registry();
    registry
        .register_named::<Value, String>(
            "text.case",
            Definition::new("Case", TargetKind::Global)
                .risk(Risk::Medium)
                .parameter(Parameter::new("text", Type::String))
                .parameter(
                    Parameter::new("force", Type::Bool)
                        .default_value(false)
                        .risk_when(true, Risk::High),
                )
                .alias(Alias::new("text.force_case", json!({"force":true})))
                .returns(Type::String),
            |_, _, _| Ok(()),
            |_, _, _, args| {
                Execution::success(if args["force"] == true {
                    args["text"].as_str().unwrap().to_uppercase()
                } else {
                    args["text"].as_str().unwrap().into()
                })
            },
        )
        .unwrap();
    let plans = catalog(json!([
        {"id":"user.alias","name":"Alias","steps":[{"command":"text.force_case"}]},
        {"id":"user.upper","name":"Upper","inputs":[{"name":"overwrite","kind":"bool","required":false,"default":false}],"steps":[
            {"command":"text.case","args":{"force":{"from":"input.overwrite"}}}]},
        {"id":"user.literal","name":"Literal","steps":[{"command":"user.upper","args":{"overwrite":{"value":true}}}]},
        {"id":"user.default","name":"Default","steps":[{"command":"user.upper"}]},
    ])).compile(&registry).unwrap();
    assert_eq!(plans[0].definition().risk, Risk::High);
    assert_eq!(plans[2].definition().risk, Risk::High);
    assert_eq!(plans[3].definition().risk, Risk::Medium);
}

#[test]
fn rollback_rejects_even_optional_external_operations_and_separate_history_segments() {
    let mut registry = registry();
    for (id, history) in [
        ("text.insert", History::Undoable("document".into())),
        ("text.publish", History::Irreversible),
        ("text.maybe", History::Conditional("document".into())),
    ] {
        registry
            .register_named::<Value, ()>(
                id,
                Definition::new(id, TargetKind::Document).history(history),
                |_, _, _| Ok(()),
                |_, _, _, _| Execution::success(()),
            )
            .unwrap();
    }
    let mut body = json!([
        {"id":"user.safe","name":"Rollback","rollback":true,"steps":[{"command":"user.leaf"}]},
        {"id":"user.leaf","name":"Leaf","steps":[{"command":"text.insert"}]}
    ]);
    catalog(body.clone()).compile(&registry).unwrap();
    for step in [
        json!({"command":"text.insert","independent":true}),
        json!({"command":"text.publish","when":"false","optional":true}),
        json!({"command":"text.maybe"}),
        json!({"command":"text.describe"}),
    ] {
        body[1]["steps"][0] = step;
        let failure = catalog(body.clone())
            .compile(&registry)
            .err()
            .expect("unsafe rollback");
        assert_eq!(failure.code, "unsafe_rollback");
        assert_eq!(
            failure.field.as_deref(),
            Some("commands[0].steps[0].command")
        );
    }
}
