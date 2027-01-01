use super::*;

#[test]
fn host_list_frame_pins_data_when_a_new_publication_arrives_before_paint() {
    use std::sync::Arc;
    let mut view = HostView::default();
    let root = |text: &str| {
        NodeSpec::new("list", NodeKind::List).with_props(NodeProps {
            text: text.into(),
            ..Default::default()
        })
    };
    view.publish(root("old"), Arc::new("old"), vec![]).unwrap();
    let first = view.begin_frame().unwrap();
    view.publish(root("new"), Arc::new("new"), vec![]).unwrap();
    let held = view.begin_frame().unwrap();
    first.finish();
    assert_eq!(view.displayed().unwrap().as_ref(), &"old");
    held.finish();
    assert_eq!(view.displayed().unwrap().as_ref(), &"new");
    first.finish();
    assert_eq!(view.displayed().unwrap().as_ref(), &"new");
    assert!(view.begin_frame().is_none());
}
use nanobug_ui_model::{NodeKind, NodeProps, NodeSpec, OwnerContext, UiReceipt, UiTransaction};

/// Input during painting must request the following frame without changing the guest baseline.
#[test]
fn local_navigation_is_coalesced_and_survives_an_older_frame() {
    let owner = OwnerContext::new(7, 1);
    let mut ui = UiRuntime::default();
    let handle = ui.open(owner, 1).unwrap();
    ui.submit(
        owner,
        UiTransaction::snapshot(1, handle, 1, NodeSpec::new("root", NodeKind::Layout)),
    )
    .unwrap();
    ui.accept_pending();
    let original = ui.begin_frame().unwrap();
    ui.finish_frame(original.epoch);
    for _ in 0..10_000 {
        ui.invalidate_local(owner, handle).unwrap();
    }
    let local = ui
        .begin_frame()
        .expect("local focus must produce a new presentation");
    assert_eq!(local.surface(owner, handle).unwrap().sequence, 1);
    assert!(local.epoch > original.epoch);
    ui.invalidate_local(owner, handle).unwrap();
    ui.finish_frame(local.epoch);
    assert!(ui.needs_frame());
    let final_frame = ui.begin_frame().unwrap();
    ui.finish_frame(final_frame.epoch);
    assert!(!ui.needs_frame());
    ui.close_owner(owner);
    assert_eq!(ui.invalidate_local(owner, handle), Err(SubmitError::Closed));
}

/// A publication arriving during a frame must survive that frame's completion.
#[test]
fn frame_completion_never_clears_a_newer_publication() {
    let owner = OwnerContext::new(1, 1);
    let mut ui = UiRuntime::default();
    let handle = ui.open(owner, 1).unwrap();
    let root = |text: &str| {
        NodeSpec::new("label", NodeKind::Label).with_props(NodeProps {
            text: text.into(),
            ..Default::default()
        })
    };
    let first = ui
        .submit(owner, UiTransaction::snapshot(1, handle, 1, root("first")))
        .unwrap();
    assert!(ui.receipt(first).is_none());
    ui.accept_pending();
    assert!(matches!(
        ui.receipt(first),
        Some(UiReceipt::Accepted { .. })
    ));
    assert!(ui.presentation(first).is_none());
    let frame = ui.begin_frame().unwrap();
    assert_eq!(
        frame.surface(owner, handle).unwrap().root.props.text,
        "first"
    );
    let second = ui
        .submit(owner, UiTransaction::snapshot(2, handle, 2, root("second")))
        .unwrap();
    ui.accept_pending();
    ui.finish_frame(frame.epoch);
    assert!(matches!(
        ui.presentation(first),
        Some(Presentation::Presented { .. })
    ));
    assert!(ui.needs_frame());
    let next = ui.begin_frame().unwrap();
    assert_eq!(
        next.surface(owner, handle).unwrap().root.props.text,
        "second"
    );
    // Painting and hit testing continue to share the earlier immutable snapshot until replaced.
    assert_eq!(
        frame.surface(owner, handle).unwrap().root.props.text,
        "first"
    );
    ui.finish_frame(next.epoch);
    assert!(matches!(
        ui.presentation(second),
        Some(Presentation::Presented { .. })
    ));
    assert!(!ui.needs_frame());
}

/// Rendering the latest declaration must never acknowledge an intermediate, unpainted scene.
#[test]
fn a_frame_coalesces_whole_transactions_and_only_acknowledges_its_actual_scenes() {
    let owner = OwnerContext::new(2, 1);
    let mut ui = UiRuntime::default();
    let a = ui.open(owner, 1).unwrap();
    let b = ui.open(owner, 2).unwrap();
    let node = || NodeSpec::new("root", NodeKind::Layout);
    let first = ui
        .submit(owner, UiTransaction::snapshot(1, a, 1, node()))
        .unwrap();
    let mut both = UiTransaction::snapshot(2, a, 2, node());
    both.surfaces
        .extend(UiTransaction::snapshot(2, b, 1, node()).surfaces);
    let intermediate = ui.submit(owner, both).unwrap();
    assert_eq!(
        ui.submit(owner, UiTransaction::snapshot(3, a, 3, node())),
        Err(SubmitError::Busy)
    );
    ui.accept_pending();
    let frame = ui.begin_frame().unwrap();
    assert_eq!(frame.surface(owner, a).unwrap().sequence, 2);
    assert_eq!(frame.surface(owner, b).unwrap().sequence, 1);
    assert_eq!(ui.presentation(first), Some(&Presentation::Superseded));
    assert!(ui.presentation(intermediate).is_none());
    assert!(!ui.can_retry(owner, 3));
    ui.finish_frame(frame.epoch);
    assert!(ui.can_retry(owner, 3));
    assert_eq!(
        ui.presentation(intermediate),
        Some(&Presentation::Presented { epoch: frame.epoch })
    );
    let latest = ui
        .submit(owner, UiTransaction::snapshot(3, a, 3, node()))
        .unwrap();
    ui.accept_pending();
    let next = ui.begin_frame().unwrap();
    assert_eq!(next.surface(owner, a).unwrap().sequence, 3);
    assert_eq!(next.surface(owner, b).unwrap().sequence, 1);
    ui.finish_frame(next.epoch);
    assert_eq!(
        ui.presentation(latest),
        Some(&Presentation::Presented { epoch: next.epoch })
    );
    assert!(!ui.needs_frame());
}
