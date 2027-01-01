use nanobug_comparison::{ChangeKind, compare};

/// The same source ranges drive the preview and the complete replacement applied by a caller.
#[test]
fn replacement_alignment_preserves_real_lines_and_selectable_ranges() {
    let result = compare("header\nold\ntail\n", "header\nnew\nextra\ntail\n");
    assert_eq!(
        result
            .rows
            .iter()
            .map(|row| (row.old, row.new))
            .collect::<Vec<_>>(),
        vec![
            (Some(0), Some(0)),
            (Some(1), Some(1)),
            (None, Some(2)),
            (Some(2), Some(3))
        ]
    );
    assert_eq!(result.changes.len(), 1);
    let change = &result.changes[0];
    assert_eq!(
        (
            change.old_start,
            change.old_end,
            change.new_start,
            change.new_end
        ),
        (1, 2, 1, 3)
    );
    assert_eq!(change.kind, ChangeKind::Modification);
}

/// Selection IDs are bound to exact source bytes and file existence, including empty files.
#[test]
fn selected_changes_reject_stale_sources_and_preserve_unselected_lines() {
    use nanobug_comparison::{TextSnapshot, apply_selected, compare_versions};
    let old = TextSnapshot {
        text: "a\nz\n",
        exists: true,
    };
    let new = TextSnapshot {
        text: "a\nb\nc\nz\n",
        exists: true,
    };
    let snapshot = compare_versions(old, new);
    assert_eq!(
        apply_selected(old, new, &snapshot.fingerprint, &[1])
            .unwrap()
            .text,
        "a\nc\nz\n"
    );
    assert!(
        apply_selected(
            old,
            TextSnapshot {
                text: "changed\n",
                exists: true
            },
            &snapshot.fingerprint,
            &[1]
        )
        .is_err()
    );
    assert_ne!(
        compare_versions(
            TextSnapshot {
                text: "",
                exists: false
            },
            new
        )
        .fingerprint,
        compare_versions(
            TextSnapshot {
                text: "",
                exists: true
            },
            new
        )
        .fingerprint
    );
}

/// Both sources retain lines absent from the result while sharing the same result anchor.
#[test]
fn three_columns_align_source_only_lines_around_the_result() {
    let view =
        nanobug_comparison::align_three("a\nremoved\nz\n", "a\nz\n", "a\nremoved\nextra\nz\n");
    assert_eq!(
        view.rows
            .iter()
            .map(|row| (row.current, row.result, row.incoming))
            .collect::<Vec<_>>(),
        vec![
            (Some(0), Some(0), Some(0)),
            (Some(1), None, Some(1)),
            (None, None, Some(2)),
            (Some(2), Some(1), Some(3)),
            (Some(3), Some(2), Some(4))
        ]
    );
}

/// The editable last line exists even when the result is empty or ends with a newline.
#[test]
fn three_columns_include_the_final_editable_empty_line() {
    for result in ["", "tail\n"] {
        let view = nanobug_comparison::align_three("tail", result, "tail");
        assert_eq!(
            view.rows.last().unwrap().result,
            Some(result.bytes().filter(|byte| *byte == b'\n').count())
        );
    }
}
