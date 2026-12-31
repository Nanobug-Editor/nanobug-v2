//! A single keymap.edit publishes every change in a scope, including a
//! mask for the previous inherited key or demotion of a former primary.
use super::*;

fn physical_keys(entry: &Entry) -> Option<String> {
    entry
        .keys
        .parse::<nanobug::shortcuts::bindings::Sequence>()
        .ok()
        .map(|keys| keys.to_string().replace("<Leader>", "Space"))
}

// Different modes and conditions must remain independently editable. A user
// can diagnose a particular runtime context without deleting another one.
fn same_context(a: &Entry, b: &Entry) -> bool {
    b.enabled != Some(false)
        && a.profile == b.profile
        && a.modal == b.modal
        && a.focus == b.focus
        && a.mode == b.mode
        && a.text == b.text
        && a.when == b.when
}

fn mask(entry: &Entry, scope: Scope) -> Entry {
    // A migrated global override suppresses the package's command across
    // upgrades. A narrower scope can only mask the inherited physical key.
    let replace_default = entry.replace_default && scope == Scope::Global;
    Entry {
        keys: if replace_default {
            String::new()
        } else {
            entry.keys.clone()
        },
        command: entry.command.clone().filter(|_| replace_default),
        replace_default,
        unbind: true,
        primary: false,
        enabled: None,
        args: Default::default(),
        ..entry.clone()
    }
}

