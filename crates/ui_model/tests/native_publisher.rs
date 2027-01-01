use nanobug_ui_model::{panel::*, *};
use std::collections::BTreeMap;

fn panel() -> Panel {
    serde_json::from_value(serde_json::json!({"id":"checks","layout":{"type":"split","axis":"vertical","children":[
        {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"files"}},
        {"size":{"type":"fixed","value":2},"node":{"type":"pane","id":"buttons"}}]},
        "panes":[{"id":"files","title":"Files","content":{"type":"list","rows":[{"id":"a","checkbox":"unchecked"},{"id":"b","checkbox":"unchecked"}]}},
        {"id":"buttons","title":"","content":{"type":"buttons","items":[{"label":"Commit","action":"commit","disabled":true}]}}],
        "list_snapshots":{"files":{"revision":7,"retain_rows":false}}
    })).unwrap()
}

#[test]
fn focus_updates_reuse_checked_rows_and_apply_only_new_marks() {
    let owner = OwnerContext::new(102, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let mut publisher = PanelPublisher::new(surface);
    let initial = publisher.update_current(panel()).unwrap().unwrap();
    publisher
        .acknowledge(&store.apply(owner, &initial))
        .unwrap();
    let checked = ListRowState {
        checkbox: Some(nanobug_ui_model::panel::CheckState::Checked),
        ..Default::default()
    };
    let first = publisher
        .patch_row_states(
            "files",
            7,
            &BTreeMap::from([(0, Property::Set(checked.clone()))]),
            &BTreeMap::new(),
        )
        .unwrap()
        .unwrap();
    publisher.acknowledge(&store.apply(owner, &first)).unwrap();
    let mut focused = panel();
    focused.focus = Some("files".into());
    focused.focus_revision = 3;
    focused.list_snapshots.get_mut("files").unwrap().retain_rows = true;
    let Content::List { rows, .. } = &mut focused.panes[0].content else {
        panic!()
    };
    rows.clear();
    let second = publisher
        .update_current_with_row_states(
            focused.clone(),
            &[("files", &BTreeMap::from([(1, Property::Set(checked))]))],
        )
        .unwrap()
        .unwrap();
    assert!(second.resources.iter().all(|resource| !matches!(
        resource,
        ResourceChange::Provide {
            content: ResourceContent::Rows(_),
            ..
        }
    )));
    let receipt = store.apply(owner, &second);
    assert!(matches!(receipt, UiReceipt::Accepted { .. }));
    publisher.acknowledge(&receipt).unwrap();
    let prepared = NativeResourceAdapter::default()
        .prepare(store.surface(owner, surface).unwrap())
        .unwrap();
    let Content::List { rows, .. } = &prepared.panes[0].content else {
        panic!()
    };
    assert!(
        rows.iter()
            .enumerate()
            .all(|(index, row)| prepared.row("files", index, row).checkbox
                == Some(nanobug_ui_model::panel::CheckState::Checked))
    );
    focused.list_snapshots.get_mut("files").unwrap().revision = 8;
    assert!(
        publisher
            .update_current_with_row_states(focused, &[("files", &BTreeMap::new())])
            .is_err(),
        "changed baselines cannot reuse old marks"
    );
}

#[test]
fn busy_holds_the_exact_transaction_without_retrying_until_ready() {
    let mut publisher = PanelPublisher::new(SurfaceHandle { id: 1, opening: 1 });
    let first = publisher.update(panel(), vec![]).unwrap().unwrap();
    for _ in 0..100 {
        assert!(
            publisher
                .acknowledge(&UiReceipt::Busy { id: first.id })
                .unwrap()
                .is_none(),
            "a Busy receipt must not feed an immediate retry loop"
        );
    }
    assert_eq!(publisher.ready(first.id).unwrap(), first);
    assert!(publisher.ready(first.id).is_none());
}

#[test]
fn failed_receipts_never_automatically_republish_invalid_or_stale_views() {
    for stale in [false, true] {
        let mut publisher = PanelPublisher::new(SurfaceHandle { id: 1, opening: 1 });
        let first = publisher.update(panel(), vec![]).unwrap().unwrap();
        let receipt = if stale {
            UiReceipt::Stale { id: first.id }
        } else {
            UiReceipt::Rejected {
                id: first.id,
                reason: "invalid layout".into(),
            }
        };
        assert!(publisher.acknowledge(&receipt).unwrap().is_none());
        assert!(publisher.acknowledge(&receipt).unwrap().is_none());
    }
}

#[test]
fn missing_baseline_allows_one_resynchronization_until_new_data_arrives() {
    let surface = SurfaceHandle { id: 1, opening: 1 };
    let mut publisher = PanelPublisher::new(surface);
    let first = publisher.update(panel(), vec![]).unwrap().unwrap();
    let reset = publisher
        .acknowledge(&UiReceipt::NeedSnapshot {
            id: first.id,
            surface,
            accepted: 4,
        })
        .unwrap()
        .unwrap();
    assert_eq!(reset.surfaces[0].sequence, 5);
    assert!(
        publisher
            .acknowledge(&UiReceipt::NeedSnapshot {
                id: reset.id,
                surface,
                accepted: 4
            })
            .unwrap()
            .is_none(),
        "repeated host resync must not create a snapshot storm"
    );
    assert!(publisher.update(panel(), vec![]).unwrap().is_some());
}

#[test]
fn rejected_native_candidate_does_not_change_old_projection_identity() {
    let owner = OwnerContext::new(79, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let mut publisher = PanelPublisher::new(surface);
    let first = publisher.update(panel(), vec![]).unwrap().unwrap();
    publisher.acknowledge(&store.apply(owner, &first)).unwrap();
    let old = store.surface(owner, surface).unwrap().clone();
    let mut adapter = NativeResourceAdapter::default();
    let prior = adapter.prepare(&old).unwrap();
    let mut next = panel();
    next.list_snapshots.get_mut("files").unwrap().revision = 8;
    let Content::List { rows, .. } = &mut next.panes[0].content else {
        panic!()
    };
    rows.push(Row {
        id: "c".into(),
        ..Default::default()
    });
    let mut bad = publisher.update(next, vec![]).unwrap().unwrap();
    let SurfaceChange::Patch { operations, .. } = &mut bad.surfaces[0].change else {
        panic!()
    };
    operations.push(UiOp::Remove {
        node: "button:buttons/0".into(),
    });
    assert!(matches!(
        store.apply(owner, &bad),
        UiReceipt::Accepted { .. }
    ));
    assert!(
        adapter
            .prepare(store.surface(owner, surface).unwrap())
            .is_err()
    );
    let restored = adapter.prepare(&old).unwrap();
    assert_eq!(
        restored.list_snapshots["files"].revision, prior.list_snapshots["files"].revision,
        "a failed prepared candidate must not invalidate the accepted projection"
    );
}

#[test]
fn resynchronization_retires_the_last_confirmed_resources_after_a_lost_patch() {
    let owner = OwnerContext::new(80, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let mut publisher = PanelPublisher::new(surface);
    let first = publisher.update(panel(), vec![]).unwrap().unwrap();
    let old = first
        .resources
        .iter()
        .find_map(|change| match change {
            ResourceChange::Provide {
                resource,
                content: ResourceContent::Rows(_),
            } => Some(resource.clone()),
            _ => None,
        })
        .unwrap();
    publisher.acknowledge(&store.apply(owner, &first)).unwrap();
    let mut next = panel();
    let Content::List { rows, .. } = &mut next.panes[0].content else {
        panic!()
    };
    rows.push(Row {
        id: "new".into(),
        ..Default::default()
    });
    let mut lost = publisher.update(next, vec![]).unwrap().unwrap();
    let SurfaceChange::Patch { base_sequence, .. } = &mut lost.surfaces[0].change else {
        panic!()
    };
    *base_sequence = 999;
    let receipt = store.apply(owner, &lost);
    assert!(matches!(receipt, UiReceipt::NeedSnapshot { .. }));
    let reset = publisher.acknowledge(&receipt).unwrap().unwrap();
    let receipt = store.apply(owner, &reset);
    assert!(matches!(receipt, UiReceipt::Accepted { .. }), "{receipt:?}");
    publisher.acknowledge(&receipt).unwrap();
    assert!(
        store.resource(owner, &old).is_none(),
        "resync leaked the old confirmed rows"
    );
}

#[test]
fn visiting_many_native_pane_ids_evicts_old_hidden_resources() {
    let owner = OwnerContext::new(81, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let mut publisher = PanelPublisher::new(surface);
    let mut oldest = None;
    for index in 0..80 {
        let id = format!("page-{index}");
        let panel:Panel=serde_json::from_value(serde_json::json!({
            "id":"pages","layout":{"type":"pane","id":id},
            "panes":[{"id":id,"title":"Page","content":{"type":"list","rows":[{"id":"one","text":"One"}]}}]
        })).unwrap();
        let tx = publisher.update_current(panel).unwrap().unwrap();
        if index == 0 {
            oldest = tx.resources.iter().find_map(|change| match change {
                ResourceChange::Provide {
                    resource,
                    content: ResourceContent::Rows(_),
                } => Some(resource.clone()),
                _ => None,
            });
        }
        let receipt = store.apply(owner, &tx);
        assert!(matches!(receipt, UiReceipt::Accepted { .. }), "{receipt:?}");
        publisher.acknowledge(&receipt).unwrap();
        while publisher.maintain() {}
    }
    assert!(store.resource(owner, &oldest.unwrap()).is_none());
}

#[test]
fn rejection_of_an_older_inflight_view_does_not_swallow_a_newer_user_target() {
    let owner = OwnerContext::new(82, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let mut publisher = PanelPublisher::new(surface);
    let first = publisher.update_current(panel()).unwrap().unwrap();
    publisher.acknowledge(&store.apply(owner, &first)).unwrap();
    let mut earlier = panel();
    earlier.focus = Some("files".into());
    let inflight = publisher.update_current(earlier).unwrap().unwrap();
    let mut later = panel();
    later.focus = Some("buttons".into());
    assert!(publisher.update_current(later).unwrap().is_none());
    let next = publisher
        .acknowledge(&UiReceipt::Stale { id: inflight.id })
        .unwrap();
    assert!(
        next.is_some(),
        "an obsolete reply suppressed a newer user target"
    );
    let next = next.unwrap();
    assert!(
        !next.resources.iter().any(|change| matches!(
            change,
            ResourceChange::Provide {
                content: ResourceContent::Rows(_),
                ..
            }
        )),
        "a stale focus update must not resend the already accepted file/history rows"
    );
    let receipt = store.apply(owner, &next);
    assert!(matches!(receipt, UiReceipt::Accepted { .. }), "{receipt:?}");
}

#[test]
fn stale_focus_does_not_consume_the_sequence_resynchronization_attempt() {
    let owner = OwnerContext::new(83, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let mut publisher = PanelPublisher::new(surface);
    let first = publisher.update_current(panel()).unwrap().unwrap();
    publisher.acknowledge(&store.apply(owner, &first)).unwrap();
    let mut earlier = panel();
    earlier.focus = Some("files".into());
    let inflight = publisher.update_current(earlier).unwrap().unwrap();
    let mut later = panel();
    later.focus = Some("buttons".into());
    publisher.update_current(later).unwrap();
    let mut next = publisher
        .acknowledge(&UiReceipt::Stale { id: inflight.id })
        .unwrap()
        .unwrap();
    let SurfaceChange::Patch { base_sequence, .. } = &mut next.surfaces[0].change else {
        panic!()
    };
    *base_sequence = 999;
    let receipt = store.apply(owner, &next);
    assert!(matches!(receipt, UiReceipt::NeedSnapshot { .. }));
    let reset = publisher
        .acknowledge(&receipt)
        .unwrap()
        .expect("first explicit resync remains available");
    assert!(matches!(
        store.apply(owner, &reset),
        UiReceipt::Accepted { .. }
    ));
}

#[test]
fn pending_state_updates_coalesce_without_losing_resets_or_repeating_resources() {
    let owner = OwnerContext::new(77, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let mut publisher = PanelPublisher::new(surface);
    let first = publisher.update(panel(), vec![]).unwrap().unwrap();
    let checked = Property::Set(ListRowState {
        checkbox: Some(nanobug_ui_model::panel::CheckState::Checked),
        ..Default::default()
    });
    assert!(
        publisher
            .patch_row_states(
                "files",
                7,
                &BTreeMap::from([(0, checked.clone())]),
                &BTreeMap::new()
            )
            .unwrap()
            .is_none()
    );
    assert!(
        publisher
            .patch_row_states(
                "files",
                7,
                &BTreeMap::from([(0, Property::Reset), (1, checked)]),
                &BTreeMap::from([("button:buttons/0".into(), true)])
            )
            .unwrap()
            .is_none()
    );
    let receipt = store.apply(owner, &first);
    let patch = publisher.acknowledge(&receipt).unwrap().unwrap();
    assert!(patch.resources.is_empty());
    assert!(matches!(
        store.apply(owner, &patch),
        UiReceipt::Accepted { .. }
    ));
    let scene = store.surface(owner, surface).unwrap();
    let mut adapter = NativeResourceAdapter::default();
    let prepared = adapter.prepare(scene).unwrap();
    let Content::List { rows, .. } = &prepared.panes[0].content else {
        panic!()
    };
    assert_eq!(
        prepared.row("files", 0, &rows[0]).checkbox,
        Some(nanobug_ui_model::panel::CheckState::Unchecked)
    );
    assert_eq!(
        prepared.row("files", 1, &rows[1]).checkbox,
        Some(nanobug_ui_model::panel::CheckState::Checked)
    );
    assert!(matches!(&prepared.panes[1].content, Content::Buttons { items } if !items[0].disabled));
}

#[test]
fn expanded_history_resolves_boundaries_before_complete_validation() {
    let panel: Panel = serde_json::from_value(serde_json::json!({
        "id":"history", "layout":{"type":"expanded_row","row":"top","next":"bottom","child":{"type":"pane","id":"detail"}},
        "panes":[
            {"id":"top","title":"","content":{"type":"list","rows":[{"id":"one","text":"First"}]}},
            {"id":"bottom","title":"","content":{"type":"list","rows":[{"id":"two","text":"Second"}]}},
            {"id":"detail","title":"File","content":{"type":"label","text":"Detail"}}
        ]
    })).unwrap();
    panel.validate().unwrap();
    let owner = OwnerContext::new(78, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let transaction = PanelPublisher::new(surface)
        .update(panel, vec![])
        .unwrap()
        .unwrap();
    let mut adapter = NativeResourceAdapter::default();
    let result = store.apply_checked(owner, &transaction, &[], |scenes| {
        let prepared = adapter.prepare(&scenes[&surface])?;
        prepared.validate_prepared()
    });
    assert!(matches!(result, UiReceipt::Accepted { .. }), "{result:?}");
}
