//! Show changed fields first, then the complete unchanged context. Sensitive
//! literals and device-specific data have already been removed by the host.
use super::*;
use crate::grid::keymap::transfer::Item;
use crate::ui::text::UNITS_PER_COLUMN;
use serde_json::Value;
use std::collections::BTreeMap;

fn fields(item: &Item) -> BTreeMap<String, String> {
    fn expand(out: &mut BTreeMap<String, String>, path: String, value: Value) {
        match value {
            Value::Object(fields) => {
                for (name, value) in fields {
                    let child = if path.is_empty() {
                        if name == "import_review" {
                            continue;
                        }
                        name
                    } else if name == "value" && path.contains(".args.") {
                        path.clone()
                    } else {
                        format!("{path}.{name}")
                    };
                    expand(out, child, value)
                }
            }
            Value::Array(items) => {
                for (index, value) in items.into_iter().enumerate() {
                    expand(out, format!("{path}[{}]", index + 1), value);
                }
            }
            Value::Null => {}
            value => {
                out.insert(path, value.to_string());
            }
        }
    }
    let value = match item {
        Item::Command(c) => serde_json::to_value(c),
        Item::Binding(b) => serde_json::to_value(b),
    };
    let mut result = BTreeMap::new();
    if let Ok(value) = value {
        expand(&mut result, String::new(), value);
    }
    result
}

pub(super) fn compare(rows: &mut Vec<Row>, item: &Item, others: &[Item]) {
    let incoming = fields(item);
    if others.is_empty() {
        rows.extend(
            incoming
                .iter()
                .map(|(k, v)| row(text("transfer.incoming"), &format!("{k} = {v}"))),
        );
        return;
    }
    for other in others {
        let local = fields(other);
        let mut common = vec![];
        for key in incoming
            .keys()
            .chain(local.keys())
            .collect::<std::collections::BTreeSet<_>>()
        {
            if incoming.get(key) == local.get(key) {
                common.push(row(
                    text("transfer.same"),
                    &format!("{key} = {}", incoming[key]),
                ));
            } else {
                for (side, values) in [("transfer.incoming", &incoming), ("transfer.local", &local)]
                {
                    let value = values.get(key).map_or("—", String::as_str);
                    rows.push(row(text(side), &format!("{key} = {value}")));
                }
            }
        }
        rows.extend(common);
    }
}

#[derive(Default)]
pub(super) struct Wrap {
    width: usize,
    original: Vec<Row>,
    source: Vec<usize>,
}

impl Palette {
    /// Reflow at the current measured grid width. Preserve the selected logical
    /// field across resizes and keep action indices identical for mouse and keys.
    pub(in crate::grid) fn fit_transfer_details(
        &mut self,
        area: Rect,
        spacing: &TextSpacing,
    ) -> bool {
        let body = self.body(area);
        let Some(Center::Transfer(page)) = self.center.as_deref_mut() else {
            return false;
        };
        if !matches!(
            page.stage,
            Stage::Resolve(Some(_)) | Stage::Check(..) | Stage::Restore(_)
        ) {
            return false;
        }
        let width = body.w.saturating_sub(value_col(body) + 1);
        let layout = &mut page.layout;
        if width < 2 || layout.width == width {
            return false;
        }
        if layout.original.is_empty() {
            layout.original = std::mem::take(&mut self.rows);
        }
        let selected = layout
            .source
            .get(self.selected)
            .copied()
            .unwrap_or(self.selected);
        layout.width = width;
        layout.source.clear();
        self.rows.clear();
        for (index, item) in layout.original.iter().enumerate() {
            if index == selected {
                self.selected = self.rows.len()
            }
            let mut part = item.title.as_str();
            loop {
                let end = if item.id == "›" {
                    part.len()
                } else {
                    spacing
                        .fitting_cells(part, width * UNITS_PER_COLUMN)
                        .last()
                        .map_or(part.len(), |cell| cell.byte + cell.text.len())
                };
                let label = if part.len() == item.title.len() {
                    &item.id
                } else {
                    ""
                };
                self.rows.push(row(label, &part[..end]));
                layout.source.push(index);
                if end == 0 || end == part.len() {
                    break;
                }
                part = &part[end..];
            }
        }
        self.matches = (0..self.rows.len()).collect();
        self.reveal = true;
        true
    }
}
