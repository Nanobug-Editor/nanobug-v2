//! One canonical line algorithm for views, selection, and applying selected changes.

use crate::{Change, ChangeKind, Comparison, DiffRow, TextSnapshot};
use gix_imara_diff::{Algorithm, Diff, InternedInput};
use sha2::{Digest, Sha256};

/// Version of deterministic change identities; callers include this in retained selection stamps.
pub const ALGORITHM_ID: &str = "nanobug-comparison-v1";

/// Compare complete `old` and `new` text, treating both as existing files.
pub fn compare(old: &str, new: &str) -> Comparison {
    compare_versions(
        TextSnapshot {
            text: old,
            exists: true,
        },
        TextSnapshot {
            text: new,
            exists: true,
        },
    )
}

/// Compare exact snapshots, including file existence in the stable result fingerprint.
pub fn compare_versions(old: TextSnapshot<'_>, new: TextSnapshot<'_>) -> Comparison {
    let (rows, changes) = align(old.text, new.text);
    Comparison {
        rows,
        changes,
        fingerprint: fingerprint(&[old, new]),
    }
}

/// Hash ordered snapshots with lengths and presence flags so different inputs cannot alias.
pub(crate) fn fingerprint(sources: &[TextSnapshot<'_>]) -> String {
    let mut hash = Sha256::new();
    hash.update(ALGORITHM_ID.as_bytes());
    hash.update([0]);
    for source in sources {
        hash.update([u8::from(source.exists)]);
        hash.update((source.text.len() as u64).to_le_bytes());
        hash.update(source.text.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

/// Apply `selected` change IDs to exact `old`/`new` snapshots after checking `expected_fingerprint`.
/// Replacements remain indivisible, duplicate IDs are harmless, and stale inputs return an error.
pub fn apply_selected(
    old: TextSnapshot<'_>,
    new: TextSnapshot<'_>,
    expected_fingerprint: &str,
    selected: &[usize],
) -> Result<crate::SelectedText, crate::ComparisonError> {
    let comparison = compare_versions(old, new);
    if comparison.fingerprint != expected_fingerprint {
        return Err(crate::model::failure("比较源内容已经变化，请重新选择改动"));
    }
    let wanted: std::collections::BTreeSet<_> = selected.iter().copied().collect();
    if wanted.iter().any(|id| *id >= comparison.changes.len()) {
        return Err(crate::model::failure("所选改动行已经失效"));
    }
    let old_lines: Vec<_> = old.text.split_inclusive('\n').collect();
    let new_lines: Vec<_> = new.text.split_inclusive('\n').collect();
    let mut text = String::new();
    let mut cursor = 0;
    for change in comparison
        .changes
        .iter()
        .filter(|change| wanted.contains(&change.id))
    {
        text.push_str(&old_lines[cursor..change.old_start].concat());
        text.push_str(&new_lines[change.new_start..change.new_end].concat());
        cursor = change.old_end;
    }
    text.push_str(&old_lines[cursor..].concat());
    Ok(crate::SelectedText {
        text,
        complete: wanted.len() == comparison.changes.len(),
    })
}
/// Align complete lines with Histogram/Myers fallback and preserve selectable change semantics.
/// Both the preview and partial commit use this exact postprocessed edit sequence.
pub fn align(old: &str, new: &str) -> (Vec<DiffRow>, Vec<Change>) {
    let input = InternedInput::new(old, new);
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    let mut operations = Vec::new();
    let (mut old_end, mut new_end) = (0, 0);
    for hunk in diff.hunks() {
        let old_range = hunk.before.start as usize..hunk.before.end as usize;
        let new_range = hunk.after.start as usize..hunk.after.end as usize;
        if old_end < old_range.start {
            operations.push((
                ChangeKind::Equal,
                old_end..old_range.start,
                new_end..new_range.start,
            ));
        }
        let kind = if old_range.is_empty() {
            ChangeKind::Addition
        } else if new_range.is_empty() {
            ChangeKind::Deletion
        } else {
            ChangeKind::Modification
        };
        (old_end, new_end) = (old_range.end, new_range.end);
        operations.push((kind, old_range, new_range));
    }
    if old_end < input.before.len() {
        operations.push((
            ChangeKind::Equal,
            old_end..input.before.len(),
            new_end..input.after.len(),
        ));
    }
    let mut rows = Vec::with_capacity(input.before.len().max(input.after.len()));
    let mut changes = Vec::new();
    for (tag, old_range, new_range) in operations {
        let (old_start, old_len, new_start, new_len) = (
            old_range.start,
            old_range.len(),
            new_range.start,
            new_range.len(),
        );
        match tag {
            ChangeKind::Equal => {
                for offset in 0..old_len {
                    rows.push(DiffRow {
                        old: Some(old_start + offset),
                        new: Some(new_start + offset),
                        kind: ChangeKind::Equal,
                        change: None,
                    });
                }
            }
            ChangeKind::Modification => {
                let id = changes.len();
                changes.push(Change {
                    id,
                    old_start,
                    old_end: old_start + old_len,
                    new_start,
                    new_end: new_start + new_len,
                    kind: ChangeKind::Modification,
                });
                for offset in 0..old_len.max(new_len) {
                    rows.push(DiffRow {
                        old: (offset < old_len).then_some(old_start + offset),
                        new: (offset < new_len).then_some(new_start + offset),
                        kind: ChangeKind::Modification,
                        change: Some(id),
                    });
                }
            }
            ChangeKind::Deletion => {
                for offset in 0..old_len {
                    let id = changes.len();
                    changes.push(Change {
                        id,
                        old_start: old_start + offset,
                        old_end: old_start + offset + 1,
                        new_start,
                        new_end: new_start,
                        kind: ChangeKind::Deletion,
                    });
                    rows.push(DiffRow {
                        old: Some(old_start + offset),
                        new: None,
                        kind: ChangeKind::Deletion,
                        change: Some(id),
                    });
                }
            }
            ChangeKind::Addition => {
                for offset in 0..new_len {
                    let id = changes.len();
                    changes.push(Change {
                        id,
                        old_start,
                        old_end: old_start,
                        new_start: new_start + offset,
                        new_end: new_start + offset + 1,
                        kind: ChangeKind::Addition,
                    });
                    rows.push(DiffRow {
                        old: None,
                        new: Some(new_start + offset),
                        kind: ChangeKind::Addition,
                        change: Some(id),
                    });
                }
            }
        }
    }
    (rows, changes)
}
