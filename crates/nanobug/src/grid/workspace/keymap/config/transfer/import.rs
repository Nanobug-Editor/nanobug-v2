//! Build and validate a candidate on a private profile before publishing anything.
use super::*;
use crate::grid::keymap::transfer::{Item, Preview, Proposal, conflict, keep_local};
use sequences::profile::{Profile, user_command_ids};

fn invalid() -> Failure {
    Failure::failed("invalid_transfer")
}

impl Section {
    fn valid_for_import(&self, global: Option<&Self>) -> bool {
        self.commands.iter().all(|c| c.import_review.is_none())
            && self.bindings.iter().all(|b| b.import_review.is_none())
            && self.missing == self.referenced_missing(global)
    }
}

impl Preview {
    fn collect(
        &mut self,
        profile: &mut Profile,
        scope: Location,
        mut section: Section,
        registry: &HostRegistry,
    ) -> CommandResult<()> {
        // A retained reference may already be satisfied on this machine.
        // A project can use a global declaration, never the reverse.
        if scope == Location::Project && !section.missing.is_empty() {
            for command in &profile.layer_mut(Location::Global)?.0.commands {
                section.missing.remove(&command.id);
            }
        }
        let (catalog, bindings) = profile.layer_mut(scope)?;
        for command in &catalog.commands {
            section.missing.remove(&command.id);
        }
        let mut comparison = Bundle {
            version: 1,
            global: Section {
                commands: catalog.commands.clone(),
                bindings: bindings.clone(),
                ..Section::default()
            },
            project: None,
        };
        comparison.scrub(registry);
        let Section {
            commands, bindings, ..
        } = comparison.global;
        self.reserved
            .extend(user_command_ids(section.commands.iter(), section.bindings.iter()).cloned());
        self.bindings
            .extend(bindings.iter().cloned().map(|b| (scope, b)));
        let mut ids = BTreeMap::new();
        for command in &section.commands {
            if let Some(previous) = ids.insert(command.id.as_str(), command) {
                if previous != command {
                    return Err(invalid());
                }
                continue;
            }
            let local = commands.iter().find(|item| item.id == command.id).cloned();
            self.changes.push(Proposal {
                scope,
                replacement: None,
                warning: None,
                value: Item::Command(Composite {
                    import_review: Some(String::new()),
                    ..command.clone()
                }),
                missing: command
                    .steps
                    .iter()
                    .filter(|step| section.missing.contains(&step.command))
                    .map(|step| step.command.clone())
                    .collect(),
                keep: local.is_some(),
                local: local.map(Item::Command).into_iter().collect(),
            });
        }
        let mut seen = Vec::new();
        for mut b in section.bindings {
            if !b.unbind {
                b.import_review = Some(String::new())
            }
            if seen.contains(&b) {
                continue;
            }
            // The resolver keeps the first same-priority binding from disk.
            // Preserve that order and let the user reassign later candidates.
            let competing = seen.iter().any(|previous| conflict(previous, &b));
            let local = bindings
                .iter()
                .filter(|item| keep_local(item, &b))
                .cloned()
                .map(Item::Binding)
                .collect::<Vec<_>>();
            seen.push(b.clone());
            self.changes.push(Proposal {
                scope,
                replacement: None,
                warning: None,
                value: Item::Binding(b),
                missing: vec![],
                keep: competing || !local.is_empty(),
                local,
            });
        }
        Ok(())
    }

    fn apply_to(&self, profile: &mut Profile, include_kept: bool) -> CommandResult<()> {
        for change in self
            .changes
            .iter()
            .filter(|item| include_kept || !item.keep)
        {
            let (catalog, bindings) = profile.layer_mut(change.scope)?;
            match &self.resolved(change) {
                Item::Command(command) => {
                    catalog.missing.extend(change.missing.iter().cloned());
                    catalog.missing.remove(&command.id);
                    if let Some(existing) =
                        catalog.commands.iter_mut().find(|old| old.id == command.id)
                    {
                        *existing = command.clone()
                    } else {
                        catalog.commands.push(command.clone())
                    }
                }
                Item::Binding(b) => {
                    if b.enabled != Some(false) {
                        bindings.retain(|item| !conflict(item, b));
                    } else if bindings.iter().any(|item| conflict(item, b)) {
                        // Even Take All must preserve this row's local review.
                        continue;
                    }
                    bindings.push(b.clone())
                }
            }
        }
        Ok(())
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn preview_shortcuts(
        &self,
        path: &Path,
    ) -> CommandResult<Preview> {
        if !path.is_absolute() || !path.is_file() {
            return Err(invalid());
        }
        let text = batch::read_text(path)?.ok_or_else(invalid)?;
        let mut bundle: Bundle = serde_json::from_str(&text).map_err(|_| invalid())?;
        // Reject private decision data before consulting local profiles. In
        // particular, a stale local draft cannot hide a forged review record.
        if bundle.version != 1
            || !bundle.global.valid_for_import(None)
            || bundle
                .project
                .as_ref()
                .is_some_and(|p| !p.valid_for_import(Some(&bundle.global)))
        {
            return Err(invalid());
        }
        let mut profile = self.command_profile(true)?;
        let registry = self.command_registry();
        bundle.scrub(registry);
        let mut preview = Preview {
            fingerprint: profile.fingerprint(),
            registrations: registry
                .definitions()
                .filter_map(|d| Some((d.id.clone(), registry.registration(&d.id)?)))
                .collect(),
            changes: vec![],
            reserved: profile.reserved_command_ids(),
            bindings: vec![],
        };
        preview.collect(&mut profile, Location::Global, bundle.global, registry)?;
        if let Some(project) = bundle.project {
            preview.collect(&mut profile, Location::Project, project, registry)?
        }
        if preview.changes.is_empty() {
            return Err(invalid());
        }
        self.review_candidate(&mut preview, &mut profile)?;
        Ok(preview)
    }

    fn review_candidate(&self, preview: &mut Preview, profile: &mut Profile) -> CommandResult<()> {
        // Skipped commands still show the risk of the incoming alternative.
        // Everything selected uses the actual overlay, including local choices.
        if preview.changes.iter().any(|c| c.keep) {
            let mut incoming = profile.clone();
            preview.apply_to(&mut incoming, true)?;
            self.annotate_import(preview, &mut incoming, true)?;
        }
        preview.apply_to(profile, false)?;
        self.annotate_import(preview, profile, false)
    }

    pub(in crate::grid::workspace) fn refresh_import_preview(
        &self,
        preview: &mut Preview,
    ) -> CommandResult<()> {
        let mut profile = self.command_profile(true)?;
        if profile.fingerprint() != preview.fingerprint {
            return Err(Failure::unavailable("stale_keymap"));
        }
        self.review_candidate(preview, &mut profile)
    }

    pub(in crate::grid::workspace) fn import_shortcuts(
        &mut self,
        preview: Preview,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let mut profile = self.command_profile(true)?;
        let registry = self.command_registry();
        if profile.fingerprint() != preview.fingerprint
            || registry.definitions().count() != preview.registrations.len()
            || preview
                .registrations
                .iter()
                .any(|(id, stamp)| !stamp.current(registry, id))
        {
            return Err(Failure::unavailable("stale_keymap"));
        }
        preview.check_bindings().map_err(Failure::failed)?;
        preview.apply_to(&mut profile, false)?;
        let mut edits = profile.prepare()?;
        self.backup_shortcuts(&mut edits)?;
        profile.commit_prepared(self, w, cx, &edits)
    }
}
