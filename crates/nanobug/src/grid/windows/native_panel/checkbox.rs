//! Adapt plugin checkbox states to the host's shared Canvas component and tree geometry.

use super::{Frame, TextSpacing, file_tree};
use crate::ui::components::{
    grid_checkbox::{CheckState, GridCheckbox},
    grid_tree::TreeRow,
};
use nanobug_plugin_sdk::panel::{CheckState as State, Row};

/// Additional quarter-column gap between a leading checkbox and the following file/directory icon.
pub(super) const ICON_GAP: usize = crate::ui::text::UNITS_PER_COLUMN / 4;

/// Find the control's full hit target using the same width and row geometry as the painter.
pub(super) fn columns(
    width: usize,
    row: &Row,
    tree: &TreeRow<'_>,
    spacing: &TextSpacing,
) -> Option<std::ops::Range<usize>> {
    row.checkbox?;
    if row.file.is_some() {
        return file_tree::checkbox_columns(width, row, tree, spacing);
    }
    let slot = tree.content_columns(width, 6);
    let column = slot.start.max(1);
    let end = if row.current && width > 1 {
        width.saturating_sub(2)
    } else {
        slot.end
    };
    (end.saturating_sub(column) >= GridCheckbox::COLUMNS)
        .then_some(column..column + GridCheckbox::COLUMNS)
}

/// Paint `state` at a frame cell; `enabled` controls opacity without altering selection semantics.
pub(super) fn paint(frame: &mut Frame, column: usize, row: usize, state: State, enabled: bool) {
    frame.checkbox(
        column,
        row,
        GridCheckbox {
            enabled,
            state: match state {
                State::Unchecked => CheckState::Unchecked,
                State::Checked => CheckState::Checked,
                State::Mixed => CheckState::Mixed,
            },
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{
        render::Metrics,
        windows::native_panel::{Effect, NativePanel},
    };
    use gpui::{FontId, NoopTextSystem, point, px};
    use nanobug_plugin_sdk::panel::Panel;
    use serde_json::json;
    use std::sync::Arc;

    /// A checkbox click is separate from row activation, even when the row is a directory.
    #[test]
    fn checkbox_click_does_not_expand_or_activate_and_disabled_is_inert() {
        let frame: Panel = serde_json::from_value(json!({
            "id":"checks", "focus":"files", "layout":{"type":"pane","id":"files"},
            "panes":[{"id":"files","title":"Files","content":{"type":"list", "on_select":"preview", "rows":[
                {"id":"dir","text":"src","expanded":true,"checkbox":"mixed"},
                {"id":"file","depth":1,"file":{"path":"src/file.rs","decoration":"M"},"checkbox":"checked"}
            ]}, "bindings":[{"key":"Checkbox","action":"toggle"},{"key":"Click","action":"expand"},
                {"key":"DoubleClick","action":"activate"}]}]
        })).unwrap();
        frame.validate().unwrap();
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let metrics = Metrics {
            origin: point(px(0.), px(0.)),
            cw: 9.,
            lh: 20.,
            font_size: 16.,
        };
        let mut panel = NativePanel::new(&frame, 1, "");
        panel.layout(super::super::Rect {
            w: 40,
            h: 10,
            ..Default::default()
        });
        let body = panel.body_area("files").unwrap();
        for index in 0..2 {
            let nanobug_plugin_sdk::panel::Content::List { rows, .. } =
                &panel.frame.panes[0].content
            else {
                panic!()
            };
            let tree = panel.panes["files"]
                .tree
                .as_ref()
                .unwrap()
                .visible_rows(index, 1)
                .next()
                .unwrap()
                .1;
            let columns = columns(body.w, &rows[index], &tree, &spacing).unwrap();
            // The right half of the larger square must remain a control click, not activate the row.
            let position = metrics.at(
                (body.x + columns.end - 1) as f32 + 0.5,
                (body.y + index) as f32 + 0.5,
            );
            let effects = panel.press(position, 1, metrics, &spacing, 0.);
            assert_eq!(effects.len(), 1);
            assert!(
                matches!(&effects[0], Effect::Action { action, argument, .. }
                if action == "toggle" && argument["id"] == if index == 0 { "dir" } else { "file" })
            );
            let Effect::Action {
                pane,
                action,
                argument,
            } = &effects[0]
            else {
                panic!()
            };
            assert!(panel.selected_checkbox(pane, action, argument));
            assert!(!panel.selected_checkbox(pane, "expand", argument));
            assert!(!panel.selected_checkbox(pane, action, &json!({"id":"other"})));
            assert!(panel.press(position, 2, metrics, &spacing, 0.).is_empty());
            let nanobug_plugin_sdk::panel::Content::List { rows, .. } =
                &mut panel.frame.panes[0].content
            else {
                panic!()
            };
            rows[index].disabled = true;
            assert!(panel.press(position, 1, metrics, &spacing, 0.).is_empty());
        }
    }
}
