//! Prompt buttons are resolved for the text owner. Browsing help reflects the mode to which it returns.
use super::{BrowserAction, Workspace, json};
use crate::grid::windows::plugin_manager::ManagerKeys;

fn join<const N: usize>(keys: &[Option<String>; N]) -> String {
    keys.iter()
        .filter_map(Option::as_deref)
        .collect::<Vec<_>>()
        .join("/")
}

fn compact_key(label: String) -> String {
    if label == "Escape" {
        "Esc".into()
    } else {
        label
    }
}

impl Workspace {
    pub(in crate::grid::workspace::plugins) fn plugin_manager_keys(&self) -> ManagerKeys {
        let manager = &self.plugins.manager;
        if !self.plugins.open {
            return ManagerKeys::default();
        }
        let mut context = self.shortcut_context();
        let current = self.command_hints_for(&context);
        let mut keys = ManagerKeys::default();
        let key = |id: &str| current.primary(id).map(compact_key);
        if self.plugins.protects_input() {
            if !self.credential_ui_active() {
                return keys;
            }
            keys.prompt = [key("credential.confirm"), key("credential.cancel")];
            keys.show_dialog_hints = true;
            if self.credential_field() {
                // The field already draws its response buttons next to the masked value.
                for (label, id) in [
                    ("plugin_manager.paste_hint", "credential.paste"),
                    ("plugin_manager.backspace_hint", "credential.backspace"),
                ] {
                    if let Some(key) = key(id) {
                        keys.footer.push((label, key));
                    }
                }
                return keys;
            }
            for (label, key) in ["plugin_manager.confirm_hint", "picker.hint_back"]
                .into_iter()
                .zip(&keys.prompt)
            {
                if let Some(key) = key {
                    keys.footer.push((label, key.clone()));
                }
            }
            let movement = join(
                &["next", "previous"]
                    .map(|to| current.primary_for("credential.move", &json!({"to":to}))),
            );
            if !movement.is_empty() {
                keys.footer.push(("picker.hint_move", movement));
            }
            return keys;
        }
        if manager.prompt.is_some() {
            keys.prompt = [key("plugins.finish_input"), key("plugins.cancel_input")];
            for (label, key) in ["picker.hint_apply", "picker.hint_cancel"]
                .into_iter()
                .zip(&keys.prompt)
            {
                if let Some(key) = key {
                    keys.footer.push((label, key.clone()));
                }
            }
        } else if matches!(context.mode, "review" | "remove") {
            keys.prompt = [key("plugins.accept_review"), key("plugins.cancel_review")];
            keys.readme = key("plugins.review_document");
            keys.pages = [key("plugins.review_previous"), key("plugins.review_next")];
            return keys;
        }
        // While a draft is open, the first outside click resolves a browser control using
        // its normal width. Never replace the active prompt's labels with those of the list.
        let underlying = if manager.help || manager.prompt.is_some() {
            let plugins = &self.plugins;
            context.mode = if plugins
                .language
                .as_ref()
                .is_some_and(|results| results.is_completion())
            {
                "completion"
            } else if plugins.language.is_some()
                || plugins.outline.is_some()
                || plugins.formatting.choices.is_some()
            {
                "results"
            } else if manager.detail.is_some() {
                if manager.detail_page.browser_tab().is_some() {
                    "detail"
                } else {
                    "browse"
                }
            } else {
                "list"
            };
            context.text = false;
            Some(self.command_hints_for(&context))
        } else {
            None
        };
        let browser = underlying.as_ref().unwrap_or(&current);
        let key = |id: &str| browser.primary(id).map(compact_key);
        keys.activate = key("plugins.activate");
        let movement = |to: &str| browser.primary_for("plugins.move", &json!({"to":to}));
        let pair = |a: &str, b: &str| join(&[key(a), key(b)]);
        let direction = join(&[movement("next"), movement("previous")]);
        let back = pair("plugins.back", "plugins.escape");
        keys.actions = BrowserAction::ALL.map(|action| key(action.id()).map(|key| (action, key)));
        keys.sources = std::array::from_fn(|index| {
            browser.primary_for("plugins.source", &json!({"index":index}))
        });
        keys.details = std::array::from_fn(|index| {
            browser.primary_for("plugins.detail", &json!({"index":index}))
        });
        if manager.help {
            keys.help = vec![
                ("plugin_manager.help_tabs", join(&keys.sources)),
                (
                    "plugin_manager.help_panes",
                    format!(
                        "{} {}",
                        join(&keys.details),
                        key("plugins.toggle_pane").unwrap_or_default()
                    ),
                ),
                (
                    "plugin_manager.help_commands",
                    key("plugins.commands").unwrap_or_default(),
                ),
                (
                    "plugin_manager.help_actions",
                    join(
                        &[
                            "plugins.settings",
                            "plugins.disable",
                            "plugins.enable",
                            "plugins.retry",
                            "plugins.uninstall",
                        ]
                        .map(key),
                    ),
                ),
                (
                    "plugin_manager.help_zip",
                    pair("plugins.choose_zip", "plugins.development"),
                ),
                (
                    "plugin_manager.help_market",
                    pair("plugins.install", "plugins.update"),
                ),
                (
                    "plugin_manager.help_search",
                    key("plugins.filter").unwrap_or_default(),
                ),
                ("plugin_manager.help_jk", direction),
                (
                    "plugin_manager.help_edges",
                    join(&[movement("first"), movement("last")]),
                ),
                (
                    "plugin_manager.help_enter",
                    keys.activate.clone().unwrap_or_default(),
                ),
                ("plugin_manager.help_back", back),
                (
                    "plugin_manager.help_close",
                    current.primary("plugins.help").unwrap_or_default(),
                ),
            ];
            keys.help.retain(|(_, value)| !value.trim().is_empty());
        } else if manager.prompt.is_none() {
            if matches!(context.mode, "results" | "completion")
                && (self.plugins.outline.is_some() || self.plugins.language.is_some())
            {
                let jumps = self.plugins.outline.is_some()
                    || self
                        .plugins
                        .language
                        .as_ref()
                        .is_some_and(|list| list.jumps_to_result());
                keys.show_dialog_hints = true;
                let activate = if jumps {
                    "picker.hint_jump"
                } else {
                    "editor.document_accept"
                };
                keys.footer.extend([
                    (activate, keys.activate.clone().unwrap_or_default()),
                    ("picker.hint_back", back),
                    ("picker.hint_move", direction),
                ]);
                if context.mode == "completion" {
                    let all = |keys: Vec<String>| {
                        keys.into_iter()
                            .map(compact_key)
                            .collect::<Vec<_>>()
                            .join("/")
                    };
                    let mut close = browser.keys("plugins.escape", &json!({}));
                    close.extend(browser.keys("plugins.back", &json!({})));
                    let mut movement = browser.keys("plugins.move", &json!({"to":"next"}));
                    movement.extend(browser.keys("plugins.move", &json!({"to":"previous"})));
                    keys.expanded_footer.extend([
                        (activate, all(browser.keys("plugins.activate", &json!({})))),
                        ("picker.hint_back", all(close)),
                        ("picker.hint_move", all(movement)),
                    ]);
                    keys.expanded_footer.retain(|(_, value)| !value.is_empty());
                }
            } else if context.modal == Some("plugins")
                && context.mode == "browse"
                && self.plugins.edit_check.is_some()
            {
                keys.show_dialog_hints = true;
                keys.footer.push(("picker.hint_cancel", back));
            } else if context.mode == "document" {
                keys.footer.push(("picker.hint_move", direction));
                keys.footer.push((
                    "picker.hint_back",
                    key("plugins.close_document").unwrap_or_default(),
                ));
            } else {
                let search = !manager.search.is_empty() && !manager.showing_commands();
                if search {
                    keys.footer.push((
                        "picker.hint_clear_filter",
                        key("plugins.escape").unwrap_or_default(),
                    ));
                }
                keys.footer.extend([
                    (
                        "plugin_manager.filter",
                        key("plugins.filter").unwrap_or_default(),
                    ),
                    ("picker.hint_move", direction),
                    (
                        "plugin_manager.switch_pane",
                        key("plugins.toggle_pane").unwrap_or_default(),
                    ),
                    (
                        "plugin_manager.hint_tabs",
                        join(
                            &[join(&keys.sources), join(&keys.details)]
                                .map(|keys| (!keys.is_empty()).then_some(keys)),
                        ),
                    ),
                    (
                        if manager.showing_commands() {
                            "plugin_manager.run_command"
                        } else {
                            "plugin_manager.confirm_hint"
                        },
                        keys.activate.clone().unwrap_or_default(),
                    ),
                    (
                        "picker.hint_back",
                        if search {
                            key("plugins.back").unwrap_or_default()
                        } else {
                            back
                        },
                    ),
                    ("picker.hint_help", key("plugins.help").unwrap_or_default()),
                ]);
            }
            keys.footer.retain(|(_, value)| !value.is_empty());
        }
        keys
    }
}
