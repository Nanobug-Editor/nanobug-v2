//! Only public key labels and host action names cross into the read-only hint.
use super::{Call, Source, Workspace};
use crate::grid::workspace::leader_hint::PassiveHint;
use nanobug::commands::Owner;

impl Workspace {
    pub(in crate::grid::workspace) fn response_hint(&self) -> Option<PassiveHint> {
        self.passive_hint(&self.keymap.protected.resolver, [], |binding| {
            let id = binding.command.as_deref()?;
            if self
                .command_registry()
                .definition(id)
                .is_none_or(|d| d.owner != Owner::Host)
            {
                return None;
            }
            let available = match id {
                "execution.cancel" => self
                    .command_registry()
                    .available(id, &binding.args, &Call::user(Source::Keyboard), self)
                    .is_ok(),
                "prompt.text" | "prompt.paste" => {
                    self.command_prompt.is_some() && self.accepts_native_text()
                }
                _ if self.command_prompt.is_some() => self.prompt_choice_available(id),
                _ => self.credential_ui_active(),
            };
            if !available {
                return None;
            }
            self.command_title(id)
        })
    }
}
