//! Fill spare title width with the neighboring captions' actual suffix and prefix.

use super::*;

/// Extend the fully revealed `visible` range into spare `columns`, using `entries` and `spacing`.
/// The additional `segments` retain original content origins for painting and clipped hit regions.
pub(super) fn expose(
    entries: &[Entry],
    visible: Range<usize>,
    columns: Range<usize>,
    spacing: &TextSpacing,
    segments: &mut Vec<Segment>,
) {
    let is_buffer = |item: &Segment| matches!(item.hit, Some((HeaderTarget::Buffer(_), _)));
    let Some(first) = segments.iter().position(is_buffer) else {
        return;
    };
    let last = segments.iter().rposition(is_buffer).unwrap();
    let left = first > 0 && visible.start > 0;
    let right = last + 1 < segments.len() && visible.end < entries.len();
    let clip = if left {
        segments[first - 1].columns.end
    } else {
        columns.start
    }..if right {
        segments[last + 1].columns.start
    } else {
        columns.end
    };
    let used = segments[last].columns.end - segments[first].columns.start;
    let spare = clip.len().saturating_sub(used);
    // A revealed range advances one buffer per action; previews retain at least one hidden column.
    let capacity = |index: usize| entries[index].width(spacing) + SEPARATOR_COLUMNS - 1;
    let left_capacity = if left { capacity(visible.start - 1) } else { 0 };
    let right_capacity = if right { capacity(visible.end) } else { 0 };
    let mut before = (if right { spare / 2 } else { spare }).min(left_capacity);
    let mut after = (spare - before).min(right_capacity);
    before += (spare - before - after).min(left_capacity - before);
    // Prefer one useful edge slice over two empty separator reservations in a narrow strip.
    if before <= SEPARATOR_COLUMNS {
        let transfer = before.min(right_capacity - after);
        before -= transfer;
        after += transfer;
    }
    if after <= SEPARATOR_COLUMNS {
        let transfer = after.min(left_capacity - before);
        after -= transfer;
        before += transfer;
    }
    // Avoid reserving an entire separator when none of the adjacent caption could be exposed.
    let before = if before > SEPARATOR_COLUMNS {
        before
    } else {
        0
    };
    let after = if after > SEPARATOR_COLUMNS { after } else { 0 };
    for item in &mut segments[first..=last] {
        item.columns.start += before;
        item.columns.end += before;
        item.origin += (before * UNITS_PER_COLUMN) as isize;
        if let Some((_, hit)) = &mut item.hit {
            hit.start += before;
            hit.end += before;
        }
    }
    if before > 0 {
        let entry = &entries[visible.start - 1];
        let end = clip.start + before - SEPARATOR_COLUMNS;
        segments.push(caption(
            entry,
            spacing,
            clip.start..end,
            end as isize - entry.width(spacing) as isize,
        ));
        segments.push(divider(end..end + SEPARATOR_COLUMNS, entry.id));
    }
    if after > 0 {
        let start = segments[last].columns.end;
        segments.push(divider(
            start..start + SEPARATOR_COLUMNS,
            entries[visible.end - 1].id,
        ));
        segments.push(caption(
            &entries[visible.end],
            spacing,
            start + SEPARATOR_COLUMNS..start + after,
            (start + SEPARATOR_COLUMNS) as isize,
        ));
    }
    segments.sort_by_key(|item| item.columns.start);
}

/// Retain all of `entry` at signed column `origin`, exposing only `columns`.
fn caption(entry: &Entry, spacing: &TextSpacing, columns: Range<usize>, origin: isize) -> Segment {
    let mut label = entry.label.clone();
    if entry.modified {
        label.push_str(MODIFIED);
    }
    Segment {
        hit: Some((HeaderTarget::Buffer(entry.id), columns.clone())),
        columns,
        label,
        icon: entry.icon,
        active: entry.active,
        animated: None,
        separator_after: None,
        origin: origin * UNITS_PER_COLUMN as isize,
        animated_origin: None,
        partial: true,
        close_column: entry.close.then(|| entry.width(spacing) - 1),
    }
}

/// Keep the full divider before a clipped neighbor, keyed by preceding buffer `id`.
fn divider(columns: Range<usize>, id: u64) -> Segment {
    Segment {
        origin: (columns.start * UNITS_PER_COLUMN) as isize,
        columns,
        label: String::new(),
        hit: None,
        icon: None,
        active: false,
        animated: None,
        separator_after: Some(id),
        animated_origin: None,
        partial: false,
        close_column: None,
    }
}
