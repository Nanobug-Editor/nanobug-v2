//! Delivery regressions pin atomic presentation and the lifetime of released resources.
use nanobug_ui_model::*;
use std::sync::{Arc, Mutex};

#[test]
fn partial_overlap_waits_for_the_whole_external_frame_to_finish() {
    let owner = OwnerContext::new(99, 1);
    let mut ui = UiRuntime::default();
    let a = ui.open(owner, 1).unwrap();
    let b = ui.open(owner, 2).unwrap();
    let root = || NodeSpec::new("root", NodeKind::Label);
    let mut both = UiTransaction::snapshot(1, a, 1, root());
    both.surfaces
        .extend(UiTransaction::snapshot(1, b, 1, root()).surfaces);
    ui.submit(owner, both).unwrap();
    let partial = || UiTransaction::snapshot(2, a, 2, root());
    assert_eq!(
        ui.submit(owner, partial()),
        Err(SubmitError::Busy),
        "queued atomic batch"
    );
    ui.accept_pending();
    assert_eq!(
        ui.submit(owner, partial()),
        Err(SubmitError::Busy),
        "accepted atomic batch"
    );
    let runtime = Arc::new(Mutex::new(ui));
    let frame = PublishedFrame::capture(&runtime).unwrap();
    assert_eq!(
        runtime.lock().unwrap().submit(owner, partial()),
        Err(SubmitError::Busy),
        "external paint lease"
    );
    frame.finish();
    let mut ui = runtime.lock().unwrap();
    let next = ui.submit(owner, partial()).unwrap();
    ui.accept_pending();
    assert!(matches!(ui.receipt(next), Some(UiReceipt::Accepted { .. })));
    let scene = ui.begin_frame().unwrap();
    assert_eq!(scene.surface(owner, a).unwrap().sequence, 2);
    assert_eq!(scene.surface(owner, b).unwrap().sequence, 1);
}

#[test]
fn released_resources_are_charged_until_old_scenes_retire() {
    let owner = OwnerContext::new(100, 1);
    let mut ui = SceneStore::default();
    let surface = ui.open(owner, 1).unwrap();
    let reference = |version| ResourceRef {
        id: "large".into(),
        version,
        kind: ResourceKind::Text,
    };
    let transaction = |version| {
        let resource = reference(version);
        let mut tx = UiTransaction::snapshot(
            version,
            surface,
            version,
            NodeSpec::new("editor", NodeKind::Editor)
                .with_resource(ResourceSlot::Content, resource.clone()),
        );
        tx.resources.push(ResourceChange::Provide {
            resource,
            content: ResourceContent::Text("x".repeat(15 * 1024 * 1024)),
        });
        if version > 1 {
            tx.resources.push(ResourceChange::Release {
                resource: reference(version - 1),
            });
        }
        tx
    };
    let mut held = Vec::new();
    for version in 1..=4 {
        assert!(matches!(
            ui.apply(owner, &transaction(version)),
            UiReceipt::Accepted { .. }
        ));
        held.push(ui.surface(owner, surface).unwrap().clone());
    }
    let fifth = transaction(5);
    assert!(
        matches!(ui.apply(owner, &fifth), UiReceipt::Rejected { .. }),
        "registry Release must not refund live scene memory"
    );
    assert_eq!(ui.surface(owner, surface).unwrap().sequence, 4);
    drop(held);
    assert!(
        matches!(ui.apply(owner, &fifth), UiReceipt::Accepted { .. }),
        "retired frames return their resource budget"
    );
}

#[test]
fn blocked_partial_batch_does_not_block_independent_owner_and_drop_releases_it() {
    let owner = OwnerContext::new(101, 1);
    let other = OwnerContext::new(102, 1);
    let mut ui = UiRuntime::default();
    let a = ui.open(owner, 1).unwrap();
    let b = ui.open(owner, 2).unwrap();
    let c = ui.open(other, 1).unwrap();
    let root = || NodeSpec::new("root", NodeKind::Label);
    let mut both = UiTransaction::snapshot(1, a, 1, root());
    both.surfaces
        .extend(UiTransaction::snapshot(1, b, 1, root()).surfaces);
    let first = ui.submit(owner, both).unwrap();
    ui.accept_pending();
    let runtime = Arc::new(Mutex::new(ui));
    let frame = PublishedFrame::capture(&runtime).unwrap();
    {
        let mut ui = runtime.lock().unwrap();
        assert_eq!(
            ui.submit(owner, UiTransaction::snapshot(2, a, 2, root())),
            Err(SubmitError::Busy)
        );
        assert!(!ui.can_retry(owner, 2));
        assert!(
            ui.submit(other, UiTransaction::snapshot(2, c, 1, root()))
                .is_ok()
        );
        ui.accept_pending();
    }
    drop(frame);
    let mut ui = runtime.lock().unwrap();
    assert!(ui.can_retry(owner, 2));
    assert_eq!(ui.presentation(first), Some(&Presentation::Superseded));
    ui.close_owner(owner);
    assert_eq!(
        ui.submit(owner, UiTransaction::snapshot(2, a, 2, root())),
        Err(SubmitError::Closed)
    );
}
