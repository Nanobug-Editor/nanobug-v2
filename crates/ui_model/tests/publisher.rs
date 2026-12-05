//! Caller-visible acknowledgement and atomic batch behavior, independent of the transport.
use nanobug_ui_model::*;

#[test]
fn publisher_uses_only_confirmed_baselines_and_preserves_pending_on_busy() {
    let mut runtime = UiRuntime::default();
    let owner = OwnerContext::new(7, 2);
    let a = runtime.open(owner, 1).unwrap();
    let b = runtime.open(owner, 2).unwrap();
    let mut publisher = UiPublisher::new([a, b]);
    let transaction = publisher
        .batch(|batch| {
            batch.snapshot(a, NodeSpec::new("a", NodeKind::Label))?;
            batch.snapshot(b, NodeSpec::new("b", NodeKind::Label))
        })
        .unwrap();
    assert_eq!(publisher.sequence(a), Some(0));
    assert!(publisher.batch(|batch| batch.patch(a, Vec::new())).is_err());
    publisher
        .acknowledge(&UiReceipt::Busy { id: transaction.id })
        .unwrap();
    assert_eq!(publisher.retry(transaction.id).unwrap(), &transaction);
    let ticket = runtime.submit(owner, transaction.clone()).unwrap();
    runtime.accept_pending();
    publisher
        .acknowledge(runtime.receipt(ticket).unwrap())
        .unwrap();
    assert_eq!(publisher.sequence(a), Some(1));
    assert_eq!(publisher.sequence(b), Some(1));
    assert!(runtime.presentation(ticket).is_none());
    let patch = publisher
        .batch(|batch| {
            batch.patch(
                a,
                vec![UiOp::SetProps {
                    node: "a".into(),
                    patch: NodePropsPatch {
                        text: Some(Property::Set("new".into())),
                        ..Default::default()
                    },
                }],
            )
        })
        .unwrap();
    assert!(matches!(
        patch.surfaces[0].change,
        SurfaceChange::Patch {
            base_sequence: 1,
            ..
        }
    ));
    let frame = runtime.begin_frame().unwrap();
    runtime.finish_frame(frame.epoch);
    assert!(matches!(
        runtime.presentation(ticket),
        Some(Presentation::Presented { .. })
    ));
}

#[test]
fn a_rejected_batch_changes_no_baseline_and_requires_snapshot_when_requested() {
    let a = SurfaceHandle { id: 1, opening: 5 };
    let mut publisher = UiPublisher::new([a]);
    assert!(
        publisher
            .batch(|batch| {
                batch.snapshot(a, NodeSpec::new("ok", NodeKind::Label))?;
                batch.snapshot(
                    SurfaceHandle { id: 2, opening: 5 },
                    NodeSpec::new("wrong", NodeKind::Label),
                )
            })
            .is_err()
    );
    let first = publisher
        .batch(|batch| batch.snapshot(a, NodeSpec::new("ok", NodeKind::Label)))
        .unwrap();
    assert_eq!(first.id, 1);
    publisher
        .acknowledge(&UiReceipt::NeedSnapshot {
            id: 1,
            surface: a,
            accepted: 4,
        })
        .unwrap();
    assert!(publisher.batch(|batch| batch.patch(a, Vec::new())).is_err());
    let reset = publisher
        .batch(|batch| batch.snapshot(a, NodeSpec::new("ok", NodeKind::Label)))
        .unwrap();
    assert_eq!(reset.surfaces[0].sequence, 5);
    assert!(
        publisher
            .acknowledge(&UiReceipt::Accepted {
                id: reset.id,
                surfaces: vec![(a, 99)]
            })
            .is_err()
    );
    assert_eq!(publisher.sequence(a), Some(4));
}
