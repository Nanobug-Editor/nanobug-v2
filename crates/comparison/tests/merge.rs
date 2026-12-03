use nanobug_comparison::{MergeAction, merge, transform_result};

/// A common ancestor, not side-by-side text windows, determines uncontested changes.
#[test]
fn three_way_merge_combines_independent_source_edits() {
    let plan = merge(
        "head\nbody\ntail\n",
        "new head\nbody\ntail\n",
        "head\nbody\nnew tail\n",
    );
    assert_eq!(plan.result, "new head\nbody\nnew tail\n");
    assert!(plan.conflicts.is_empty());
    let conflict = merge("base\n", "current\n", "incoming\n");
    assert_eq!(conflict.conflicts.len(), 1);
    let resolved = transform_result(
        "base\n",
        "current\n",
        "incoming\n",
        &conflict.result,
        MergeAction::UseBoth,
        Some(0),
    )
    .unwrap();
    assert_eq!(resolved, "current\nincoming\n");
}

/// Resolving an EOF conflict must not invent terminal newlines in either source version.
#[test]
fn conflict_resolution_preserves_absent_terminal_newlines() {
    let plan = merge("base", "current", "incoming");
    assert_eq!(
        transform_result(
            "base",
            "current",
            "incoming",
            &plan.result,
            MergeAction::UseCurrent,
            Some(0)
        )
        .unwrap(),
        "current"
    );
}
