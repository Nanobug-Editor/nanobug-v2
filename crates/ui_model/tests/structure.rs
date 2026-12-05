//! Structural updates preserve logical instances, never the accidental array position.

use nanobug_ui_model::*;

#[test]
fn reorder_preserves_instances_but_explicit_replacement_drops_them() {
    let mut store = SceneStore::default();
    let owner = OwnerContext::new(1, 1);
    let surface = store.open(owner, 1).unwrap();
    let first = UiTransaction::snapshot(
        1,
        surface,
        1,
        NodeSpec::new("root", NodeKind::Layout).with_children(vec![
            NodeSpec::new("a", NodeKind::Editor),
            NodeSpec::new("b", NodeKind::Label),
        ]),
    );
    assert!(matches!(
        store.apply(owner, &first),
        UiReceipt::Accepted { .. }
    ));
    let a = store
        .surface(owner, surface)
        .unwrap()
        .instance("a")
        .unwrap();
    let patch = |id, sequence, operations| UiTransaction {
        id,
        resources: vec![],
        surfaces: vec![SurfaceUpdate {
            surface,
            sequence,
            guards: vec![],
            change: SurfaceChange::Patch {
                base_sequence: sequence - 1,
                operations,
            },
        }],
    };
    let reordered = patch(
        2,
        2,
        vec![UiOp::Move {
            node: "b".into(),
            parent: "root".into(),
            before: Some("a".into()),
        }],
    );
    assert!(matches!(
        store.apply(owner, &reordered),
        UiReceipt::Accepted { .. }
    ));
    assert_eq!(
        store.surface(owner, surface).unwrap().instance("a"),
        Some(a)
    );
    assert_eq!(
        store.surface(owner, surface).unwrap().root.children[0].id,
        "b"
    );
    let replaced = patch(
        3,
        3,
        vec![UiOp::Replace {
            node: "a".into(),
            replacement: NodeSpec::new("a", NodeKind::Editor),
        }],
    );
    assert!(matches!(
        store.apply(owner, &replaced),
        UiReceipt::Accepted { .. }
    ));
    assert_ne!(
        store.surface(owner, surface).unwrap().instance("a"),
        Some(a)
    );
    let invalid = patch(
        4,
        4,
        vec![
            UiOp::Remove { node: "b".into() },
            UiOp::Move {
                node: "root".into(),
                parent: "a".into(),
                before: None,
            },
        ],
    );
    assert!(matches!(
        store.apply(owner, &invalid),
        UiReceipt::Rejected { .. }
    ));
    assert!(store.surface(owner, surface).unwrap().node("b").is_some());
}

#[test]
fn entity_keys_allocate_ids_and_type_changes_never_reuse_old_state() {
    let mut ids = EntityIdentities::default();
    let a = ids.identify("path-a", false);
    let b = ids.identify("path-b", false);
    assert_eq!(ids.identify("path-b", false), b);
    assert_eq!(ids.identify("path-a", false), a);
    assert_ne!(ids.identify("path-a", true), a);
    ids.forget(&"path-b");
    assert_ne!(ids.identify("path-b", false), b);
}