impl Workspace {
    pub(super) fn review_bindings(
        &mut self,
        op: Op,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let palette = self
            .palette
            .as_ref()
            .ok_or_else(|| Failure::unavailable("palette_closed"))?;
        let scope = palette
            .center_scope()
            .ok_or_else(|| Failure::unavailable("no_binding"))?;
        let source = self
            .keymap_source(scope)
            .ok_or_else(|| Failure::unavailable("keymap_scope_unavailable"))?;
        let profile = self.keymap_preferences(scope).0.map(str::to_owned);
        let entries = self.keymap_bindings(scope)?;
        if op == Op::Reset {
            let plan = Review {
                replacement: None,
                scope,
                source,
                profile,
                entries: entries.to_vec(),
            };
            self.palette.as_mut().unwrap().preview(plan);
            self.sync(window, cx);
            return Ok(());
        }
        authorize_center_write(&call)?;
        let review = palette
            .review()
            .filter(|p| p.source == source && p.profile == profile && p.entries == entries)
            .ok_or_else(|| Failure::unavailable("stale_keymap"))?;
        if let Some(assignment) = &review.replacement {
            if let Some((id, stamp)) = &assignment.registration
                && !stamp.current(self.command_registry(), id)
            {
                return Err(Failure::unavailable("stale_keymap"));
            }
            let editing = assignment.from_editor;
            let next = json!({"scope":scope,"bindings":assignment.next});
            self.execute_command("keymap.edit", next, call, window, cx)
                .into_ready()
                .unwrap()?;
            if editing {
                self.palette.as_mut().unwrap().back();
            }
            self.close_palette(window, cx);
            return Ok(());
        }
        // Reset the profile first so a failed preference write can never discard
        // the user's keys. If the keymap changed on disk, restore the old choice.
        let change_profile = scope != Scope::Session
            && profile.is_some()
            && (scope == Scope::Project || profile.as_deref() != Some("builtin"));
        if change_profile {
            self.execute_command(
                "keymap.reset_profile",
                json!({"scope":scope}),
                call.clone(),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
        }
        let result = self
            .execute_command(
                "keymap.edit",
                json!({"scope":scope,"bindings":[]}),
                call.clone(),
                window,
                cx,
            )
            .into_ready()
            .unwrap();
        if let Err(err) = result {
            if change_profile {
                self.execute_command(
                    "keymap.select_profile",
                    json!({"scope":scope,"profile":profile}),
                    call,
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()?;
            }
            return Err(err);
        }
        self.close_palette(window, cx);
        Ok(())
    }

    pub(super) fn edit_assignment(
        &mut self,
        op: Op,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let palette = self
            .palette
            .as_ref()
            .ok_or_else(|| Failure::unavailable("palette_closed"))?;
        let (source, scope, adding, mut entry) = if let Some(draft) = palette.draft() {
            if self.keymap_source(draft.scope) != draft.owner
                || draft
                    .entry
                    .command
                    .as_deref()
                    .is_some_and(|id| match &draft.registration {
                        Some(stamp) => !stamp.current(self.command_registry(), id),
                        None => self.command_registry().definition(id).is_some(),
                    })
            {
                return Err(Failure::unavailable("stale_keymap"));
            }
            (
                &draft.source,
                draft.scope,
                draft.adding,
                draft.entry.clone(),
            )
        } else {
            let (source, scope) = palette
                .assignment()
                .ok_or_else(|| Failure::unavailable("no_binding"))?;
            (source, scope, false, source.entry.clone())
        };
        let mut next = self.keymap_bindings(scope)?.to_vec();
        let index = source
            .index
            .filter(|_| !adding && source.layer == Some(scope.layer()));
        if let Some(i) = index
            && next.get(i) != Some(&source.entry)
        {
            return Err(Failure::unavailable("stale_keymap"));
        }
        if scope != Scope::Global || adding {
            entry.replace_default = false;
        }
        match op {
            Op::Save => {}
            Op::Primary => entry.primary = true,
            Op::Toggle => entry.enabled = Some(entry.enabled == Some(false)),
            Op::Unbind => entry = mask(&entry, scope),
            Op::Delete => {
                next.remove(index.ok_or_else(|| Failure::unavailable("invalid_binding_index"))?);
            }
            _ => return Err(Failure::unavailable("no_binding")),
        }
        let mut conflicts = vec![];
        let mut description = String::new();
        if op != Op::Delete {
            if matches!(op, Op::Save | Op::Toggle | Op::Primary | Op::Unbind)
                && entry.enabled != Some(false)
                && let Some(physical) = physical_keys(&entry)
            {
                for (i, other) in next.iter().enumerate() {
                    if Some(i) != index
                        && same_context(&entry, other)
                        && physical_keys(other).as_deref() == Some(&physical)
                    {
                        conflicts.push(i);
                    }
                }
                if !conflicts.is_empty() {
                    description = format!(
                        "{} → {}",
                        crate::grid::keymap::display_keys(&entry.keys),
                        entry
                            .command
                            .as_deref()
                            .unwrap_or_else(|| i18n::text("diagnosis.unbound"))
                    );
                }
            }
            if entry.primary
                && let Some(id) = entry.command.as_deref()
                && let Some(def) = self.command_registry().definition(id)
            {
                let args = serde_json::Value::Object(entry.args.clone());
                for row in next.iter_mut().filter(|row| {
                    row.primary && row.profile == entry.profile && row.modal == entry.modal
                }) {
                    if let Some(other) = row.command.as_deref()
                        && def.same_preset(
                            id,
                            &args,
                            other,
                            &serde_json::Value::Object(row.args.clone()),
                        )
                    {
                        row.primary = false;
                    }
                }
            }
            if let Some(i) = index {
                next[i] = entry;
            } else {
                if !adding
                    && source.layer.is_some()
                    && !source.entry.keys.is_empty()
                    && source.entry.keys != entry.keys
                {
                    next.push(mask(&source.entry, scope));
                }
                next.push(entry);
            }
        }
        if !conflicts.is_empty() {
            for &i in conflicts.iter().rev() {
                next.remove(i);
            }
            let plan = Review {
                scope,
                source: self
                    .keymap_source(scope)
                    .ok_or_else(|| Failure::unavailable("keymap_scope_unavailable"))?,
                profile: self.keymap_preferences(scope).0.map(str::to_owned),
                entries: self.keymap_bindings(scope)?.to_vec(),
                replacement: Some(Replacement {
                    registration: source.entry.command.as_ref().and_then(|id| {
                        self.command_registry()
                            .registration(id)
                            .map(|stamp| (id.clone(), stamp))
                    }),
                    conflicts,
                    next,
                    description,
                    from_editor: op == Op::Save,
                }),
            };
            self.palette.as_mut().unwrap().preview(plan);
            self.sync(window, cx);
            return Ok(());
        }
        self.execute_command(
            "keymap.edit",
            json!({"scope":scope,"bindings":next}),
            call,
            window,
            cx,
        )
        .into_ready()
        .unwrap()?;
        if op == Op::Save {
            self.close_palette(window, cx);
        } else {
            self.sync(window, cx);
        }
        Ok(())
    }
}
