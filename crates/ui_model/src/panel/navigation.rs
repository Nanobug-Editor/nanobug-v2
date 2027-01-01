//! Host-owned browsing intents may survive an unrelated paint, never a changed target.

use super::*;

impl Panel {
    /// Returning may race a checkbox repaint, but not a different navigation destination.
    pub fn validated_return(&self, pane: &str, action: &str, argument: &Value) -> bool {
        !self.closed
            && pane == "@panel"
            && self.on_escape.as_deref() == Some(action)
            && argument.get("focus_revision").and_then(Value::as_u64) == Some(self.focus_revision)
            && argument
                .get("focus")
                .and_then(Value::as_str)
                .is_some_and(|id| {
                    self.focus.as_deref() == Some(id)
                        && self.panes.iter().any(|entry| entry.id == id)
                })
    }

    /// Opening a menu may follow a cursor acknowledgement, but must retain the exact row snapshot.
    pub fn validated_row_menu(&self, pane: &str, action: &str, argument: &Value) -> bool {
        !self.closed && self.panes.iter().find(|entry| entry.id == pane).is_some_and(|entry|
            entry.bindings.iter().any(|binding| binding.key == "ContextMenu" && binding.action == action)
                && self.list_snapshots.get(pane).is_some_and(|snapshot|
                    argument.get("rows_revision").and_then(Value::as_u64) == Some(snapshot.revision))
                && matches!(&entry.content, Content::List { rows, .. } if argument.get("id")
                    .and_then(Value::as_str).is_some_and(|id| rows.iter().any(|row| row.id==id && !row.disabled))))
    }

    /// Classify callbacks that report navigation rather than activate an operation.
    pub fn navigation_action(&self, pane: &str, action: &str) -> bool {
        self.panes.iter().find(|entry| entry.id == pane).is_some_and(|entry| {
            entry.on_focus.as_deref() == Some(action)
                || matches!(&entry.content, Content::List { on_select: Some(selected), .. } if selected == action)
        })
    }

    /// Rebase focus onto the same live pane or selection onto the same immutable row version.
    /// The caller must separately validate owner, generation, panel identity and nonfuture revision.
    pub fn validated_navigation(&self, pane: &str, action: &str, argument: &Value) -> bool {
        if self.closed {
            return false;
        }
        let Some(entry) = self.panes.iter().find(|entry| entry.id == pane) else {
            return false;
        };
        if entry.on_focus.as_deref() == Some(action) {
            return argument.get("pane").and_then(Value::as_str) == Some(pane);
        }
        let Content::List {
            rows,
            on_select: Some(selected),
            ..
        } = &entry.content
        else {
            return false;
        };
        selected == action
            && self.list_snapshots.get(pane).is_some_and(|snapshot| {
                argument.get("rows_revision").and_then(Value::as_u64) == Some(snapshot.revision)
            })
            && argument
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| rows.iter().any(|row| row.id == id && !row.disabled))
    }

    /// Enter/double-click may follow a selection acknowledgement for the exact same immutable row.
    /// Arbitrary key bindings, menu buttons, writes, changed rows and disabled rows are not rebased.
    pub fn validated_row_activation(&self, pane: &str, action: &str, argument: &Value) -> bool {
        if self.closed {
            return false;
        }
        let Some(entry) = self.panes.iter().find(|entry| entry.id == pane) else {
            return false;
        };
        let Content::List {
            rows,
            on_activate: Some(activate),
            ..
        } = &entry.content
        else {
            return false;
        };
        activate == action
            && self.list_snapshots.get(pane).is_some_and(|snapshot| {
                argument.get("rows_revision").and_then(Value::as_u64) == Some(snapshot.revision)
            })
            && argument
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| rows.iter().any(|row| row.id == id && !row.disabled))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn delayed_navigation_requires_the_same_target_and_activation_requires_the_same_rows() {
        let mut panel: Panel = serde_json::from_value(json!({
            "id":"nav", "layout":{"type":"pane","id":"list"},
            "list_snapshots":{"list":{"revision":8,"retain_rows":false}},
            "panes":[{"id":"list","title":"List","on_focus":"focus","content":{
                "type":"list","rows":[{"id":"a","text":"A"}],"on_select":"select","on_activate":"run"
            }}]
        })).unwrap();
        let selection = json!({"id":"a","rows_revision":8});
        assert!(panel.validated_navigation("list", "focus", &json!({"pane":"list"})));
        assert!(panel.validated_navigation("list", "select", &selection));
        assert!(!panel.validated_navigation("list", "run", &selection));
        assert!(panel.validated_row_activation("list", "run", &selection));
        assert!(!panel.validated_row_activation("list", "commit", &selection));
        assert!(!panel.validated_row_activation(
            "list",
            "run",
            &json!({"id":"a","rows_revision":7})
        ));
        assert!(!panel.validated_navigation(
            "list",
            "select",
            &json!({"id":"b","rows_revision":8})
        ));
        assert!(!panel.validated_navigation(
            "list",
            "select",
            &json!({"id":"a","rows_revision":7})
        ));
        panel.closed = true;
        assert!(!panel.validated_navigation("list", "select", &selection));
        assert!(!panel.validated_navigation("list", "focus", &json!({"pane":"list"})));
    }
}
