//! Read-only migration metadata for bundles released before profile contributions existed.
pub(super) mod archive;
pub(super) use archive::previous;
use nanobug_plugin_sdk::profiles::{LanguageServer, Profiles};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Deserialize)]
pub(super) struct PreviousPackage {
    pub preferences: String,
    pub fallback: String,
    pub context_key: String,
    pub input_key: String,
    pub profiles: Profiles,
}

#[derive(Deserialize)]
pub(super) struct Catalog {
    archive: BTreeMap<String, archive::Entry>,
    pub packages: BTreeMap<String, PreviousPackage>,
    pub servers: BTreeMap<String, LanguageServer>,
    pub windows_search: BTreeMap<String, nanobug_plugin_sdk::native_tools::WindowsSearch>,
    pub repository: nanobug_plugin_sdk::native_tools::Repository,
    pub legacy_server: String,
    legacy_server_key: String,
    pub adapters: BTreeMap<String, String>,
    pub scan_settings: BTreeMap<String, String>,
    pub formatters: BTreeMap<String, nanobug_plugin_sdk::profiles::Formatter>,
}

pub(super) static PREVIOUS: LazyLock<Catalog> = LazyLock::new(|| {
    toml::from_str(include_str!("../../plugins/languages/compatibility.toml"))
        .expect("invalid bundled language compatibility catalog")
});

impl super::package::Release {
    /// Build compatibility fields for a worker request from the verified release.
    /// Ordinary activation, read-only preview and direct worker clients use the same policy.
    pub fn guest_fields(&self, profile: Option<&str>) -> BTreeMap<String, serde_json::Value> {
        let manifest = &self.manifest;
        let mut fields = BTreeMap::new();
        let Some(entry) = previous(manifest) else {
            return fields;
        };
        if manifest.profiles.is_none()
            && let Some((old, value)) = PREVIOUS.packages.get(&manifest.id).zip(profile)
        {
            fields.insert(old.input_key.clone(), value.into());
        }
        if let Some(grammar) = &entry.query {
            fields.insert("archive_query".into(), grammar.clone().into());
        }
        if let Some(tool) = &entry.offline {
            fields.insert("archive_offline".into(), tool.clone().into());
        }
        if let Some(tool) = &entry.formatter {
            fields.insert("archive_formatter".into(), tool.clone().into());
        }
        fields
    }
}

/// Match a saved package preference across an upgrade or rollback.
pub fn same_provider(a: &str, b: &str) -> bool {
    [(a, b), (b, a)].iter().any(|(id, previous)| {
        PREVIOUS
            .packages
            .get(*id)
            .is_some_and(|p| p.profiles.choices.contains_key(*previous))
    })
}
