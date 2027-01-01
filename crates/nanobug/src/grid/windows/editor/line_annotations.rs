//! Physical-row decorations share the text viewport without changing source bytes or line numbers.
use super::EditorWindow;
use nanobug_plugin_sdk::panel::DocumentAnnotations;

impl EditorWindow {
    pub(in crate::grid) fn set_line_annotations(
        &mut self,
        value: Option<DocumentAnnotations>,
    ) -> bool {
        let same = match (&self.line_annotations, &value) {
            (None, None) => true,
            (Some(old), Some(new)) => {
                old.opening == new.opening
                    && old.revision == new.revision
                    && (old.rows.ptr_eq(&new.rows) || old.rows == new.rows)
            }
            _ => false,
        };
        if same {
            return false;
        }
        self.line_annotations = value;
        self.projection_generation += 1;
        true
    }
    pub(super) fn current_line_annotations(&self) -> Option<&DocumentAnnotations> {
        let doc = &self.vim().doc;
        self.line_annotations.as_ref().filter(|labels| {
            labels.opening == doc.opening
                && labels.revision == doc.revision
                && !labels.rows.is_empty()
        })
    }
    /// Reserve a bounded auxiliary gutter even on narrow panes; code always retains room.
    pub(super) fn annotation_width(&self, available: usize) -> usize {
        if self.current_line_annotations().is_none() {
            0
        } else {
            (available / 3).min(36)
        }
    }
    pub(super) fn line_annotation(&self, line: usize) -> Option<&str> {
        self.current_line_annotations()?
            .rows
            .get(line)
            .map(String::as_str)
    }
}
