//! Window unit tests run the same default panel bindings without constructing a Session.
//! Workspace tests cover registry permissions, overrides, command completion and real guest I/O.

use super::*;
use crate::grid::windows::native_panel::Effect;
use crate::ui::text::TextSpacing;
use nanobug::shortcuts::bindings::{Context as ShortcutContext, Keymap};
use std::{path::Path, sync::OnceLock};

impl NativePanel {
    pub(in crate::grid) fn key(
        &mut self,
        key: &gpui::Keystroke,
        spacing: &TextSpacing,
        directory: &Path,
        now: f64,
    ) -> Vec<Effect> {
        static KEYS: OnceLock<Keymap> = OnceLock::new();
        let map = KEYS.get_or_init(|| {
            let mut bindings = vec![];
            navigation_bindings(&mut bindings);
            Keymap::new(bindings)
        });
        let Ok(stroke) = crate::ui::keys::stroke(key) else {
            return vec![];
        };
        let mut shortcut = ShortcutContext {
            focus: "native",
            ..Default::default()
        };
        if let Some(context) = Context::for_panel(self) {
            context.variables(&mut shortcut.variables, true);
            if self.fold_shortcut() == Some(stroke.as_str()) {
                return perform(self, "panel.fold", &Args::default(), spacing, now);
            }
            if (context.browse || self.menu_open())
                && let Some(declared) = self
                    .controls()
                    .into_iter()
                    .find(|control| control.keys.iter().any(|key| key == stroke.as_str()))
            {
                return self.activate_control(&declared).unwrap_or_default();
            }
        }
        if let Some(binding) = map.resolve(&stroke.as_str().parse().unwrap(), &shortcut) {
            let args = serde_json::from_value(binding.args.clone()).unwrap_or_default();
            return perform(
                self,
                binding.command.as_deref().unwrap(),
                &args,
                spacing,
                now,
            );
        }
        self.editor_input(key, spacing, directory, now)
    }
}
