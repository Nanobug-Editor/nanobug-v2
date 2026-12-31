//! Local import decisions are independent of run-time consent and permission grants.
//! Always inspect the active overlay, including references in global parents.
use super::*;
use crate::grid::keymap::transfer::{Item, Pending, Preview, ReviewList};
use nanobug::{
    commands::{Risk, composites::Operand},
    i18n::text,
};
use sequences::profile::Profile;
use serde_json::{Value, json};

struct Assessment {
    relink: bool,
    reason: &'static str,
    stamp: Option<String>,
    details: Vec<(String, String)>,
}

impl Assessment {
    fn unknown(id: &str) -> Self {
        Self {
            relink: false,
            reason: "transfer.unknown",
            stamp: None,
            details: vec![("ID".into(), id.into())],
        }
    }
}

pub(in crate::grid::workspace::keymap::config) struct Graph<'a> {
    registry: &'a HostRegistry,
    commands: BTreeMap<&'a str, &'a Composite>,
}

impl<'a> Graph<'a> {
    pub(in crate::grid::workspace::keymap::config) fn new(
        registry: &'a HostRegistry,
        global: &'a Catalog,
        local: Option<&'a Catalog>,
    ) -> Self {
        let commands = global
            .commands
            .iter()
            .chain(local.into_iter().flat_map(|c| &c.commands))
            .map(|c| (c.id.as_str(), c))
            .collect();
        Self { registry, commands }
    }

    fn inspect(&self, id: &str, args: Value) -> Option<Assessment> {
        let mut work = vec![(id, args, BTreeMap::<&str, &str>::new())];
        let mut digest = Sha256::new();
        let mut details = vec![];
        let mut risk = Risk::Low;
        let mut relink = false;
        // References to results have no concrete value yet. The compiler projects
        // their worst case onto the parent. Include the unresolved expression to
        // invalidate an earlier decision when its source or fallback changes.
        let mut remaining = 4096usize;
        while let Some((name, args, sources)) = work.pop() {
            let Ok((mut review, mut options)) = self.registry.review_preset(name, &args) else {
                return Some(Assessment::unknown(name));
            };
            let Some(def) = self.registry.definition(name) else {
                return Some(Assessment::unknown(name));
            };
            if review.risk == Risk::Unknown {
                return Some(Assessment::unknown(name));
            }
            // A step receiving a result will not use the receiver's default,
            // including when that result passes through a nested user command.
            if let Some(fields) = options.as_object_mut() {
                fields.retain(|key, _| !sources.contains_key(key.as_str()));
            }
            let confirms = Workspace::confirms_import(&review.id, &options);
            if confirms {
                review.risk = Risk::High;
                review.causes.push("action".into());
            }
            risk = risk.combine(review.risk);
            let Ok(bytes) = serde_json::to_vec(&(
                &review.id,
                &review.owner,
                &review.permissions,
                def.target,
                review.risk,
                &review.causes,
                &options,
            )) else {
                return Some(Assessment::unknown(name));
            };
            digest.update(bytes);
            let title = match review.owner {
                nanobug::commands::Owner::Host => {
                    let title = def.name_for(name, &options);
                    nanobug::i18n::lookup(title).unwrap_or(title)
                }
                nanobug::commands::Owner::Composite(_) => &def.name,
                nanobug::commands::Owner::Plugin(_) => "",
            };
            let caption = if title.is_empty() {
                review.id
            } else {
                format!("{} · {}", review.id, title.replace(char::is_control, "�"))
            };
            details.push(("ID".into(), caption));
            for (field, source) in sources {
                details.push((field.to_owned(), format!("← {source}")));
            }
            if review.risk == Risk::High && !review.causes.is_empty() {
                let mut fields = review.causes;
                if confirms {
                    fields = vec![text("transfer.confirmation").to_owned()];
                } else if matches!(review.owner, nanobug::commands::Owner::Host)
                    && options.get("force") == Some(&Value::Bool(true))
                {
                    for field in fields.iter_mut().filter(|f| *f == "force") {
                        *field = text("transfer.force").to_owned();
                    }
                }
                details.push((
                    text("transfer.high").into(),
                    nanobug::i18n::format(
                        "command_prompt.options",
                        &[("fields", &fields.join(", "))],
                    ),
                ));
            }
            for field in def.parameters.iter().filter(|p| p.kind.is_sensitive()) {
                relink = true;
                let Ok(bytes) = serde_json::to_vec(&(&field.name, &field.kind)) else {
                    return Some(Assessment::unknown(name));
                };
                digest.update(bytes);
                details.push((field.name.clone(), text("transfer.private").into()));
            }
            for (field, value) in options.as_object().into_iter().flatten() {
                details.push((field.clone(), value.to_string()));
            }
            for permission in review.permissions {
                details.push((text("transfer.permission").into(), permission));
            }
            let Some(command) = self.commands.get(name) else {
                continue;
            };
            let Some(next) = remaining.checked_sub(command.steps.len()) else {
                return Some(Assessment::unknown(name));
            };
            remaining = next;
            for step in command.steps.iter().rev() {
                let mut args = json!({});
                let mut sources = BTreeMap::new();
                for (key, input) in &step.args {
                    let actual = match input {
                        Operand::Value { value } => Some(value),
                        Operand::Reference { from, .. } => {
                            from.strip_prefix("input.").and_then(|path| {
                                path.split('.').try_fold(&options, |value, key| {
                                    if value.is_array() {
                                        value.get(key.parse::<usize>().ok()?)
                                    } else {
                                        value.get(key)
                                    }
                                })
                            })
                        }
                    };
                    if let Some(value) = actual {
                        args[key] = value.clone()
                    } else if let Operand::Reference { from, .. } = input {
                        sources.insert(key.as_str(), from.as_str());
                        let Ok(bytes) = serde_json::to_vec(&(key, input)) else {
                            return Some(Assessment::unknown(name));
                        };
                        digest.update(bytes);
                    }
                }
                work.push((&step.command, args, sources));
            }
        }
        (risk == Risk::High || relink).then(|| Assessment {
            relink,
            reason: if risk == Risk::High {
                "transfer.high"
            } else {
                "transfer.sensitive"
            },
            stamp: Some(format!("{:x}", digest.finalize())),
            details,
        })
    }

