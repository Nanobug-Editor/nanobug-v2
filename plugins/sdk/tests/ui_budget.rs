use nanobug_plugin_sdk::{Output, ui::*};

#[test]
fn typed_ui_resources_do_not_expand_the_ordinary_side_effect_budget() {
    let mut output = Output {
        ui: Some(Publication {
            transaction: UiTransaction::snapshot(
                1,
                SurfaceHandle { id: 1, opening: 1 },
                1,
                NodeSpec::new("root", NodeKind::Label),
            ),
            observe_presented: false,
        }),
        ..Default::default()
    };
    output
        .ui
        .as_mut()
        .unwrap()
        .transaction
        .resources
        .push(ResourceChange::Provide {
            resource: ResourceRef {
                id: "large-text".into(),
                kind: ResourceKind::Text,
                version: 1,
            },
            content: ResourceContent::Text("x".repeat(2 * 1024 * 1024)),
        });
    let bytes = serde_json::to_vec(&output).unwrap().len();
    assert!(
        output
            .validate_publication_wire_budget(true, false, bytes)
            .unwrap()
    );
    assert!(
        output
            .validate_publication_wire_budget(false, false, bytes)
            .is_err()
    );
    output.message = "x".repeat(600 * 1024);
    let bytes = serde_json::to_vec(&output).unwrap().len();
    assert!(
        output
            .validate_publication_wire_budget(true, false, bytes)
            .is_err()
    );
    assert!(
        output.ui.is_some(),
        "failed budget checks restore the publication"
    );
}
