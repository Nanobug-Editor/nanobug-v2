use nanobug_ui_model::panel::{CheckState, ListRowState, Row};
use nanobug_ui_model::*;
use std::{collections::BTreeMap, sync::Arc};

#[test]
fn appended_rows_share_unchanged_pages_with_pinned_frames() {
    let owner = OwnerContext::new(57, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let base = ResourceRef {
        id: "pages".into(),
        version: 1,
        kind: ResourceKind::Rows,
    };
    let next = ResourceRef {
        version: 2,
        ..base.clone()
    };
    let mut tx = UiTransaction::snapshot(
        1,
        surface,
        1,
        NodeSpec::new("list", NodeKind::List).with_resource(ResourceSlot::Content, base.clone()),
    );
    tx.resources.push(ResourceChange::Provide {
        resource: base.clone(),
        content: ResourceContent::Rows(
            Arc::new(vec![Row {
                id: "first".into(),
                text: "retained".into(),
                ..Default::default()
            }])
            .into(),
        ),
    });
    assert!(matches!(
        store.apply(owner, &tx),
        UiReceipt::Accepted { .. }
    ));
    let pinned = store.surface(owner, surface).unwrap().clone();
    let append = UiTransaction {
        id: 2,
        resources: vec![ResourceChange::Release {
            resource: base.clone(),
        }],
        surfaces: vec![SurfaceUpdate {
            surface,
            sequence: 2,
            guards: vec![],
            change: SurfaceChange::Patch {
                base_sequence: 1,
                operations: vec![UiOp::PatchRows {
                    node: "list".into(),
                    base: base.clone(),
                    resource: next.clone(),
                    edits: vec![RowEdit {
                        at: 1,
                        delete: 0,
                        rows: vec![Row {
                            id: "second".into(),
                            ..Default::default()
                        }],
                    }],
                }],
            },
        }],
    };
    assert!(matches!(
        store.apply(owner, &append),
        UiReceipt::Accepted { .. }
    ));
    let ResourceContent::Rows(old) = &pinned.resource(&base).unwrap().content else {
        panic!()
    };
    let ResourceContent::Rows(new) = &store.resource(owner, &next).unwrap().content else {
        panic!()
    };
    assert_eq!(old.len(), 1);
    assert_eq!(new.len(), 2);
    assert!(
        std::ptr::eq(&old[0], &new[0]),
        "pagination copied the pinned prefix"
    );
}

#[test]
fn shared_pages_count_once_but_new_pages_cannot_exceed_the_owner_budget() {
    let owner = OwnerContext::new(58, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let reference = |version| ResourceRef {
        id: "pages".into(),
        version,
        kind: ResourceKind::Rows,
    };
    let row = |version: u64| Row {
        id: version.to_string(),
        text: "x".repeat(15 * 1024 * 1024),
        ..Default::default()
    };
    let mut first = UiTransaction::snapshot(
        1,
        surface,
        1,
        NodeSpec::new("list", NodeKind::List).with_resource(ResourceSlot::Content, reference(1)),
    );
    first.resources.push(ResourceChange::Provide {
        resource: reference(1),
        content: ResourceContent::Rows(vec![row(1)].into()),
    });
    assert!(matches!(
        store.apply(owner, &first),
        UiReceipt::Accepted { .. }
    ));
    let mut pinned = vec![store.surface(owner, surface).unwrap().clone()];
    for version in 2..=5 {
        let tx = UiTransaction {
            id: version,
            resources: vec![ResourceChange::Release {
                resource: reference(version - 1),
            }],
            surfaces: vec![SurfaceUpdate {
                surface,
                sequence: version,
                guards: vec![],
                change: SurfaceChange::Patch {
                    base_sequence: version - 1,
                    operations: vec![UiOp::PatchRows {
                        node: "list".into(),
                        base: reference(version - 1),
                        resource: reference(version),
                        edits: vec![RowEdit {
                            at: version as usize - 1,
                            delete: 0,
                            rows: vec![row(version)],
                        }],
                    }],
                },
            }],
        };
        let receipt = store.apply(owner, &tx);
        if version < 5 {
            assert!(matches!(receipt, UiReceipt::Accepted { .. }), "{receipt:?}");
            pinned.push(store.surface(owner, surface).unwrap().clone());
        } else {
            assert!(
                matches!(receipt, UiReceipt::Rejected { .. }),
                "75 MiB must exceed the unchanged 64 MiB budget"
            );
            assert_eq!(store.surface(owner, surface).unwrap().sequence, 4);
            assert!(store.resource(owner, &reference(5)).is_none());
        }
    }
    let ResourceContent::Rows(first_rows) = &pinned[0].resource(&reference(1)).unwrap().content
    else {
        panic!()
    };
    assert_eq!(
        first_rows.len(),
        1,
        "later pages cannot mutate an old frame"
    );
}

#[test]
fn sparse_states_retain_omissions_reset_explicitly_and_reject_wrong_structure_atomically() {
    let mut store = SceneStore::default();
    let owner = OwnerContext::new(17, 1);
    let handle = store.open(owner, 1).unwrap();
    let reference = ResourceRef {
        id: "files".into(),
        version: 7,
        kind: ResourceKind::Rows,
    };
    let rows: Arc<Vec<Row>> = Arc::new(
        (0..10_000)
            .map(|index| Row {
                id: index.to_string(),
                checkbox: Some(CheckState::Unchecked),
                ..Default::default()
            })
            .collect(),
    );
    let mut tx = UiTransaction::snapshot(
        1,
        handle,
        1,
        NodeSpec::new("files", NodeKind::Tree)
            .with_resource(ResourceSlot::Content, reference.clone()),
    );
    tx.resources.push(ResourceChange::Provide {
        resource: reference,
        content: ResourceContent::Rows(rows.clone().into()),
    });
    assert!(matches!(
        store.apply(owner, &tx),
        UiReceipt::Accepted { .. }
    ));
    let patch = |id, base, revision, changes| UiTransaction {
        id,
        surfaces: vec![SurfaceUpdate {
            surface: handle,
            sequence: base + 1,
            guards: vec![],
            change: SurfaceChange::Patch {
                base_sequence: base,
                operations: vec![UiOp::PatchRowStates {
                    node: "files".into(),
                    rows_revision: revision,
                    changes,
                }],
            },
        }],
        resources: vec![],
    };
    let checked = || {
        Property::Set(ListRowState {
            checkbox: Some(CheckState::Checked),
            ..Default::default()
        })
    };
    assert!(matches!(
        store.apply(
            owner,
            &patch(2, 1, 7, BTreeMap::from([(4, checked()), (9999, checked())]))
        ),
        UiReceipt::Accepted { .. }
    ));
    let before = store.surface(owner, handle).unwrap().clone();
    assert!(matches!(
        store.apply(
            owner,
            &patch(3, 2, 7, BTreeMap::from([(4, Property::Reset)]))
        ),
        UiReceipt::Accepted { .. }
    ));
    let after = store.surface(owner, handle).unwrap();
    assert!(after.root.row_states.get(4).is_none());
    assert_eq!(
        after.root.row_states.get(9999).unwrap().checkbox,
        Some(CheckState::Checked)
    );
    assert_eq!(
        before.root.row_states.get(4).unwrap().checkbox,
        Some(CheckState::Checked)
    );
    assert!(matches!(
        store.apply(
            owner,
            &patch(4, 3, 8, BTreeMap::from([(9999, Property::Reset)]))
        ),
        UiReceipt::Rejected { .. }
    ));
    assert_eq!(store.surface(owner, handle).unwrap().sequence, 3);
    assert_eq!(
        store
            .surface(owner, handle)
            .unwrap()
            .root
            .row_states
            .get(9999)
            .unwrap()
            .checkbox,
        Some(CheckState::Checked)
    );
}

#[test]
fn oversized_row_resource_and_out_of_range_state_leave_the_baseline_unchanged() {
    let owner = OwnerContext::new(18, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let first = UiTransaction::snapshot(1, surface, 1, NodeSpec::new("old", NodeKind::Label));
    assert!(matches!(
        store.apply(owner, &first),
        UiReceipt::Accepted { .. }
    ));
    let reference = ResourceRef {
        id: "oversize".into(),
        version: 1,
        kind: ResourceKind::Rows,
    };
    let rows: Arc<Vec<Row>> = Arc::new(
        (0..100_001)
            .map(|index| Row {
                id: index.to_string(),
                ..Default::default()
            })
            .collect(),
    );
    let mut candidate = UiTransaction::snapshot(
        2,
        surface,
        2,
        NodeSpec::new("rows", NodeKind::Tree)
            .with_resource(ResourceSlot::Content, reference.clone()),
    );
    candidate.resources.push(ResourceChange::Provide {
        resource: reference.clone(),
        content: ResourceContent::Rows(rows.into()),
    });
    assert!(matches!(
        store.apply(owner, &candidate),
        UiReceipt::Rejected { .. }
    ));
    assert_eq!(store.surface(owner, surface).unwrap().root.id, "old");
    assert!(store.resource(owner, &reference).is_none());
    candidate.resources[0] = ResourceChange::Provide {
        resource: reference,
        content: ResourceContent::Rows(
            Arc::new(vec![Row {
                id: "a".into(),
                checkbox: Some(CheckState::Unchecked),
                ..Default::default()
            }])
            .into(),
        ),
    };
    if let SurfaceChange::Snapshot { root } = &mut candidate.surfaces[0].change {
        root.row_states = RowStates::from_map(BTreeMap::from([(
            1,
            ListRowState {
                checkbox: Some(CheckState::Checked),
                ..Default::default()
            },
        )]));
    }
    assert!(matches!(
        store.apply(owner, &candidate),
        UiReceipt::Rejected { .. }
    ));
    assert_eq!(store.surface(owner, surface).unwrap().sequence, 1);
}
