//! Supervisor boundary checks exercise the same admission and preparation paths as worker output.
use super::*;

mod checkbox;
mod stale;

fn fixture() -> (tempfile::TempDir, Engine, Key, SurfaceHandle) {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = Engine::new(InstallStore::new(dir.path().join("plugins")), false);
    let key = Key {
        namespace: "ui-boundary".into(),
        instance: nanobug_plugin_sdk::Instance {
            project: 1,
            module: "main".into(),
        },
    };
    let owner = OwnerContext::new(1, 1);
    let mut runtime = UiRuntime::default();
    let handle = runtime.open(owner, 1).unwrap();
    engine.ui_publications.insert(
        key.clone(),
        Channel {
            generation: 1,
            owner,
            runtime: Arc::new(Mutex::new(runtime)),
            grant: Grant {
                contract: CONTRACT.into(),
                session: 1,
                surfaces: vec![handle],
                guards: vec![],
            },
            controls: ControlQueue::default(),
            observers: vec![],
            requests: BTreeMap::new(),
            staged: None,
            native_resources: BTreeMap::new(),
            canvas: None,
            canvas_pending: None,
            canvas_retained: vec![],
            checks: Default::default(),
        },
    );
    (dir, engine, key, handle)
}

#[test]
fn invalid_canvas_flood_respects_feedback_capacity_and_retains_one_busy_retry() {
    let (_dir, mut engine, key, handle) = fixture();
    for id in 1..=100 {
        let mut transaction =
            UiTransaction::snapshot(id, handle, id, NodeSpec::new("canvas", NodeKind::Canvas));
        for index in 0..2 {
            transaction.resources.push(ResourceChange::Provide {
                resource: ResourceRef {
                    id: format!("canvas-{index}"),
                    version: id,
                    kind: ResourceKind::Canvas,
                },
                content: ResourceContent::Canvas(Arc::new("{}".into())),
            });
        }
        engine.publish_ui(
            &key,
            1,
            Publication {
                transaction,
                observe_presented: false,
            },
            false,
        );
    }
    let channel = engine.ui_publications.get_mut(&key).unwrap();
    for id in 1..=64 {
        let notice = channel.controls.next(false).unwrap();
        assert!(
            matches!(&notice, Notice::Receipt { receipt: UiReceipt::Rejected { id: actual, .. } } if *actual == id)
        );
        channel.controls.sent(&notice);
    }
    // Non-conforming floods cannot allocate an unlimited Ready/retry identity set either.
    for id in 65..81 {
        let notice = channel.controls.next(false).unwrap();
        assert!(
            matches!(&notice, Notice::Receipt { receipt: UiReceipt::Busy { id: actual } } if *actual == id)
        );
        channel.controls.sent(&notice);
    }
    assert!(channel.controls.next(false).is_none());
    assert!(engine.view.surfaces.is_empty());
}

#[test]
fn only_user_publications_can_open_files_including_cached_native_resources() {
    for user_action in [false, true] {
        let (_dir, mut engine, key, handle) = fixture();
        let panel: panel::Panel = serde_json::from_value(serde_json::json!({
            "id":"navigation", "layout":{"type":"pane","id":"label"},
            "panes":[{"id":"label","title":"Value","content":{"type":"label","text":"ready"}}],
            "open_file":{"id":1,"path":"src/main.rs"}
        }))
        .unwrap();
        let mut publisher = panel::PanelPublisher::new(handle);
        let transaction = publisher.update_current(panel).unwrap().unwrap();
        let SurfaceChange::Snapshot { root } = &transaction.surfaces[0].change else {
            panic!()
        };
        let node = root.id.clone();
        engine.publish_ui(
            &key,
            1,
            Publication {
                transaction,
                observe_presented: false,
            },
            user_action,
        );
        assert_eq!(
            engine.view.surfaces[&key]
                .frame
                .panel
                .as_ref()
                .unwrap()
                .open_file
                .is_some(),
            user_action
        );
        let tx = UiTransaction {
            id: 2,
            surfaces: vec![SurfaceUpdate {
                surface: handle,
                sequence: 2,
                guards: vec![],
                change: SurfaceChange::Patch {
                    base_sequence: 1,
                    operations: vec![UiOp::SetProps {
                        node,
                        patch: NodePropsPatch {
                            selected: Some(Property::Set(true)),
                            ..Default::default()
                        },
                    }],
                },
            }],
            resources: vec![],
        };
        engine.publish_ui(
            &key,
            1,
            Publication {
                transaction: tx,
                observe_presented: false,
            },
            false,
        );
        assert_eq!(engine.view.surfaces[&key].revision, 2);
        assert!(
            engine.view.surfaces[&key]
                .frame
                .panel
                .as_ref()
                .unwrap()
                .open_file
                .is_none(),
            "receipt-triggered patches must not replay navigation from the cached template"
        );
    }
}

#[test]
fn disposed_native_adapter_releases_its_compiled_document_resource() {
    let (_dir, mut engine, key, handle) = fixture();
    let panel: panel::Panel = serde_json::from_value(serde_json::json!({
        "id":"large", "layout":{"type":"pane","id":"document"},
        "panes":[{"id":"document","title":"Source","content":{"type":"text","document":{"id":"source","text":"x".repeat(500_000)}}}]
    })).unwrap();
    let mut publisher = panel::PanelPublisher::new(handle);
    let tx = publisher.update_current(panel).unwrap().unwrap();
    let references: Vec<_> = tx
        .resources
        .iter()
        .filter_map(|change| match change {
            ResourceChange::Provide { resource, .. } => Some(resource.clone()),
            _ => None,
        })
        .collect();
    let document = references
        .iter()
        .find(|r| r.kind == ResourceKind::Document)
        .unwrap();
    engine.publish_ui(
        &key,
        1,
        Publication {
            transaction: tx,
            observe_presented: false,
        },
        false,
    );
    let channel = &engine.ui_publications[&key];
    let weak = Arc::downgrade(
        channel
            .runtime
            .lock()
            .unwrap()
            .store_mut()
            .surface(channel.owner, handle)
            .unwrap()
            .resource(document)
            .unwrap(),
    );
    assert_eq!(channel.native_resources.len(), 1);
    let tx = UiTransaction {
        id: 2,
        surfaces: vec![SurfaceUpdate {
            surface: handle,
            sequence: 2,
            guards: vec![],
            change: SurfaceChange::Dispose,
        }],
        resources: references
            .into_iter()
            .map(|resource| ResourceChange::Release { resource })
            .collect(),
    };
    engine.publish_ui(
        &key,
        1,
        Publication {
            transaction: tx,
            observe_presented: false,
        },
        false,
    );
    assert!(engine.ui_publications[&key].native_resources.is_empty());
    assert!(
        weak.upgrade().is_none(),
        "disposed native template must not keep released document allocations alive"
    );
}
