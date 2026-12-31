//! Scope a pair of host input callbacks to one exact list target.

use super::Action;
use nanobug_plugin_sdk::panel::{Content, Pane};

/// Only an unambiguous cursor report can be coalesced or acknowledged by a later paint.
/// Reusing an identifier for activation, focus or another binding requires ordinary delivery.
pub fn checkbox_cursor_callback(pane: &Pane, action: &str) -> bool {
    let Content::List {
        on_select: Some(select),
        on_activate,
        on_reach_end,
        ..
    } = &pane.content
    else {
        return false;
    };
    select == action
        && pane.on_focus.as_deref() != Some(action)
        && on_activate.as_deref() != Some(action)
        && on_reach_end.as_deref() != Some(action)
        && pane.bindings.iter().any(|b| b.key == "Checkbox")
        && pane.bindings.iter().all(|b| b.action != action)
}

impl Action {
    /// Pair a pending native selection only with an immediate action on that same row.
    /// An unrelated command, change of ownership or new frame is never part of the pair.
    pub fn same_panel_row(&self, next: &Self) -> bool {
        let Self::PanelAction {
            origin: super::PanelOrigin::UserInput,
            key,
            generation,
            surface_revision,
            panel_id,
            panel_revision,
            menu: None,
            checkbox: None,
            pane,
            argument,
            ..
        } = self
        else {
            return false;
        };
        matches!(next, Self::PanelAction {
            origin: super::PanelOrigin::UserInput,
            key: owner,
            generation: instance,
            surface_revision: revision,
            panel_id: panel,
            panel_revision: version,
            menu: None,
            pane: target,
            argument: args,
            ..
        } if owner == key && instance == generation && revision == surface_revision
            && panel == panel_id && version == panel_revision && target == pane
            && argument["id"].is_string() && argument["id"] == argument["selected"]
            && argument["focus"].as_str() == Some(pane) && argument["rows_revision"].is_u64()
            && args == argument)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::session::Key;
    use nanobug_plugin_sdk::Instance;
    use serde_json::json;

    fn row(action: &str) -> Action {
        Action::PanelAction {
            origin: crate::plugins::session::PanelOrigin::UserInput,
            key: Key {
                namespace: "example".into(),
                instance: Instance {
                    project: 7,
                    module: "items".into(),
                },
            },
            generation: 5,
            surface_revision: 17,
            panel_id: "selection".into(),
            panel_revision: 17,
            menu: None,
            checkbox: None,
            pane: "rows".into(),
            action: action.into(),
            argument: json!({"pane":"rows", "id":"current", "selected":"current",
                "focus":"rows","focus_revision":4,"rows_revision":12}),
        }
    }

    #[test]
    fn panel_selection_does_not_follow_changed_targets_or_parameters() {
        let prior = row("select");
        assert!(prior.same_panel_row(&row("toggle")));
        for change in 0..12 {
            let mut next = row("toggle");
            let Action::PanelAction {
                key,
                generation,
                surface_revision,
                panel_id,
                panel_revision,
                pane,
                argument,
                ..
            } = &mut next
            else {
                unreachable!()
            };
            match change {
                0 => key.namespace.push('x'),
                1 => key.instance.project += 1,
                2 => key.instance.module.push('x'),
                3 => *generation += 1,
                4 => *surface_revision += 1,
                5 => panel_id.push('x'),
                6 => *panel_revision += 1,
                7 => pane.push('x'),
                8 => argument["id"] = json!("another"),
                9 => argument["focus_revision"] = json!(5),
                10 => argument["rows_revision"] = json!(13),
                _ => argument["extra"] = json!(true),
            }
            assert!(!prior.same_panel_row(&next), "changed target {change}");
        }
    }
}
