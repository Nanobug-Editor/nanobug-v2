//! Physical spellings are defaults only. Ex parses its own grammar in window_keys.
use super::{
    CONTROL_ALIASES, Focus, TAB_BINDINGS, WINDOW_BINDINGS, WindowCommand as W, Workspace,
    commands::route,
};
use nanobug::shortcuts::bindings::{Binding, Context, Layer};
use serde_json::json;

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    bindings.push(
        Binding::new(Layer::Profile, "Escape", "workspace.cancel_drag")
            .expect("divider cancel")
            .modal("divider"),
    );
    let mut add = |keys: &str, id: &str, args: serde_json::Value, condition: &str| {
        let binding = Binding::new(Layer::Profile, keys, id)
            .unwrap_or_else(|e| panic!("{keys}: {e}"))
            .args(args)
            .when(condition)
            .unwrap();
        if let Some(suffix) = keys.strip_prefix("<Leader> ") {
            bindings.push(
                Binding::new(Layer::Profile, &format!("\\ {suffix}"), id)
                    .unwrap()
                    .args(binding.args.clone())
                    .when(condition)
                    .unwrap(),
            );
        }
        bindings.push(binding);
    };
    for (prefix, table) in [
        ("Ctrl+w", WINDOW_BINDINGS),
        ("Ctrl+w g", TAB_BINDINGS),
        ("Ctrl+w Ctrl+g", TAB_BINDINGS),
    ] {
        for binding in table {
            if binding.action == W::TabPrefix {
                continue;
            }
            let (id, args) = route(binding.action);
            for &key in binding.keys {
                let key = if key == "ctrl-d" { "Ctrl+d" } else { key };
                let mut bind = |s: &str| {
                    add(
                        &format!("{prefix} {s}"),
                        id,
                        args.clone(),
                        "host.window_keys",
                    )
                };
                bind(key);
                if CONTROL_ALIASES.contains(&key) {
                    bind(&format!("Ctrl+{key}"));
                }
                if key == "^" {
                    bind("Ctrl+6");
                    bind("Ctrl+Shift+6");
                }
                if key == "_" {
                    bind("Ctrl+Shift+-");
                }
            }
        }
    }
    for (key, direction) in [("h", "left"), ("j", "down"), ("k", "up"), ("l", "right")] {
        add(
            &format!("Ctrl+{key}"),
            "workspace.focus",
            json!({"direction":direction}),
            "host.window_controls",
        );
        add(
            &format!("<Leader> w {key}"),
            "workspace.focus",
            json!({"direction":direction}),
            "host.window_keys",
        );
    }
    for (key, axis, change) in [
        ("Up", "rows", "grow"),
        ("Down", "rows", "shrink"),
        ("Right", "columns", "grow"),
        ("Left", "columns", "shrink"),
    ] {
        add(
            &format!("Ctrl+{key}"),
            "workspace.resize",
            json!({"axis":axis,"change":change,"count":2}),
            "host.window_controls",
        );
    }
    add(
        "Alt+Escape",
        "workspace.close_window",
        json!({"target":"editor"}),
        r#"focus == "editor" || focus == "terminal""#,
    );
    add(
        "<Leader> w d",
        "workspace.close_window",
        json!({}),
        "host.window_close",
    );
    add(
        "<Leader> w m",
        "workspace.zoom",
        json!({}),
        "host.window_zoom",
    );
    add(
        "<Leader> w =",
        "workspace.equalize",
        json!({}),
        "host.window_zoom",
    );
    for (key, id) in [
        ("-", "workspace.split_horizontal"),
        ("|", "workspace.split_vertical"),
    ] {
        add(
            &format!("<Leader> {key}"),
            id,
            json!({"first":false}),
            "host.window_editor",
        );
    }
}

#[derive(Default)]
struct WindowFlags {
    keys: bool,
    controls: bool,
    editor: bool,
    close: bool,
    zoom: bool,
}

impl WindowFlags {
    fn publish(self, owner: &mut Context) {
        for (key, enabled) in [
            ("window_keys", self.keys),
            ("window_controls", self.controls),
            ("window_editor", self.editor),
            ("window_close", self.close),
            ("window_zoom", self.zoom),
        ] {
            if enabled {
                owner
                    .variables
                    .set_host(key, true)
                    .expect("valid window state");
            } else {
                owner.variables.remove_host(key);
            }
        }
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn clear_window_variables(owner: &mut Context) {
        WindowFlags::default().publish(owner);
    }

    pub(in crate::grid::workspace) fn window_variables(&self, owner: &mut Context) {
        let Some(p) = self.projects.active_project() else {
            return;
        };
        if !matches!(owner.focus, "editor" | "explorer" | "terminal") {
            return;
        }
        let editor = owner.focus == "editor";
        let keys = !owner.text;
        let controls = !editor || keys && p.editor.vim().mode == nanobug::vim::Mode::Normal;
        WindowFlags {
            keys,
            controls,
            editor: keys && controls && p.focus == Focus::Editor,
            close: keys && controls && self.can_close_leader_window(),
            zoom: keys && controls && self.can_zoom_leader_window(),
        }
        .publish(owner);
    }
    pub(in crate::grid::workspace) fn take_window_count(&mut self) -> Option<usize> {
        let p = self.projects.active_project()?;
        let focus = p.focus;
        let p = self.projects.active_mut();
        match focus {
            Focus::Editor => {
                if let Some(terminal) = p.editor.terminal_mut() {
                    terminal.take_window_count().flatten()
                } else {
                    p.editor.take_window_count().flatten()
                }
            }
            Focus::Manager => p.manager.as_mut().and_then(|m| m.take_window_count()),
        }
    }
}
