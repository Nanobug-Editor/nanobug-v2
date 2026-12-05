//! No silent protocol fallback and no guest-supplied authority.
use nanobug_plugin_sdk::{GridSurface, Output, ui::*};

#[test]
fn negotiation_is_exclusive_and_owner_is_not_a_wire_field() {
    let handle = SurfaceHandle { id: 1, opening: 1 };
    let grant = Grant {
        contract: CONTRACT.into(),
        session: 1,
        surfaces: vec![handle],
        guards: Vec::new(),
    };
    let mut output = Output {
        ui: Some(Publication {
            transaction: UiTransaction::snapshot(
                1,
                handle,
                1,
                NodeSpec::new("label", NodeKind::Label),
            ),
            observe_presented: false,
        }),
        ..Default::default()
    };
    assert!(validate_output(None, &output).is_err());
    validate_output(Some(&grant), &output).unwrap();
    output.surface = Some(GridSurface::default());
    assert!(validate_output(Some(&grant), &output).is_err());
    output.ui = None;
    assert!(validate_output(Some(&grant), &output).is_err());
    validate_output(None, &output).unwrap();
    let mut value = serde_json::to_value(UiTransaction::snapshot(
        1,
        handle,
        1,
        NodeSpec::new("label", NodeKind::Label),
    ))
    .unwrap();
    value["owner"] = serde_json::json!({"id": 999, "generation":1});
    assert!(serde_json::from_value::<UiTransaction>(value).is_err());
}
