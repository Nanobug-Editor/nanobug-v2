//! Resolve legends on publication or keymap replacement, never during an animation frame.
use super::{PopupSource, Workspace};
use crate::grid::{windows::editor::HoverHints, workspace::keymap::Hints};
use nanobug::i18n;
use serde_json::json;

fn key(hints: &Hints<'_>, id: &str) -> String {
    hints.primary(id).unwrap_or_else(|| "—".into())
}

fn directions(hints: &Hints<'_>, id: &str, values: &[&str]) -> String {
    values
        .iter()
        .map(|to| {
            hints
                .primary_for(id, &json!({"to":to}))
                .unwrap_or_else(|| "—".into())
        })
        .collect::<Vec<_>>()
        .join("/")
}

impl Workspace {
    pub(in crate::grid::workspace) fn refresh_hover_hints(&mut self) {
        let Some(hover) = self
            .plugins
            .definition_hover
            .as_ref()
            .filter(|h| h.content.is_some())
        else {
            return;
        };
        let hints = self.hover_hints(matches!(hover.source, PopupSource::Diagnostics(_)));
        if let Some(content) = self
            .plugins
            .definition_hover
            .as_mut()
            .and_then(|h| h.content.as_mut())
        {
            content.hints = hints;
        }
    }

    pub(in crate::grid::workspace) fn hover_hints(&self, diagnostic: bool) -> HoverHints {
        let mut owner = self.shortcut_context();
        owner.focus = "hover";
        owner.modal = Some("hover");
        owner.mode = if diagnostic { "diagnostics" } else { "browse" };
        owner.text = false;
        owner.vim = false;
        owner.vim_position = "";
        let hints = self.command_hints_for(&owner);
        let browse = |label| {
            i18n::format(
                label,
                &[
                    ("back", &key(&hints, "hover.back")),
                    ("focus", &key(&hints, "hover.focus")),
                    (
                        "scroll",
                        &directions(&hints, "hover.scroll", &["down", "up"]),
                    ),
                    (
                        "page",
                        &directions(&hints, "hover.scroll", &["page_up", "page_down"]),
                    ),
                    (
                        "edges",
                        &directions(&hints, "hover.scroll", &["first", "last"]),
                    ),
                ],
            )
        };
        let short = browse(if diagnostic {
            "editor.hover_close_hint"
        } else {
            "editor.hover_focus_hint"
        });
        let long = browse(if diagnostic {
            "editor.hover_scroll_hint"
        } else {
            "editor.hover_browse_hint"
        });
        owner.mode = "read";
        let reader = self.command_hints_for(&owner);
        let read = i18n::format(
            "editor.hover_read_hint",
            &[
                ("back", &key(&reader, "hover.back")),
                ("close", &key(&reader, "hover.close")),
                (
                    "move",
                    &directions(&reader, "hover.move", &["left", "down", "up", "right"]),
                ),
                ("find", &key(&reader, "hover.search")),
                ("link", &key(&reader, "hover.open_link")),
                (
                    "matches",
                    &format!(
                        "{}/{}",
                        key(&reader, "hover.previous"),
                        key(&reader, "hover.next")
                    ),
                ),
            ],
        );
        HoverHints {
            short: short.into(),
            long: long.into(),
            read: read.into(),
        }
    }
}
