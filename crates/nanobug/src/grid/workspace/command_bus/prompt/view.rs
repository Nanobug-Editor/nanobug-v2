use super::{CommandPrompt, INPUT_ROW, Rect, TextSpacing, Workspace};
use crate::{
    grid::render::Frame,
    ui::{
        text::UNITS_PER_COLUMN,
        theme::{GOLD, TEXT},
    },
};
use gpui::Context;
use nanobug::{
    commands::{Interaction, Owner, Selection, Type},
    filesystem::display_path,
    i18n,
};

impl CommandPrompt {
    pub(in crate::grid::workspace) fn caret(
        &self,
        area: Rect,
        spacing: &TextSpacing,
    ) -> (f32, f32, f32, bool, bool) {
        let Some(input) = &self.input else {
            return (0., 0., 1., false, false);
        };
        let offset = input.layout(area.w.saturating_sub(4), spacing, |layout| {
            layout.caret_columns()
        });
        (
            (area.x + 2) as f32 + offset,
            (area.y + INPUT_ROW) as f32,
            1.,
            true,
            true,
        )
    }

    /// Never offer confirmation behind an ellipsis. Preserve byte offsets at page boundaries.
    pub(super) fn page(&self, area: Rect, spacing: &TextSpacing) -> (Vec<&str>, Option<usize>) {
        let mut offset = self.pages.last().copied().unwrap_or_default();
        let mut lines = Vec::new();
        let width = area.w.saturating_sub(4) * UNITS_PER_COLUMN;
        while offset < self.details.len() && lines.len() < area.h.saturating_sub(4) {
            let rest = &self.details[offset..];
            let length = spacing
                .fitting_cells(rest, width)
                .last()
                .map_or(0, |cell| cell.byte + cell.text.len());
            lines.push(&rest[..length]);
            offset += length;
            if self.details[offset..].starts_with('\n') {
                offset += 1;
            } else if length == 0 {
                break;
            }
        }
        (lines, (offset < self.details.len()).then_some(offset))
    }
}

/// Keep the registered ID first, including when two commands use the same label.
fn command_heading(id: &str, label: &str) -> String {
    let label = label
        .split(|ch: char| ch.is_control() || ch.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if label.is_empty() || label == id {
        return id.to_owned();
    }
    format!("{id}  ·  {label}")
}

impl Workspace {
    pub(super) fn command_review_details(&self, request: &Interaction) -> String {
        let review = request.review();
        let owner = match &review.owner {
            Owner::Host => i18n::text("command_prompt.host"),
            Owner::Composite(id) if id == &review.id => self
                .command_registry()
                .definition(id)
                .filter(|def| def.owner == review.owner)
                .map_or("", |def| def.name.as_str()),
            Owner::Plugin(name) | Owner::Composite(name) => name.as_str(),
        };
        let heading = command_heading(&review.id, owner);
        // Capture the original label once. A field needs no arguments or review data.
        if !review.missing.is_empty() {
            return heading;
        }
        let target = &review.target;
        let mut scope = i18n::text("command_prompt.global").to_owned();
        if let Some(project) = self
            .projects
            .ordered()
            .find(|p| Some(p.plugin_scope) == target.project)
        {
            scope = display_path(&project.root).into_owned();
            if let Some(pane) = target.pane {
                scope.push_str(&format!("  ·  #{pane}"));
                if let Some(buffer) = project.editor_by_id(pane).and_then(|editor| {
                    editor
                        .buffers()
                        .iter()
                        .find(|b| Some(b.id) == target.buffer)
                }) {
                    let document = buffer.vim.doc.path.as_ref().map_or_else(
                        || format!("#{}", buffer.vim.doc.buffer_number()),
                        |path| {
                            display_path(path.strip_prefix(&project.root).unwrap_or(path))
                                .into_owned()
                        },
                    );
                    scope.push_str(&format!("  ·  {document}"));
                }
            }
            match &target.selection {
                Some(Selection::Text { range, .. } | Selection::Lines { range, .. }) => {
                    scope.push_str(&format!("  ·  {}..{}", range.start, range.end))
                }
                Some(Selection::Block { anchor, cursor }) => {
                    scope.push_str(&format!("  ·  {anchor} × {cursor}"))
                }
                _ => {}
            }
        }
        let reason = if review.causes.is_empty() {
            i18n::text("command_prompt.operation").to_string()
        } else {
            i18n::format(
                "command_prompt.options",
                &[("fields", &review.causes.join(", "))],
            )
        };
        // JSON escapes control characters. Scope and permission labels must also stay on one line.
        let single_line = |value: &str| value.replace(char::is_control, "�");
        let permissions = if review.permissions.is_empty() {
            String::new()
        } else {
            format!(
                "\n{}",
                i18n::format(
                    "command_prompt.permissions",
                    &[("names", &single_line(&review.permissions.join(", ")))]
                )
            )
        };
        format!(
            "{heading}\n{}\n{}{}\n{}",
            single_line(&scope),
            single_line(&reason),
            permissions,
            request.public_arguments()
        )
    }

    pub(in crate::grid::workspace) fn refresh_command_prompt(&self, cx: &mut Context<Self>) {
        let Some((prompt, area)) = self.command_prompt.as_ref().zip(self.command_prompt_area())
        else {
            return;
        };
        let spacing = &self.spacing;
        let title = if prompt.input.is_some() {
            "command_prompt.argument"
        } else {
            "command_prompt.risk"
        };
        let mut frame = Frame::titled(area, i18n::text(title), spacing);
        if CommandPrompt::fits(area) {
            let review = prompt.request.review();
            let slot = 2..area.w - 2;
            if let Some(input) = &prompt.input {
                frame.label(
                    1,
                    slot.clone(),
                    &spacing.ellipsize(&prompt.details, slot.len()),
                    TEXT,
                    spacing,
                );
                let field = &review.missing[0];
                let hint = match &field.kind {
                    Type::Choice(choices) => choices.join(" / "),
                    Type::String => i18n::text("command_prompt.text").into(),
                    Type::Bool => "true / false".into(),
                    Type::Sensitive { .. } => i18n::text("command_prompt.secret").into(),
                    Type::Integer | Type::Unsigned | Type::Number => {
                        i18n::text("command_prompt.number").into()
                    }
                    _ => "JSON".into(),
                };
                let field = format!("{}  ·  {hint}", field.name);
                frame.label(
                    2,
                    slot.clone(),
                    &spacing.ellipsize(&field, slot.len()),
                    GOLD,
                    spacing,
                );
                input.layout(slot.len(), spacing, |layout| {
                    frame.text_field(INPUT_ROW, slot, &layout, spacing)
                });
            } else {
                for (row, line) in prompt.page(area, spacing).0.into_iter().enumerate() {
                    frame.label(row + 1, slot.clone(), line, TEXT, spacing);
                }
            }
            frame.confirm_buttons(
                &prompt.buttons(area, spacing, &self.command_hints()),
                TEXT,
                spacing,
            );
        }
        self.popup_panel
            .update(cx, |panel, cx| panel.set(frame, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::command_heading;

    #[test]
    fn command_headings_keep_the_id_even_when_labels_match_or_span_lines() {
        for label in ["", " \t\n", "user.auth", "  user.auth \r\n"] {
            assert_eq!(command_heading("user.auth", label), "user.auth");
        }
        let label = "项目\r\n  登录\u{2028}测试\0";
        assert_eq!(
            command_heading("user.auth", label),
            "user.auth  ·  项目 登录 测试"
        );
        assert_eq!(
            command_heading("user.other", label),
            "user.other  ·  项目 登录 测试"
        );
    }
}
