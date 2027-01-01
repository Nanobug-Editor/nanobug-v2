//! Shared tree geometry and content slots for semantic native lists.

use super::file_tree;
#[cfg(test)]
use crate::ui::theme::SELECTION;
use crate::{
    grid::render::{Frame, LabelStyle},
    ui::{
        components::{
            grid_file_row::FileRowState,
            grid_tree::{GridTree, TreeRow},
        },
        file_icons::EntryIcon,
        text::{TextSpacing, UNITS_PER_COLUMN},
        theme::{ACCENT, TEXT},
    },
};
use nanobug_plugin_sdk::panel::Row;

/// Row decorations do not affect navigation; hierarchy, order and table/graph kind do.
pub(super) fn same_geometry(
    previous: &nanobug_plugin_sdk::panel::Rows,
    next: &nanobug_plugin_sdk::panel::Rows,
) -> bool {
    previous.len() == next.len()
        && previous.iter().zip(next).all(|(a, b)| {
            a.id == b.id
                && a.depth == b.depth
                && a.graph.is_some() == b.graph.is_some()
                && a.columns.is_empty() == b.columns.is_empty()
        })
}

/// Index non-tabular `rows` without changing legacy lists that use depth only as indentation.
/// The caller excludes fixed table headers; valid preorder includes flat and empty trees.
pub(super) fn tree<'a>(
    rows: impl IntoIterator<Item = &'a Row, IntoIter: Clone>,
) -> Option<GridTree> {
    let rows = rows.into_iter();
    let mut next_depth = 0;
    for row in rows.clone() {
        if row.graph.is_some() || !row.columns.is_empty() || row.depth > next_depth {
            return None;
        }
        next_depth = row.depth + 1;
    }
    Some(GridTree::from_preorder(
        rows.enumerate().map(|(index, row)| (index, row.depth)),
    ))
}

