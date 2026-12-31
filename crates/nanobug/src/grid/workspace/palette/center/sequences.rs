//! Translate editor intents into command and settings operations; never infer a path from UI text.
use super::*;
use crate::grid::windows::palette::center::sequences::{EditSource, Intent, Library, row};
use nanobug::commands::{OriginKind, Visibility};

impl Workspace {
    fn sequence_library(&self, scope: Scope) -> Library {
        // Settings search covers assigned keys, even when editor bindings are
        // temporarily inactive behind the modal or contain preset arguments.
        let mut assigned = std::collections::BTreeMap::<_, std::collections::BTreeSet<_>>::new();
        for binding in self.keymap.resolver.map().bindings() {
            if binding.layer <= scope.layer()
                && let Some(id) = binding.command.as_deref()
                && id.starts_with("user.")
            {
                assigned
                    .entry(id)
                    .or_default()
                    .insert(key_label(&binding.keys));
            }
        }
        let overrides = self
            .sequence_catalog(Scope::Project)
            .commands
            .into_iter()
            .map(|item| item.id)
            .collect::<std::collections::BTreeSet<_>>();
        let rows = self
            .sequence_catalog(scope)
            .commands
            .into_iter()
            .map(|item| {
                let mut entry = row(&item.id, item.name);
                entry.keys = assigned
                    .remove(item.id.as_str())
                    .unwrap_or_default()
                    .into_iter()
                    .collect();
                if scope == Scope::Global && overrides.contains(&item.id) {
                    entry.disabled = Some(i18n::text("composites.shadowed").into());
                } else {
                    entry.registration = self.command_registry().registration(&item.id);
                    if entry.registration.is_none() {
                        entry.disabled = Some(i18n::text("composites.unresolved").into());
                    }
                }
                entry
            })
            .collect();
        Library {
            scope,
            source: self.sequence_source(scope).unwrap_or_default(),
            rows,
            project: self.sequence_source(Scope::Project).is_some(),
        }
    }

    pub(super) fn refresh_sequences(&self, page: &mut Palette, scope: Scope) {
        if page.in_sequences() {
            page.refresh_library(self.sequence_library(scope));
        }
    }

    fn begin_sequence_edit(
        &mut self,
        from: Scope,
        id: Option<&str>,
        copy: Option<Op>,
    ) -> CommandResult<()> {
        let scope = if copy == Some(Op::Local) {
            Scope::Project
        } else {
            from
        };
        let owner = self
            .sequence_source(scope)
            .ok_or_else(|| Failure::unavailable("stale_keymap"))?;
        let item = id
            .map(|id| {
                self.sequence_catalog(from)
                    .commands
                    .into_iter()
                    .find(|item| item.id == id)
                    .ok_or_else(|| Failure::unavailable("stale_keymap"))
            })
            .transpose()?;
        let registrations = item
            .iter()
            .flat_map(|item| std::iter::once(&item.id).chain(item.steps.iter().map(|s| &s.command)))
            .filter_map(|id| {
                self.command_registry()
                    .registration(id)
                    .map(|r| (id.clone(), r))
            })
            .collect();
        let generation = self.keymap_generation();
        let schemas = self
            .sequence_registry(scope)?
            .definitions()
            .filter(|d| d.visibility != Visibility::Internal)
            .flat_map(|def| {
                let mut entries =
                    vec![(def.id.clone(), (def.parameters.clone(), def.result.clone()))];
                for alias in &def.aliases {
                    let params = def
                        .parameters
                        .iter()
                        .filter(|p| alias.preset.get(&p.name).is_none())
                        .cloned()
                        .collect();
                    entries.push((alias.id.clone(), (params, def.result.clone())));
                }
                entries
            })
            .collect();
        self.palette.as_mut().unwrap().begin_sequence(
            EditSource {
                scope,
                owner,
                generation,
                registrations,
            },
            item,
            schemas,
            copy,
        );
        Ok(())
    }

    fn sequence_choices(&self, scope: Scope) -> CommandResult<Vec<Row>> {
        let registry = self.sequence_registry(scope)?;
        let mut rows = Vec::new();
        for def in registry.definitions() {
            if def.visibility == Visibility::Internal
                || !def.sources.contains(&OriginKind::Composite)
            {
                continue;
            }
            for id in std::iter::once(&def.id).chain(def.aliases.iter().map(|a| &a.id)) {
                let title = if def.id.starts_with("user.") {
                    def.name.as_str()
                } else {
                    let Some(title) = self.command_title(id) else {
                        continue;
                    };
                    title
                };
                let mut option = row(id, title);
                option.registration = self.command_registry().registration(id);
                rows.push(option);
            }
        }
        Ok(rows)
    }

