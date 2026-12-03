//! Three-way source reconciliation using shared ancestor coordinates.

use crate::{
    MergeBlock, MergePlan, TextSnapshot,
    conflict::{Edit, line_edits, overlap, render_block},
    diff::fingerprint,
};

/// Merge complete `current` and `incoming` texts against their common `base`.
/// Independent edits and identical changes apply automatically; competing edits retain diff3 blocks.
pub fn merge(base: &str, current: &str, incoming: &str) -> MergePlan {
    let current_edits = line_edits(base, current);
    let incoming_edits = line_edits(base, incoming);
    let mut edits: Vec<_> = current_edits
        .into_iter()
        .map(|edit| (false, edit))
        .chain(incoming_edits.into_iter().map(|edit| (true, edit)))
        .collect();
    edits.sort_by_key(|(_, edit)| (edit.start, edit.end));
    let lines: Vec<_> = base.split_inclusive('\n').collect();
    let mut result = String::new();
    let mut conflicts = Vec::new();
    let mut cursor = 0;
    let mut index = 0;
    while index < edits.len() {
        let start = edits[index].1.start;
        let mut end = edits[index].1.end;
        let mut after = index + 1;
        // Overlap is transitive: a broad replacement can connect several smaller changes.
        while after < edits.len()
            && edits[index..after]
                .iter()
                .any(|(_, edit)| overlap(edit, &edits[after].1))
        {
            end = end.max(edits[after].1.end);
            after += 1;
        }
        result.push_str(&lines[cursor..start].concat());
        let original = lines[start..end].concat();
        let ours = apply_region(
            &lines,
            start,
            end,
            edits[index..after]
                .iter()
                .filter_map(|(side, edit)| (!side).then_some(edit)),
        );
        let theirs = apply_region(
            &lines,
            start,
            end,
            edits[index..after]
                .iter()
                .filter_map(|(side, edit)| (*side).then_some(edit)),
        );
        if ours == theirs || theirs == original {
            result.push_str(&ours);
        } else if ours == original {
            result.push_str(&theirs);
        } else {
            let mut block = MergeBlock {
                id: conflicts.len(),
                start: result.len(),
                end: 0,
                current: ours,
                base: Some(original),
                incoming: theirs,
                current_decision: None,
                incoming_decision: None,
            };
            result.push_str(&render_block(&block));
            block.end = result.len();
            conflicts.push(block);
        }
        cursor = end;
        index = after;
    }
    result.push_str(&lines[cursor..].concat());
    MergePlan {
        result,
        conflicts,
        fingerprint: fingerprint(&[
            TextSnapshot {
                text: base,
                exists: true,
            },
            TextSnapshot {
                text: current,
                exists: true,
            },
            TextSnapshot {
                text: incoming,
                exists: true,
            },
        ]),
    }
}

/// Apply one side's ordered edits within an ancestor region, retaining untouched original lines.
fn apply_region<'a>(
    lines: &[&str],
    start: usize,
    end: usize,
    edits: impl Iterator<Item = &'a Edit>,
) -> String {
    let mut output = String::new();
    let mut cursor = start;
    for edit in edits {
        output.push_str(&lines[cursor..edit.start].concat());
        output.push_str(&edit.text);
        cursor = edit.end;
    }
    output.push_str(&lines[cursor..end].concat());
    output
}
