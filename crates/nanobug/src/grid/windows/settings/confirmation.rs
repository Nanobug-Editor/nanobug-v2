//! Use the settings popover layers and shared shortcuts for a destructive policy decision.
use super::{Action, GridShortcut, Intent, Legend, Settings};
use crate::{
    grid::render::{Frame, GridLayer, Metrics, OutlineStyle, Rect},
    ui::{
        components::grid_confirm::{ConfirmLayout, ConfirmRow, GridConfirm},
        text::TextSpacing,
        theme::{ACCENT, TEXT},
    },
};
use gpui::{App, Bounds, Pixels};
use nanobug::i18n;

/// Place the cleanup responses for the current `key` bindings on the last row of `body`.
fn choices(body: Rect, key: &Legend, spacing: &TextSpacing) -> ConfirmLayout<Action> {
    GridConfirm::new([
        (
            Action::DismissCleanup,
            GridShortcut::assigned(
                i18n::text("settings.cancel"),
                key(Intent::Host(Action::DismissCleanup)),
            )
            .button(),
        ),
        (
            Action::AcceptCleanup,
            GridShortcut::assigned(
                i18n::text("file_history.settings_accept"),
                key(Intent::Host(Action::AcceptCleanup)),
            )
            .button(),
        ),
    ])
    .layout(body, ConfirmRow::bottom(0).columns(1..body.w), spacing)
}

fn geometry(area: Rect) -> Option<(Rect, Rect)> {
    let w = area.w.min(64);
    let h = 7;
    if w < 6 || area.h < h {
        return None;
    }
    let frame = Rect {
        x: area.x + (area.w - w) / 2,
        y: area.y + (area.h - h) / 2,
        w,
        h,
    };
    Some((
        frame,
        Rect {
            x: frame.x + 1,
            y: frame.y + 1,
            w: w - 2,
            h: h - 2,
        },
    ))
}

impl Settings {
    /// A pending cleanup decision owns every click, including clicks outside its panel.
    pub(in crate::grid) fn confirming_cleanup(&self) -> bool {
        self.cleanup.is_some()
    }

    pub(in crate::grid) fn show_cleanup(&mut self, lines: Option<[String; 2]>) {
        self.clear_editor();
        self.cleanup = lines;
    }

    pub(super) fn confirmation_click(
        &self,
        area: Rect,
        col: usize,
        row: usize,
        spacing: &TextSpacing,
        key: &Legend,
    ) -> Option<Action> {
        let (_, body) = geometry(area)?;
        choices(body, key, spacing).hit((col, row))
    }

    pub(super) fn refresh_confirmation(
        &self,
        area: Rect,
        spacing: &TextSpacing,
        key: &Legend,
        cx: &mut App,
    ) {
        let Some(lines) = &self.cleanup else { return };
        let Some((frame, body)) = geometry(area) else {
            return;
        };
        let mut border = Frame::new(frame.w, frame.h);
        border.hide_theme_background();
        border.outline(
            Rect {
                x: 0,
                y: 0,
                w: frame.w,
                h: frame.h,
            },
            ACCENT,
            OutlineStyle::Solid,
            [],
        );
        let mut content = Frame::new(body.w, body.h);
        content.hide_theme_background();
        content.label(
            0,
            1..body.w,
            i18n::text("file_history.settings_cleanup"),
            ACCENT,
            spacing,
        );
        for (n, line) in lines.iter().enumerate() {
            content.label(n + 1, 1..body.w, line, TEXT, spacing);
        }
        for button in choices(body, key, spacing).buttons() {
            content.button(
                button.row,
                button,
                if button.action == Action::DismissCleanup {
                    ACCENT
                } else {
                    TEXT
                },
                spacing,
            );
        }
        self.panels[3].update(cx, |panel, cx| panel.set(border, cx));
        self.panels[4].update(cx, |panel, cx| panel.set(content, cx));
    }

    pub(super) fn confirmation_layers(
        &self,
        area: Rect,
        metrics: Metrics,
    ) -> Option<(Bounds<Pixels>, [GridLayer; 2])> {
        let (frame, body) = geometry(area)?;
        let layer = |index: usize, rect: Rect| GridLayer {
            panel: self.panels[index].clone(),
            bounds: rect.pixels(metrics),
            clip: None,
            feather: Default::default(),
        };
        Some((frame.pixels(metrics), [layer(3, frame), layer(4, body)]))
    }
}
