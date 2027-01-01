//! Setting values remain in the form; this projection publishes dependent flags together.
use super::*;
use nanobug_ui_model::{CheckState, NodeKind, NodeProps, NodeSpec};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(in crate::grid) struct Controls {
    pub(super) pending: usize,
    pub(super) dirty: Vec<bool>,
}
impl Settings {
    pub(super) fn publish_controls(&self, editing: Option<&Value>, height: usize) -> Arc<Controls> {
        let form = &self.forms[self.page];
        let mut pending = self
            .forms
            .iter()
            .map(|form| form.dirty().count)
            .sum::<usize>();
        let mut dirty = form.dirty().rows.clone();
        if let Some(value) = editing {
            pending = pending.saturating_sub(usize::from(dirty[self.row]));
            dirty[self.row] = value != &form.applied[self.row];
            pending += usize::from(dirty[self.row]);
        }
        // Settings providers may have arbitrarily many fields; only visible controls are nodes.
        let visible: std::collections::BTreeSet<_> = self
            .body_rows()
            .into_iter()
            .skip(self.form_scroll.y().first_cell())
            .take(height.saturating_add(1).min(2048))
            .filter_map(|row| match row {
                view::BodyRow::Field(index) | view::BodyRow::Notice(index, _) => Some(index),
                _ => None,
            })
            .collect();
        let mut nodes = Vec::with_capacity(visible.len() + 1);
        for index in visible {
            let field = &form.page.fields[index];
            let value = if index == self.row {
                editing.unwrap_or(&form.draft[index])
            } else {
                &form.draft[index]
            };
            let kind = match field.kind {
                Kind::Toggle => NodeKind::Checkbox,
                Kind::Notice | Kind::Info => NodeKind::Label,
                _ => NodeKind::Editor,
            };
            // Provider IDs can be long. Length-prefix both components to retain an unambiguous,
            // bounded identity without truncating two different settings to the same node.
            let mut identity = Sha256::new();
            identity.update(form.page.id.len().to_le_bytes());
            identity.update(form.page.id.as_bytes());
            identity.update(field.id.as_bytes());
            nodes.push(
                NodeSpec::new(format!("field:{:x}", identity.finalize()), kind).with_props(
                    NodeProps {
                        text: if matches!(field.kind, Kind::Code) {
                            field.label.clone()
                        } else {
                            super::view::display_value(&field.kind, value)
                                .chars()
                                .take(1024)
                                .collect()
                        },
                        enabled: !matches!(field.kind, Kind::Notice | Kind::Info),
                        selected: dirty[index],
                        checked: matches!(field.kind, Kind::Toggle).then_some(
                            if value.as_bool().unwrap_or(false) {
                                CheckState::Checked
                            } else {
                                CheckState::Unchecked
                            },
                        ),
                        ..Default::default()
                    },
                ),
            );
        }
        nodes.push(
            NodeSpec::new("pending", NodeKind::Label).with_props(NodeProps {
                text: pending.to_string(),
                ..Default::default()
            }),
        );
        self.controls.publish(
            NodeSpec::new("settings-controls", NodeKind::Layout).with_children(nodes),
            Arc::new(Controls { pending, dirty }),
        )
    }
    pub(in crate::grid) fn begin_controls_frame(
        &self,
    ) -> Option<crate::ui::update::HostPaint<Controls>> {
        self.controls.begin_frame()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reactive_settings_reuses_navigation_projection_and_keeps_apply_atomic() {
        let mut form = Form::new(Page {
            id: "test".into(),
            path: vec![],
            fields: (0..200)
                .map(|id| Field {
                    id: id.to_string(),
                    label: id.to_string(),
                    kind: Kind::Toggle,
                    value: json!(false),
                    default: json!(false),
                })
                .collect(),
        });
        let initial = form.dirty();
        for _ in 0..10_000 {
            assert!(Arc::ptr_eq(&initial, &form.dirty()));
        }
        batch(|| {
            let mut draft = form.draft.edit().unwrap();
            draft[0] = json!(true);
            draft[199] = json!(true);
        })
        .unwrap();
        let changed = form.dirty();
        assert_eq!(changed.count, 2);
        assert!(changed.rows[0] && changed.rows[199]);
        assert_eq!(form.changes(Action::Apply).len(), 2);
        form.applied.set((*form.draft).clone()).unwrap();
        assert_eq!(form.dirty().count, 0);
        assert_eq!(
            form.changes(Action::Cancel).len(),
            2,
            "opening snapshot remains independent"
        );
    }
}
