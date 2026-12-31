//! Line-local layout and navigation over a JavaScript draft with one shared selection.

use super::*;
use crate::ui::components::grid_text_field::FieldEdit;
use crate::ui::{components::grid_text_field::FieldLayout, text::TextSpacing};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// A visible code line with selection and composition already projected from the full draft.
pub(super) struct CodeLine {
    text: String,
    field: GridTextField,
    composition: Composition,
}

impl CodeLine {
    /// Measure the line in the same slot used by pointer hits and the caret.
    pub(super) fn layout<'a>(&'a self, width: usize, spacing: &TextSpacing) -> FieldLayout<'a> {
        self.field
            .layout(&self.text, &self.composition, width, spacing)
    }
}

/// Find a logical line including an empty final line, without its line separator.
fn line_range(text: &str, line: usize) -> Range<usize> {
    let start = if line == 0 {
        0
    } else {
        text.match_indices('\n')
            .nth(line - 1)
            .map_or(text.len(), |(index, _)| index + 1)
    };
    let end = text[start..]
        .find('\n')
        .map_or(text.len(), |end| start + end);
    start..end
}

/// Resolve the logical line owning a UTF-8 insertion endpoint.
pub(super) fn line_at(text: &str, caret: usize) -> usize {
    text[..caret].bytes().filter(|byte| *byte == b'\n').count()
}

/// Map global selection endpoints to one line while keeping the active caret's direction.
pub(super) fn line(
    text: &str,
    field: Option<&GridTextField>,
    composition: &Composition,
    row: usize,
) -> CodeLine {
    let (display, caret) = field.map_or_else(
        || (std::borrow::Cow::Borrowed(text), 0),
        |field| field.displayed(text, composition),
    );
    let range = line_range(&display, row);
    let mut local = GridTextField::default();
    let text = display[range.clone()].to_owned();
    let point = caret.clamp(range.start, range.end) - range.start;
    if let Some(field) = field.filter(|_| composition.is_empty()) {
        let selection = field.selection(&display);
        let anchor = if caret == selection.start {
            selection.end
        } else {
            selection.start
        };
        local.place(
            &text,
            anchor.clamp(range.start, range.end) - range.start,
            false,
        );
        local.place(&text, point, true);
    } else {
        local.place(&text, point, false);
    }
    CodeLine {
        text,
        field: local,
        composition: Composition::default(),
    }
}

/// Place the shared caret from a click measured within a logical code line.
pub(super) fn place(
    text: &str,
    field: &mut GridTextField,
    row: usize,
    x: f32,
    width: usize,
    spacing: &TextSpacing,
) {
    let range = line_range(text, row);
    let line = line(text, Some(field), &Composition::default(), row);
    let byte = line.layout(width, spacing).byte_at(x, spacing);
    field.place(text, range.start + byte, false);
}

/// Handle code-specific line movement and indentation, leaving ordinary selection editing shared.
pub(super) fn edit(text: &mut String, field: &mut GridTextField, action: Intent) {
    use Intent::{Line, Text};
    use LineEdit::*;
    let caret = field.caret(text);
    let row = line_at(text, caret);
    let range = line_range(text, row);
    match action {
        Line(Newline, _) => {
            let indentation: String = text[range.start..caret]
                .chars()
                .take_while(|ch| matches!(ch, ' ' | '\t'))
                .collect();
            field.insert(text, &format!("\n{indentation}"));
        }
        Line(Indent, _) => {
            field.insert(text, "    ");
        }
        Text(FieldEdit::Home, extend) => field.place(text, range.start, extend),
        Text(FieldEdit::End, extend) => field.place(text, range.end, extend),
        Line(direction, extend) => {
            let step = match direction {
                Previous => -1,
                Next => 1,
                PageUp => -8,
                _ => 8,
            };
            let next = row
                .saturating_add_signed(step)
                .min(text.bytes().filter(|byte| *byte == b'\n').count());
            let target = line_range(text, next);
            let column = text[range.start..caret].graphemes(true).count();
            let byte = text[target.clone()]
                .grapheme_indices(true)
                .nth(column)
                .map_or(target.len(), |(byte, _)| byte);
            field.place(text, target.start + byte, extend);
        }
        Text(edit, extend) => {
            field.apply(text, edit, extend);
        }
        _ => {}
    }
}

