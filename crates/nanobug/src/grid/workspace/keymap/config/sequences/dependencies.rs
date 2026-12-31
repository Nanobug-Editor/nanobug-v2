//! Resolve references against each project's namespace, including dormant profiles.
use super::{
    profile::{Owner, Profile},
    *,
};
use crate::grid::keymap::{Removal, Resolution, key_label, layer_name};
use nanobug::{commands::Definition, shortcuts::bindings::Layer};

fn compatible(old: &Definition, next: &Definition) -> bool {
    old.result == next.result
        && old.parameters.iter().all(|p| {
            next.parameters.iter().any(|n| {
                p.name == n.name
                    && p.kind == n.kind
                    && (p.required || !n.required)
                    && p.default == n.default
            })
        })
        && next
            .parameters
            .iter()
            .filter(|n| n.required)
            .all(|n| old.parameters.iter().any(|p| p.name == n.name))
}

fn add_calls(refs: &mut Vec<(String, String)>, label: &str, command: &Composite, id: &str) {
    for (index, step) in command.steps.iter().enumerate() {
        if step.command == id {
            refs.push((label.into(), format!("{}  ·  #{}", command.id, index + 1)));
        }
    }
}

impl Profile {
    fn affected(&self, owner: &Owner, id: &str) -> BTreeSet<Owner> {
        let mut affected = BTreeSet::new();
        for source in self.bindings.keys() {
            let project = match source {
                Owner::Project(_) => Some(source),
                // One session key follows the active tab across projects.
                Owner::Session if matches!(owner, Owner::Project(_)) => continue,
                Owner::Session => self.active.as_ref(),
                _ => None,
            };
            let resolved = project
                .filter(|o| self.commands[*o].commands.iter().any(|item| item.id == id))
                .unwrap_or(&Owner::Global);
            if resolved == owner {
                affected.insert(source.clone());
            }
        }
        affected
    }

    fn references(
        &self,
        affected: &BTreeSet<Owner>,
        id: &str,
        names: &BTreeMap<Owner, String>,
    ) -> Vec<(String, String)> {
        let mut refs = Vec::new();
        for owner in affected {
            let label = names.get(owner).cloned().unwrap_or_else(|| owner.label());
            if let Some(catalog) = self.commands.get(owner) {
                for command in &catalog.commands {
                    add_calls(&mut refs, &label, command, id);
                }
            }
            for (index, entry) in self.bindings[owner].iter().enumerate() {
                if entry.command.as_deref() == Some(id) {
                    refs.push((
                        label.clone(),
                        format!(
                            "{}  ·  #{}",
                            crate::grid::keymap::display_keys(&entry.keys),
                            index + 1
                        ),
                    ));
                }
            }
        }
        refs
    }

    fn substitute(&mut self, scope: Location, id: &str, choice: &Resolution) -> CommandResult<()> {
        let owner = self.owner(scope)?;
        let affected = self.affected(&owner, id);
        let commands = &mut self.commands.get_mut(&owner).unwrap().commands;
        let index = commands
            .iter()
            .position(|item| item.id == id)
            .ok_or_else(|| Failure::unavailable("stale_keymap"))?;
        commands.remove(index);
        let fallback = owner != Owner::Global
            && self.commands[&Owner::Global]
                .commands
                .iter()
                .any(|c| c.id == id);
        if !fallback
            && !matches!(choice, Resolution::Replace(_))
            && affected
                .iter()
                .filter_map(|o| self.commands.get(o))
                .flat_map(|c| &c.commands)
                .flat_map(|item| &item.steps)
                .any(|step| step.command == id)
        {
            self.commands
                .get_mut(&owner)
                .unwrap()
                .missing
                .insert(id.to_owned());
        }
        for source in affected {
            if let Resolution::Replace(replacement) = choice
                && let Some(file) = self.commands.get_mut(&source)
            {
                for step in file.commands.iter_mut().flat_map(|item| &mut item.steps) {
                    if step.command == id {
                        step.command = replacement.clone();
                    }
                }
            }
            for entry in self.bindings.get_mut(&source).unwrap() {
                if entry.command.as_deref() != Some(id) {
                    continue;
                }
                match choice {
                    Resolution::Replace(replacement) => entry.command = Some(replacement.clone()),
                    Resolution::Unbind => {
                        entry.command = None;
                        entry.args.clear();
                        entry.primary = false;
                        entry.unbind = true;
                    }
                    Resolution::Keep => {}
                }
            }
        }
        Ok(())
    }
}

