use super::*;
use nanobug::app_data::StagedFile;

impl Workspace {
    pub(in crate::grid::workspace) fn export_shortcuts(
        &self,
        path: &Path,
        selection: &Selection,
    ) -> CommandResult<()> {
        let fail = || Failure::failed("export_failed");
        if !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            return Err(fail());
        }
        let mut profile = self.command_profile(false)?;
        let mut section = |scope| -> CommandResult<Section> {
            let (catalog, entries) = profile.layer_mut(scope)?;
            let mut bindings = vec![];
            for item in selection
                .choices
                .iter()
                .filter(|c| c.scope == scope && c.checked)
            {
                bindings.push(
                    entries
                        .get(item.index)
                        .ok_or_else(|| Failure::unavailable("stale_keymap"))?
                        .clone(),
                );
            }
            for b in &mut bindings {
                b.import_review = None;
            }
            for c in &mut catalog.commands {
                c.import_review = None;
            }
            Ok(Section {
                bindings,
                commands: std::mem::take(&mut catalog.commands),
                missing: std::mem::take(&mut catalog.missing),
            })
        };
        let mut bundle = Bundle {
            version: 1,
            global: section(Location::Global)?,
            project: (selection.project == Some(true))
                .then(|| section(Location::Project))
                .transpose()?,
        };
        bundle.scrub(self.command_registry());
        bundle.select(selection.range);
        if let Some(project) = &mut bundle.project {
            // A deleted global command may have only project callers. Carry
            // that marker with those callers, without changing other projects.
            project
                .missing
                .extend(bundle.global.missing.iter().cloned());
            project.missing = project.referenced_missing(Some(&bundle.global));
        }
        bundle.global.missing = bundle.global.referenced_missing(None);
        let bytes = serde_json::to_vec_pretty(&bundle).map_err(|_| fail())?;
        if bytes.len() as u64 > super::super::super::storage::LIMIT {
            return Err(fail());
        }
        StagedFile::new(path, &bytes)
            .and_then(StagedFile::create_new)
            .map_err(|_| fail())
    }
}

impl Bundle {
    fn select(&mut self, range: Range) {
        if range == Range::All {
            return;
        }
        let mut global = BTreeSet::new();
        let mut project = BTreeSet::new();
        if range == Range::Dependencies {
            let lookup = |section: &Section| {
                section
                    .commands
                    .iter()
                    .enumerate()
                    .map(|(index, c)| (c.id.clone(), index))
                    .collect::<BTreeMap<_, _>>()
            };
            let globals = lookup(&self.global);
            let locals = self.project.as_ref().map(lookup).unwrap_or_default();
            let mut work = vec![];
            for id in self
                .global
                .bindings
                .iter()
                .filter_map(|b| b.command.as_deref())
            {
                work.push((false, id));
                if self.project.is_some() {
                    work.push((true, id));
                }
            }
            if let Some(local) = &self.project {
                work.extend(
                    local
                        .bindings
                        .iter()
                        .filter_map(|b| Some((true, b.command.as_deref()?))),
                );
            }
            let mut seen = BTreeSet::new();
            while let Some((local, id)) = work.pop() {
                if !seen.insert((local, id)) {
                    continue;
                }
                let command = if local && let Some(&i) = locals.get(id) {
                    project.insert(i);
                    &self.project.as_ref().unwrap().commands[i]
                } else if let Some(&i) = globals.get(id) {
                    global.insert(i);
                    // Global definitions must also compile without this project's overrides.
                    if local {
                        work.push((false, id))
                    }
                    &self.global.commands[i]
                } else {
                    continue;
                };
                work.extend(
                    command
                        .steps
                        .iter()
                        .map(|step| (local, step.command.as_str())),
                );
            }
        }
        let retain = |section: &mut Section, selected: BTreeSet<usize>| {
            section.commands = std::mem::take(&mut section.commands)
                .into_iter()
                .enumerate()
                .filter_map(|(i, c)| selected.contains(&i).then_some(c))
                .collect();
        };
        retain(&mut self.global, global);
        if let Some(local) = &mut self.project {
            retain(local, project)
        }
    }
}
