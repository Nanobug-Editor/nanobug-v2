use super::*;
use crate::grid::keymap::transfer::Item;

impl Palette {
    fn preview_mut(&mut self) -> Option<&mut Preview> {
        let Center::Transfer(page) = self.center.as_deref_mut()? else {
            return None;
        };
        let Stage::Preview(preview) = &mut page.stage else {
            return None;
        };
        Some(preview)
    }

    pub(in crate::grid) fn refresh_decisions<E>(
        &mut self,
        update: impl FnOnce(&mut Preview) -> Result<(), E>,
    ) -> Result<(), E> {
        if let Some(preview) = self.preview_mut() {
            let result = update(preview);
            self.rows = preview.rows();
            result?;
        }
        Ok(())
    }

    fn open_decision(&mut self, index: Option<usize>) {
        let page = self.transfer_page().unwrap();
        let Stage::Preview(preview) = &page.stage else {
            return;
        };
        let mut rows = vec![];
        let mut action = |name| rows.push(row("›", text(name)));
        let caption = if let Some(i) = index {
            let change = &preview.changes[i];
            if change.local.is_empty() {
                action("transfer.skip");
                action("transfer.add");
            } else {
                action("transfer.keep");
                action("transfer.replace");
            }
            if matches!(change.value, Item::Command(_)) {
                action("transfer.copy_id")
            }
            action("transfer.manual");
            let item = preview.resolved(change);
            comparison::compare(&mut rows, &item, &change.local);
            "transfer.inspect"
        } else {
            action("transfer.keep_all");
            action("transfer.take_all");
            action("transfer.copy_all");
            "transfer.batch_title"
        };
        let mut next = Self::inspection(Kind::Bindings, text(caption).into(), rows);
        next.center = Some(Box::new(Center::Transfer(Box::new(Page {
            generation: page.generation,
            layout: Default::default(),
            stage: Stage::Resolve(index),
            path: String::new(),
            editing: false,
        }))));
        let old = std::mem::replace(self, next);
        self.previous = Some(Box::new(old));
    }

    pub(super) fn decide_transfer(&mut self, batch: bool) -> Result<bool, &'static str> {
        let n = self.selected;
        let page = self.transfer_page().ok_or("transfer.invalid")?;
        match page.stage {
            Stage::Export(_) | Stage::Import | Stage::Repair(..) => return Ok(false),
            Stage::Check(stamp, ref item) if item.repair.is_some() => {
                self.show_transfer(page.generation, Stage::Repair(stamp, item.clone()));
            }
            Stage::Restore(_) | Stage::Check(..) => {}
            Stage::Pending(ref review) => {
                if let Some(item) = review.items.get(n) {
                    self.show_transfer(
                        page.generation,
                        Stage::Check(review.fingerprint, item.clone()),
                    );
                }
            }
            Stage::Preview(_) => self.open_decision((!batch).then_some(n)),
            Stage::Resolve(index) => {
                let generation = page.generation;
                let preview = self
                    .previous
                    .as_mut()
                    .and_then(|p| p.preview_mut())
                    .ok_or("transfer.invalid")?;
                if let Some(i) = index {
                    let (manual, label, value) = match &preview.changes[i].value {
                        Item::Command(c) => (3, "ID", c.id.clone()),
                        Item::Binding(b) => (2, text("key_center.keys"), b.keys.clone()),
                    };
                    if n > manual {
                        return Ok(true);
                    }
                    if n == manual {
                        let mut next = Self::inspection(
                            Kind::Bindings,
                            text("transfer.manual").into(),
                            vec![row(label, "")],
                        );
                        next.center = Some(Box::new(Center::Transfer(Box::new(Page {
                            generation,
                            layout: Default::default(),
                            stage: Stage::Manual(i),
                            path: String::new(),
                            editing: true,
                        }))));
                        next.query = value;
                        next.field.select_prefix(&next.query, next.query.len());
                        next.previous = self.previous.take();
                        *self = next;
                        return Ok(true);
                    }
                }
                preview.decide(index, n)?;
                self.back();
            }
            Stage::Manual(index) => {
                let preview = self
                    .previous
                    .as_mut()
                    .and_then(|p| p.preview_mut())
                    .ok_or("transfer.invalid")?;
                preview.manual(index, &self.query)?;
                self.back();
            }
        }
        Ok(true)
    }
}
