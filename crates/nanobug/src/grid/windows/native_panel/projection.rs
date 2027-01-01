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
        let automatic=self.frame.panes.iter().any(|pane|matches!(&pane.content,Content::Text{document} if document.presentation.scroll_group.as_deref()==Some(group)&&document.presentation.host_compare));
        let two = columns.len() == 2 && columns[1].1 && (!columns[0].1 || automatic);
        if !two && (columns.len() != 3 || !columns[0].1 || columns[1].1 || !columns[2].1) {
            return false;
        }
        if two {
            // Placeholder editors have no comparison identity until all opaque sources are attached.
            if self.frame.panes.iter().any(|pane| matches!(&pane.content, Content::Text { document }
                if document.presentation.scroll_group.as_deref()==Some(group) &&
                    (document.binding.is_some_and(|handle|self.panes[&pane.id].bound_handle!=Some(handle)) ||
                     document.binding.is_none() && document.snapshot.is_some_and(|snapshot|self.panes[&pane.id].snapshot!=Some(snapshot))))) {
                return false;
            }
            let (Some(new), Some(old)) = (
                self.panes
                    .get(&columns[0].0)
                    .and_then(|state| state.editor.as_ref()),
                self.panes
                    .get(&columns[1].0)
                    .and_then(|state| state.editor.as_ref()),
            ) else {
                return false;
            };
            if self.panes[&columns[0].0].bound_handle.is_none() && !automatic {
                return false;
            }
            let versions = [
                (new.vim().doc.opening, new.vim().doc.revision),
                (old.vim().doc.opening, old.vim().doc.revision),
            ];
            if self
                .hunks
                .get(group)
                .is_some_and(|ready| ready.versions == versions)
                || self.comparisons.contains(group, versions)
            {
                return true;
            }
            self.comparisons.queue(super::projection_worker::Job {
                name: group.into(),
                columns: [columns[0].0.clone(), columns[1].0.clone()],
                versions,
                texts: [
                    new.vim().doc.content_snapshot(),
                    old.vim().doc.content_snapshot(),
                ],
            });
            return true;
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
        let presentations: Vec<_> = crate::ui::components::comparison::three_way_presentations(
            documents[0],
            documents[1],
            documents[2],
            group,
        )
        .into();
        for ((id, _), mut presentation) in columns.into_iter().zip(presentations) {
            presentation.annotations = self
                .frame
                .panes
                .iter()
                .find_map(|pane| (pane.id == id).then_some(&pane.content))
                .and_then(|content| match content {
                    Content::Text { document } => document.presentation.annotations.clone(),
                    _ => None,
                });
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
