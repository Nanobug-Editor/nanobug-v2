use nanobug_comparison::{ChangeKind, CompactComparison};

/// Full-source alignment must keep late changes while viewport reads stay bounded.
#[test]
fn large_sparse_changes_are_complete_and_viewport_reads_are_bounded() {
    let old = (0..200_000)
        .map(|n| format!("{n:06}: unchanged 中文 {}\n", "x".repeat(60)))
        .collect::<String>();
    let new = old.replace("199999: unchanged", "199999: changed");
    let result = CompactComparison::compute(&old, &new);
    assert_eq!(result.row_count(), 200_000);
    assert!(result.spans().len() <= 3);
    let rows = result.rows(199_995..200_100).collect::<Vec<_>>();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[4].old, Some(199_999));
    assert_eq!(rows[4].new, Some(199_999));
    assert_eq!(rows[4].kind, ChangeKind::Modification);
    assert_eq!(result.changes().len(), 1);
    assert_eq!(result.changes()[0].new_end, 200_000);
}
