//! Validated plugin key contributions, after the host resolves command identities.
//! A provider publishes a complete replacement only when its update is ready.
use crate::{
    commands::{CommandResult, Failure, Host, Owner, Registry, Visibility},
    shortcuts::bindings::{Binding, Layer},
};
use std::collections::{BTreeMap, BTreeSet};

/// The host supplies project scopes on individual bindings. A package cannot choose
/// the source, layer, owner, or fully-qualified profile name.
#[derive(Default)]
pub struct Contribution {
    pub defaults: Vec<Binding>,
    /// Keys track all declarations. Packages must provide nonempty profiles, so
    /// an empty list denotes a declaration unavailable in the current project.
    pub profiles: BTreeMap<String, Vec<Binding>>,
}

#[derive(Default)]
pub struct Contributions {
    current: BTreeMap<String, Contribution>,
    retired: BTreeSet<String>,
}

impl Contributions {
    /// Providers may contribute a profile without exposing any ordinary command.
    pub fn owners(&self) -> impl Iterator<Item = &str> {
        self.current.keys().map(String::as_str)
    }

    /// Validate the whole candidate before replacing its predecessor. Keep the current
    /// contribution while installing an upgrade. Call remove only for a real unmount.
    pub fn publish<H: Host>(
        &mut self,
        namespace: &str,
        mut contribution: Contribution,
        registry: &Registry<H>,
    ) -> CommandResult<()> {
        if !namespace.split('.').all(valid_segment) {
            return Err(Failure::denied("invalid_keymap_owner"));
        }
        let owner = Owner::Plugin(namespace.into());
        let validate = |binding: &mut Binding, profile: Option<&str>| -> CommandResult<()> {
            if let Some(id) = &binding.command {
                let definition = registry
                    .definition(id)
                    .ok_or_else(|| Failure::unavailable("unknown_command"))?;
                if definition.visibility == Visibility::Internal
                    || definition.owner != owner
                        && (profile.is_none() || definition.visibility != Visibility::Public)
                {
                    return Err(Failure::denied("foreign_binding"));
                }
                registry.validate_preset(id, &binding.args)?;
            } else if profile.is_none() || !binding.args.as_object().is_some_and(|a| a.is_empty()) {
                return Err(Failure::denied("invalid_plugin_mask"));
            }
            binding.layer = if profile.is_some() {
                Layer::Profile
            } else {
                Layer::Plugin
            };
            binding.profile = profile.map(str::to_owned);
            binding.origin = Some(format!("plugin.{namespace}"));
            Ok(())
        };
        for binding in &mut contribution.defaults {
            validate(binding, None)?;
        }
        for (name, mut bindings) in std::mem::take(&mut contribution.profiles) {
            if !valid_segment(&name) {
                return Err(Failure::failed("invalid_profile"));
            }
            let id = format!("plugin.{namespace}.{name}");
            for binding in &mut bindings {
                validate(binding, Some(&id))?;
            }
            contribution.profiles.insert(id, bindings);
        }
        if let Some(previous) = self.current.get(namespace) {
            self.retired.extend(
                previous
                    .profiles
                    .keys()
                    .filter(|id| !contribution.profiles.contains_key(*id))
                    .cloned(),
            );
        }
        self.current.insert(namespace.to_owned(), contribution);
        Ok(())
    }

    pub fn remove(&mut self, namespace: &str) {
        if let Some(removed) = self.current.remove(namespace) {
            self.retired.extend(removed.profiles.into_keys());
        }
    }

    pub fn take_retired(&mut self) -> BTreeSet<String> {
        std::mem::take(&mut self.retired)
    }

    /// A declaration can return before its commands are ready for the active project.
    pub fn declares_profile(&self, id: &str) -> bool {
        self.current
            .values()
            .any(|source| source.profiles.contains_key(id))
    }

    pub fn profiles(&self) -> impl Iterator<Item = &str> {
        self.current
            .values()
            .flat_map(|source| &source.profiles)
            .filter(|(_, bindings)| !bindings.is_empty())
            .map(|(name, _)| name.as_str())
    }

    pub fn bindings<'a>(&'a self, selected: &'a str) -> impl Iterator<Item = &'a Binding> {
        self.current.values().flat_map(move |source| {
            source
                .defaults
                .iter()
                .chain(source.profiles.get(selected).into_iter().flatten())
        })
    }
}

fn valid_segment(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
