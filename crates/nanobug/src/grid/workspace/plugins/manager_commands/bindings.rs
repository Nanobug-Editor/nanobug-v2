//! Only the top manager page contributes bindings. Inline input has a separate mode.
use super::{BrowserAction, Detail, input_fields, json};
use crate::grid::workspace::keyboard;
use nanobug::{
    i18n,
    shortcuts::bindings::{Binding, Layer},
};

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    for key in ["Backspace", "Shift+Backspace"] {
        let mut binding = Binding::new(Layer::Profile, key, "credential.backspace")
            .unwrap()
            .modal("credential");
        binding.text = Some(true);
        keys.push(binding);
    }
    keys.extend(input_fields::paste_bindings("credential.paste").map(|b| b.modal("credential")));
    keys.extend(super::credential_controls());
    keyboard::leader_bindings(keys, "P", "plugins.open_manager", true);
    let mut add = |modes: &[&str], key: &str, id: &str, args: serde_json::Value| {
        for mode in modes {
            let mut binding = Binding::new(Layer::Profile, key, id)
                .unwrap()
                .modal("plugins")
                .mode(mode)
                .args(args.clone());
            binding.text = Some(*mode == "input");
            binding.primary = matches!(key, "Escape" | "j" | "k");
            keys.push(binding);
        }
    };
    let browser = &["list", "detail"];
    let browsing = &["list", "detail", "browse", "results", "completion"];
    let navigation = &[
        "list",
        "detail",
        "browse",
        "document",
        "results",
        "completion",
    ];
    for (key, to) in [
        ("j", "next"),
        ("Down", "next"),
        ("k", "previous"),
        ("Up", "previous"),
        ("Home", "first"),
        ("End", "last"),
        ("PageUp", "page_up"),
        ("PageDown", "page_down"),
    ] {
        add(navigation, key, "plugins.move", json!({"to":to}));
    }
    for (key, id) in [
        ("Escape", "plugins.escape"),
        ("q", "plugins.back"),
        ("?", "plugins.help"),
    ] {
        add(browsing, key, id, json!({}));
        add(&["help"], key, id, json!({}));
    }
    add(browsing, "Enter", "plugins.activate", json!({}));
    for key in ["Tab", "Ctrl+y"] {
        add(&["completion"], key, "plugins.activate", json!({}));
    }
    for (key, to) in [("Ctrl+n", "next"), ("Ctrl+p", "previous")] {
        add(&["completion"], key, "plugins.move", json!({"to":to}));
    }
    add(&["completion"], "Ctrl+e", "plugins.escape", json!({}));
    add(&["waiting"], "Escape", "plugins.escape", json!({}));
    for (key, id) in [
        ("/", "plugins.filter"),
        ("Tab", "plugins.toggle_pane"),
        ("b", "plugins.development"),
    ] {
        add(browser, key, id, json!({}));
    }
    for index in 0..2 {
        add(
            browser,
            &(index + 1).to_string(),
            "plugins.source",
            json!({"index":index}),
        );
    }
    for index in 0..Detail::BROWSER.len() {
        add(
            browser,
            &(index + 3).to_string(),
            "plugins.detail",
            json!({"index":index}),
        );
    }
    for index in 0..Detail::BROWSER.len() {
        add(
            &["browse"],
            &(index + 1).to_string(),
            "plugins.detail",
            json!({"index":index}),
        );
    }
    for (key, id) in [
        ("Enter", "plugins.accept_review"),
        ("Escape", "plugins.cancel_review"),
        ("q", "plugins.cancel_review"),
    ] {
        add(&["remove", "review"], key, id, json!({}));
    }
    for (key, id) in [
        ("Left", "plugins.review_previous"),
        ("Right", "plugins.review_next"),
        ("3", "plugins.review_document"),
    ] {
        add(&["review"], key, id, json!({}));
    }
    for key in ["Escape", "q", "Enter", "3"] {
        add(&["document"], key, "plugins.close_document", json!({}));
    }
    for (key, id) in [
        ("Enter", "plugins.finish_input"),
        ("Escape", "plugins.cancel_input"),
        ("Ctrl+v", "plugins.paste"),
        ("Cmd+v", "plugins.paste"),
    ] {
        add(&["input"], key, id, json!({}));
    }
    keys.extend(
        input_fields::bindings("plugins", "plugins.text")
            .into_iter()
            .map(|b| b.mode("input")),
    );
    for action in BrowserAction::ALL {
        for mode in browser {
            keys.extend(
                keyboard::mnemonic_bindings(
                    "plugins",
                    i18n::text(action.title()),
                    action.id(),
                    json!({}),
                )
                .into_iter()
                .filter(|b| !b.keys.to_string().starts_with("Alt+"))
                .map(|b| b.mode(mode)),
            );
        }
    }
}
