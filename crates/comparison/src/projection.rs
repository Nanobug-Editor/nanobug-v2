//! Merge-pane projection anchored to the editable result, independent of native windows.

use crate::{ChangeKind, ThreeWayRow, ThreeWayRows, align};

/// Align `current` and `incoming` source lines around shared physical `result` lines.
/// Lines missing from the result remain visible as source-only rows; no padding mutates the text.
pub fn align_three(current: &str, result: &str, incoming: &str) -> ThreeWayRows {
    let current_lines: Vec<_> = current.split_inclusive('\n').collect();
    let result_count = result.split_inclusive('\n').count();
    let incoming_lines: Vec<_> = incoming.split_inclusive('\n').collect();
    let ours = Projection::new(current, result, result_count);
    let theirs = Projection::new(incoming, result, result_count);
    let mut rows = Vec::new();
    for anchor in 0..=result_count {
        let left = &ours.before[anchor];
        let right = &theirs.before[anchor];
        let left_text = left
            .iter()
            .map(|line| current_lines[*line])
            .collect::<String>();
        let right_text = right
            .iter()
            .map(|line| incoming_lines[*line])
            .collect::<String>();
        for row in align(&left_text, &right_text).0 {
            rows.push(ThreeWayRow {
                current: row.old.map(|index| left[index]),
                result: None,
                incoming: row.new.map(|index| right[index]),
                current_kind: ChangeKind::Deletion,
                result_kind: ChangeKind::Equal,
                incoming_kind: ChangeKind::Deletion,
            });
        }
        if anchor < result_count {
            let (current, current_kind) = ours.at[anchor];
            let (incoming, incoming_kind) = theirs.at[anchor];
            let result_kind =
                if current_kind == ChangeKind::Equal && incoming_kind == ChangeKind::Equal {
                    ChangeKind::Equal
                } else if current.is_none() && incoming.is_none() {
                    ChangeKind::Addition
                } else {
                    ChangeKind::Modification
                };
            rows.push(ThreeWayRow {
                current,
                result: Some(anchor),
                incoming,
                current_kind,
                result_kind,
                incoming_kind,
            });
        }
    }
    // Editor documents retain a final empty caret line after LF (and one line for empty text).
    // It is a real editor line, unlike the padding used to align deleted source content.
    let tail =
        |text: &str, count: usize| (text.is_empty() || text.ends_with('\n')).then_some(count);
    let current_tail = tail(current, current_lines.len());
    let result_tail = tail(result, result_count);
    let incoming_tail = tail(incoming, incoming_lines.len());
    if current_tail.is_some() || result_tail.is_some() || incoming_tail.is_some() {
        rows.push(ThreeWayRow {
            current: current_tail,
            result: result_tail,
            incoming: incoming_tail,
            current_kind: ChangeKind::Equal,
            result_kind: ChangeKind::Equal,
            incoming_kind: ChangeKind::Equal,
        });
    }
    ThreeWayRows { rows }
}

/// One source projected onto a result, with deleted source lines collected before each anchor.
struct Projection {
    /// Source-only physical lines before a result line, including the end-of-document anchor.
    before: Vec<Vec<usize>>,
    /// Source line paired with each result line and its change classification.
    at: Vec<(Option<usize>, ChangeKind)>,
}

impl Projection {
    /// Project complete `source` text onto a `result` containing `result_count` physical lines.
    fn new(source: &str, result: &str, result_count: usize) -> Self {
        let mut projection = Self {
            before: vec![Vec::new(); result_count + 1],
            at: vec![(None, ChangeKind::Addition); result_count],
        };
        let mut anchor = 0;
        for row in align(source, result).0 {
            if let Some(result_line) = row.new {
                projection.at[result_line] = (row.old, row.kind);
                anchor = result_line + 1;
            } else if let Some(source_line) = row.old {
                projection.before[anchor].push(source_line);
            }
        }
        projection
    }
}
