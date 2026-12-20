//! Reader for a frozen, identity- and version-scoped release catalog.
use super::PREVIOUS;
use crate::plugins::package::Manifest;
use nanobug_plugin_sdk::comparison::{CaptureInput, CaptureResult};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
pub(super) struct FormatterAdapter {
    name: String,
    versions: semver::VersionReq,
    tool: String,
    adapter: String,
    project_value: Value,
}

/// Reuse a frozen provider only for the registered package and exact old declaration.
pub(in crate::plugins) fn formatter_adapter(
    manifest: &Manifest,
    module: &crate::plugins::package::Module,
    tool: &str,
) -> Option<&'static str> {
    let entry = PREVIOUS.formatter_adapters.get(&manifest.id)?;
    let matched = match &module.archived_formatter {
        Some(field) => field == &entry.project_value,
        None => {
            module.formatter.is_none() && previous(manifest)?.formatter.as_deref() == Some(tool)
        }
    };
    (matched
        && entry.name == manifest.name
        && entry.versions.matches(&manifest.version)
        && entry.tool == tool)
        .then_some(&entry.adapter)
}

#[derive(Deserialize)]
pub(in crate::plugins) struct Entry {
    name: String,
    versions: semver::VersionReq,
    #[serde(default)]
    pub servers: Vec<String>,
    pub formatter: Option<String>,
    pub offline: Option<String>,
    pub query: Option<String>,
    pub tool: Option<String>,
    pub search: Option<String>,
    pub capture: Option<Layout>,
}

pub(in crate::plugins) fn previous(manifest: &Manifest) -> Option<&'static Entry> {
    PREVIOUS
        .archive
        .get(&manifest.id)
        .filter(|entry| entry.name == manifest.name && entry.versions.matches(&manifest.version))
}

#[derive(Deserialize)]
pub(in crate::plugins) struct Layout {
    inputs: [String; 2],
    skip: Vec<String>,
    handle: String,
    runs: String,
}

impl Layout {
    /// Adapt only the fields named by the previous provider's wire description.
    pub(in crate::plugins) fn capture<T>(
        &self,
        body: &mut Value,
        pointer: &str,
        prepare: impl FnOnce(CaptureInput) -> anyhow::Result<(CaptureResult, T)>,
    ) -> anyhow::Result<Option<T>> {
        let Some(pair) = body.pointer_mut(pointer).filter(|v| !v.is_null()) else {
            return Ok(None);
        };
        if self
            .skip
            .iter()
            .any(|p| pair.pointer(p).is_some_and(|v| !v.is_null()))
        {
            return Ok(None);
        }
        let mut take = |path: &str| -> anyhow::Result<String> {
            match pair.pointer_mut(path) {
                Some(Value::String(s)) => Ok(std::mem::take(s)),
                _ => anyhow::bail!("Missing complete comparison source"),
            }
        };
        let (result, data) = prepare(CaptureInput {
            left: take(&self.inputs[0])?,
            right: take(&self.inputs[1])?,
        })?;
        pair[&self.handle] = result.handle.into();
        pair[&self.runs] = serde_json::to_value(result.runs)?;
        Ok(Some(data))
    }
}

#[test]
fn archived_layout_is_bound_to_release_and_identity() {
    let mut manifest: Manifest =
        toml::from_str("name='Git'\nid='git'\nversion='0.1.48'\n[engines]\nnanobug='*'").unwrap();
    let layout = previous(&manifest).unwrap().capture.as_ref().unwrap();
    let mut data = serde_json::json!({"pair":{"new":{"text":"abc"},"old":{"text":"c"},"meta":27}});
    layout
        .capture(&mut data, "/pair", |value| {
            assert_eq!(value.left, "abc");
            assert_eq!(value.right, "c");
            Ok((
                CaptureResult {
                    handle: 77,
                    runs: vec![],
                },
                (),
            ))
        })
        .unwrap();
    assert_eq!(data["pair"]["comparison"], 77);
    assert_eq!(data["pair"]["meta"], 27);
    manifest.name = "Other".into();
    assert!(previous(&manifest).is_none());
    manifest.name = "Git".into();
    manifest.version = semver::Version::new(0, 1, 49);
    assert!(previous(&manifest).is_none());
}

