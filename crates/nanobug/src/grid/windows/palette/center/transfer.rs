//! The palette keeps the draft across failed writes and cancels it on Back.
use super::super::Press;
use super::{Center, Kind, Op, Palette, Row, view::value_col};
use crate::{
    grid::render::{Frame, Rect},
    ui::{
        text::TextSpacing,
        theme::{GOLD, MUTED, SELECTION, TEXT},
    },
};
use nanobug::i18n::text;
mod comparison;
mod decision;
use crate::grid::keymap::transfer::{Item, Pending, Preview, Range, ReviewList, Selection};

#[derive(Clone)]
pub(in crate::grid) enum Stage {
    Export(Selection),
    Import,
    Preview(Preview),
    Resolve(Option<usize>),
    Manual(usize),
    Pending(ReviewList),
    Check([u8; 32], Pending),
    Repair([u8; 32], Pending),
    Restore(crate::grid::keymap::transfer::Restore),
}

pub(in crate::grid) struct Page {
    layout: comparison::Wrap,
    pub generation: u64,
    pub path: String,
    pub stage: Stage,
    pub(super) editing: bool,
}

impl Page {
    pub(super) fn shortcut_target(&self) -> impl PartialEq + use<> {
        let review = match &self.stage {
            Stage::Check(fingerprint, item) | Stage::Repair(fingerprint, item) => {
                Some((*fingerprint, item.scope, item.command, item.index))
            }
            _ => None,
        };
        (std::mem::discriminant(&self.stage), review)
    }

    pub(super) fn enabled(&self, op: Op) -> bool {
        match &self.stage {
            Stage::Pending(list) => {
                return op == Op::Close || op == Op::Edit && !list.items.is_empty();
            }
            Stage::Check(_, item) => {
                return op == Op::Close
                    || op == Op::Confirm && item.stamp.is_some()
                    || op == Op::Edit && item.repair.is_some();
            }
            _ => {}
        }
        op == Op::Close
            || (op == Op::Edit && !matches!(self.stage, Stage::Restore(_)))
            || (op == Op::Save && !matches!(self.stage, Stage::Resolve(_) | Stage::Manual(_)))
            || (op == Op::More && matches!(self.stage, Stage::Preview(_)))
    }

