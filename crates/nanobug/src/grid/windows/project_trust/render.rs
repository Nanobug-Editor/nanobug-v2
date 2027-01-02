use super::*;
use crate::{
    grid::render::{Frame, LabelStyle},
    ui::theme::{ACCENT, FOOTER_BLUE, GOLD, MUTED, SELECTION, TEXT},
};
use nanobug::filesystem::display_path;
use nanobug::i18n::text;
use std::path::Path;

/// Right align a short value without obscuring it with a long label or file name.
fn pair(
    frame: &mut Frame,
    y: usize,
    slot: Range<usize>,
    label: &str,
    value: &str,
    ink: u32,
    spacing: &TextSpacing,
) {
    let x = slot
        .end
        .saturating_sub(spacing.columns(value))
        .max(slot.start);
    let width = x.saturating_sub(slot.start + 1);
    frame.label(
        y,
        slot.start..slot.start + width,
        &spacing.ellipsize_start(label, width),
        TEXT,
        spacing,
    );
    frame.label(y, x..slot.end, value, ink, spacing);
}

fn path(frame: &mut Frame, row: usize, slot: Range<usize>, value: &Path, spacing: &TextSpacing) {
    // Keep the volume and the final folder visible, including when a deep path wraps.
    let value = display_path(value);
    let split = spacing
        .fitting_cells(&value, slot.len() * crate::ui::text::UNITS_PER_COLUMN)
        .last()
        .map_or(0, |cell| cell.byte + cell.text.len());
    frame.label(row, slot.clone(), &value[..split], FOOTER_BLUE, spacing);
    if split < value.len() {
        frame.label(
            row + 1,
            slot.clone(),
            &spacing.ellipsize_start(&value[split..], slot.len()),
            FOOTER_BLUE,
            spacing,
        );
    }
}

fn section(frame: &mut Frame, rect: Rect, title: &str, color: u32, spacing: &TextSpacing) {
    frame.section_border(rect, color, |frame, slot| {
        frame.label(rect.y, slot, title, color, spacing)
    });
}

