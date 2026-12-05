//! Adapt semantic plugin file rows to the same tree and entry drawing as Explorer.

use crate::{
    grid::render::{Frame, LabelStyle},
    ui::{
        components::{
            grid_file_row::{FileRowLabel, FileRowState, GridFileRow},
            grid_tree::TreeRow,
        },
        text::TextSpacing,
        theme::{TEXT, ThemeComponent},
    },
};
use nanobug_plugin_sdk::panel::Row;
use std::path::Path;

/// Filename and trailing marker slots within one tree row, shared by its clipped and expanded views.
struct RowSlots {
    /// Filename columns after the icon and tree connectors.
    name: std::ops::Range<usize>,
    /// Git status or partial-selection annotation, ahead of the checkbox.
    decoration: std::ops::Range<usize>,
    /// Optional checked-state text and its fixed trailing columns.
    checkbox: Option<(std::ops::Range<usize>, &'static str)>,
}

/// Allocate row `width` to markers first, then let `tree_row` fit its icon and name using `spacing`.
fn row_slots(width: usize, row: &Row, tree_row: &TreeRow<'_>, spacing: &TextSpacing) -> RowSlots {
    let right = width.saturating_sub(1);
    let checkbox = row
        .checked
        .filter(|_| right >= 3)
        .map(|checked| (right - 3..right, if checked { "[x]" } else { "[ ]" }));
    let decoration_end = checkbox
        .as_ref()
        .map_or(right, |(slot, _)| slot.start.saturating_sub(1));
    let decoration_width = row
        .file
        .as_ref()
        .map_or(0, |file| spacing.columns(&file.decoration))
        .min(decoration_end);
    let decoration = decoration_end - decoration_width..decoration_end;
    let name_end = if decoration_width > 0 {
        decoration.start.saturating_sub(1)
    } else {
        decoration_end
    };
    let slot = tree_row.content_columns(name_end, 6);
    RowSlots {
        name: (slot.start + 2).min(slot.end)..slot.end,
        decoration,
        checkbox,
    }
}

/// Reveal an elided file name using Explorer's measurement, starting at the original name column.
/// `available` is the total row width up to the panel's right edge; markers follow the revealed name.
pub(super) fn name_preview(
    width: usize,
    available: usize,
    row: &Row,
    tree_row: &TreeRow<'_>,
    spacing: &TextSpacing,
) -> Option<(std::ops::Range<usize>, Frame)> {
    let metadata = row.file.as_ref()?;
    let slots = row_slots(width, row, tree_row, spacing);
    if slots.name.is_empty() {
        return None;
    }
    let suffix = format!(
        "{}{}{}{}",
        if metadata.decoration.is_empty() {
            ""
        } else {
            " "
        },
        metadata.decoration,
        if row.checked.is_some() { " " } else { "" },
        row.checked
            .map_or("", |checked| if checked { "[x]" } else { "[ ]" })
    );
    let max_name = available.saturating_sub(slots.name.start + spacing.columns(&suffix) + 1);
    let mut file = GridFileRow::new(
        Path::new(&metadata.path),
        row.expanded.is_some(),
        row.expanded == Some(true),
        0..width,
    );
    file.name_columns = slots.name.clone();
    file.state = FileRowState::Selected;
    let FileRowLabel::Overflow(name) = file.label(spacing, Some(max_name)) else {
        return None;
    };
    let name_width = spacing.columns(&name);
    let preview_width = name_width + spacing.columns(&suffix) + 1;
    let mut preview = Frame::new(preview_width, 1);
    preview.set_theme_component(ThemeComponent::ExplorerTree);
    if let Some(tint) = file.state.tint() {
        preview.tint(0, 0, preview_width, tint);
    }
    preview.label(0, 0..name_width, &name, file.ink(), spacing);
    preview.styled_label(
        0,
        name_width..preview_width,
        &suffix,
        TEXT,
        spacing,
        if row.disabled {
            LabelStyle::Dimmed
        } else {
            LabelStyle::Text
        },
    );
    Some((slots.name.start..slots.name.start + preview_width, preview))
}

/// Draw `row` in `frame` at relative `y` within `width`, supplying file content to `tree_row`'s slot.
/// `selection` records whether a modal subdues the selected row; `spacing` measures clipped labels.
/// Return `false` for text-only nodes, whose content slot is drawn by the text-tree renderer.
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
    let RowSlots {
        name,
        decoration,
        checkbox,
    } = row_slots(width, row, tree_row, spacing);
    let decoration_width = decoration.len();
    let name_end = name.end;
    let has_markers = checkbox.is_some() || decoration_width > 0;
    let slot = tree_row.content_columns(name_end, 6);
    frame.tree_row(y, tree_row, slot, |frame, _| {
        let mut file = GridFileRow::new(
            Path::new(&metadata.path),
            row.expanded.is_some(),
            row.expanded == Some(true),
            0..width,
        );
        file.name_columns = name;
        file.state = selection.map_or(FileRowState::Normal, FileRowState::selection);
        file.mark = row.current.then_some(0);
        if has_markers && name_end < 3 {
            // At extreme widths only the status/check state fits; no icon may overlap its labels.
            if let Some(tint) = file.state.tint() {
                frame.tint(y, 0, width, tint);
            }
        } else {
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
    });
    true
}

#[cfg(test)]
mod tests {
    use super::super::list_tree::tree;
    use super::*;
    use crate::{
        grid::{
            render::Rect,
            windows::{WindowFrame, manager::ManagerWindow},
        },
        ui::{
            components::grid_tree::GridTree,
            file_icons::EntryIcon,
            theme::{ACCENT, SELECTION, ThemeComponent},
        },
    };
    use gpui::{FontId, NoopTextSystem};
    use nanobug_plugin_sdk::panel::FileRow;
    use std::sync::Arc;

