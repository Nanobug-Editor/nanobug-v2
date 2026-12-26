//! Use the settings popover layers and shared shortcuts for a destructive policy decision.
use super::{Action, GridShortcut, Settings};
use crate::{
    grid::render::{Frame, GridLayer, Metrics, OutlineStyle, Rect},
    ui::{
        components::grid_confirm::{ButtonAlign, GridConfirm},
        text::TextSpacing,
        theme::{ACCENT, TEXT},
    },
};
use gpui::{App, Bounds, KeyDownEvent, Pixels};
use nanobug::i18n;

fn choices() -> GridConfirm<Action> {
    GridConfirm::new([
        (
            Action::DismissCleanup,
            GridShortcut::localized_button(i18n::text("settings.cancel")),
        ),
        (
            Action::AcceptCleanup,
            GridShortcut::localized_button(i18n::text("file_history.settings_accept")),
        ),
    ])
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
    pub(in crate::grid) fn show_cleanup(&mut self, lines: Option<[String; 2]>) {
        self.clear_editor();
        self.cleanup = lines;
    }

    pub(super) fn confirmation_key(&self, event: &KeyDownEvent) -> Option<Action> {
        let key = &event.keystroke;
        if event.is_held
            || key.modifiers.control
            || key.modifiers.platform
            || key.modifiers.function
        {
            return None;
        }
        if matches!(key.key.as_str(), "enter" | "escape") {
            Some(Action::DismissCleanup)
        } else {
            choices().key(&key.key)
        }
    }

    pub(super) fn confirmation_click(
        &self,
        area: Rect,
        col: usize,
        row: usize,
        spacing: &TextSpacing,
    ) -> Option<Action> {
        let (_, body) = geometry(area)?;
        if !body.contains(col, row) || row != body.y + body.h - 1 {
            return None;
        }
        GridConfirm::hit(
            &choices().slots(1..body.w, ButtonAlign::Start, 2, spacing),
            col - body.x,
        )
    }

    pub(super) fn refresh_confirmation(&self, area: Rect, spacing: &TextSpacing, cx: &mut App) {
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
        for button in choices().slots(1..body.w, ButtonAlign::Start, 2, spacing) {
            content.button(
                body.h - 1,
                &button,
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