    pub(super) fn manage_sequences(
        &mut self,
        op: Op,
        req: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        self.finish_text_input(window, cx);
        if op == Op::Execute {
            let id = match self.selected_sequence() {
                Ok(id) => id,
                Err(error) => return Execution::failure(error),
            };
            self.palette = None;
            self.sync(window, cx);
            let job = self.execute_recorded_command(&id, json!({}), req.call.clone(), window, cx);
            return Self::control_result(job, req, cx);
        }
        let result = self.sequence_operation(op, &req.call, window, cx);
        self.sync(window, cx);
        Execution::ready(result)
    }

    fn selected_sequence(&self) -> CommandResult<String> {
        let row = self
            .palette
            .as_ref()
            .and_then(Palette::selected)
            .ok_or_else(|| Failure::unavailable("stale_keymap"))?;
        if row
            .registration
            .as_ref()
            .is_some_and(|r| !r.current(self.command_registry(), &row.id))
        {
            return Err(Failure::unavailable("stale_keymap"));
        }
        Ok(row.id.clone())
    }

    fn sequence_operation(
        &mut self,
        op: Op,
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let page = self
            .palette
            .as_ref()
            .ok_or_else(|| Failure::unavailable("palette_closed"))?;
        let scope = match op {
            Op::Global => Scope::Global,
            Op::Project => Scope::Project,
            _ => page
                .center_scope()
                .filter(|&s| s != Scope::Session)
                .unwrap_or(Scope::Global),
        };
        match op {
            Op::Composites | Op::Global | Op::Project => {
                let library = self.sequence_library(scope);
                let selected = page.selected().map(|r| r.id.clone());
                self.palette
                    .as_mut()
                    .unwrap()
                    .show_sequences(library, selected.as_deref());
                return Ok(());
            }
            Op::More => {
                self.palette.as_mut().unwrap().sequence_menu();
                return Ok(());
            }
            Op::New => return self.begin_sequence_edit(scope, None, None),
            Op::Copy | Op::Local | Op::Promote => {
                let id = self.selected_sequence()?;
                if op == Op::Promote {
                    authorize_center_write(call)?;
                    self.promote_sequence(&id, window, cx)?;
                    let library = self.sequence_library(Scope::Global);
                    self.palette
                        .as_mut()
                        .unwrap()
                        .show_sequences(library, Some(&id));
                    return Ok(());
                }
                return self.begin_sequence_edit(scope, Some(&id), Some(op));
            }
            _ => {}
        }
        let intent = self
            .palette
            .as_mut()
            .unwrap()
            .sequence_intent(op)
            .map_err(Failure::failed)?;
        match intent {
            Intent::None => {}
            Intent::Open(id) => self.begin_sequence_edit(scope, Some(&id), None)?,
            Intent::Bind(id) => {
                self.palette = Some(Palette::bindings(self.binding_catalog(scope), id, scope));
            }
            Intent::Review(id) => {
                let plan = self.preview_removal(scope, &id)?;
                self.palette.as_mut().unwrap().review_sequence(plan);
            }
            Intent::Remove(plan, choice) => {
                authorize_center_write(call)?;
                let id = if let crate::grid::keymap::Resolution::Replace(id) = &choice {
                    Some(id.as_str())
                } else {
                    None
                };
                self.remove_sequence(scope, &plan, &choice, window, cx)?;
                let library = self.sequence_library(scope);
                let page = self.palette.as_mut().unwrap();
                page.back();
                page.show_sequences(library, id);
            }
            Intent::Choose => {
                let rows = self.sequence_choices(scope)?;
                self.palette.as_mut().unwrap().pick_command(rows);
            }
            Intent::Save => {
                authorize_center_write(call)?;
                let draft = self
                    .palette
                    .as_ref()
                    .and_then(Palette::sequence_draft)
                    .unwrap();
                if Some(&draft.owner) != self.sequence_source(scope).as_ref()
                    || draft.generation != self.keymap_generation()
                    || draft
                        .registrations
                        .iter()
                        .any(|(id, r)| !r.current(self.command_registry(), id))
                {
                    return Err(Failure::unavailable("stale_keymap"));
                }
                let item = draft.item.clone();
                let id = item.id.clone();
                let original = draft.original.clone();
                self.save_sequence(scope, original.as_deref(), item, window, cx)?;
                let next = self.sequence_library(scope);
                let page = self.palette.as_mut().unwrap();
                page.back();
                page.show_sequences(next, Some(&id));
            }
        }
        Ok(())
    }
}
