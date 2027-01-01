//! Pre-open capability checks independent of project activation and worker readiness.

mod surface;
pub use surface::{SurfaceClient, SurfaceProvider};

use super::{
    package::{HostCompatibility, Installed, Provider},
    session::{Options, View},
};
use crate::view::{ViewContext, ViewPolicy};
use nanobug_plugin_sdk::Permission;
use std::path::Path;

/// Associate declared extensions with read-only buffers, including disabled providers.
/// Authorization is checked separately before changing layout and before sending bytes.
pub fn bind_extensions(installed: &[Installed]) {
    crate::syntax::registry::bind(crate::syntax::registry::Registry::build(
        installed
            .iter()
            .filter(|record| record.enabled)
            .flat_map(|record| &record.release.manifest.languages),
    ));
    crate::document::set_preview_extensions(
        installed
            .iter()
            .flat_map(|package| &package.release.manifest.modules)
            .filter(|module| module.provides.contains(&Provider::Preview))
            .flat_map(|module| {
                module
                    .document_extensions
                    .iter()
                    .filter(move |extension| {
                        ViewPolicy(ViewContext::Editor)
                            .accepts_surface(extension, module.view.as_ref())
                    })
                    .cloned()
            }),
    );
}

/// Match `path` against enabled `installed` declarations compatible with `host`.
/// This static capability check requires document permission and a preview WASM module;
/// project activation rules and runtime readiness are evaluated after opening the file.
pub fn supports_file_preview(
    installed: &[Installed],
    host: &HostCompatibility,
    path: &Path,
) -> bool {
    installed.iter().any(|record| {
        record.enabled
            && record.grants.contains(&Permission::ReadDocument)
            && record
                .release
                .manifest
                .permissions
                .contains(&Permission::ReadDocument)
            && host.check(&record.release.manifest).is_ok()
            && record.release.manifest.modules.iter().any(|module| {
                module.wasm.is_some()
                    && module.provides.contains(&Provider::Preview)
                    && !module.document_extensions.is_empty()
                    && module.accepts_document(Some(path))
                    && path
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|ext| {
                            ViewPolicy(ViewContext::Editor)
                                .accepts_surface(ext, module.view.as_ref())
                        })
            })
    })
}

