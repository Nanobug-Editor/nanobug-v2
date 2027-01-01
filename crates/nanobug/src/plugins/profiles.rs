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
    formatter_adapters: BTreeMap<String, archive::FormatterAdapter>,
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
    toml::from_str(include_str!(concat!(
        env!("NANOBUG_WORKSPACE_DIR"),
        "/plugins/languages/compatibility.toml"
    )))
    .expect("invalid bundled language compatibility catalog")
});

impl super::package::Release {
    /// Select the private policy once per verified release, before starting its guest.
    pub fn worker_compatibility(&self) -> Option<nanobug_plugin_wire::Compatibility> {
        let manifest = &self.manifest;
        let commands = manifest.command_contract();
        let Some(entry) = previous(manifest) else {
            return commands.then_some(nanobug_plugin_wire::Compatibility {
                commands,
                ..Default::default()
            });
        };
        Some(nanobug_plugin_wire::Compatibility {
            commands,
            profile_alias: PREVIOUS
                .packages
                .get(&manifest.id)
                .filter(|_| manifest.profiles.is_none())
                .map(|old| old.input_key.clone()),
            query: entry.query.clone(),
            offline: entry.offline.clone(),
            formatter: entry.formatter.clone(),
        })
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

#[test]
fn worker_policy_applies_only_to_a_registered_package_release() {
    let mut release: super::package::Release = serde_json::from_value(serde_json::json!({
        "manifest":{"id":"sql","name":"SQL","version":"0.1.1","engines":{"nanobug":"*"}},
        "digest":"test", "files":{}, "source":"old.zip"
    }))
    .unwrap();
    let policy = release.worker_compatibility().unwrap();
    assert_eq!(
        policy.profile_alias.as_deref(),
        Some("document_sql_dialect")
    );
    assert_eq!(policy.query.as_deref(), Some("sql"));
    assert_eq!(policy.offline.as_deref(), Some("sqlformat"));
    release.manifest.name = "Unrelated".into();
    assert!(release.worker_compatibility().is_none());
    release.manifest.name = "SQL".into();
    release.manifest.version = semver::Version::new(0, 2, 1);
    assert!(release.worker_compatibility().is_none());
}