impl Settings {
    /// Only the code child owns the active outline while its field has form focus.
    pub(super) fn code_focused(&self) -> bool {
        self.pane == Pane::Form && matches!(self.field().map(|field| &field.kind), Some(Kind::Code))
    }

    /// Read the current visible JavaScript draft, including text still being edited.
    pub(super) fn code_text(&self, index: usize) -> &str {
        if index == self.row
            && let Some(Editor::Code { text, .. }) = &self.editor
        {
            return text;
        }
        self.forms[self.page].draft[index]
            .as_str()
            .unwrap_or_default()
    }

    /// Include preedit line breaks when clamping the independently scrolling code body.
    pub(super) fn code_line_count(&self, index: usize) -> usize {
        if index == self.row
            && let Some(Editor::Code { text, field }) = &self.editor
        {
            return field
                .displayed(text, &self.composition)
                .0
                .bytes()
                .filter(|byte| *byte == b'\n')
                .count()
                + 1;
        }
        self.code_text(index)
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count()
            + 1
    }

    /// Include composed native text when choosing the row followed by smooth scrolling.
    pub(super) fn code_caret_line(&self) -> Option<usize> {
        let Editor::Code { text, field } = self.editor.as_ref()? else {
            return None;
        };
        let (displayed, caret) = field.displayed(text, &self.composition);
        Some(line_at(&displayed, caret))
    }

    /// Return the selected draft text for the workspace's native clipboard action.
    pub(in crate::grid) fn selected_text(&self) -> Option<&str> {
        match self.editor.as_ref()? {
            Editor::Code { text, field } | Editor::Input { text, field } => {
                let selected = field.selection(text);
                (!selected.is_empty()).then(|| &text[selected])
            }
            _ => None,
        }
    }

    /// Remove a copied selection through the same insertion path used by native text.
    pub(in crate::grid) fn cut_selection(&mut self) {
        if self.selected_text().is_some() {
            self.insert_text("");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_navigation_preserves_unicode_and_line_endpoints() {
        let mut text = "const 中文 = 1;\nreturn 中文;\n".to_owned();
        let mut field = GridTextField::default();
        field.place(&text, "const 中".len(), false);
        edit(&mut text, &mut field, Intent::Line(LineEdit::Next, false));
        assert_eq!(field.caret(&text), "const 中文 = 1;\nreturn ".len());
        edit(&mut text, &mut field, Intent::Text(FieldEdit::End, false));
        assert_eq!(field.caret(&text), text.len() - 1);
        edit(&mut text, &mut field, Intent::Line(LineEdit::Next, false));
        assert_eq!(field.caret(&text), text.len());
    }

    #[test]
    fn code_enter_inherits_indent_and_replaces_multiline_selection() {
        let mut text = "    return true;".to_owned();
        let mut field = GridTextField::default();
        edit(
            &mut text,
            &mut field,
            Intent::Line(LineEdit::Newline, false),
        );
        assert_eq!(text, "    return true;\n    ");
        edit(
            &mut text,
            &mut field,
            Intent::Text(FieldEdit::SelectAll, false),
        );
        assert!(field.insert(&mut text, "return false;\n"));
        assert_eq!(text, "return false;\n");
        assert_eq!(line_range(&text, 1), text.len()..text.len());
    }

    #[test]
    fn code_lines_project_a_cross_line_selection_and_native_composition() {
        let text = "const 名 = 1;\nreturn 名;";
        let mut field = GridTextField::default();
        field.place(text, "const ".len(), false);
        field.place(text, "const 名 = 1;\nreturn ".len(), true);
        let first = line(text, Some(&field), &Composition::default(), 0);
        assert_eq!(&first.text[first.field.selection(&first.text)], "名 = 1;");
        let second = line(text, Some(&field), &Composition::default(), 1);
        assert_eq!(
            &second.text[second.field.selection(&second.text)],
            "return "
        );
        let mut composition = Composition::default();
        composition.mark(None, "中文", None);
        let composed = line(text, Some(&field), &composition, 0);
        assert_eq!(composed.text, "const 中文名;");
        assert_eq!(composed.field.caret(&composed.text), "const 中文".len());
        assert_eq!(text, "const 名 = 1;\nreturn 名;");
    }
}
