//! Versioned interchange. Only selected bindings, definitions and portable IDs may leave the host.
mod backup;
mod export;
mod import;
mod privacy;
mod review;
use super::*;
use crate::grid::keymap::transfer::{Range, Selection};
use nanobug::commands::composites::Composite;
pub(super) use review::Graph;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    version: u32,
    global: Section,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<Section>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Section {
    bindings: Vec<Entry>,
    commands: Vec<Composite>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    missing: BTreeSet<String>,
}

impl Section {
    // Never carry the entire deletion history. A marker is meaningful only
    // for an unresolved step in a command included in this section.
    fn referenced_missing(&self, global: Option<&Self>) -> BTreeSet<String> {
        if self.missing.is_empty() {
            return BTreeSet::new();
        }
        let declared = self
            .commands
            .iter()
            .chain(global.into_iter().flat_map(|g| &g.commands))
            .map(|c| &c.id)
            .collect::<BTreeSet<_>>();
        self.commands
            .iter()
            .flat_map(|command| &command.steps)
            .map(|step| &step.command)
            .filter(|id| {
                self.missing.contains(*id)
                    && id.starts_with("user.")
                    && nanobug::commands::Definition::valid_id(id)
                    && !declared.contains(*id)
            })
            .cloned()
            .collect()
    }
}