/// Only the compatibility reader knows the retired spelling. Preserve the wire
/// key when saving an installed release so a rollback can still read the store.
pub(in crate::plugins) mod modules {
    use super::{PREVIOUS, Value};
    use crate::plugins::package::Module;
    use serde::{
        Deserialize, Deserializer, Serialize, Serializer, de::Error as _, ser::Error as _,
    };

    pub fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<Module>, D::Error> {
        Vec::<Value>::deserialize(input)?
            .into_iter()
            .map(|mut value| {
                if let Some(fields) = value.as_object_mut() {
                    if fields.contains_key("legacy_server") {
                        return Err(D::Error::custom("reserved module field"));
                    }
                    if let Some(flag) = fields.remove(&PREVIOUS.legacy_server_key) {
                        fields.insert("legacy_server".into(), flag);
                    }
                }
                let old = value
                    .get_mut("formatter")
                    .and_then(Value::as_object_mut)
                    .and_then(|fields| fields.remove("project_value"))
                    .filter(|field| !field.is_null());
                let mut module: Module = serde_json::from_value(value).map_err(D::Error::custom)?;
                module.archived_formatter = old;
                Ok(module)
            })
            .collect()
    }

    pub fn serialize<S: Serializer>(modules: &[Module], out: S) -> Result<S::Ok, S::Error> {
        if !modules
            .iter()
            .any(|m| m.legacy_server || m.archived_formatter.is_some())
        {
            return modules.serialize(out);
        }
        let mut values = serde_json::to_value(modules).map_err(S::Error::custom)?;
        for (module, value) in modules.iter().zip(values.as_array_mut().unwrap()) {
            if let Some(old) = &module.archived_formatter {
                value["formatter"]["project_value"] = old.clone();
            }
            if let Some(fields) = value.as_object_mut()
                && let Some(flag) = fields.remove("legacy_server")
            {
                fields.insert(PREVIOUS.legacy_server_key.clone(), flag);
            }
        }
        values.serialize(out)
    }
}

#[test]
fn old_formatter_is_opaque_and_bound_to_the_original_release() {
    let mut host = serde_json::json!({
        "name":"Rust", "id":"rust", "version":"0.3.7", "engines":{"nanobug":"*"},
        "modules":[{"id":"format","formatter":{"executable":"rustfmt", "args":[],
          "project_value":PREVIOUS.formatter_adapters["rust"].project_value}}]
    });
    let manifest: Manifest = serde_json::from_value(host.clone()).unwrap();
    let adapter = |m: &Manifest| formatter_adapter(m, &m.modules[0], "rustfmt");
    assert_eq!(adapter(&manifest), Some("rust"));
    assert_eq!(
        serde_json::to_value(&manifest).unwrap()["modules"][0]["formatter"]["project_value"],
        host["modules"][0]["formatter"]["project_value"]
    );
    host["version"] = "0.3.8".into();
    assert!(adapter(&serde_json::from_value(host.clone()).unwrap()).is_none());
    host["version"] = "0.3.7".into();
    host["modules"][0]["formatter"]["project_value"]["key"] = "changed".into();
    assert!(adapter(&serde_json::from_value(host).unwrap()).is_none());
}

#[test]
fn historical_module_fields_round_trip_without_becoming_new_manifest_options() {
    let input = "name='Rust'\nid='rust'\nversion='0.3.5'\n[engines]\nnanobug='*'\n[[modules]]\nid='old'\nrust_analyzer=true";
    let manifest: Manifest = toml::from_str(input).unwrap();
    assert!(manifest.modules[0].legacy_server);
    let saved = serde_json::to_value(&manifest).unwrap();
    assert_eq!(saved["modules"][0]["rust_analyzer"], true);
    assert!(saved["modules"][0].get("legacy_server").is_none());
    assert!(serde_json::from_value::<Manifest>(saved).unwrap().modules[0].legacy_server);
    assert!(toml::from_str::<Manifest>(&input.replace("rust_analyzer", "legacy_server")).is_err());
    assert!(toml::from_str::<Manifest>(&input.replace("rust_analyzer", "unknown")).is_err());
}
