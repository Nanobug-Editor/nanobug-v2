//! Native history views advertise which actions their current controls actually provide.
use super::{HistoryWindow, Workspace, name};
use crate::ui::components::grid_shortcut::GridShortcut;
use nanobug::{
    i18n,
    shortcuts::bindings::{Binding, Layer, Variables},
};
use std::collections::BTreeSet;

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    for (focus, mode) in [
        ("editor", "normal"),
        ("explorer", "browse"),
        ("terminal", "browse"),
    ] {
        bindings.push(
            Binding::new(Layer::Profile, "<Leader> f h", "history.open")
                .unwrap()
                .focus(focus)
                .mode(mode),
        );
    }
    let mut add = |keys: &str, id: &str, flag: &str, text: bool| {
        let mut b = Binding::new(Layer::Profile, keys, id)
            .unwrap()
            .focus("native")
            .when(&format!("host.history_{flag}"))
            .unwrap();
        if text {
            b.text = Some(true);
        }
        bindings.push(b);
    };
    let mut seen = BTreeSet::new();
    for (action, label) in [
        ("open", "open_snapshot"),
        ("restore", "restore"),
        ("restore", "restore_checked"),
        ("restore", "restore_after"),
        ("restore_before", "restore_before"),
        ("restore_before", "checked_before"),
        ("restore_all", "restore_all"),
        ("restore_before_all", "restore_before_all"),
        ("restore_paths", "restore_paths"),
        ("restore_remove", "restore_remove"),
        ("cancel", "cancel"),
        ("confirm", "confirm"),
        ("confirm_save", "restore_save"),
        ("skip", "restore_skip"),
        ("skip_save", "restore_skip_save"),
        ("change_scope", "scoped_changes"),
        ("change_scope", "all_changes"),
        ("toggle_compare", "switch_current"),
        ("toggle_compare", "switch_operation"),
        ("toggle_snapshots", "formal_only"),
        ("toggle_snapshots", "all_snapshots"),
        ("label", "manual"),
        ("label_confirm", "label_save"),
        ("scope_file", "scope_file"),
        ("scope_directory", "scope_directory"),
        ("scope_project", "scope_project"),
        ("refresh", "refresh"),
        ("filter_apply", "filter_apply"),
        ("filter_cancel", "filter_cancel"),
        ("filter_clear", "filter_clear"),
        ("filter_source", "filter_source"),
        ("filter_kind", "filter_kind"),
        ("filter_notes", "filter_notes"),
    ] {
        let key =
            GridShortcut::localized_button(i18n::lookup(&format!("file_history.{label}")).unwrap())
                .legend()
                .to_ascii_lowercase();
        if key.len() == 1 && seen.insert((action, key.clone())) {
            let flag = format!("key_{action}_{key}");
            add(&key, &name(action), &flag, false);
            add(&key.to_ascii_uppercase(), &name(action), &flag, false);
        }
    }
    for (key, id) in [
        ("j", "down"),
        ("Down", "down"),
        ("k", "up"),
        ("Up", "up"),
        ("Home", "first"),
        ("End", "last"),
        ("Enter", "activate"),
        ("PageDown", "page_down"),
        ("PageUp", "page_up"),
    ] {
        add(key, &format!("history.{id}"), "list", false);
    }
    for (key, id) in [
        ("g", "first"),
        ("G", "last"),
        ("l", "activate"),
        ("Ctrl+d", "page_down"),
        ("Ctrl+u", "page_up"),
        ("h", "collapse"),
        ("Left", "collapse"),
        ("Right", "expand"),
    ] {
        add(key, &format!("history.{id}"), "rows", false);
    }
    for (key, id) in [
        ("Tab", "focus_next"),
        ("Shift+Tab", "focus_previous"),
        ("Ctrl+h", "focus_left"),
        ("Ctrl+l", "focus_right"),
        ("Ctrl+j", "focus_down"),
        ("Ctrl+k", "focus_up"),
        ("Ctrl+Right", "wider"),
        ("Ctrl+Left", "narrower"),
    ] {
        add(key, &format!("history.{id}"), "navigate", false);
    }
    for (key, id, flag) in [
        ("Escape", "back", "back"),
        ("Escape", "cancel", "cancel"),
        ("m", "menu", "browse"),
        ("/", "filter", "table"),
        ("r", "restore", "detail"),
        ("b", "restore_before", "detail"),
        ("o", "open_snapshot", "comparison"),
        ("t", "toggle_compare", "comparison"),
        ("] c", "next_difference", "diff"),
        ("[ c", "previous_difference", "diff"),
        ("x", "restore_all", "changes"),
        ("e", "restore_before_all", "changes"),
        ("a", "change_scope", "changes"),
        ("Space", "mark_change", "changes"),
        ("Enter", "filter_apply", "filter_edit"),
        ("Escape", "filter_cancel", "filter"),
        ("Enter", "label_confirm", "label_edit"),
    ] {
        add(key, &format!("history.{id}"), flag, false);
    }
    for (key, id, flag) in [
        ("Enter", "filter_apply", "filter_edit"),
        ("Escape", "filter_cancel", "filter"),
        ("Enter", "label_confirm", "label_edit"),
        ("Escape", "cancel", "cancel"),
        ("Tab", "focus_next", "filter"),
        ("Shift+Tab", "focus_previous", "filter"),
        ("Ctrl+v", "paste_text", "paste"),
        ("Ctrl+Shift+v", "paste_text", "clipboard"),
        ("Meta+v", "paste_text", "clipboard"),
    ] {
        add(key, &format!("history.{id}"), flag, true);
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn history_variables(&self, vars: &mut Variables) {
        let Some(history) = self
            .file_history
            .window
            .as_ref()
            .filter(|_| self.file_changes.conflict.is_none())
        else {
            return;
        };
        flags(history, vars);
    }
}

