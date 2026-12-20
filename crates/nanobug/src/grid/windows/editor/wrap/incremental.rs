//! Reuse measured source rows across local edits and caret/preedit changes.
use super::{Document, Range, WrapKey};

/// Replace an old row interval and renumber the unchanged suffix after line insertion/deletion.
pub(super) struct Reflow {
    pub old: Range<usize>,
    pub new: Range<usize>,
    pub shift: isize,
}

/// Return the physical rows whose geometry can have changed, or require a full reflow.
pub(super) fn affected(old: &WrapKey, next: &WrapKey, doc: &Document) -> Option<Reflow> {
    if old.version.0 != next.version.0
        // Small Markdown is reparsed synchronously and can change hanging indents on
        // neighbouring list items. Large sources invalidate on background markup adoption.
        || (next.markdown && doc.text.len() < super::super::markdown::BACKGROUND_BYTES)
        || old.columns != next.columns || old.hidden != next.hidden
        || old.markdown != next.markdown || old.tabstop != next.tabstop
        || old.metrics != next.metrics
    {
        return None;
    }
    let shift = next.document_rows as isize - old.document_rows as isize;
    let edit = if old.version != next.version && !doc.metadata_revised_since(old.version.1) {
        Some(doc.replacement_since(old.version.1)?)
    } else {
        if shift != 0 {
            return None;
        }
        None
    };
    let row_at = |byte| {
        doc.starts
            .partition_point(|&start| start <= byte)
            .saturating_sub(1)
    };
    let new_end = edit
        .as_ref()
        .map(|(range, inserted)| row_at(range.start + inserted) + 1);
    let old_end = new_end.map(|end| end.saturating_add_signed(-shift));
    let translate_row = |row: usize| {
        if old_end.is_some_and(|end| row >= end) {
            row.saturating_add_signed(shift)
        } else {
            row.min(doc.starts.len().saturating_sub(1))
        }
    };
    let mut changed = doc.starts.len()..0;
    let mut include = |row: usize| {
        let row = doc.document_row(doc.display_row(row));
        changed.start = changed.start.min(row);
        changed.end = changed.end.max(doc.folded_end_row(row).unwrap_or(row) + 1);
    };
    if let Some((range, inserted)) = &edit {
        include(row_at(range.start));
        include(row_at(range.start + inserted));
    }
    if old.composition != next.composition || edit.is_some() {
        if let Some((at, _)) = &old.composition {
            let byte = edit.as_ref().map_or(*at, |(range, inserted)| {
                if *at <= range.start {
                    *at
                } else if *at >= range.end {
                    at - range.len() + inserted
                } else {
                    range.start
                }
            });
            include(row_at(byte));
        }
        if let Some((at, _)) = &next.composition {
            include(row_at(*at));
        }
    }
    for (old, next) in [
        (old.end_caret, next.end_caret),
        (old.expanded_header, next.expanded_header),
    ] {
        if old != next || shift != 0 {
            if let Some(row) = old {
                include(translate_row(row));
            }
            if let Some(row) = next {
                include(row);
            }
        }
    }
    if changed.end == 0 {
        changed = 0..0;
    }
    Some(Reflow {
        old: changed.start..changed.end.saturating_add_signed(-shift),
        new: changed,
        shift,
    })
}
