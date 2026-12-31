//! Render and hit-test the same live command shortcuts, including remapped ones.
use super::super::Buttons;
use super::{Op, Palette};
use crate::{
    grid::render::Rect,
    ui::{
        components::{
            grid_button_row::{BorrowedButtonRow, BorrowedButtonSlot, ButtonAlign},
            grid_shortcut::GridShortcut,
        },
        text::TextSpacing,
    },
};
use nanobug::i18n::text;

pub(super) fn plain(label: &'static str) -> String {
    let s = text(label);
    s.split_once("(&")
        .map_or(s, |(before, _)| before.trim_end())
        .replace('&', "")
}

pub(in crate::grid) struct Captions(Vec<(Op, &'static str, String, Option<String>)>);

impl Captions {
    pub(in crate::grid) fn from_keys(mut key: impl FnMut(Op) -> Option<String>) -> Self {
        Self(
            Op::SHORTCUTS
                .iter()
                .copied()
                .chain([
                    (Op::Search, "key_center.switch"),
                    (Op::More, "transfer.batch"),
                    (Op::Confirm, "transfer.approve"),
                    (Op::Confirm, "transfer.link"),
                    (Op::Save, "key_center.save"),
                    (Op::Replace, "composites.replace"),
                    (Op::Add, "composites.step_button"),
                    (Op::Unbind, "composites.unbind"),
                    (Op::Confirm, "composites.keep"),
                    (Op::Confirm, "composites.restore"),
                    (Op::Confirm, "composites.delete"),
                ])
                .map(|(op, label)| (op, label, plain(label), key(op)))
                .collect(),
        )
    }
    fn key(&self, op: Op) -> Option<&str> {
        self.0
            .iter()
            .find(|(o, _, _, _)| *o == op)
            .and_then(|(_, _, _, k)| k.as_deref())
    }
    fn button(&self, op: Op, label: &'static str) -> GridShortcut<'_> {
        if matches!(op, Op::Save | Op::Search) {
            return GridShortcut::localized_button(text(label));
        }
        let Some((_, _, title, assigned)) = self
            .0
            .iter()
            .find(|(item, name, _, _)| *item == op && *name == label)
        else {
            return GridShortcut::localized_button(text(label));
        };
        let Some(keys) = assigned.as_deref() else {
            return GridShortcut::menu(title, None).button();
        };
        if keys.chars().count() == 1 {
            GridShortcut::menu(title, keys.chars().next()).button()
        } else {
            GridShortcut::physical("", title, keys, "")
        }
    }
}
impl Palette {
    fn open_label(&self) -> &'static str {
        if self.selected().is_some_and(|row| row.disabled.is_some()) {
            "key_center.repair"
        } else {
            "key_center.edit"
        }
    }

    pub(super) fn controls<'b>(
        &self,
        area: Rect,
        buttons: &'b Buttons,
        spacing: &TextSpacing,
    ) -> Vec<BorrowedButtonSlot<'b, Op>> {
        use Op::*;
        let mut slots = vec![];
        let mut append = |row, choices: &[(Op, &'static str)]| {
            let controls = BorrowedButtonRow::new(
                choices
                    .iter()
                    .map(|&(op, label)| (op, buttons.center.button(op, label))),
            );
            slots.extend(
                controls
                    .slots(2..area.w.saturating_sub(2), ButtonAlign::Start, 1, spacing)
                    .into_iter()
                    .map(|mut b| {
                        b.row = row;
                        b
                    }),
            );
        };
        let y = area.h.saturating_sub(3);
        let narrow = area.w < 72;
        let tiny = area.w < 43;
        let cancel = (Close, "palette.cancel");
        if let Some(page) = self.transfer_page() {
            page.controls(y, &mut append);
        } else if let Some(page) = self.sequence_page() {
            page.controls(y, narrow, &mut append);
        } else if self.recording() {
            append(2, &[(Stop, "key_center.stop")]);
        } else if let Some(plan) = self.review() {
            let yes = if plan.replacement.is_some() {
                (Replace, "key_center.replace")
            } else {
                (Confirm, "key_center.confirm")
            };
            append(y, &[yes, cancel]);
        } else if self.preference().is_some() {
            append(y, &[(Edit, "key_center.choose"), cancel]);
        } else if self.draft().is_some() {
            append(2, &[(Record, "key_center.record")]);
            let save = (Save, "key_center.save");
            if tiny && !self.can_clear() {
                append(y, &[save, cancel]);
            } else {
                append(y, &[save, cancel, (Clear, "key_center.clear")]);
            }
        } else {
            let top = [
                (Reset, "key_center.reset"),
                (Global, "key_center.global"),
                (Project, "key_center.project"),
                (Profiles, "key_center.profiles"),
                (Vim, "key_center.vim"),
                (Inspect, "palette.inspect"),
                (Composites, "composites.open"),
            ];
            let n = if tiny {
                1
            } else if narrow {
                3
            } else {
                top.len()
            };
            append(1, &top[..n]);
            let close = (Close, "palette.close");
            let edit = (Edit, self.open_label());
            let add = (Add, "key_center.add");
            let more = (More, "key_center.more");
            if tiny {
                append(y, &[close, edit, more]);
            } else if narrow {
                append(y, &[close, edit, add, more]);
            } else {
                append(
                    y,
                    &[
                        close,
                        edit,
                        add,
                        (Primary, "key_center.primary"),
                        (Toggle, "key_center.toggle"),
                        (Unbind, "key_center.unbind"),
                        (Delete, "key_center.delete"),
                        more,
                    ],
                );
            }
        }
        slots
    }

    pub(super) fn center_hint(&self, b: &Buttons, width: usize, spacing: &TextSpacing) -> String {
        use Op::*;
        let mut out = String::new();
        let mut item = |name: &'static str, key: Option<&str>| {
            let Some(key) = key else {
                return;
            };
            let label = format!("{}: {}", text(name), key.trim());
            let separator = if out.is_empty() { "" } else { " | " };
            if spacing.columns(&out) + spacing.columns(separator) + spacing.columns(&label) <= width
            {
                out.push_str(separator);
                out.push_str(&label);
            }
        };
        if self.recording() {
            return String::new();
        }
        if self.transfer_page().is_some() {
            if self.enabled(Save) {
                item("key_center.save", b.center.key(Save));
            }
            if self.enabled(Edit) {
                item("key_center.choose", b.run.as_deref());
            }
        } else if self.sequence_page().is_some() {
            if self.enabled(Save) {
                item("key_center.save", b.center.key(Save));
            }
            if self.enabled(Search) {
                item("key_center.switch", b.center.key(Search));
            }
            item(
                if self.enabled(Confirm) {
                    "palette.cancel"
                } else {
                    "key_center.choose"
                },
                b.run.as_deref(),
            );
        } else if self.draft().is_some() {
            item("key_center.save", b.center.key(Save));
            item("key_center.edit", b.run.as_deref());
        } else if self.review().is_some() {
            item("palette.cancel", b.run.as_deref());
        } else if self.preference().is_some() {
            item("key_center.choose", b.run.as_deref());
        } else {
            item("key_center.switch", b.center.key(Search));
            item(self.open_label(), b.run.as_deref());
            item("palette.inspect", b.diagnose.as_deref());
        }
        item(
            if self.can_diagnose() {
                "palette.close"
            } else {
                "palette.back"
            },
            b.close.as_deref(),
        );
        if let (Some(prev), Some(next)) = (&b.previous, &b.next) {
            item("palette.navigate", Some(&format!("{prev}/{next}")));
        }
        out
    }
}