    /// The transient row reuses Explorer's full-name measurement and keeps Git state visible.
    #[test]
    fn selected_name_preview_preserves_full_name_and_trailing_markers() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let row = Row {
            checked: Some(true),
            file: Some(FileRow {
                path: "src/很长的文件名称-for-comparison.rs".into(),
                decoration: "M [2处]".into(),
            }),
            ..Row::default()
        };
        let tree = GridTree::from_preorder([(0, 0)]);
        let (_, tree_row) = tree.visible_rows(0, 1).next().unwrap();
        let (columns, preview) = name_preview(24, 90, &row, &tree_row, &spacing).unwrap();
        assert_eq!(columns.start, 3);
        let name_width = spacing.columns("很长的文件名称-for-comparison.rs");
        let mut expected = Frame::new(columns.len(), 1);
        expected.set_theme_component(ThemeComponent::ExplorerTree);
        expected.tint(0, 0, columns.len(), SELECTION);
        expected.label(
            0,
            0..name_width,
            "很长的文件名称-for-comparison.rs",
            ACCENT,
            &spacing,
        );
        expected.label(0, name_width..columns.len(), " M [2处] [x]", TEXT, &spacing);
        assert!(preview == expected);
        assert!(columns.end <= 90);
        assert_eq!(
            preview.cell_paint_at(0, columns.len() - 1).background,
            SELECTION
        );
        assert!(
            name_preview(90, 90, &row, &tree_row, &spacing).is_none(),
            "a fitted name must not create an overlay"
        );
        assert!(
            name_preview(24, 15, &row, &tree_row, &spacing).is_none(),
            "no extra space must keep the inline row"
        );
        let (columns, preview) = name_preview(24, 32, &row, &tree_row, &spacing).unwrap();
        assert!(columns.end <= 32);
        let mut expected = Frame::new(columns.len(), 1);
        expected.set_theme_component(ThemeComponent::ExplorerTree);
        expected.tint(0, 0, columns.len(), SELECTION);
        let clipped = spacing.ellipsize("很长的文件名称-for-comparison.rs", 16);
        assert!(clipped.ends_with('…'));
        let label_width = spacing.columns(&clipped);
        expected.label(0, 0..label_width, &clipped, ACCENT, &spacing);
        expected.label(
            0,
            label_width..columns.len(),
            " M [2处] [x]",
            TEXT,
            &spacing,
        );
        assert!(
            preview == expected,
            "the viewport edge must elide only the name, keeping the markers"
        );
    }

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
            manager.key("j", None);
            if expanded {
                manager.key("enter", None);
                manager.key("j", None);
            }
            let mut rows = rows(expanded);
            for row in &mut rows {
                row.depth += 1;
            }
            rows.insert(
                0,
                Row {
                    text: project.path().file_name().unwrap().to_string_lossy().into(),
                    expanded: Some(true),
                    ..Row::default()
                },
            );
            let tree = tree(&rows).unwrap();
            let selected = 1 + usize::from(expanded);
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
                        if tree_row.id() == 0 {
                            // The project's configured root scrolls with the rest of the tree.
                            let slot = tree_row.content_columns(body.w.saturating_sub(1), 6);
                            actual.tree_row(y, &tree_row, slot, |frame, slot| {
                                frame.label(y, slot, &rows[0].text, crate::ui::theme::GOLD, &spacing);
                            });
                            continue;
                        }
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
        let tree = GridTree::from_preorder([(0, 0)]);
        let (_, tree_row) = tree.visible_rows(0, 1).next().unwrap();
        let mut actual = Frame::new(24, 1);
        paint_row(&mut actual, 0, 24, &row, &tree_row, Some(true), &spacing);
        let mut expected = Frame::new(24, 1);
        expected.tint(0, 0, 24, SELECTION);
        expected.icon(
            1,
            0,
            EntryIcon::for_path(Path::new("src/very-long-name.rs"), false, false).image(),
        );
        expected.label(0, 3..13, "very-long…", ACCENT, &spacing);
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
        let tree = GridTree::from_preorder([(0, 0)]);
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
