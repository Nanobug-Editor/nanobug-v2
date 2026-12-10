//! Retain exact storage keys independently from the effective values shown by the form.

use nanobug::plugins::session::{ConfigScope, Rule, ScanOverride};
use serde_json::Value;
use std::collections::BTreeMap;

impl super::PluginCoordinator {
    /// Read installed metadata for relabeling settings without exposing session state for mutation.
    pub(in crate::grid::workspace) fn installed_packages(
        &self,
    ) -> &[nanobug::plugins::package::Installed] {
        &self.view.installed
    }
}

/// Immutable release and backend affected by an open settings page.
pub(in crate::grid::workspace) struct Source {
    pub namespace: String,
    pub digest: String,
    pub data: Data,
}

pub(in crate::grid::workspace) enum Data {
    Enabled(bool),
    /// One module's activation override, committed through the settings supervisor.
    Rule(StoredRule),
    Manifest {
        scope: ConfigScope,
        /// Remove a newly created empty owner record when restoring full inheritance.
        owner_was_absent: bool,
        fields: BTreeMap<String, StoredField>,
    },
    Scan {
        project: u64,
        opening: ScanOverride,
        applied: ScanOverride,
    },
}

/// Keep the inherited template and exact override snapshots for Apply, Cancel and compensation.
pub(in crate::grid::workspace) struct StoredRule {
    pub scope: ConfigScope,
    pub module: String,
    pub owner_was_absent: bool,
    pub opening: Option<Rule>,
    pub previous: Option<Rule>,
    pub applied: Option<Rule>,
    /// The code field can retain an unused draft while switching to an explicit boolean mode.
    pub script: String,
    /// Current inherited code used by Reset and as a starting point for customization.
    pub template: String,
    /// Verified package source used when a global override is removed.
    pub bundled: String,
}

pub(in crate::grid::workspace) struct StoredField {
    pub opening: BTreeMap<String, Value>,
    pub applied: BTreeMap<String, Value>,
    /// Raw aliases/absence before the most recent successful write, for a failed cross-page transaction.
    pub previous: BTreeMap<String, Value>,
    /// Current value inherited when this scope has no valid explicit override.
    pub fallback: Value,
    pub declaration: nanobug::plugins::package::SettingDecl,
    /// Resolved value at opening, possibly inherited from a different scope.
    pub opening_value: Value,
    /// Plugin arrays, objects, nonintegers, and unrestricted values use editable JSON.
    pub json_text: bool,
}
