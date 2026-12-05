//! Identity-bound pagination callbacks may outlive unrelated native paint revisions.

use super::*;

impl Panel {
    /// Validate a delayed pagination notification against the current visible immutable tail.
    /// Callers must additionally check the plugin generation and panel identity before using this.
    pub fn validated_pagination(&self, pane: &str, action: &str, argument: &Value) -> bool {
        if self.closed || !pageable(&self.layout, pane) {
            return false;
        }
        self.panes
            .iter()
            .find(|entry| entry.id == pane)
            .is_some_and(|entry| {
                let Content::List {
                    rows,
                    on_reach_end: Some(declared),
                    ..
                } = &entry.content
                else {
                    return false;
                };
                declared == action
                    && argument.get("loaded").and_then(Value::as_u64) == Some(rows.len() as u64)
                    && rows.last().is_some_and(|last| {
                        argument.get("last_id").and_then(Value::as_str) == Some(last.id.as_str())
                    })
            })
    }
}

/// Fixed expanded summaries and hidden zero-size branches are not pageable list viewports.
fn pageable(layout: &Layout, pane: &str) -> bool {
    match layout {
        Layout::Pane { id } | Layout::Inline { id } => id == pane,
        Layout::PaneWithFooter { .. } => false,
        Layout::Frame { child, .. } | Layout::ExpandedRow { child, .. } => pageable(child, pane),
        Layout::Split { children, .. } => children.iter().any(|child| {
            !matches!(child.size, Size::Fixed(0..=2) | Size::Flex(0)) && pageable(&child.node, pane)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn delayed_pagination_requires_current_tail_declaration_and_visible_pane() {
        let mut panel: Panel = serde_json::from_value(json!({
            "id":"paging","layout":{"type":"pane","id":"list"},
            "panes":[{"id":"list","title":"List","content":{"type":"list",
                "rows":[{"id":"one"},{"id":"two"}],"on_select":"select","on_reach_end":"more"}}]
        }))
        .unwrap();
        let valid = json!({"loaded":2,"last_id":"two"});
        assert!(panel.validated_action("list", "more"));
        assert!(panel.validated_pagination("list", "more", &valid));
        assert!(!panel.validated_pagination("list", "select", &valid));
        assert!(!panel.validated_pagination("list", "more", &json!({"loaded":1,"last_id":"two"})));
        assert!(!panel.validated_pagination("list", "more", &json!({"loaded":2,"last_id":"old"})));
        panel.closed = true;
        assert!(!panel.validated_pagination("list", "more", &valid));
        panel.closed = false;
        panel.layout = Layout::Pane {
            id: "another-pane".into(),
        };
        assert!(!panel.validated_pagination("list", "more", &valid));
    }
}