fn flags(history: &HistoryWindow, vars: &mut Variables) {
    let panel = &history.panel;
    let mut put = |key: &str, on: bool| {
        if on {
            vars.set_host(&format!("history_{key}"), true)
                .expect("valid history variable");
        }
    };
    let menu = panel.menu_open();
    let navigate = history.can_navigate();
    let filter = history.editing_filter();
    let label = history.editing_label();
    let browse = navigate && !filter && !label && !history.confirming();
    let changes = browse && panel.focus() == "changes";
    let comparison =
        browse && history.comparison().is_some() && !changes && panel.focus() != "actions";
    put("list", menu || history.active_list());
    put("rows", !menu && history.active_list());
    put("navigate", navigate);
    put("back", browse);
    put("cancel", label || menu || history.confirming());
    put("browse", browse && panel.focus() != "actions");
    put("table", browse && panel.focus() == "history");
    put("comparison", comparison);
    put("detail", comparison || changes);
    put("diff", comparison && panel.editor().is_some());
    put("changes", changes);
    put("filter", filter);
    put("filter_edit", filter && panel.focus() != "filter-options");
    put("label_edit", label && panel.focus() == "label-input");
    put("clipboard", !menu && panel.accepts_text());
    put(
        "paste",
        !menu && panel.accepts_text() && panel.editor().is_some_and(|e| !e.vim().mode.is_insert()),
    );
    for (action, key) in history.button_keys() {
        if key.len() == 1 {
            put(&format!("key_{action}_{key}"), true);
        }
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn history_footer(
        &self,
        columns: usize,
    ) -> Option<crate::ui::components::grid_key_hints::GridKeyHints> {
        if self.file_changes.conflict.is_some() {
            return None;
        }
        let history = self.file_history.window.as_ref()?;
        let keys = self.command_hints();
        let mut hints = crate::ui::components::grid_key_hints::GridKeyHints::new(columns);
        let mut add = |action: &'static str, ids: &[&str]| {
            let key = ids
                .iter()
                .filter_map(|id| keys.primary(id))
                .map(|key| if key == "Escape" { "Esc".into() } else { key })
                .collect::<Vec<_>>()
                .join("/");
            if !key.is_empty() {
                hints.push(i18n::text(action), &key, &self.spacing);
            }
        };
        if history.confirming() || history.panel.menu_open() {
            add("history_hint.move", &["history.down", "history.up"]);
            add("history_hint.open", &["history.activate"]);
            add("history_hint.cancel", &["history.cancel"]);
        } else if history.editing_filter() {
            add("history_hint.switch", &["history.focus_next"]);
            add("history_hint.apply", &["history.filter_apply"]);
            add("history_hint.cancel", &["history.filter_cancel"]);
        } else if history.editing_label() {
            add("history_hint.save", &["history.label_confirm"]);
            add("history_hint.cancel", &["history.cancel"]);
        } else if history.panel.focus() == "changes" {
            add("history_hint.check", &["history.mark_change"]);
            add("history_hint.before", &["history.restore_before"]);
            add("history_hint.after", &["history.restore"]);
            add("history_hint.scope", &["history.restore_all"]);
            add("history_hint.back", &["history.back"]);
        } else if history.comparison().is_some() {
            add("history_hint.back", &["history.back"]);
            add("history_hint.switch", &["history.focus_next"]);
            add(
                "history_hint.changes",
                &["history.previous_difference", "history.next_difference"],
            );
            add("history_hint.restore", &["history.restore"]);
            add("history_hint.menu", &["history.menu"]);
        } else {
            add("history_hint.switch", &["history.focus_next"]);
            add("history_hint.move", &["history.down", "history.up"]);
            add("history_hint.open", &["history.activate"]);
            add("history_hint.menu", &["history.menu"]);
            add("history_hint.back", &["history.back"]);
        }
        Some(hints)
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn refresh_history_keys(&mut self) {
        let Some(history) = self
            .file_history
            .window
            .as_ref()
            .filter(|_| self.file_changes.conflict.is_none())
        else {
            return;
        };
        let buttons = history.button_keys();
        let mut assigned = std::collections::BTreeMap::new();
        if !buttons.is_empty() {
            let keys = self.command_hints();
            for (action, _) in buttons {
                assigned.insert(action.to_owned(), keys.primary(&name(action)));
            }
        }
        self.file_history
            .window
            .as_mut()
            .unwrap()
            .panel
            .set_assigned_keys(assigned);
    }
}
