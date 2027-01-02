//! Project trust belongs to the editor. Keep prompt layout, choices and input together.
mod render;
#[cfg(test)]
mod tests;

use crate::{
    grid::render::Rect,
    ui::{
        components::{
            grid_confirm::{ConfirmLayout, ConfirmRow, GridConfirm},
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

impl Choice {
    pub(in crate::grid) fn id(self) -> &'static str {
        use TrustChoice::*;
        match self {
            Self::Close => "close",
            Self::Save(Project) => "project",
            Self::Save(Restricted) => "restricted",
            Self::Review(ParentDirectory) => "review_parent",
            Self::Review(RemoveTrustedDirectory) => "review_remove",
            Self::Review(InheritDirectory) => "review_inherit",
            Self::Save(_) => "confirm",
            Self::Review(_) => unreachable!("only directory changes need a second review"),
        }
    }
}

/// Every control is measured once for painting and both input methods.
pub(in crate::grid) struct Layout {
    area: Rect,
    page: Page,
    sections: [Rect; 2],
    /// All visible actions, including the independently positioned section rows.
    actions: ConfirmLayout<Choice>,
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
        key: impl Fn(Choice, &str) -> Option<String>,
    ) -> Self {
        use Choice::*;
        use TrustChoice::*;
        let mut layout = Self {
            area,
            page,
            sections: [Rect::default(); 2],
            actions: ConfirmLayout::new(area),
        };
        let width = area.w.saturating_sub(4);
        let footer = area.h.saturating_sub(2);
        let caption = |choice: Choice, label: &'static str| {
            let label = i18n::text(label);
            GridShortcut::assigned(label, key(choice, label)).button()
        };
        let mut row = |y: usize, columns: Range<usize>, choices: &[(Choice, &'static str)]| {
            // Borders cannot offer approval after the window shrinks.
            if y == 0 || y >= area.h.saturating_sub(1) {
                return;
            }
            let captions = choices
                .iter()
                .map(|&(choice, key)| (choice, caption(choice, key)));
            layout.actions.add(
                &GridConfirm::new(captions),
                ConfirmRow::at(y).columns(columns),
                spacing,
            );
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
                    left.y + h - 2,
                    inner(left),
                    &[(Save(Restricted), "project_trust.open_restricted")],
                );
                row(
                    right.y + h - 2,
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
                // A collapsed section must not move its actions onto the next section.
                if current.h > 0 {
                    row(
                        rule.y.saturating_sub(2).max(current.y),
                        inner(current),
                        &actions,
                    );
                }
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
                if rule.y >= current.y
                    && let Some(action) = rule_action
                {
                    let columns = inner(rule);
                    let button = caption(action.0, action.1);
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
                let close = caption(Close, "project_trust.close");
                row(
                    footer,
                    end.saturating_sub(close.columns(spacing)).max(2)..end,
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
                let affected = layout.sections[0];
                // The row below the affected projects explains the scope of the change.
                if y > affected.y + affected.h {
                    row(
                        y,
                        2..2 + width,
                        &[(Close, "project_trust.cancel"), (Save(choice), key)],
                    );
                }
            }
        }
        layout
    }

    pub(in crate::grid) fn visible_choice(&self, id: &str) -> Option<Choice> {
        if id == "close" {
            return Some(Choice::Close);
        }
        self.actions
            .buttons()
            .iter()
            .find(|button| button.action.id() == id)
            .map(|button| button.action)
    }

    pub(in crate::grid) fn hit(&self, x: usize, y: usize) -> Option<Choice> {
        self.actions.hit((x, y))
    }
}
