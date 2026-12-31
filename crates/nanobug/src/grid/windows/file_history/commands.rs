//! Expose only the actions and identifiers in the currently published history view.
use super::HistoryWindow;
use crate::ui::components::grid_shortcut::GridShortcut;
use nanobug::vim::Mode;
use nanobug_plugin_sdk::panel::Content;

impl HistoryWindow {
    pub(in crate::grid) fn confirming(&self) -> bool {
        self.confirming
    }

    pub(in crate::grid) fn editing_filter(&self) -> bool {
        self.filter_draft.is_some()
    }

    pub(in crate::grid) fn editing_label(&self) -> bool {
        self.label_prompt.is_some()
    }

    pub(in crate::grid) fn prompt_focus(&mut self, reverse: bool) {
        let fields = ["filter-query", "filter-from", "filter-to", "filter-options"];
        let current = fields
            .iter()
            .position(|id| *id == self.panel.focus())
            .unwrap_or_default();
        let next = (current + if reverse { 3 } else { 1 }) % fields.len();
        self.rebuild(Some(fields[next]));
        self.focus_filter_field();
    }

    pub(in crate::grid) fn can_navigate(&self) -> bool {
        !self.panel.menu_open()
            && self.panel.editor().is_none_or(|editor| {
                matches!(
                    editor.vim().mode,
                    Mode::Plain
                        | Mode::Normal
                        | Mode::Visual
                        | Mode::VisualLine
                        | Mode::VisualBlock
                ) && !editor.vim().awaiting_key()
            })
    }

    pub(in crate::grid) fn active_list(&self) -> bool {
        self.panel
            .frame()
            .panes
            .iter()
            .any(|p| p.id == self.panel.focus() && matches!(p.content, Content::List { .. }))
    }

    /// Bind a localized mnemonic only when this view offers that actual, enabled action.
    pub(in crate::grid) fn button_keys(&self) -> Vec<(&str, String)> {
        let frame = self.panel.frame();
        let mut result = vec![];
        let buttons = if let Some(menu) = &frame.menu {
            Some(menu.items.as_slice())
        } else {
            frame.panes.iter().find_map(|p| match &p.content {
                Content::Buttons { items } if p.id == self.panel.focus() || self.confirming => {
                    Some(items.as_slice())
                }
                _ => None,
            })
        };
        for item in buttons.into_iter().flatten().filter(|item| !item.disabled) {
            let key = GridShortcut::localized_button(&item.label)
                .legend()
                .to_ascii_lowercase();
            if !key.is_empty() {
                result.push((item.action.as_str(), key));
            }
        }
        result
    }

    /// A command can opt in to a specific displayed row, never to an arbitrary path or byte range.
    pub(in crate::grid) fn permits(&self, action: &str, id: Option<&str>) -> bool {
        let frame = self.panel.frame();
        let offered = |action: &str| {
            frame.menu.as_ref().is_some_and(|m|m.items.iter().any(|i|!i.disabled&&i.action==action))
                || frame.panes.iter().any(|pane|matches!(&pane.content,Content::Buttons{items} if items.iter().any(|i|!i.disabled&&i.action==action)))
        };
        if self.confirming {
            return self
                .restore_buttons()
                .iter()
                .any(|item| !item.disabled && item.action == action);
        }
        if self.label_prompt.is_some() {
            return matches!(action, "label_changed" | "label_confirm" | "cancel");
        }
        if self.filter_draft.is_some() {
            return matches!(
                action,
                "filter_text"
                    | "filter_since"
                    | "filter_until"
                    | "filter_focus"
                    | "filter_apply"
                    | "filter_cancel"
                    | "filter_clear"
                    | "filter_source"
                    | "filter_kind"
                    | "filter_notes"
            );
        }
        if self.menu {
            return action == "cancel" || offered(action);
        }
        let row = |pane: &str| {
            if let Some(id) = id {
                return self.panel.has_list_row(pane, id);
            }
            self.panel.focus() == pane && self.panel.selection_context()["id"].is_string()
        };
        match action {
            "back" => true,
            "menu" => !self.loading() && (self.comparison.is_some() || self.changes.is_none()),
            "select" | "compare" => {
                !self.loading()
                    && self.changes.is_none()
                    && self.comparison.is_none()
                    && row("history")
            }
            "browse" | "browse_open" => self.explorer.is_some() && row("explorer"),
            "preview_change" | "click_change" | "open_change" | "mark_change" => {
                self.changes.is_some() && row("changes")
            }
            "filter" | "filter_clear" | "toggle_snapshots" => {
                self.changes.is_none() && self.comparison.is_none()
            }
            "change_scope" => self.changes.as_ref().is_some_and(|c| c.switchable()),
            "scope_file" | "label" => self.label_path().is_some(),
            "scope_directory" | "scope_project" | "refresh" => true,
            "toggle_compare" => self.comparison.as_ref().is_some_and(|d| d.before.is_some()),
            "open" => self.comparison.is_some(),
            "restore_all" | "restore_before_all" => !self.loading() && self.changes.is_some(),
            "restore" | "restore_before" => {
                !self.loading() && (self.comparison.is_some() || self.changes.is_some())
            }
            _ => false,
        }
    }
}
