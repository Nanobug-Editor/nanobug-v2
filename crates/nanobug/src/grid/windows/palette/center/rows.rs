//! Align names, command IDs and key sequences. A compact list keeps the
//! selected sequence visible even when the identifier is several screens long.
use super::{Assignment, Center, Palette, Row};
use crate::{
    grid::{
        keymap::layer_name,
        render::{Frame, Rect},
    },
    ui::{
        text::TextSpacing,
        theme::{ACCENT, GOLD, MUTED, SELECTION, TEXT},
    },
};
use nanobug::i18n::text;

pub(super) fn review_label(e: &super::Entry) -> String {
    let mut details = vec![
        e.command
            .clone()
            .unwrap_or_else(|| text("diagnosis.unbound").to_owned()),
    ];
    for (name, value) in [
        ("modal", &e.modal),
        ("focus", &e.focus),
        ("mode", &e.mode),
        ("profile", &e.profile),
        ("when", &e.when),
    ] {
        if let Some(v) = value {
            details.push(format!("{name}={v}"));
        }
    }
    if let Some(typing) = e.text {
        details.push(format!("text={typing}"));
    }
    details.join(" · ")
}

fn context(source: &Assignment) -> String {
    let e = &source.entry;
    let mut parts = Vec::new();
    if let Some(layer) = source.layer {
        parts.push(layer_name(layer).to_owned());
    }
    if e.enabled == Some(false) {
        parts.push(text("key_center.muted").into());
    }
    if e.primary {
        parts.push(text("key_center.star").into());
    }
    if let Some(profile) = &e.profile {
        parts.push(profile.clone());
    }
    for label in [&e.modal, &e.focus, &e.mode, &e.when].into_iter().flatten() {
        parts.push(label.clone());
    }
    if let Some(typing) = e.text {
        parts.push(if typing { "text" } else { "!text" }.into());
    }
    parts.join(" · ")
}

fn key_text(row: &Row) -> &str {
    row.keys
        .first()
        .map(String::as_str)
        .unwrap_or_else(|| text("palette.unbound"))
}

impl Palette {
    pub(super) fn center_rows(
        &self,
        area: Rect,
        frame: &mut Frame,
        rows: &mut Frame,
        spacing: &TextSpacing,
    ) {
        let Some(Center::List { records, .. }) = self.center.as_deref() else {
            return;
        };
        let body = self.body(area);
        let first = self.scroll.y().first_cell();
        let visible = self.matches.iter().skip(first).take(body.h + 1);
        let key_width = (body.w / 3).max(26).min(body.w / 2 + 2);
        let start = body.w.saturating_sub(key_width + 1).max(5);
        let name = if start >= 47 {
            (start * 2 / 5).min(32)
        } else {
            start - 1
        };
        for (n, &i) in visible.enumerate() {
            let row = &self.rows[i];
            let source = &records[i];
            let entry = &source.entry;
            let disabled = entry.enabled == Some(false) || row.disabled.is_some();
            let selected = n + first == self.selected;
            if selected {
                rows.tint(n, 0, body.w, SELECTION);
            }
            let title = spacing.ellipsize(&row.title, name.saturating_sub(2));
            rows.label(
                n,
                1..name,
                &title,
                if disabled { MUTED } else { TEXT },
                spacing,
            );
            if name + 2 < start {
                let detail = if row.id.is_empty() {
                    context(source)
                } else {
                    row.id.clone()
                };
                let caption = spacing.ellipsize_start(&detail, start - name - 2);
                rows.label(n, name..start - 2, &caption, MUTED, spacing);
            }
            let marker = if disabled {
                "×"
            } else if entry.primary {
                "★"
            } else if entry.unbind {
                "−"
            } else {
                ""
            };
            rows.label(
                n,
                start - 2..start,
                marker,
                if disabled { MUTED } else { ACCENT },
                spacing,
            );
            let label = spacing.ellipsize(key_text(row), key_width);
            rows.label(
                n,
                start..body.w - 1,
                &label,
                if disabled || row.keys.is_empty() {
                    MUTED
                } else {
                    GOLD
                },
                spacing,
            );
        }
        let slot = 2..area.w - 2;
        if let (Some(row), Some((source, _))) = (self.selected(), self.assignment()) {
            let details = context(source);
            let mut parts = vec![];
            if spacing.columns(key_text(row)) > key_width {
                parts.push(key_text(row));
            }
            if !details.is_empty() {
                parts.push(&details);
            }
            if !row.id.is_empty() && name + 2 >= start {
                parts.push(&row.id);
            }
            if let Some(origin) = &source.origin {
                parts.push(origin);
            }
            let caption = parts.join("   ·   ");
            let caption = spacing.ellipsize(&caption, slot.len());
            frame.label(area.h - 4, slot, &caption, MUTED, spacing);
        } else {
            rows.label(0, 1..body.w - 1, text("key_center.empty"), MUTED, spacing);
        }
    }
}