/// Use `view` once its registry is authoritative, otherwise resolve `options`' exact profile.
/// Empty installed lists after startup must never fall back to stale disk declarations.
pub(super) fn can_preview_with_view(
    options: &Options,
    view: &View,
    path: &Path,
) -> anyhow::Result<bool> {
    if !options.enabled || view.core_only {
        return Ok(false);
    }
    if !view.installations_loaded {
        return options.can_preview_file(path);
    }
    Ok(supports_file_preview(
        &view.installed,
        &HostCompatibility::current(view.development),
        path,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{collections::BTreeMap, fs, sync::Arc};

    /// Construct a recorded preview package without starting a worker or requiring a project.
    fn installed() -> Installed {
        serde_json::from_value(json!({
            "release": {
                "manifest": {
                    "name": "Image", "id": "image", "version": "0.1.0",
                    "engines": {"nanobug": "^0.1.1"}, "permissions": ["read_document"],
                    "modules": [{"id": "preview", "wasm": "image.wasm", "provides": ["preview"],
                        "document_extensions": ["png", "svg", "jpe"]}]
                },
                "digest": "00".repeat(32), "files": {"image.wasm": "11".repeat(32)}, "source": "image.zip"
            },
            "grants": ["read_document"], "previous": null, "enabled": true
        }))
        .unwrap()
    }

    /// Installed capability needs the correct provider, extension, permissions and host version.
    #[test]
    fn preview_availability_checks_declarations_without_ready_modules() {
        let host = HostCompatibility::current(false);
        let available =
            |record: Installed| supports_file_preview(&[record], &host, Path::new("image.PNG"));
        assert!(available(installed()));
        assert!(!supports_file_preview(&[], &host, Path::new("image.png")));
        assert!(!supports_file_preview(
            &[installed()],
            &host,
            Path::new("image.webp")
        ));
        let mut record = installed();
        record.enabled = false;
        assert!(!available(record));
        let mut record = installed();
        record.grants.clear();
        assert!(!available(record));
        let mut record = installed();
        record.release.manifest.modules[0].provides.clear();
        assert!(!available(record));
        let mut record = installed();
        record.release.manifest.modules[0].wasm = None;
        assert!(!available(record));
        let mut record = installed();
        record.release.manifest.engines.nanobug = ">=99.0.0".parse().unwrap();
        assert!(!available(record));
    }

    #[test]
    fn comparison_opt_in_is_scoped_to_its_exact_view_and_features() -> anyhow::Result<()> {
        use crate::view::ViewContext::*;
        let directory = tempfile::tempdir()?;
        let mut record = installed();
        let module = &mut record.release.manifest.modules[0];
        module.document_extensions.insert("csv".into());
        module.view = Some(serde_json::from_value(json!({
            "contexts": ["diff"], "capabilities": ["compare_text", "split", "custom_scroll"]
        }))?);
        let csv = Path::new("report.CSV");
        assert!(!supports_file_preview(
            std::slice::from_ref(&record),
            &HostCompatibility::current(false),
            csv
        ));
        let provider = SurfaceProvider {
            store: Options::take(&mut vec![], directory.path())?.store()?,
            release: Arc::new(record.release),
            module: "preview".into(),
            generation: 1,
        };
        assert!(provider.accepts_view(Diff, csv));
        assert!(!provider.accepts_view(Merge, csv));
        assert!(!provider.accepts_view(Editor, csv));
        assert!(!provider.accepts_view(Embedded, csv));
        assert!(!provider.accepts_view(Diff, Path::new("picture.png")));
        assert_eq!(provider.snapshot_extensions().collect::<Vec<_>>(), ["csv"]);
        Ok(())
    }

    #[test]
    fn ordinary_preview_cannot_claim_text_comparisons() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let mut record = installed();
        record.release.manifest.modules[0]
            .document_extensions
            .insert("csv".into());
        let provider = SurfaceProvider {
            store: Options::take(&mut vec![], directory.path())?.store()?,
            release: Arc::new(record.release),
            module: "preview".into(),
            generation: 1,
        };
        assert!(provider.accepts_snapshot(Path::new("report.csv")));
        assert!(provider.snapshot_extensions().any(|ext| ext == "png"));
        assert!(!provider.snapshot_extensions().any(|ext| ext == "csv"));
        Ok(())
    }

    /// Startup reads the chosen profile, while an initialized empty view and pause stay definitive.
    #[test]
    fn startup_preview_check_uses_profile_until_installations_are_loaded() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let profile = directory.path().join("profile");
        let mut args = vec!["--plugin-profile".into(), profile.clone().into_os_string()];
        let options = Options::take(&mut args, directory.path())?;
        let store = options.clone().store()?;
        let record = installed();
        fs::write(
            store.root().join("installed.json"),
            serde_json::to_vec(&BTreeMap::from([(
                record.release.manifest.identity().namespace(),
                record.clone(),
            )]))?,
        )?;
        let path = Path::new("before-project.PNG");
        assert!(options.can_preview_file(path)?);
        assert!(can_preview_with_view(&options, &View::default(), path)?);
        let mut view = View {
            installations_loaded: true,
            ..View::default()
        };
        assert!(!can_preview_with_view(&options, &view, path)?);
        view.installed = Arc::new(vec![record]);
        assert!(view.modules.is_empty());
        assert!(can_preview_with_view(&options, &view, path)?);
        view.core_only = true;
        assert!(!can_preview_with_view(&options, &view, path)?);
        let mut disabled = options.clone();
        disabled.enabled = false;
        assert!(!disabled.can_preview_file(path)?);
        fs::write(store.root().join("installed.json"), b"broken registry")?;
        assert!(options.can_preview_file(path).is_err());
        Ok(())
    }
}
