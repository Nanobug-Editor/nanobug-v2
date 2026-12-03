//! Keep native comparison rows coupled to the exact live result before asynchronous callbacks.

use super::*;
use nanobug_plugin_sdk::panel::TextPresentation;

impl NativePanel {
    /// Recompute an editable comparison after local input; unknown projections fall back to real lines.
    pub(super) fn refresh_edited_projection(&mut self) {
        let group = self
            .frame
            .panes
            .iter()
            .find(|pane| pane.id == self.focus)
            .and_then(|pane| match &pane.content {
                Content::Text { document } => document.presentation.scroll_group.clone(),
                _ => None,
            });
        if let Some(group) = group
            && self.realign_comparison_group(&group)
        {
            if let Some(state) = self.panes.get_mut(&self.focus) {
                state.reveal_pending = true;
            }
            return;
        }
        // Arbitrary guest projections cannot be transformed without knowing their mapping semantics.
        // Showing physical lines is safe until the guest publishes a matching text revision.
        if let Some(pane) = self
            .frame
            .panes
            .iter_mut()
            .find(|pane| pane.id == self.focus)
            && let Content::Text { document } = &mut pane.content
            && let Some(editor) = self
                .panes
                .get_mut(&self.focus)
                .and_then(|state| state.editor.as_mut())
        {
            document.presentation = TextPresentation::default();
            editor.set_native_presentation(document.presentation.clone());
        }
    }

    /// Rebuild `group` only when it is an ordered source/editable-result/source comparison.
    /// All three texts are read from native documents, never a potentially stale guest echo.
    pub(super) fn realign_comparison_group(&mut self, group: &str) -> bool {
        let columns: Vec<_> = self
            .frame
            .panes
            .iter()
            .filter_map(|pane| match &pane.content {
                Content::Text { document }
                    if document.presentation.scroll_group.as_deref() == Some(group) =>
                {
                    Some((pane.id.clone(), document.read_only))
                }
                _ => None,
            })
            .collect();
        if columns.len() != 3 || !columns[0].1 || columns[1].1 || !columns[2].1 {
            return false;
        }
        let documents: Option<Vec<_>> = columns
            .iter()
            .map(|(id, _)| {
                self.panes
                    .get(id)
                    .and_then(|state| state.editor.as_ref())
                    .map(|editor| editor.vim().doc.text.as_str())
            })
            .collect();
        let Some(documents) = documents else {
            return false;
        };
        let presentations = crate::ui::components::comparison::three_way_presentations(
            documents[0],
            documents[1],
            documents[2],
            group,
        );
        for ((id, _), presentation) in columns.into_iter().zip(presentations) {
            if let Some(editor) = self
                .panes
                .get_mut(&id)
                .and_then(|state| state.editor.as_mut())
            {
                editor.set_native_presentation(presentation.clone());
                if let Some(pane) = self.frame.panes.iter_mut().find(|pane| pane.id == id)
                    && let Content::Text { document } = &mut pane.content
                {
                    // The frame's text remains the guest publication. Updating it locally
                    // would falsely acknowledge an edit before revision-checked save actions.
                    document.presentation = presentation;
                }
            }
        }
        true
    }
}