impl Layout {
    pub(in crate::grid) fn draw<'a>(
        &self,
        status: &ProjectTrust,
        projects: impl Iterator<Item = &'a ProjectTrust>,
        waiting: bool,
        back: &str,
        confirm: &str,
        spacing: &TextSpacing,
    ) -> Frame {
        let mut frame = Frame::new(self.area.w, self.area.h);
        let (title, hint) = match self.page {
            Page::First => ("project_trust.title", "project_trust.first_hint"),
            Page::Manage => ("project_trust.manage", "project_trust.manage_hint"),
            Page::Confirm(_) => ("project_trust.confirm", "project_trust.confirm_hint"),
        };
        frame.border(text(title), true, false, spacing);
        let slot = 2..self.area.w.saturating_sub(2);
        match self.page {
            Page::First => {
                frame.label(1, slot.clone(), text("project_trust.ask"), TEXT, spacing);
                path(&mut frame, 2, slot.clone(), &status.root, spacing);
                let [left, right] = self.sections;
                section(
                    &mut frame,
                    left,
                    text("project_trust.restricted"),
                    ACCENT,
                    spacing,
                );
                section(
                    &mut frame,
                    right,
                    text("project_trust.trust_title"),
                    MUTED,
                    spacing,
                );
                for (i, (a, b)) in [
                    ("project_trust.browse", "project_trust.run"),
                    ("project_trust.highlight", "project_trust.format"),
                    ("project_trust.paused", "project_trust.risk"),
                ]
                .into_iter()
                .enumerate()
                {
                    if i + 3 >= left.h {
                        continue;
                    }
                    frame.label(
                        left.y + 1 + i,
                        inner(left),
                        text(a),
                        if i == 2 { MUTED } else { TEXT },
                        spacing,
                    );
                    frame.label(
                        right.y + 1 + i,
                        inner(right),
                        text(b),
                        if i == 2 { GOLD } else { TEXT },
                        spacing,
                    );
                }
            }
            Page::Manage => self.management(&mut frame, status, spacing),
            Page::Confirm(choice) => self.preview(&mut frame, choice, status, projects, spacing),
        }
        let y = self.area.h.saturating_sub(2);
        let end = self
            .actions
            .buttons()
            .iter()
            .filter(|b| b.row == y)
            .map(|b| b.columns.start.saturating_sub(1))
            .min()
            .unwrap_or(slot.end);
        frame.styled_label(
            y,
            slot.start..end,
            &nanobug::i18n::format(hint, &[("back", &back), ("confirm", &confirm)]),
            TEXT,
            spacing,
            LabelStyle::Dimmed,
        );
        for (index, button) in self.actions.buttons().iter().enumerate() {
            let ink = if waiting {
                MUTED
            } else if index == 0 {
                if self.page != Page::Manage {
                    frame.tint(
                        button.row,
                        button.columns.start,
                        button.columns.end,
                        SELECTION,
                    );
                }
                ACCENT
            } else if matches!(self.page, Page::Confirm(_)) {
                GOLD
            } else {
                TEXT
            };
            frame.button_enabled(button.row, button, ink, spacing, !waiting);
        }
        frame
    }

    fn management(&self, frame: &mut Frame, status: &ProjectTrust, spacing: &TextSpacing) {
        let slot = 2..self.area.w.saturating_sub(2);
        let state = if status.trusted {
            "project_trust.trusted"
        } else {
            "project_trust.restricted"
        };
        let source = if status.explicit {
            "project_trust.explicit"
        } else if status.trusted_directory.is_some() {
            "project_trust.inherited"
        } else {
            "project_trust.undecided"
        };
        let color = if status.trusted { ACCENT } else { GOLD };
        let start = slot
            .end
            .saturating_sub(spacing.columns(text(source)))
            .max(slot.start);
        frame.label(1, slot.start..start, text(state), color, spacing);
        frame.label(1, start..slot.end, text(source), MUTED, spacing);
        path(frame, 2, slot, &status.root, spacing);
        let [current, rule] = self.sections;
        if current.h >= 3 {
            section(
                frame,
                current,
                text("project_trust.current"),
                MUTED,
                spacing,
            );
        }
        if current.h >= 6 {
            pair(
                frame,
                5,
                inner(current),
                text("project_trust.safe"),
                text("project_trust.available"),
                ACCENT,
                spacing,
            );
        }
        if current.h >= 5 {
            pair(
                frame,
                if current.h >= 6 { 6 } else { 5 },
                inner(current),
                text("project_trust.native"),
                text(if status.trusted {
                    "project_trust.available"
                } else {
                    "project_trust.unavailable"
                }),
                color,
                spacing,
            );
        }
        if current.h >= 4 {
            frame.label(
                4 + (current.h - 3).min(3),
                inner(current),
                text("project_trust.risk"),
                MUTED,
                spacing,
            );
        }
        section(frame, rule, text("project_trust.rule"), MUTED, spacing);
        if let Some(dir) = status.trusted_directory.as_ref().or(status.parent.as_ref()) {
            let trusted = status.trusted_directory.is_some();
            pair(
                frame,
                rule.y + 1,
                inner(rule),
                &display_path(dir),
                text(if trusted {
                    "project_trust.trusted"
                } else {
                    "project_trust.undecided"
                }),
                if trusted { ACCENT } else { MUTED },
                spacing,
            );
        } else {
            frame.label(
                rule.y + 1,
                inner(rule),
                text("project_trust.none"),
                MUTED,
                spacing,
            );
        }
        let end = self
            .actions
            .buttons()
            .iter()
            .find(|b| b.row == rule.y + 2)
            .map_or(inner(rule).end, |b| b.columns.start.saturating_sub(1));
        frame.label(
            rule.y + 2,
            inner(rule).start..end,
            text("project_trust.priority"),
            MUTED,
            spacing,
        );
    }

    fn preview<'a>(
        &self,
        frame: &mut Frame,
        choice: TrustChoice,
        status: &ProjectTrust,
        projects: impl Iterator<Item = &'a ProjectTrust>,
        spacing: &TextSpacing,
    ) {
        use TrustChoice::*;
        let (question, scope, effect) = match choice {
            ParentDirectory => (
                "project_trust.ask_parent",
                status.parent.as_ref(),
                "project_trust.parent_effect",
            ),
            RemoveTrustedDirectory => (
                "project_trust.ask_remove",
                status.trusted_directory.as_ref(),
                "project_trust.remove_effect",
            ),
            InheritDirectory => (
                "project_trust.ask_inherit",
                Some(&status.root),
                "project_trust.inherit_effect",
            ),
            _ => unreachable!(),
        };
        let Some(scope) = scope else { return };
        let slot = 2..self.area.w.saturating_sub(2);
        frame.label(1, slot.clone(), text(question), GOLD, spacing);
        path(frame, 2, slot.clone(), scope, spacing);
        frame.label(4, slot.clone(), text(effect), TEXT, spacing);
        let area = self.sections[0];
        section(frame, area, text("project_trust.affected"), MUTED, spacing);
        let mut affected: Vec<_> = projects
            .filter(|p| {
                if choice == InheritDirectory {
                    p.root == status.root
                } else {
                    p.root.starts_with(scope)
                }
            })
            .collect();
        affected.sort_by_key(|p| (p.root != status.root, &p.root));
        affected.dedup_by_key(|p| &p.root);
        let rows = area.h.saturating_sub(2);
        for (i, project) in affected.iter().take(rows).enumerate() {
            let y = area.y + 1 + i;
            if i + 1 == rows && affected.len() > rows {
                let more = i18n::format(
                    "project_trust.more",
                    &[("count", &(affected.len() - i).to_string())],
                );
                frame.label(y, inner(area), &more, MUTED, spacing);
                break;
            }
            let (key, ink) = if project.explicit && choice != InheritDirectory {
                (
                    if project.trusted {
                        "project_trust.still_trusted"
                    } else {
                        "project_trust.still_restricted"
                    },
                    MUTED,
                )
            } else if choice == RemoveTrustedDirectory
                && project.trusted_directory.as_ref() == Some(scope)
                && project.outer_directory.is_none()
            {
                ("project_trust.will_restrict", GOLD)
            } else {
                ("project_trust.will_inherit", ACCENT)
            };
            let name = project
                .root
                .strip_prefix(scope)
                .ok()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(&project.root);
            pair(
                frame,
                y,
                inner(area),
                &display_path(name),
                text(key),
                ink,
                spacing,
            );
        }
        let note = if choice == InheritDirectory {
            i18n::format(
                "project_trust.source",
                &[(
                    "path",
                    &display_path(status.trusted_directory.as_ref().unwrap()),
                )],
            )
        } else {
            text("project_trust.priority").to_string()
        };
        frame.label(area.y + area.h, slot, &note, MUTED, spacing);
    }
}
