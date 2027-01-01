use nanobug_ui_model::{panel::*, *};

fn panel(count: usize) -> Panel {
    serde_json::from_value(serde_json::json!({
        "id":"resources", "layout":{"type":"split","axis":"horizontal","children":[
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"history"}},
            {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"file"}}]},
        "panes":[
            {"id":"history","title":"History","content":{"type":"list","header":[{"text":"Commit","weight":1}],"rows":
                (0..count).map(|index| serde_json::json!({"id":format!("c{index}"),"columns":[{"text":format!("Commit {index}"),"weight":1}]})).collect::<Vec<_>>() }},
            {"id":"file","title":"File","content":{"type":"text","document":{"id":"large","revision":1,"read_only":true,
                "text":"// 中文 and unicode 🦀 line\n".repeat(50_000)}}}
        ],"list_snapshots":{"history":{"revision":1,"retain_rows":false}}
    })).unwrap()
}

#[test]
fn pagination_sends_only_new_rows_and_reuses_fifty_thousand_line_document() {
    let owner = OwnerContext::new(90, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let mut publisher = PanelPublisher::new(surface);
    let first = publisher.update(panel(1000), vec![]).unwrap().unwrap();
    let receipt = store.apply(owner, &first);
    assert!(matches!(receipt, UiReceipt::Accepted { .. }), "{receipt:?}");
    publisher.acknowledge(&receipt).unwrap();
    let mut next = panel(1500);
    next.list_snapshots.get_mut("history").unwrap().revision = 2;
    next.list_snapshots.get_mut("history").unwrap().append_from = Some(1);
    let Content::List { rows, .. } = &mut next.panes[0].content else {
        panic!()
    };
    rows.drain(..1000);
    let Content::Text { document } = &mut next.panes[1].content else {
        panic!()
    };
    document.text.clear();
    document.retain_content = true;
    let transaction = publisher.update(next, vec![]).unwrap().unwrap();
    let bytes = serde_json::to_vec(&transaction).unwrap().len();
    eprintln!("500 appended rows with 50k-line retained document: {bytes} wire bytes");
    assert!(
        bytes < 200_000,
        "page repeated old rows or body: {bytes} bytes"
    );
    let mut adapter = NativeResourceAdapter::default();
    let receipt = store.apply_checked(owner,&transaction,&[],|scenes| {
        let panel = adapter.prepare(&scenes[&surface])?;
        assert!(matches!(&panel.panes[0].content,Content::List { rows,.. } if rows.len()==1500 && rows[1499].id=="c1499"));
        assert!(matches!(&panel.panes[1].content,Content::Text { document } if document.text.lines().count()==50_000));
        Ok(())
    });
    assert!(matches!(receipt, UiReceipt::Accepted { .. }), "{receipt:?}");
}

#[test]
fn replacing_large_history_reclaims_obsolete_rows_in_finite_small_steps() {
    use std::sync::Arc;
    let owner = OwnerContext::new(95, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let mut publisher = PanelPublisher::new(surface);
    let first = publisher.update(panel(16_534), vec![]).unwrap().unwrap();
    let old_rows = first
        .resources
        .iter()
        .find_map(|change| match change {
            ResourceChange::Provide {
                content: ResourceContent::Rows(rows),
                ..
            } => Some(Arc::downgrade(rows.single_page().unwrap())),
            _ => None,
        })
        .unwrap();
    // Host and guest have separate allocations across the real wire.
    let wire: UiTransaction = serde_json::from_slice(&serde_json::to_vec(&first).unwrap()).unwrap();
    let receipt = store.apply(owner, &wire);
    publisher.acknowledge(&receipt).unwrap();
    drop(first);
    let mut next = panel(100);
    next.list_snapshots.get_mut("history").unwrap().revision = 2;
    let Content::List { rows, .. } = &mut next.panes[0].content else {
        panic!()
    };
    for row in rows.iter_mut() {
        row.id.insert_str(0, "other:");
    }
    let changed = publisher.update(next, vec![]).unwrap().unwrap();
    assert!(publisher.maintenance_pending());
    let receipt = store.apply(owner, &changed);
    assert!(matches!(receipt, UiReceipt::Accepted { .. }), "{receipt:?}");
    publisher.acknowledge(&receipt).unwrap();
    assert!(
        old_rows.upgrade().is_some(),
        "receipt must not destroy the old history"
    );
    let mut turns = 0;
    while publisher.maintenance_pending() {
        publisher.maintain();
        turns += 1;
        assert!(turns < 132);
    }
    assert_eq!(turns, 130);
    assert!(old_rows.upgrade().is_none());
    assert!(!publisher.maintain());
}

#[test]
fn one_hundred_thousand_history_rows_page_without_repeating_documents() {
    use std::time::Instant;
    let owner = OwnerContext::new(91, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let mut publisher = PanelPublisher::new(surface);
    let mut adapter = NativeResourceAdapter::default();
    let mut guest = Vec::new();
    let mut host = Vec::new();
    let mut maximum_bytes = 0;
    let mut text_allocation = None;
    for page in 0..100 {
        let mut next = panel(1000);
        let Content::List { rows, .. } = &mut next.panes[0].content else {
            panic!()
        };
        for (index, row) in rows.iter_mut().enumerate() {
            row.id = format!("c{}", page * 1000 + index);
            row.columns[0].text = format!("Commit {}", page * 1000 + index);
        }
        let metadata = next.list_snapshots.get_mut("history").unwrap();
        metadata.revision = page as u64 + 1;
        if page > 0 {
            metadata.append_from = Some(page as u64);
            next.panes[1].content = Content::Text {
                document: TextDocument {
                    id: "large".into(),
                    revision: 1,
                    read_only: true,
                    retain_content: true,
                    ..Default::default()
                }
                .into(),
            };
        }
        let start = Instant::now();
        let transaction = publisher.update(next, vec![]).unwrap().unwrap();
        guest.push(start.elapsed().as_secs_f64() * 1000.);
        let bytes = serde_json::to_vec(&transaction).unwrap().len();
        if page > 0 {
            maximum_bytes = maximum_bytes.max(bytes);
            assert!(
                bytes < 300_000,
                "page {page}: repeated prefix/body ({bytes})"
            );
            assert!(!transaction.resources.iter().any(|change| matches!(
                change,
                ResourceChange::Provide {
                    content: ResourceContent::Document(_),
                    ..
                }
            )));
        }
        let start = Instant::now();
        let receipt = store.apply_checked(owner, &transaction, &[], |scenes| {
            let prepared = adapter.prepare(&scenes[&surface])?;
            let Content::List { rows, .. } = &prepared.panes[0].content else {
                panic!()
            };
            assert_eq!(rows.len(), (page + 1) * 1000);
            assert_eq!(
                rows.last().unwrap().id,
                format!("c{}", (page + 1) * 1000 - 1)
            );
            let Content::Text { document } = &prepared.panes[1].content else {
                panic!()
            };
            if let Some(pointer) = text_allocation {
                assert_eq!(document.text.as_ptr(), pointer);
            } else {
                text_allocation = Some(document.text.as_ptr());
            }
            Ok(())
        });
        host.push(start.elapsed().as_secs_f64() * 1000.);
        assert!(
            matches!(receipt, UiReceipt::Accepted { .. }),
            "page {page}: {receipt:?}"
        );
        publisher.acknowledge(&receipt).unwrap();
    }
    guest.sort_by(f64::total_cmp);
    host.sort_by(f64::total_cmp);
    eprintln!(
        "100k rows/100 pages/50k-line body: guest p95/p99={:.2}/{:.2} ms; background host={:.2}/{:.2} ms; page max={maximum_bytes} bytes (not UI/pixel latency)",
        guest[94], guest[98], host[94], host[98]
    );
}

#[test]
fn row_splices_are_atomic_and_keep_selection_states_by_identity() {
    use std::collections::BTreeMap;
    let owner = OwnerContext::new(92, 1);
    let mut store = SceneStore::default();
    let surface = store.open(owner, 1).unwrap();
    let base = ResourceRef {
        id: "rows".into(),
        version: 1,
        kind: ResourceKind::Rows,
    };
    let next = ResourceRef {
        version: 2,
        ..base.clone()
    };
    let row = |id: &str| Row {
        id: id.into(),
        checkbox: Some(panel::CheckState::Unchecked),
        ..Default::default()
    };
    let mut root =
        NodeSpec::new("files", NodeKind::Tree).with_resource(ResourceSlot::Content, base.clone());
    root.row_states = RowStates::from_map(BTreeMap::from([(
        1,
        ListRowState {
            checkbox: Some(panel::CheckState::Checked),
            ..Default::default()
        },
    )]));
    let mut first = UiTransaction::snapshot(1, surface, 1, root);
    first.resources.push(ResourceChange::Provide {
        resource: base.clone(),
        content: ResourceContent::Rows(vec![row("a"), row("b")].into()),
    });
    assert!(matches!(
        store.apply(owner, &first),
        UiReceipt::Accepted { .. }
    ));
    let transaction = |id, base: ResourceRef, edits| UiTransaction {
        id,
        resources: vec![],
        surfaces: vec![SurfaceUpdate {
            surface,
            sequence: 2,
            guards: vec![],
            change: SurfaceChange::Patch {
                base_sequence: 1,
                operations: vec![UiOp::PatchRows {
                    node: "files".into(),
                    base,
                    resource: next.clone(),
                    edits,
                }],
            },
        }],
    };
    for invalid in [
        transaction(
            2,
            ResourceRef {
                version: 99,
                ..base.clone()
            },
            vec![],
        ),
        transaction(
            3,
            base.clone(),
            vec![RowEdit {
                at: 3,
                delete: 1,
                rows: vec![],
            }],
        ),
        transaction(
            4,
            base.clone(),
            vec![RowEdit {
                at: 0,
                delete: 0,
                rows: vec![row("b")],
            }],
        ),
        transaction(
            5,
            base.clone(),
            vec![
                RowEdit {
                    at: 0,
                    delete: 1,
                    rows: vec![],
                },
                RowEdit {
                    at: 9,
                    delete: 0,
                    rows: vec![row("c")],
                },
            ],
        ),
    ] {
        assert!(matches!(
            store.apply(owner, &invalid),
            UiReceipt::Rejected { .. }
        ));
        assert_eq!(store.surface(owner, surface).unwrap().sequence, 1);
        assert!(store.resource(owner, &next).is_none());
        assert!(
            store
                .surface(owner, surface)
                .unwrap()
                .root
                .row_states
                .get(1)
                .is_some()
        );
    }
    let valid = transaction(
        6,
        base,
        vec![RowEdit {
            at: 0,
            delete: 1,
            rows: vec![],
        }],
    );
    assert!(matches!(
        store.apply(owner, &valid),
        UiReceipt::Accepted { .. }
    ));
    assert!(
        store
            .surface(owner, surface)
            .unwrap()
            .root
            .row_states
            .get(0)
            .is_some()
    );
    assert!(
        store
            .surface(owner, surface)
            .unwrap()
            .root
            .row_states
            .get(1)
            .is_none()
    );
}
