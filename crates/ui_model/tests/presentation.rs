//! Cross-thread frame leases pin exact resources and acknowledge only frames really drawn.
use nanobug_ui_model::*;
use std::sync::{Arc, Mutex};

#[test]
fn native_paint_completion_does_not_wait_for_supervisor_preparation() {
    let runtime = Arc::new(Mutex::new(UiRuntime::default()));
    let owner = OwnerContext::new(2, 1);
    let handle = runtime.lock().unwrap().open(owner, 1).unwrap();
    {
        let mut runtime = runtime.lock().unwrap();
        runtime
            .submit(
                owner,
                UiTransaction::snapshot(1, handle, 1, NodeSpec::new("label", NodeKind::Label)),
            )
            .unwrap();
        runtime.accept_pending();
    }
    let frame = PublishedFrame::capture(&runtime).unwrap();
    let preparing = runtime.lock().unwrap();
    let (done, answer) = std::sync::mpsc::channel();
    let paint = std::thread::spawn(move || {
        frame.finish();
        done.send(frame.is_presented()).unwrap();
    });
    let immediate = answer.recv_timeout(std::time::Duration::from_millis(200));
    drop(preparing);
    paint.join().unwrap();
    assert_eq!(immediate.unwrap(), true);
}

#[test]
fn dropping_unpainted_frames_is_superseded_and_late_paint_keeps_newer_work() {
    let runtime = Arc::new(Mutex::new(UiRuntime::default()));
    let owner = OwnerContext::new(1, 3);
    let handle = runtime.lock().unwrap().open(owner, 1).unwrap();
    let submit = |id| {
        let mut runtime = runtime.lock().unwrap();
        let ticket = runtime
            .submit(
                owner,
                UiTransaction::snapshot(id, handle, id, NodeSpec::new("stable", NodeKind::Label)),
            )
            .unwrap();
        runtime.accept_pending();
        ticket
    };
    let first = submit(1);
    let old = PublishedFrame::capture(&runtime).unwrap();
    let second = submit(2);
    let new = PublishedFrame::capture(&runtime).unwrap();
    assert!(runtime.lock().unwrap().presentation(first).is_none());
    drop(old);
    assert_eq!(
        runtime.lock().unwrap().presentation(first),
        Some(&Presentation::Superseded)
    );
    assert!(runtime.lock().unwrap().presentation(second).is_none());
    let third = submit(3);
    new.finish();
    assert!(matches!(
        runtime.lock().unwrap().presentation(second),
        Some(Presentation::Presented { .. })
    ));
    assert!(runtime.lock().unwrap().needs_frame());
    let last = PublishedFrame::capture(&runtime).unwrap();
    runtime.lock().unwrap().close_owner(owner);
    last.finish();
    assert!(
        runtime.lock().unwrap().presentation(third).is_none(),
        "retired owners cannot reappear on late paint"
    );
}

#[test]
fn adapter_failure_rolls_back_every_surface_and_never_yields_a_frame() {
    let owner = OwnerContext::new(1, 1);
    let mut runtime = UiRuntime::default();
    let a = runtime.open(owner, 1).unwrap();
    let b = runtime.open(owner, 2).unwrap();
    let mut tx = UiTransaction::snapshot(1, a, 1, NodeSpec::new("ok", NodeKind::Label));
    tx.surfaces.push(SurfaceUpdate {
        surface: b,
        sequence: 1,
        guards: Vec::new(),
        change: SurfaceChange::Snapshot {
            root: NodeSpec::new("unsupported", NodeKind::Image),
        },
    });
    let ticket = runtime.submit(owner, tx).unwrap();
    runtime.accept_pending_checked(|scenes| {
        assert_eq!(scenes.len(), 2);
        Err("cannot prepare image resource".into())
    });
    assert!(matches!(
        runtime.receipt(ticket),
        Some(UiReceipt::Rejected { .. })
    ));
    assert!(runtime.store_mut().surface(owner, a).is_none());
    assert!(runtime.store_mut().surface(owner, b).is_none());
    assert!(runtime.begin_frame().is_none());
}
