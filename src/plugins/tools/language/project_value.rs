//! Bounded TOML discovery for formatter arguments with optional parent inheritance.
use crate::plugins::package::read_limited;
use anyhow::{Context, Result, ensure};
use nanobug_plugin_sdk::profiles::ProjectValue;
use std::{io, path::Path};
use toml::Value;
const MANIFEST_LIMIT: u64 = 1024 * 1024;

pub(super) fn lookup(spec: &ProjectValue, root: &Path, directory: &Path) -> Result<Option<String>> {
    let read = |doc: &Value| {
        spec.inherited_path
            .iter()
            .try_fold(doc, |v, k| v.get(k.as_str()))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let mut ancestors = directory.ancestors().take_while(|p| p.starts_with(root));
    while let Some(dir) = ancestors.next() {
        let Some(doc) = read_manifest(root, &dir.join(&spec.filename))? else {
            continue;
        };
        let Some(section) = doc.get(spec.section.as_str()) else {
            return Ok(None);
        };
        let Some(value) = section.get(spec.key.as_str()) else {
            return Ok(Some(spec.default.clone()));
        };
        if let Some(value) = value.as_str() {
            return Ok(Some(value.to_owned()));
        }
        ensure!(
            value.get(spec.inherit.as_str()).and_then(Value::as_bool) == Some(true),
            "Expected a string or inherited value for {}",
            spec.key
        );
        let inherited =
            if let Some(base) = section.get(spec.inherit.as_str()).and_then(Value::as_str) {
                read_manifest(root, &dir.join(base).join(&spec.filename))?
                    .as_ref()
                    .and_then(read)
            } else if doc.get(spec.inherit.as_str()).is_some() {
                read(&doc)
            } else {
                let mut result = None;
                for parent in ancestors {
                    if let Some(doc) = read_manifest(root, &parent.join(&spec.filename))?
                        && doc.get(spec.inherit.as_str()).is_some()
                    {
                        result = read(&doc);
                        break;
                    }
                }
                result
            };
        return Ok(Some(inherited.with_context(|| {
            format!("Missing inherited {} within the open project", spec.key)
        })?));
    }
    Ok(None)
}
fn read_manifest(root: &Path, path: &Path) -> Result<Option<Value>> {
    let resolved = match path.canonicalize() {
        Ok(resolved) => resolved,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("Cannot resolve {}", path.display()));
        }
    };
    ensure!(
        resolved.starts_with(root),
        "Project manifest is outside the open project"
    );
    ensure!(resolved.is_file(), "Project manifest is not a regular file");
    let bytes = read_limited(&resolved, MANIFEST_LIMIT)
        .with_context(|| format!("Cannot read {}", path.display()))?;
    let text =
        std::str::from_utf8(&bytes).with_context(|| format!("{} is not UTF-8", path.display()))?;
    let manifest =
        toml::from_str(text).with_context(|| format!("Cannot parse {}", path.display()))?;
    Ok(Some(manifest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn cargo_edition(root: &Path, directory: &Path) -> Result<Option<String>> {
        let spec = crate::plugins::profiles::PREVIOUS.formatters["rustfmt"]
            .project_value
            .as_ref()
            .unwrap();
        lookup(spec, root, directory)
    }

    #[test]
    fn cargo_edition_distinguishes_inheritance_from_the_legacy_default() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path().canonicalize()?;
        let member = root.join("crates/member");
        let source = member.join("src");
        fs::create_dir_all(&source)?;
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = ['crates/member']\n[workspace.package]\nedition = '2024'\n",
        )?;
        let manifest = member.join("Cargo.toml");
        fs::write(
            &manifest,
            "[package]\nname = 'member'\nedition.workspace = true\n",
        )?;
        assert_eq!(cargo_edition(&root, &source)?.as_deref(), Some("2024"));
        fs::write(&manifest, "[package]\nname = 'member'\n")?;
        assert_eq!(cargo_edition(&root, &source)?.as_deref(), Some("2015"));
        assert_eq!(cargo_edition(&root, &root)?, None);
        Ok(())
    }
}