    fn binding(&self, entry: &Entry) -> Option<Assessment> {
        if entry.unbind {
            return None;
        }
        self.inspect(entry.command.as_deref()?, Value::Object(entry.args.clone()))
    }

    fn warning(&self, item: &Item) -> Option<&'static str> {
        match item {
            Item::Binding(binding) => self.binding(binding),
            Item::Command(command) => self.inspect(&command.id, json!({})),
        }
        .map(|review| review.reason)
    }

    pub(in crate::grid::workspace::keymap::config) fn pending_binding(
        &self,
        entry: &Entry,
    ) -> bool {
        entry.import_review.as_ref().is_some_and(|previous| {
            self.binding(entry)
                .is_some_and(|a| a.stamp.as_ref() != Some(previous))
        })
    }

    pub(in crate::grid::workspace::keymap::config) fn pending_commands(&self) -> BTreeSet<String> {
        let mut reverse: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut work = vec![];
        for (id, command) in &self.commands {
            for step in &command.steps {
                reverse.entry(&step.command).or_default().push(id);
            }
            if let Some(previous) = command.import_review.as_ref()
                && self
                    .inspect(id, json!({}))
                    .is_some_and(|a| a.stamp.as_ref() != Some(previous))
            {
                work.push(*id);
            }
        }
        // Block the entire caller, including earlier steps that by themselves
        // could run. This also covers existing local parents of a new override.
        let mut blocked = BTreeSet::new();
        while let Some(id) = work.pop() {
            if blocked.insert(id.to_owned())
                && let Some(parents) = reverse.get(id)
            {
                work.extend(parents)
            }
        }
        blocked
    }
}

fn layers(profile: &mut Profile) -> CommandResult<(Catalog, Catalog)> {
    let global = profile.layer_mut(Location::Global)?.0.clone();
    let local = profile
        .layer_mut(Location::Project)
        .map(|(commands, _)| commands.clone())
        .unwrap_or_default();
    Ok((global, local))
}

impl Workspace {
    pub(super) fn annotate_import(
        &self,
        preview: &mut Preview,
        profile: &mut Profile,
        kept: bool,
    ) -> CommandResult<()> {
        let (global, local) = layers(profile)?;
        let Ok(registry) = sequences::compile(self.command_registry(), &global, &local) else {
            // Keeping a same-ID command with an incompatible signature can
            // invalidate its imported parents. Allow choosing Copy or Replace;
            // final validation of the selected graph remains mandatory.
            for change in preview.changes.iter_mut().filter(|c| c.keep == kept) {
                change.warning = Some("transfer.unknown");
            }
            return Ok(());
        };
        let graph = Graph::new(&registry, &global, Some(&local));
        // Global imports also take effect outside the active project. A local
        // override must never mask the operation stored in the global profile.
        let base = (!local.commands.is_empty())
            .then(|| sequences::compile(self.command_registry(), &global, &Catalog::default()))
            .transpose()?;
        let base = base.as_ref().map(|r| Graph::new(r, &global, None));
        for i in 0..preview.changes.len() {
            let change = &preview.changes[i];
            if change.keep != kept {
                continue;
            }
            let item = preview.resolved(change);
            let current = graph.warning(&item);
            let outside = base
                .as_ref()
                .filter(|_| change.scope == Location::Global)
                .and_then(|graph| graph.warning(&item));
            preview.changes[i].warning = match (current, outside) {
                (Some("transfer.unknown"), _) | (_, Some("transfer.unknown")) => {
                    Some("transfer.unknown")
                }
                (Some("transfer.high"), _) | (_, Some("transfer.high")) => Some("transfer.high"),
                _ => current.or(outside),
            };
        }
        Ok(())
    }

