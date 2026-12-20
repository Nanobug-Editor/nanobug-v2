//! Project trust belongs to the editor. Keep prompt layout, choices and input together.
mod render;
#[cfg(test)]
mod tests;

use crate::{
    grid::render::Rect,
    ui::{
        components::{
            grid_confirm::{ButtonAlign, ConfirmButton, GridConfirm},
            grid_dialog::GridDialog,
            grid_shortcut::GridShortcut,
        },
        text::TextSpacing,
    },
};
use nanobug::{
    i18n,
    plugins::session::{ProjectTrust, TrustChoice},
};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::grid) enum Page {
    First,
    Manage,
    Confirm(TrustChoice),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::grid) enum Choice {
    Save(TrustChoice),
    Review(TrustChoice),
    Close,
}

/// Every control is measured once for painting and both input methods.
pub(in crate::grid) struct Layout {
    area: Rect,
    page: Page,
    sections: [Rect; 2],
    buttons: Vec<ConfirmButton<Choice>>,
}

fn inner(rect: Rect) -> Range<usize> {
    rect.x + 2..(rect.x + rect.w).saturating_sub(2)
}

impl Page {
    pub(in crate::grid) fn area(self, viewport: Rect) -> Rect {
        let height = match self {
            Self::First if viewport.w < 92 && viewport.h >= 19 => 19,
            Self::First => 13,
            Self::Manage => 17,
            Self::Confirm(_) => 16,
        };
        GridDialog::new(viewport).centered(92, height)
    }
}

impl Layout {
    pub(in crate::grid) fn new(
        area: Rect,
        page: Page,
        status: &ProjectTrust,
        spacing: &TextSpacing,
    ) -> Self {
        use Choice::*;
        use TrustChoice::*;
        let mut layout = Self {
            area,
            page,
            sections: [Rect::default(); 2],
            buttons: Vec::new(),
        };
        let width = area.w.saturating_sub(4);
        let footer = area.h.saturating_sub(2);
        let mut row = |y: usize, columns: Range<usize>, choices: &[(Choice, &'static str)]| {
            let captions = choices
                .iter()
                .map(|&(choice, key)| (choice, GridShortcut::localized_button(i18n::text(key))));
            let mut slots =
                GridConfirm::new(captions).slots(columns, ButtonAlign::Start, 2, spacing);
            for button in &mut slots {
                button.row = y;
            }
            layout.buttons.extend(slots);
        };
        match page {
            Page::First => {
                let stacked = area.h == 19;
                let w = if stacked {
                    width
                } else {
                    width.saturating_sub(2) / 2
                };
                let h = if stacked {
                    6
                } else {
                    area.h.saturating_sub(6).clamp(3, 7)
                };
                let left = Rect { x: 2, y: 4, w, h };
                let right = if stacked {
                    Rect { y: 11, ..left }
                } else {
                    Rect { x: 4 + w, ..left }
                };
                layout.sections = [left, right];
                row(
                    (left.y + h - 2).min(footer),
                    inner(left),
                    &[(Save(Restricted), "project_trust.open_restricted")],
                );
                row(
                    (right.y + h - 2).min(footer),
                    inner(right),
                    &[(Save(Project), "project_trust.project")],
                );
            }
            Page::Manage => {
                let rule = Rect {
                    x: 2,
                    y: footer.saturating_sub(4),
                    w: width,
                    h: 4,
                };
                let current = Rect {
                    x: 2,
                    y: 4,
                    w: width,
                    h: rule.y.saturating_sub(4),
                };
                layout.sections = [current, rule];
                let mut actions = vec![if status.trusted {
                    (Save(Restricted), "project_trust.restrict")
                } else {
                    (Save(Project), "project_trust.project")
                }];
                if !status.decided {
                    actions.insert(0, (Save(Restricted), "project_trust.restrict"));
                }
                if status.explicit && status.trusted_directory.is_some() {
                    actions.push((Review(InheritDirectory), "project_trust.inherit"));
                }
                row(rule.y.saturating_sub(2).max(4), inner(current), &actions);
                let rule_action = if status.trusted_directory.is_some() {
                    Some((
                        Review(RemoveTrustedDirectory),
                        "project_trust.remove_directory",
                    ))
                } else {
                    status
                        .parent
                        .as_ref()
                        .map(|_| (Review(ParentDirectory), "project_trust.directory"))
                };
                if let Some(action) = rule_action {
                    let columns = inner(rule);
                    let button = GridShortcut::localized_button(i18n::text(action.1));
                    row(
                        rule.y + 2,
                        columns
                            .end
                            .saturating_sub(button.columns(spacing))
                            .max(columns.start)..columns.end,
                        &[action],
                    );
                }
                let end = area.w.saturating_sub(2);
                let close = GridShortcut::localized_button(i18n::text("project_trust.close"));
                row(
                    footer,
                    end.saturating_sub(close.columns(spacing))..end,
                    &[(Close, "project_trust.close")],
                );
            }
            Page::Confirm(choice) => {
                let y = footer.saturating_sub(1);
                layout.sections[0] = Rect {
                    x: 2,
                    y: 5,
                    w: width,
                    h: y.saturating_sub(6),
                };
                let key = match choice {
                    ParentDirectory => "project_trust.yes_parent",
                    RemoveTrustedDirectory => "project_trust.yes_remove",
                    InheritDirectory => "project_trust.yes_inherit",
                    _ => unreachable!(),
                };
                row(
                    y,
                    2..2 + width,
                    &[(Close, "project_trust.cancel"), (Save(choice), key)],
                );
            }
        }
        // Never bind an invisible approval action after resizing the window.
        layout.buttons.retain(|button| {
            button.row > 0 && button.row < area.h.saturating_sub(1) && !button.columns.is_empty()
        });
        layout
    }

    pub(in crate::grid) fn key(&self, key: &str) -> Option<Choice> {
        match key {
            "escape" => Some(Choice::Close),
            "enter" | "return" if self.page != Page::Manage => Some(Choice::Close),
            _ => self
                .buttons
                .iter()
                .find(|b| b.caption.matches(key))
                .map(|b| b.action),
        }
    }

    pub(in crate::grid) fn hit(&self, x: usize, y: usize) -> Option<Choice> {
        if !self.area.contains(x, y) {
            return None;
        }
        self.buttons
            .iter()
            .find(|b| b.row == y - self.area.y && b.columns.contains(&(x - self.area.x)))
            .map(|b| b.action)
    }
}
