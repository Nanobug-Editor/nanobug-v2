use nanobug_plugin_sdk::{Input, Output};
use serde_json::json;

#[test]
fn explicit_scope_filter_and_bounded_busy_consumer_require_repair() {
    use nanobug_plugin_sdk::files::{self, Batch, Change, Kind, Watch};
    let watch: Watch = serde_json::from_value(
        json!({"path":"target","recursive":true,"kinds":["changed"],"exclude":["target/private"]}),
    )
    .unwrap();
    assert!(watch.matches(&Change {
        path: "target/sub/generated.rs".into(),
        kind: Kind::Changed
    }));
    assert!(!watch.matches(&Change {
        path: "target/sub/generated.rs".into(),
        kind: Kind::Removed
    }));
    assert!(!watch.matches(&Change {
        path: "target/private/secret".into(),
        kind: Kind::Changed
    }));
    assert!(!watch.matches(&Change {
        path: "elsewhere/file.rs".into(),
        kind: Kind::Changed
    }));
    let invalid: Watch = serde_json::from_value(json!({"path":"../outside"})).unwrap();
    assert!(files::validate(&[invalid]).is_err());
    let mut pending = Batch::default();
    for index in 1..=300 {
        pending.merge(&Batch {
            sequence: index,
            rescan: false,
            changes: vec![Change {
                path: format!("file-{index}").into(),
                kind: Kind::Changed,
            }],
        });
    }
    assert!(pending.rescan);
    assert!(pending.changes.is_empty());
    assert_eq!(pending.sequence, 300);
    pending.merge(&Batch {
        sequence: 1,
        rescan: false,
        changes: vec![],
    });
    assert!(pending.rescan);
    assert_eq!(pending.sequence, 300);
}

#[test]
fn file_subscription_wire_preserves_legacy_defaults_and_distinct_events() {
    let old: Input = serde_json::from_value(
        json!({"event":{"event":"open"},"document":null,"settings":{},"draft":""}),
    )
    .unwrap();
    assert!(
        serde_json::to_value(old)
            .unwrap()
            .get("file_changes_contract")
            .is_none()
    );
    let output: Output =
        serde_json::from_value(json!({"file_subscriptions":[{"path":".","recursive":true}]}))
            .expect("opt-in subscription output");
    assert_eq!(
        serde_json::to_value(output).unwrap()["file_subscriptions"][0]["path"],
        "."
    );
    let input: Input = serde_json::from_value(json!({"event":{"event":"files_changed","batch":{"sequence":4,"rescan":false,"changes":[{"path":"unopened.rs","kind":"changed"}]}},"document":null,"settings":{},"draft":"local draft"})).expect("distinct disk event");
    assert!(input.document.is_none());
    assert_eq!(input.draft, "local draft");
}