impl Workspace {
    // Shared definitions follow the active overlay at run time, but a project
    // edit must never add their owners to Profile::affected.
    fn inherited_references(
        &self,
        id: &str,
        global: &Catalog,
        inherited: &BTreeSet<String>,
    ) -> Vec<(String, String)> {
        let mut refs = Vec::new();
        for command in &global.commands {
            if inherited.contains(&command.id) {
                add_calls(&mut refs, layer_name(Layer::User), command, id);
            }
        }
        // The settings window can mask editor shortcuts. Include assignments
        // across input contexts in the selected profile, not just this modal.
        let selected = self.keymap.profile.as_ref();
        for binding in self.keymap.resolver.map().bindings() {
            if binding.layer != Layer::Project
                && binding.enabled
                && binding.profile.as_deref().is_none_or(|p| p == selected)
                && binding.command.as_deref() == Some(id)
            {
                let keys = key_label(&binding.keys);
                let reference = if binding.layer == Layer::Profile {
                    format!("{selected}  ·  {keys}")
                } else {
                    keys
                };
                refs.push((layer_name(binding.layer).into(), reference));
            }
        }
        refs
    }

    // Use only tab and recent-history identities already in memory. No checkout
    // is visited and no additional project metadata is written to the profile.
    fn dependency_labels(&self) -> BTreeMap<Owner, String> {
        let Some(data) = self.keymap.config.data.as_deref() else {
            return Default::default();
        };
        let mut known = BTreeMap::new();
        for root in self
            .projects
            .ordered()
            .filter(|p| p.manager.is_some())
            .map(|p| &p.root)
            .chain(&self.recent_projects.roots)
        {
            let path = super::super::project_file(data, root);
            if let (Some(file), Some(name)) =
                (path.file_name().and_then(|f| f.to_str()), root.file_name())
            {
                known.insert(
                    Owner::Project(file.into()),
                    name.to_string_lossy().into_owned(),
                );
            }
        }
        let mut counts = BTreeMap::new();
        for name in known.values() {
            *counts.entry(name.to_lowercase()).or_insert(0) += 1;
        }
        let active = self
            .keymap
            .config
            .active
            .as_ref()
            .and_then(|(_, p)| p.file_name())
            .and_then(|f| f.to_str());
        for (owner, title) in &mut known {
            let Owner::Project(file) = owner else {
                continue;
            };
            if counts[&title.to_lowercase()] > 1 {
                *title = format!("{title} · {}", file.chars().take(8).collect::<String>());
            }
            let label = if Some(file.as_str()) == active {
                "composites.current_project"
            } else {
                "diagnosis.project"
            };
            *title = format!("{} · {title}", nanobug::i18n::text(label));
        }
        known
    }

    pub(in crate::grid::workspace) fn preview_removal(
        &self,
        scope: Location,
        id: &str,
    ) -> CommandResult<Removal> {
        let profile = self.command_profile(scope == Location::Global)?;
        let owner = profile.owner(scope)?;
        let refs = profile.references(&profile.affected(&owner, id), id, &self.dependency_labels());
        let mut choices = vec![];
        let global = &profile.commands[&Owner::Global];
        let restores_global =
            scope == Location::Project && global.commands.iter().any(|item| item.id == id);
        let (registry, inherited) = if scope == Location::Global {
            let registry = Workspace::registry_with_composites(
                self.command_registry(),
                &published_catalog(self.command_registry(), global),
            )?;
            (registry, Vec::new())
        } else {
            let (registry, inherited) =
                compile_project(self.command_registry(), global, &profile.commands[&owner])?;
            (registry, self.inherited_references(id, global, &inherited))
        };
        if !refs.is_empty()
            && let Some(original) = registry.definition(id)
        {
            for other in registry
                .definitions()
                .filter(|d| d.id.starts_with("user.") && d.id != id && compatible(original, d))
            {
                let mut proposed = profile.clone();
                proposed.substitute(scope, id, &Resolution::Replace(other.id.clone()))?;
                if proposed.validate().is_ok() {
                    choices.push((other.id.clone(), other.name.clone()));
                }
            }
        }
        Ok(Removal {
            id: id.into(),
            generation: self.keymap_generation(),
            fingerprint: profile.fingerprint(),
            restores_global,
            references: refs,
            inherited,
            replacements: choices,
        })
    }

    pub(in crate::grid::workspace) fn remove_sequence(
        &mut self,
        scope: Location,
        review: &Removal,
        choice: &Resolution,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let mut profile = self.command_profile(scope == Location::Global)?;
        if profile.fingerprint() != review.fingerprint
            || review.generation != self.keymap_generation()
            || matches!(choice,Resolution::Replace(other) if !review.replacements.iter().any(|(id,_)|id==other))
        {
            return Err(Failure::unavailable("stale_keymap"));
        }
        profile.substitute(scope, &review.id, choice)?;
        profile.commit(self, window, cx)
    }
}
