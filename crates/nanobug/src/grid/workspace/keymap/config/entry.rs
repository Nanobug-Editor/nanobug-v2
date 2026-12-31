//! Compilation and validation against the current command registry.
use super::{Binding, CommandResult, Entry, Failure, HostRegistry, Layer};

impl Entry {
    pub(super) fn validate(
        &self,
        registry: &HostRegistry,
        layer: Layer,
        from_disk: bool,
    ) -> CommandResult<()> {
        if self.replace_default {
            let valid = self
                .command
                .as_deref()
                .and_then(nanobug::plugins::package::command_namespace)
                .is_some();
            if !valid || layer != Layer::User || self.profile.is_some() || !self.args.is_empty() {
                return Err(Failure::failed("invalid_binding").field("replace_default"));
            }
            if self.unbind && self.keys.is_empty() {
                return Ok(());
            }
        }
        let binding = self
            .compile(layer)
            .map_err(|field| Failure::failed("invalid_binding").field(field))?;
        let Some(id) = self.command.as_deref() else {
            return Ok(());
        };
        if id == "keymap.edit" && !self.args.is_empty() {
            return Err(Failure::denied("nested_binding"));
        }
        match registry.validate_preset(id, &binding.args) {
            Err(error) if from_disk && error.code == "unverified_arguments" => Ok(()),
            result => result,
        }
    }

    pub(super) fn compile(&self, layer: Layer) -> Result<Binding, &'static str> {
        let mut binding = match (&self.command, self.unbind) {
            (Some(id), false) if !id.is_empty() => Binding::new(layer, &self.keys, id),
            (None, true) if self.args.is_empty() => Binding::unbind(layer, &self.keys),
            _ => return Err("command"),
        }
        .map_err(|_| "keys")?;
        if self.timeout_ms == Some(0) {
            return Err("timeout_ms");
        }
        if let Some(expression) = &self.when {
            binding = binding.when(expression).map_err(|_| "when")?;
        }
        binding.profile = self.profile.clone();
        binding.args = self.args.clone().into();
        binding.primary = self.primary;
        binding.enabled = self.enabled.unwrap_or(true);
        binding.immediate = self.immediate;
        binding.focus = self.focus.clone();
        binding.mode = self.mode.clone();
        binding.modal = self.modal.clone();
        binding.text = self.text;
        binding.timeout = self
            .timeout_ms
            .map(|ms| std::time::Duration::from_millis(ms.into()));
        Ok(binding)
    }
}