    pub(super) fn controls(&self, y: usize, append: &mut impl FnMut(usize, &[(Op, &'static str)])) {
        let save = match self.stage {
            Stage::Export(_) => "transfer.write",
            Stage::Import => "transfer.preview",
            Stage::Restore(_) => "transfer.recover",
            Stage::Repair(..) => "transfer.repair",
            Stage::Check(_, ref item) if item.repair.is_some() => {
                append(
                    y,
                    &[(Op::Close, "palette.back"), (Op::Edit, "transfer.repair")],
                );
                return;
            }
            Stage::Check(_, ref item) => {
                append(
                    y,
                    &[
                        (Op::Close, "palette.back"),
                        (
                            Op::Confirm,
                            if item.relink {
                                "transfer.link"
                            } else {
                                "transfer.approve"
                            },
                        ),
                    ],
                );
                return;
            }
            Stage::Pending(_) => {
                append(
                    y,
                    &[(Op::Close, "palette.back"), (Op::Edit, "transfer.inspect")],
                );
                return;
            }
            Stage::Preview(_) => {
                append(
                    y,
                    &[
                        (Op::Save, "transfer.apply"),
                        (Op::Close, "palette.cancel"),
                        (Op::More, "transfer.batch"),
                        (Op::Edit, "transfer.inspect"),
                    ],
                );
                return;
            }
            Stage::Resolve(_) | Stage::Manual(_) => {
                append(
                    y,
                    &[(Op::Edit, "key_center.choose"), (Op::Close, "palette.back")],
                );
                return;
            }
        };
        append(y, &[(Op::Save, save), (Op::Close, "palette.cancel")]);
    }
}

fn row(label: &str, value: &str) -> Row {
    Row {
        id: label.into(),
        title: value.into(),
        keys: vec![],
        disabled: None,
        args: serde_json::Value::Null,
        target: None,
        registration: None,
    }
}

impl Palette {
    pub(in crate::grid) fn transfer_page(&self) -> Option<&Page> {
        match self.center.as_deref()? {
            Center::Transfer(page) => Some(page),
            _ => None,
        }
    }

    pub(in crate::grid) fn in_transfer(&self) -> bool {
        self.transfer_page().is_some()
    }

    pub(in crate::grid) fn show_transfer(&mut self, generation: u64, stage: Stage) {
        let (title, rows, editing) = match &stage {
            Stage::Export(selection) => ("transfer.export_title", selection.rows(""), true),
            Stage::Repair(..) => ("transfer.repair", vec![row("ID", "")], true),
            Stage::Import => (
                "transfer.import_title",
                vec![row(text("transfer.path"), "")],
                true,
            ),
            Stage::Preview(preview) => ("transfer.preview", preview.rows(), false),
            Stage::Pending(pending) => (
                "transfer.pending",
                pending
                    .items
                    .iter()
                    .map(|item| {
                        row(
                            &format!(
                                "{} · {}",
                                text(item.reason),
                                crate::grid::keymap::layer_name(item.scope.layer())
                            ),
                            &item.label,
                        )
                    })
                    .collect(),
                false,
            ),
            Stage::Check(_, item) => (
                "transfer.check",
                std::iter::once(row(text(item.reason), &item.label))
                    .chain(item.details.iter().map(|(k, v)| row(k, v)))
                    .collect(),
                false,
            ),
            Stage::Restore(restore) => (
                "transfer.restore_title",
                restore
                    .paths
                    .iter()
                    .map(|(path, existed)| {
                        row(
                            text(if *existed {
                                "transfer.recover"
                            } else {
                                "transfer.remove"
                            }),
                            path,
                        )
                    })
                    .collect(),
                false,
            ),
            Stage::Resolve(_) | Stage::Manual(_) => unreachable!(),
        };
        let push = matches!(stage, Stage::Check(..) | Stage::Repair(..));
        let initial = if let Stage::Repair(_, item) = &stage {
            item.repair.clone().unwrap_or_default()
        } else {
            String::new()
        };
        let mut next = Self::inspection(Kind::Bindings, text(title).into(), rows);
        next.query.clone_from(&initial);
        next.field.select_prefix(&next.query, next.query.len());
        next.center = Some(Box::new(Center::Transfer(Box::new(Page {
            generation,
            layout: Default::default(),
            stage,
            path: initial,
            editing,
        }))));
        if self.in_transfer() && !push {
            next.previous = self.previous.take();
            *self = next;
        } else {
            let old = std::mem::replace(self, next);
            self.previous = Some(Box::new(old));
        }
    }

    pub(in crate::grid) fn activate_transfer(&mut self, batch: bool) -> Result<(), &'static str> {
        if self.decide_transfer(batch)? {
            return Ok(());
        }
        if self.editing_field() {
            return self.finish_transfer_input(false);
        }
        if self.selected == 0
            && let Some(Center::Transfer(p)) = self.center.as_deref_mut()
            && !matches!(p.stage, Stage::Preview(_))
        {
            p.editing = true;
            self.query.clone_from(&p.path);
            self.field.select_prefix(&self.query, self.query.len());
        } else if let Some(Center::Transfer(p)) = self.center.as_deref_mut() {
            if let Stage::Export(selection) = &mut p.stage {
                selection.toggle(self.selected);
                self.rows = selection.rows(&p.path);
            }
            self.matches = (0..self.rows.len()).collect();
            self.reveal = true;
        }
        Ok(())
    }

    pub(super) fn finish_transfer_input(&mut self, cancel: bool) -> Result<(), &'static str> {
        if matches!(
            self.transfer_page().map(|p| &p.stage),
            Some(Stage::Manual(_))
        ) {
            if cancel {
                self.back();
                return Ok(());
            }
            return Err("transfer.finish");
        }
        if let Some(Center::Transfer(p)) = self.center.as_deref_mut()
            && p.editing
        {
            if !cancel {
                p.path = self.query.trim().trim_matches('"').to_owned();
                self.rows[0].title.clone_from(&p.path);
            }
            p.editing = false;
            self.query.clear();
            self.field = Default::default();
            self.composition.clear();
        }
        Ok(())
    }

    pub(super) fn press_transfer(
        &mut self,
        area: Rect,
        x: f32,
        y: f32,
        spacing: &TextSpacing,
    ) -> Option<Press<Op>> {
        let body = self.body(area);
        let i = self.scroll.rows(self.row_count(), body.h).hit(y - 4.)?;
        if self.editing_field() && i == self.selected {
            let col = value_col(body);
            let byte = self
                .field
                .layout(&self.query, &self.composition, body.w - col - 1, spacing)
                .byte_at((x - (col + 1) as f32).max(0.), spacing);
            self.field.place(&self.query, byte, false);
            return None;
        }
        Some(Press::Row(i, Some(Op::Edit)))
    }

    pub(super) fn transfer_frames(
        &self,
        area: Rect,
        frame: &mut Frame,
        rows: &mut Frame,
        spacing: &TextSpacing,
    ) {
        let body = self.body(area);
        let col = value_col(body);
        let slot = 2..area.w - 2;
        let mut title = slot.clone();
        if self.rows.len() > body.h {
            let position = format!("{}/{}", self.selected + 1, self.rows.len());
            let start = slot
                .end
                .saturating_sub(spacing.columns(&position))
                .max(slot.start);
            frame.label(1, start..slot.end, &position, MUTED, spacing);
            title.end = start.saturating_sub(1).max(slot.start);
        }
        frame.label(
            1,
            title.clone(),
            &spacing.ellipsize(&self.header, title.len()),
            GOLD,
            spacing,
        );
        let subtitle = match &self.transfer_page().unwrap().stage {
            Stage::Export(_) => text("transfer.example"),
            Stage::Import => text("transfer.import_example"),
            Stage::Repair(..) => text("transfer.repair_help"),
            Stage::Restore(_) => text("transfer.restore_help"),
            Stage::Preview(_) => text("transfer.preview_hint"),
            Stage::Pending(pending) => text(if pending.items.is_empty() {
                "transfer.clean"
            } else {
                "transfer.pending_help"
            }),
            Stage::Check(_, item) => text(if item.relink {
                "transfer.link_help"
            } else if item.stamp.is_some() {
                "transfer.check_help"
            } else {
                "transfer.unknown_help"
            }),
            Stage::Resolve(Some(_)) => text("transfer.compare"),
            Stage::Resolve(None) => text("transfer.batch_help"),
            Stage::Manual(_) => text("transfer.manual_help"),
        };
        frame.label(
            2,
            slot.clone(),
            &spacing.ellipsize(subtitle, slot.len()),
            MUTED,
            spacing,
        );
        let first = self.scroll.y().first_cell();
        for (n, item) in self.rows.iter().skip(first).take(body.h + 1).enumerate() {
            let active = self.selected == n + first;
            if active {
                rows.tint(n, 0, body.w, SELECTION)
            }
            rows.label(
                n,
                1..col - 1,
                &spacing.ellipsize(&item.id, col - 2),
                if active { GOLD } else { MUTED },
                spacing,
            );
            let range = col..body.w - 1;
            if active && self.editing_field() {
                let layout =
                    self.field
                        .layout(&self.query, &self.composition, range.len(), spacing);
                rows.text_field(n, range, &layout, spacing);
            } else {
                rows.label(
                    n,
                    range.clone(),
                    &spacing.ellipsize(&item.title, range.len()),
                    TEXT,
                    spacing,
                );
            }
        }
    }
}

impl Selection {
    fn rows(&self, path: &str) -> Vec<Row> {
        let n = self.visible();
        let selected = self.choices[..n].iter().filter(|c| c.checked).count();
        let range = match self.range {
            Range::Dependencies => "transfer.default",
            Range::Bindings => "transfer.bindings",
            Range::All => "transfer.all",
        };
        let project = match self.project {
            Some(true) => "key_center.on",
            Some(false) => "key_center.off",
            None => "transfer.no_project",
        };
        let mut rows = vec![
            row(text("transfer.path"), path),
            row(text("transfer.range"), text(range)),
            row(text("composites.current_project"), text(project)),
            row(text("transfer.select_all"), &format!("{selected} / {n}")),
        ];
        rows.extend(self.choices[..n].iter().map(|item| {
            let mark = if item.checked { "☑" } else { "□" };
            row(
                &format!(
                    "{mark}  {}",
                    crate::grid::keymap::layer_name(item.scope.layer())
                ),
                &item.label,
            )
        }));
        rows
    }
    fn toggle(&mut self, i: usize) {
        let n = self.visible();
        match i {
            1 => {
                self.range = match self.range {
                    Range::Dependencies => Range::Bindings,
                    Range::Bindings => Range::All,
                    Range::All => Range::Dependencies,
                }
            }
            2 => self.project = self.project.map(|p| !p),
            3 => {
                let all = self.choices[..n].iter().all(|c| c.checked);
                self.choices[..n].iter_mut().for_each(|c| c.checked = !all)
            }
            _ => {
                if let Some(c) = self.choices.get_mut(i.saturating_sub(4)) {
                    c.checked = !c.checked
                }
            }
        }
    }
}

impl Preview {
    fn rows(&self) -> Vec<Row> {
        self.changes
            .iter()
            .enumerate()
            .map(|(i, change)| {
                let status = match (change.keep, change.local.is_empty()) {
                    (true, true) => "transfer.skip",
                    (true, false) => "transfer.keep",
                    (false, true) => "transfer.add",
                    (false, false) => "transfer.replace",
                };
                let source = crate::grid::keymap::layer_name(change.scope.layer());
                let item = self.resolved(change);
                let mut title = item.label();
                if !change.missing.is_empty() {
                    title = format!(
                        "{} {} · {title}",
                        text("composites.unresolved"),
                        change.missing.join(", ")
                    );
                }
                if change.keep
                    && let Item::Binding(b) = &item
                    && let Some(row) = self.competing_row(i, b)
                {
                    title = format!("{} #{} · {title}", text("diagnosis.conflict"), row + 1);
                }
                let title = change
                    .warning
                    .map(|warning| format!("{} · {title}", text(warning)))
                    .unwrap_or(title);
                let status = if change.replacement.is_some() {
                    "transfer.copy"
                } else {
                    status
                };
                row(&format!("{} · {source}", text(status)), &title)
            })
            .collect()
    }
}
