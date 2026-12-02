//! Adapt semantic plugin file rows to the same tree and entry drawing as Explorer.

use crate::{
    grid::render::{Frame, LabelStyle},
    ui::{
        components::{
            grid_file_row::{FileRowState, GridFileRow},
            grid_tree::{GridTree, TreeRoots, TreeRow},
        },
        text::TextSpacing,
        theme::TEXT,
    },
};
use nanobug_plugin_sdk::panel::Row;
use std::path::Path;

/// Keep ordinary list/group identities in the preorder so scrolling and selection stay unchanged.
pub(super) fn tree(rows: &[Row]) -> Option<GridTree> {
    rows.iter().any(|row| row.file.is_some()).then(|| {
        GridTree::from_preorder(
            TreeRoots::Connected,
            rows.iter()
                .enumerate()
                .map(|(index, row)| (index, row.depth)),
        )
    })
}

/// Draw `row` at frame-relative `y` within `width`, using `tree_row` for its connectors.
/// `selection` records whether a modal subdues the selected row; `spacing` measures clipped labels.
/// Return `false` for ordinary group headings, which remain owned by the list renderer.
pub(super) fn paint_row(
    frame: &mut Frame,
    y: usize,
    width: usize,
    row: &Row,
    tree_row: &TreeRow<'_>,
    selection: Option<bool>,
    spacing: &TextSpacing,
) -> bool {
    let Some(metadata) = &row.file else {
        return false;
    };
    let right = width.saturating_sub(1);
    let checkbox = row
        .checked
        .filter(|_| right >= 3)
        .map(|checked| (right - 3..right, if checked { "[x]" } else { "[ ]" }));
    let decoration_end = checkbox
        .as_ref()
        .map_or(right, |(slot, _)| slot.start.saturating_sub(1));
    // Status and partial-selection counts take space before the filename is allowed to grow.
    let decoration_width = spacing.columns(&metadata.decoration).min(decoration_end);
    let decoration = decoration_end - decoration_width..decoration_end;
    let name_end = if decoration_width > 0 {
        decoration.start.saturating_sub(1)
    } else {
        decoration_end
    };
    let has_markers = checkbox.is_some() || decoration_width > 0;
    let mut name_start = (tree_row.control_column() + 2).min(name_end.saturating_sub(4));
    if has_markers {
        // Retain the two-cell icon/name separation when the status squeezes tree indentation.
        name_start = name_start.max(2).min(name_end);
    }
    let mut file = GridFileRow::new(
        Path::new(&metadata.path),
        row.expanded.is_some(),
        row.expanded == Some(true),
        0..width,
    );
    file.name_columns = name_start..name_end;
    file.state = selection.map_or(FileRowState::Normal, FileRowState::selection);
    file.mark = row.current.then_some(0);
    if has_markers && name_end < 3 {
        // At extreme widths only the status/check state fits; no icon may overlap its labels.
        if let Some(tint) = file.state.tint() {
            frame.tint(y, 0, width, tint);
        }
    } else {
        frame.tree_row_guides(y, tree_row, file.icon_column());
        frame.file_row(y, &file, spacing, None);
    }
    let style = if row.disabled {
        LabelStyle::Dimmed
    } else {
        LabelStyle::Text
    };
    if decoration_width > 0 {
        frame.styled_label(
            y,
            decoration,
            &spacing.ellipsize(&metadata.decoration, decoration_width),
            TEXT,
            spacing,
            style,
        );
    }
    if let Some((slot, text)) = checkbox {
        frame.styled_label(y, slot, text, TEXT, spacing, style);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        grid::{
            render::Rect,
            windows::{WindowFrame, manager::ManagerWindow},
        },
        ui::{
            file_icons::EntryIcon,
            theme::{ACCENT, SELECTION, ThemeComponent},
        },
    };
    use gpui::{FontId, NoopTextSystem};
    use nanobug_plugin_sdk::panel::FileRow;
    use std::sync::Arc;

    /// Produce guest rows for the small real filesystem used by the Explorer rendering oracle.
    fn rows(expanded: bool) -> Vec<Row> {
        let mut rows = vec![Row {
            id: "src".into(),
            expanded: Some(expanded),
            file: Some(FileRow {
                path: "src".into(),
                decoration: String::new(),
            }),
            ..Row::default()
        }];
        if expanded {
            rows.push(Row {
                id: "src/很长的文件名称-for-comparison.rs".into(),
                depth: 1,
                file: Some(FileRow {
                    path: "src/很长的文件名称-for-comparison.rs".into(),
                    decoration: String::new(),
                }),
                ..Row::default()
            });
        }
        rows.push(Row {
            id: "README.md".into(),
            file: Some(FileRow {
                path: "README.md".into(),
                decoration: String::new(),
            }),
            ..Row::default()
        });
        rows
    }

    /// Compare complete retained drawing data, including real icons, guides, tint and clipped labels.
    #[test]
    fn file_rows_render_like_explorer_with_expansion_selection_and_narrow_names()
    -> anyhow::Result<()> {
        let project = tempfile::tempdir()?;
        std::fs::create_dir(project.path().join("src"))?;
        std::fs::write(
            project.path().join("src/很长的文件名称-for-comparison.rs"),
            "",
        )?;
        std::fs::write(project.path().join("README.md"), "")?;
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        for expanded in [false, true] {
            let mut manager = ManagerWindow::new(project.path().into());
            if expanded {
                manager.key("enter", None);
                manager.key("j", None);
            }
            let rows = rows(expanded);
            let tree = tree(&rows).unwrap();
            let selected = usize::from(expanded);
            for width in [18, 48] {
                for modal in [false, true] {
                    let area = Rect {
                        x: 0,
                        y: 0,
                        w: width,
                        h: 8,
                    };
                    let body = ManagerWindow::body(area);
                    let expected = manager
                        .frames(
                            WindowFrame {
                                area,
                                selected: false,
                                modal_open: modal,
                                controls_hovered: false,
                                spacing: &spacing,
                            },
                            width,
                            None,
                        )
                        .body;
                    let mut actual = Frame::viewport(body.w, body.h + 1, 0);
                    actual.set_theme_component(ThemeComponent::ExplorerTree);
                    for (y, tree_row) in tree.visible_rows(0, body.h) {
                        assert!(paint_row(
                            &mut actual,
                            y,
                            body.w,
                            &rows[tree_row.id()],
                            &tree_row,
                            (tree_row.id() == selected).then_some(!modal),
                            &spacing
                        ));
                    }
                    assert!(
                        actual == expected,
                        "expanded={expanded}, width={width}, modal={modal}"
                    );
                }
            }
        }
        Ok(())
    }

    /// Semantic file names cannot consume the independently clipped status and checkbox slots.
    #[test]
    fn status_and_checkbox_stay_right_of_the_clipped_real_filename() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let row = Row {
            id: "file".into(),
            text: "not-the-file.exe".into(),
            checked: Some(true),
            file: Some(FileRow {
                path: "src/very-long-name.rs".into(),
                decoration: "M [2]".into(),
            }),
            ..Row::default()
        };
        let tree = GridTree::from_preorder(TreeRoots::Connected, [(0, 0)]);
        let (_, tree_row) = tree.visible_rows(0, 1).next().unwrap();
        let mut actual = Frame::new(24, 1);
        paint_row(&mut actual, 0, 24, &row, &tree_row, Some(true), &spacing);
        let mut expected = Frame::new(24, 1);
        expected.tint(0, 0, 24, SELECTION);
        expected.tree_row_guides(0, &tree_row, 3);
        expected.icon(
            3,
            0,
            EntryIcon::for_path(Path::new("src/very-long-name.rs"), false, false).image(),
        );
        expected.label(0, 5..13, "very-lo…", ACCENT, &spacing);
        expected.label(0, 14..19, "M [2]", TEXT, &spacing);
        expected.label(0, 20..23, "[x]", TEXT, &spacing);
        assert!(actual == expected);
    }

    /// A narrow body gives change status and partial-selection counts priority over the filename.
    #[test]
    fn narrow_rows_preserve_chinese_change_counts_and_separate_checkboxes() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        assert_eq!(spacing.columns("M [2处]"), 7);
        let row = Row {
            id: "file".into(),
            checked: Some(true),
            file: Some(FileRow {
                path: "src/very-long-name.rs".into(),
                decoration: "M [2处]".into(),
            }),
            ..Row::default()
        };
        let tree = GridTree::from_preorder(TreeRoots::Connected, [(0, 0)]);
        let (_, tree_row) = tree.visible_rows(0, 1).next().unwrap();
        let mut actual = Frame::new(18, 1);
        paint_row(&mut actual, 0, 18, &row, &tree_row, Some(true), &spacing);
        let mut expected = Frame::new(18, 1);
        expected.tint(0, 0, 18, SELECTION);
        expected.icon(
            0,
            0,
            EntryIcon::for_path(Path::new("src/very-long-name.rs"), false, false).image(),
        );
        expected.label(0, 2..5, "ve…", ACCENT, &spacing);
        expected.label(0, 6..13, "M [2处]", TEXT, &spacing);
        expected.label(0, 14..17, "[x]", TEXT, &spacing);
        assert!(
            actual == expected,
            "18 columns must retain the full status and Chinese count"
        );

        let mut actual = Frame::new(8, 1);
        paint_row(&mut actual, 0, 8, &row, &tree_row, Some(true), &spacing);
        let mut expected = Frame::new(8, 1);
        expected.tint(0, 0, 8, SELECTION);
        expected.label(0, 0..3, "M …", TEXT, &spacing);
        expected.label(0, 4..7, "[x]", TEXT, &spacing);
        assert!(
            actual == expected,
            "8 columns must keep status and checkbox without an overlapping icon"
        );

        let row = Row {
            checked: None,
            ..row
        };
        let mut actual = Frame::new(8, 1);
        paint_row(&mut actual, 0, 8, &row, &tree_row, Some(true), &spacing);
        let mut expected = Frame::new(8, 1);
        expected.tint(0, 0, 8, SELECTION);
        expected.label(0, 0..7, "M [2处]", TEXT, &spacing);
        assert!(
            actual == expected,
            "status-only rows also hide squeezed filename icons"
        );
    }
}
