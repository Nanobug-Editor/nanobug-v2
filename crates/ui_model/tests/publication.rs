//! Contract tests exercise the accepted scene rather than the internal reconciliation algorithm.

use nanobug_ui_model::*;

#[test]
fn prepared_resources_are_atomic_with_the_scene_and_released_versions_cannot_be_reused() {
    let owner = OwnerContext::new(8, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let reference = ResourceRef {
        id: "panel".into(),
        version: 1,
        kind: ResourceKind::NativePanel,
    };
    let grant = PreparedResource {
        reference: reference.clone(),
        bytes: 32,
    };
    let invalid = UiTransaction::snapshot(
        1,
        surface,
        1,
        NodeSpec::new("root", NodeKind::Image)
            .with_resource(ResourceSlot::Content, reference.clone()),
    );
    assert!(matches!(
        store.apply_prepared(owner, &invalid, std::slice::from_ref(&grant)),
        UiReceipt::Rejected { .. }
    ));
    assert!(store.resource(owner, &reference).is_none());
    let valid = UiTransaction::snapshot(
        2,
        surface,
        1,
        NodeSpec::new("root", NodeKind::Layout)
            .with_resource(ResourceSlot::Content, reference.clone()),
    );
    assert!(matches!(
        store.apply_prepared(owner, &valid, std::slice::from_ref(&grant)),
        UiReceipt::Accepted { .. }
    ));
    let retained = store.surface(owner, surface).unwrap().clone();
    let mut release =
        UiTransaction::snapshot(3, surface, 2, NodeSpec::new("root", NodeKind::Layout));
    release.resources.push(ResourceChange::Release {
        resource: reference.clone(),
    });
    assert!(matches!(
        store.apply(owner, &release),
        UiReceipt::Accepted { .. }
    ));
    assert!(retained.resource(&reference).is_some());
    let replacement =
        UiTransaction::snapshot(4, surface, 3, NodeSpec::new("root", NodeKind::Layout));
    assert!(matches!(
        store.apply_prepared(owner, &replacement, &[grant]),
        UiReceipt::Rejected { .. }
    ));
    assert_eq!(store.surface(owner, surface).unwrap().sequence, 2);
}

fn root(checked: bool) -> NodeSpec {
    NodeSpec::new("root", NodeKind::Layout).with_children(vec![
        NodeSpec::new("file", NodeKind::Checkbox).with_props(NodeProps {
            checked: Some(if checked {
                CheckState::Checked
            } else {
                CheckState::Unchecked
            }),
            ..Default::default()
        }),
        NodeSpec::new("submit", NodeKind::Button).with_props(NodeProps {
            enabled: checked,
            text: "Commit".into(),
            ..Default::default()
        }),
    ])
}

#[test]
fn invalid_resource_rolls_back_every_surface_and_old_frames_keep_released_resources() {
    let owner = OwnerContext::new(2, 1);
    let mut store = SceneStore::default();
    let a = store.open(owner, 1).unwrap();
    let b = store.open(owner, 2).unwrap();
    let resource = ResourceRef {
        id: "text".into(),
        version: 1,
        kind: ResourceKind::Text,
    };
    let bound = NodeSpec::new("text", NodeKind::Editor)
        .with_resource(ResourceSlot::Content, resource.clone());
    let mut first = UiTransaction::snapshot(1, a, 1, bound.clone());
    first.resources.push(ResourceChange::Provide {
        resource: resource.clone(),
        content: ResourceContent::Text("old text".into()),
    });
    assert!(matches!(
        store.apply(owner, &first),
        UiReceipt::Accepted { .. }
    ));
    let retained = store.surface(owner, a).unwrap().clone();
    let mut invalid = UiTransaction::snapshot(2, a, 2, NodeSpec::new("text", NodeKind::Editor));
    let missing = ResourceRef {
        version: 99,
        ..resource.clone()
    };
    invalid.surfaces.push(SurfaceUpdate {
        surface: b,
        sequence: 1,
        guards: vec![],
        change: SurfaceChange::Snapshot {
            root: NodeSpec::new("image", NodeKind::Image)
                .with_resource(ResourceSlot::Content, missing),
        },
    });
    invalid.resources.push(ResourceChange::Release {
        resource: resource.clone(),
    });
    assert!(matches!(
        store.apply(owner, &invalid),
        UiReceipt::Rejected { .. }
    ));
    assert_eq!(store.surface(owner, a).unwrap().sequence, 1);
    assert!(store.surface(owner, b).is_none());
    let mut release = UiTransaction::snapshot(3, a, 2, NodeSpec::new("text", NodeKind::Editor));
    release.resources.push(ResourceChange::Release {
        resource: resource.clone(),
    });
    assert!(matches!(
        store.apply(owner, &release),
        UiReceipt::Accepted { .. }
    ));
    assert_eq!(
        retained.resource(&resource).unwrap().content,
        ResourceContent::Text("old text".into())
    );
    assert!(store.resource(owner, &resource).is_none());
}

#[test]
fn checkbox_and_button_publish_atomically_and_invalid_update_keeps_the_scene() {
    let owner = OwnerContext::new(1, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 7).unwrap();
    let initial = UiTransaction::snapshot(1, surface, 1, root(false));
    assert!(matches!(
        store.apply(owner, &initial),
        UiReceipt::Accepted { .. }
    ));
    let patch = |id, node: &str| UiTransaction {
        id,
        surfaces: vec![SurfaceUpdate {
            surface,
            sequence: 2,
            guards: vec![],
            change: SurfaceChange::Patch {
                base_sequence: 1,
                operations: vec![
                    UiOp::SetProps {
                        node: "file".into(),
                        patch: NodePropsPatch {
                            checked: Some(Property::Set(Some(CheckState::Checked))),
                            ..Default::default()
                        },
                    },
                    UiOp::SetProps {
                        node: node.into(),
                        patch: NodePropsPatch {
                            enabled: Some(Property::Set(true)),
                            ..Default::default()
                        },
                    },
                ],
            },
        }],
        resources: vec![],
    };
    assert!(matches!(
        store.apply(owner, &patch(2, "missing")),
        UiReceipt::Rejected { .. }
    ));
    let scene = store.surface(owner, surface).unwrap();
    assert_eq!(scene.sequence, 1);
    assert_eq!(
        scene.node("file").unwrap().props.checked,
        Some(CheckState::Unchecked)
    );
    assert!(!scene.node("submit").unwrap().props.enabled);
    assert!(matches!(
        store.apply(owner, &patch(3, "submit")),
        UiReceipt::Accepted { .. }
    ));
    let scene = store.surface(owner, surface).unwrap();
    assert_eq!(scene.sequence, 2);
    assert_eq!(
        scene.node("file").unwrap().props.checked,
        Some(CheckState::Checked)
    );
    assert!(scene.node("submit").unwrap().props.enabled);
    assert!(matches!(
        store.apply(owner, &patch(3, "submit")),
        UiReceipt::Duplicate { .. }
    ));
}