    fn pending_reviews(&self, profile: &mut Profile) -> CommandResult<ReviewList> {
        let (global, local) = layers(profile)?;
        let graph = Graph::new(self.command_registry(), &global, Some(&local));
        let mut items = vec![];
        for scope in [Location::Global, Location::Project] {
            let Ok((catalog, bindings)) = profile.layer_mut(scope) else {
                continue;
            };
            let mut add = |index, command, assessment: Assessment, label, repair| {
                items.push(Pending {
                    scope,
                    index,
                    command,
                    label,
                    repair,
                    relink: assessment.relink,
                    reason: assessment.reason,
                    stamp: assessment.stamp,
                    details: assessment.details,
                });
            };
            for (index, c) in catalog.commands.iter().enumerate() {
                if scope == Location::Global && local.commands.iter().any(|local| local.id == c.id)
                {
                    continue;
                }
                if let Some(previous) = &c.import_review
                    && let Some(review) = graph.inspect(&c.id, json!({}))
                    && review.stamp.as_ref() != Some(previous)
                {
                    let mut review = review;
                    let mut repair = None;
                    if review.stamp.is_none() {
                        for (i, step) in c.steps.iter().enumerate() {
                            if graph
                                .registry
                                .definition(&step.command)
                                .is_none_or(|d| d.risk == Risk::Unknown)
                            {
                                review
                                    .details
                                    .push((format!("#{}", i + 1), step.command.clone()));
                                repair.get_or_insert_with(|| step.command.clone());
                            }
                        }
                    }
                    add(
                        index,
                        true,
                        review,
                        Item::Command(c.clone()).label(),
                        repair,
                    );
                }
            }
            for (index, entry) in bindings.iter().enumerate() {
                if let Some(previous) = &entry.import_review
                    && let Some(review) = graph.binding(entry)
                    && review.stamp.as_ref() != Some(previous)
                {
                    let repair = entry.command.clone().filter(|_| review.stamp.is_none());
                    add(
                        index,
                        false,
                        review,
                        Item::Binding(entry.clone()).label(),
                        repair,
                    );
                }
            }
        }
        Ok(ReviewList {
            fingerprint: profile.fingerprint(),
            items,
        })
    }

    pub(in crate::grid::workspace) fn review_imports(&self) -> CommandResult<ReviewList> {
        let mut profile = self.command_profile(true)?;
        self.pending_reviews(&mut profile)
    }

    pub(in crate::grid::workspace) fn decide_import(
        &mut self,
        fingerprint: [u8; 32],
        item: Pending,
        replacement: Option<&str>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        let mut profile = self.command_profile(true)?;
        let current = self.pending_reviews(&mut profile)?;
        if current.fingerprint != fingerprint || !current.items.contains(&item) {
            return Err(Failure::unavailable("stale_keymap"));
        }
        let (catalog, bindings) = profile.layer_mut(item.scope)?;
        if let Some(id) = replacement {
            let previous = item
                .repair
                .as_deref()
                .ok_or_else(|| Failure::denied("risk_unverified"))?;
            if id == previous
                || !self
                    .command_registry()
                    .definition(id)
                    .is_some_and(|d| self.discoverable(d) && d.risk != Risk::Unknown)
            {
                return Err(Failure::failed("invalid_replacement"));
            }
            if item.command {
                let command = &mut catalog.commands[item.index];
                let step = command
                    .steps
                    .iter_mut()
                    .find(|s| s.command == previous)
                    .ok_or_else(|| Failure::unavailable("stale_keymap"))?;
                step.command = id.to_owned();
                command.import_review = Some(String::new());
            } else {
                let entry = &mut bindings[item.index];
                entry.command = Some(id.to_owned());
                entry.replace_default = false;
                entry.import_review = Some(String::new());
            }
        } else {
            let stamp = item
                .stamp
                .ok_or_else(|| Failure::denied("risk_unverified"))?;
            if item.command {
                catalog.commands[item.index].import_review = Some(stamp);
            } else {
                bindings[item.index].import_review = Some(stamp);
            }
        }
        let mut edits = profile.prepare()?;
        self.track_review_in_backup(&mut edits)?;
        profile.commit_prepared(self, w, cx, &edits)
    }
}