/// Paint `row` at frame-relative `y` within the row width, sharing `tree_row`'s content slot.
/// `selection` distinguishes active and modal-retained rows; `spacing` clips labels and `svg` is validated artwork.
pub(super) fn paint_row(
    frame: &mut Frame,
    y: usize,
    row: &Row,
    tree_row: &TreeRow<'_>,
    selection: Option<bool>,
    spacing: &TextSpacing,
    svg: Option<&str>,
) {
    let width = frame.row_columns(y);
    if file_tree::paint_row(frame, y, width, row, tree_row, selection, spacing) {
        return;
    }
    // Preserve the leading gutter for the shared row cursor even in a narrow tree pane.
    let slot = tree_row.content_columns(width, 6);
    let slot = slot.start.max(1).min(width)..slot.end;
    frame.tree_row(y, tree_row, slot, |frame, mut slot| {
        if let Some(active) = selection
            && let Some(tint) = FileRowState::selection(active).tint()
        {
            frame.tint(y, 0, width, tint);
        }
        // Mirror the leading one-cell content gutter at the trailing current-reference marker.
        if row.current && width > 2 {
            frame.styled_label(
                y,
                width - 2..width - 1,
                "●",
                ACCENT,
                spacing,
                if row.disabled {
                    LabelStyle::Dimmed
                } else {
                    LabelStyle::Text
                },
            );
            slot.end = width.saturating_sub(3).max(slot.start);
        }
        let mut inset = 0;
        if let Some(state) = row.checkbox
            && let Some(columns) = super::checkbox::columns(width, row, tree_row, spacing)
        {
            super::checkbox::paint(frame, columns.start, y, state, !row.disabled);
            slot.start = columns.end;
            if row.icon.is_some() || svg.is_some() {
                inset = super::checkbox::ICON_GAP;
            }
        }
        if let Some(nanobug_plugin_sdk::panel::HostIcon::Folder) = row.icon {
            if slot.len() >= 3 {
                frame.inset_icon(
                    slot.start,
                    y,
                    EntryIcon::folder(row.expanded == Some(true)).image(),
                    inset,
                );
                slot.start += 2;
            }
        } else if let Some(svg) = svg
            && slot.len() >= 3
        {
            frame.inset_icon(slot.start, y, crate::ui::icons::Icon::svg(svg), inset);
            slot.start += 2;
        }
        let text = format!(
            "{}{}{}",
            row.expanded
                .filter(|_| row.icon.is_none() && svg.is_none())
                .map_or("", |open| if open { "▾ " } else { "▸ " }),
            row.checked
                .map_or("", |checked| if checked { "[x] " } else { "[ ] " }),
            row.text,
        );
        let label =
            spacing.ellipsize_units(&text, (slot.len() * UNITS_PER_COLUMN).saturating_sub(inset));
        let style = if row.disabled {
            LabelStyle::Dimmed
        } else {
            LabelStyle::Text
        };
        frame.inset_label(
            y,
            slot,
            inset,
            (&label, style),
            if selection == Some(true) {
                ACCENT
            } else {
                TEXT
            },
            spacing,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{FontId, NoopTextSystem};
    use nanobug_plugin_sdk::panel::HostIcon;
    use std::{path::Path, sync::Arc};

    /// Plugin SVGs occupy the same icon slot without eating the first letter or selection gutter.
    #[test]
    fn plugin_svg_icon_keeps_name_and_selection() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="8" fill="#e7bd6f"/></svg>"##;
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let row = Row {
            id: "tag".into(),
            text: "v1.0".into(),
            svg_icon: Some("tag".into()),
            ..Default::default()
        };
        let tree = GridTree::from_preorder([(0, 0)]);
        let (_, tree_row) = tree.visible_rows(0, 1).next().unwrap();
        for (width, current) in [0, 1, 2, 6, 30]
            .into_iter()
            .flat_map(|width| [(width, false), (width, true)])
        {
            let row = Row {
                current,
                ..row.clone()
            };
            let mut actual = Frame::new(width, 1);
            paint_row(
                &mut actual,
                0,
                &row,
                &tree_row,
                Some(true),
                &spacing,
                Some(svg),
            );
            let slot = tree_row.content_columns(width, 6);
            let mut slot = slot.start.max(1).min(width)..slot.end;
            let mut expected = Frame::new(width, 1);
            expected.tint(0, 0, width, SELECTION);
            if current && width > 2 {
                expected.styled_label(
                    0,
                    width - 2..width - 1,
                    "●",
                    ACCENT,
                    &spacing,
                    LabelStyle::Text,
                );
                slot.end = width.saturating_sub(3).max(slot.start);
            }
            if slot.len() >= 3 {
                expected.icon(slot.start, 0, crate::ui::icons::Icon::svg(svg));
                slot.start += 2;
            }
            expected.styled_label(
                0,
                slot.clone(),
                &spacing.ellipsize("v1.0", slot.len()),
                ACCENT,
                &spacing,
                LabelStyle::Text,
            );
            assert!(actual == expected, "width={width}, current={current}");
        }
    }

    /// Named branch directories reuse the generic Explorer artwork in both expansion states.
    #[test]
    fn host_folder_icon_keeps_generic_artwork_and_name() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        for expanded in [false, true] {
            let row = Row {
                id: "src".into(),
                text: "src".into(),
                icon: Some(HostIcon::Folder),
                expanded: Some(expanded),
                ..Default::default()
            };
            let tree = GridTree::from_preorder([(0, 0)]);
            let (_, tree_row) = tree.visible_rows(0, 1).next().unwrap();
            let mut actual = Frame::new(30, 1);
            paint_row(&mut actual, 0, &row, &tree_row, Some(true), &spacing, None);
            let slot = tree_row.content_columns(30, 6);
            let mut expected = Frame::new(30, 1);
            expected.tint(0, 0, 30, SELECTION);
            expected.icon(
                slot.start.max(1),
                0,
                EntryIcon::for_path(Path::new("ordinary-dir.nanobug"), true, expanded).image(),
            );
            expected.styled_label(
                0,
                slot.start.max(1) + 2..slot.end,
                "src",
                ACCENT,
                &spacing,
                LabelStyle::Text,
            );
            assert!(actual == expected, "folder open={expanded}");
        }
    }
}
