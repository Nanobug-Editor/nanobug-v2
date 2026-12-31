//! Shared value types. No runtime, installed packages, authority or filesystem paths.
use super::{Entry, Location};
use nanobug::i18n::text;

fn binding_label(entry: &Entry) -> String {
    let keys = if entry.keys.is_empty() {
        text("diagnosis.unbound").into()
    } else {
        super::display_keys(&entry.keys)
    };
    let command = entry
        .command
        .as_deref()
        .unwrap_or_else(|| text("diagnosis.unbound"));
    if entry.enabled == Some(false) {
        format!("{} · {keys} → {command}", text("diagnosis.disabled"))
    } else {
        format!("{keys} → {command}")
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(in crate::grid) enum Range {
    #[default]
    Dependencies,
    Bindings,
    All,
}

#[derive(Clone)]
pub(in crate::grid) struct Choice {
    pub scope: Location,
    pub index: usize,
    pub label: String,
    pub checked: bool,
}

#[derive(Clone, Default)]
pub(in crate::grid) struct Selection {
    pub range: Range,
    pub project: Option<bool>,
    pub choices: Vec<Choice>,
}

impl Selection {
    pub(in crate::grid) fn append(&mut self, scope: Location, items: &[Entry]) {
        self.choices
            .extend(items.iter().enumerate().map(|(index, item)| Choice {
                scope,
                index,
                label: binding_label(item),
                checked: true,
            }));
    }
    pub(in crate::grid) fn visible(&self) -> usize {
        self.choices
            .iter()
            .take_while(|item| item.scope == Location::Global || self.project == Some(true))
            .count()
    }
}

use nanobug::commands::{Registration, composites::Composite};

#[derive(Clone, PartialEq)]
pub(in crate::grid) enum Item {
    Command(Composite),
    Binding(Entry),
}

impl Item {
    pub(in crate::grid) fn label(&self) -> String {
        match self {
            Self::Command(c) => format!("{}   {}", c.id, c.name),
            Self::Binding(b) => binding_label(b),
        }
    }
}

#[derive(Clone)]
pub(in crate::grid) struct Proposal {
    pub scope: Location,
    pub value: Item,
    pub missing: Vec<String>,
    pub local: Vec<Item>,
    pub keep: bool,
    pub warning: Option<&'static str>,
    pub replacement: Option<String>,
}

#[derive(Clone)]
pub(in crate::grid) struct Preview {
    pub fingerprint: [u8; 32],
    pub registrations: Vec<(String, Registration)>,
    pub changes: Vec<Proposal>,
    pub reserved: std::collections::BTreeSet<String>,
    pub bindings: Vec<(Location, Entry)>,
}

use nanobug::shortcuts::bindings::Sequence;

pub(in crate::grid) fn conflict(a: &Entry, b: &Entry) -> bool {
    if a.enabled == Some(false) || b.enabled == Some(false) {
        // A disabled row reserves neither the physical key nor a plugin default.
        // Only the very same saved row counts as a duplicate across machines.
        return a.enabled == b.enabled
            && a.keys == b.keys
            && a.command == b.command
            && *a
                == Entry {
                    import_review: a.import_review.clone(),
                    ..b.clone()
                };
    }
    same_slot(a, b)
}

pub(in crate::grid) fn keep_local(local: &Entry, incoming: &Entry) -> bool {
    // Importing an active version of an action disabled on this machine needs
    // an explicit choice. Choosing it still leaves the disabled row intact.
    conflict(local, incoming)
        || (local.enabled == Some(false)
            && incoming.enabled != Some(false)
            && local.command == incoming.command
            && local.unbind == incoming.unbind
            && same_slot(local, incoming))
}

fn same_slot(a: &Entry, b: &Entry) -> bool {
    if a.replace_default && b.replace_default && a.command == b.command {
        return true;
    }
    let physical = |keys: &str| {
        keys.parse::<Sequence>()
            .ok()
            .map(|k| k.to_string().replace("<Leader>", "Space"))
    };
    !a.keys.is_empty()
        && a.profile == b.profile
        && a.modal == b.modal
        && a.focus == b.focus
        && a.mode == b.mode
        && a.text == b.text
        && a.when == b.when
        && physical(&a.keys) == physical(&b.keys)
}

impl Preview {
    pub(in crate::grid) fn check_bindings(&self) -> Result<(), &'static str> {
        let mut selected = Vec::new();
        for change in self.changes.iter().filter(|c| !c.keep) {
            let Item::Binding(binding) = self.resolved(change) else {
                continue;
            };
            if selected
                .iter()
                .any(|(scope, entry)| *scope == change.scope && conflict(entry, &binding))
            {
                return Err("transfer.occupied");
            }
            selected.push((change.scope, binding));
        }
        Ok(())
    }

    pub(in crate::grid) fn competing_row(&self, index: usize, candidate: &Entry) -> Option<usize> {
        let scope = self.changes[index].scope;
        self.changes.iter().enumerate().position(|(i, other)| {
            i != index
                && other.scope == scope
                && !other.keep
                && matches!(other.value, Item::Binding(_))
                && matches!(self.resolved(other), Item::Binding(old) if conflict(&old, candidate))
        })
    }

    pub(in crate::grid) fn decide(
        &mut self,
        index: Option<usize>,
        choice: usize,
    ) -> Result<(), &'static str> {
        // A skipped shortcut may since have been assigned to a different row.
        // Reject the new decision without changing that row or leaving Compare.
        if choice == 1
            && let Some(i) = index
            && let Item::Binding(binding) = &self.changes[i].value
            && self.competing_row(i, binding).is_some()
        {
            return Err("transfer.occupied");
        }
        if index.is_none() && choice != 0 {
            // A batch can bring skipped competitors back into play. Commit the
            // whole decision only after checking it against manual assignments.
            let mut next = self.clone();
            next.choose(index, choice);
            next.check_bindings()?;
            self.changes = next.changes;
        } else {
            self.choose(index, choice);
        }
        Ok(())
    }

    fn choose(&mut self, index: Option<usize>, choice: usize) {
        let mut taken = self.reserved.clone();
        let mut copies = std::collections::BTreeMap::new();
        for (n, change) in self.changes.iter().enumerate() {
            if index.is_some_and(|i| i != n)
                && let Item::Command(c) = &change.value
                && let Some(id) = &change.replacement
            {
                taken.insert(id.clone());
                copies.insert(c.id.clone(), id.clone());
            }
        }
        for (n, change) in self.changes.iter_mut().enumerate() {
            if index.is_some_and(|i| i != n)
                || (index.is_none()
                    && choice != 0
                    && matches!(change.value, Item::Binding(_))
                    && change.replacement.is_some())
            {
                continue;
            }
            change.replacement = None;
            change.keep = choice == 0;
            if choice == 2 {
                match &change.value {
                    Item::Command(c) => {
                        let id = copies.entry(c.id.clone()).or_insert_with(|| {
                            let mut candidate = format!("{}_copy", c.id);
                            let mut serial = 2;
                            while !taken.insert(candidate.clone()) {
                                candidate = format!("{}_copy{serial}", c.id);
                                serial += 1;
                            }
                            candidate
                        });
                        change.replacement = Some(id.clone());
                    }
                    Item::Binding(_) => change.keep = !change.local.is_empty(),
                }
            }
        }
    }

    pub(in crate::grid) fn manual(
        &mut self,
        index: usize,
        value: &str,
    ) -> Result<(), &'static str> {
        let change = &self.changes[index];
        let value = value.trim();
        match &change.value {
            Item::Command(_) => {
                if !value.starts_with("user.")
                    || !nanobug::commands::Definition::valid_id(value)
                    || self.reserved.contains(value)
                    || self
                        .changes
                        .iter()
                        .enumerate()
                        .any(|(i, c)| i != index && c.replacement.as_deref() == Some(value))
                {
                    return Err("transfer.occupied");
                }
            }
            Item::Binding(entry) => {
                value
                    .parse::<Sequence>()
                    .map_err(|_| "key_center.invalid_keys")?;
                let mut candidate = entry.clone();
                candidate.keys = value.into();
                candidate.replace_default = false;
                if self
                    .bindings
                    .iter()
                    .any(|(scope, old)| *scope == change.scope && conflict(old, &candidate))
                    || self.competing_row(index, &candidate).is_some()
                {
                    return Err("transfer.occupied");
                }
            }
        }
        self.changes[index].keep = false;
        self.changes[index].replacement = Some(value.into());
        Ok(())
    }

    /// Resolve all imported references against the complete set of decisions.
    /// A local override always shadows the global item, even if it was kept.
    pub(in crate::grid) fn resolved(&self, change: &Proposal) -> Item {
        let rewrite = |id: &mut String| {
            if !id.starts_with("user.") {
                return;
            }
            for scope in [change.scope, Location::Global] {
                if let Some(c) = self.changes.iter().find(|candidate| {
                    candidate.scope == scope
                        && matches!(&candidate.value,Item::Command(cmd) if cmd.id==*id)
                }) {
                    if let Some(replacement) = &c.replacement {
                        id.clone_from(replacement)
                    }
                    break;
                }
            }
        };
        let mut value = change.value.clone();
        match &mut value {
            Item::Command(c) => {
                if let Some(id) = &change.replacement {
                    c.id.clone_from(id)
                }
                for step in &mut c.steps {
                    rewrite(&mut step.command)
                }
            }
            Item::Binding(b) => {
                if let Some(id) = &mut b.command {
                    rewrite(id)
                }
                if let Some(keys) = &change.replacement {
                    b.keys.clone_from(keys);
                    b.replace_default = false;
                }
            }
        }
        value
    }
}

#[derive(Clone, PartialEq)]
pub(in crate::grid) struct Restore {
    pub stamp: [u8; 32],
    pub paths: Vec<(String, bool)>,
}

#[derive(Clone, PartialEq)]
pub(in crate::grid) struct Pending {
    pub command: bool,
    pub relink: bool,
    pub repair: Option<String>,
    pub scope: Location,
    pub index: usize,
    pub label: String,
    pub reason: &'static str,
    pub stamp: Option<String>,
    pub details: Vec<(String, String)>,
}

#[derive(Clone, PartialEq)]
pub(in crate::grid) struct ReviewList {
    pub fingerprint: [u8; 32],
    pub items: Vec<Pending>,
}
