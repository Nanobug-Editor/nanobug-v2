//! Build a plugin archive from explicitly declared assets and optional root documentation.
use super::{
    Keymaps, MANIFEST, MAX_ARCHIVE, MAX_FILE, MAX_MANIFEST, MAX_UNPACKED, Manifest, hash_bytes,
    portable_path, read_limited, readme,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use zip::{ZipWriter, write::SimpleFileOptions};

pub(crate) fn is_documentation(name: &str) -> bool {
    readme::language(name).is_some()
}

/// Share discovery with local Cargo reloads. Never walk a repository or follow a README link.
pub(crate) fn documentation_files(root: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    let mut languages = BTreeSet::new();
    let mut total = 0;
    for item in fs::read_dir(root)? {
        let entry = item?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(tag) = readme::language(&name) else {
            continue;
        };
        ensure!(
            entry.file_type()?.is_file(),
            "{name} must be a regular file"
        );
        ensure!(languages.insert(tag), "Duplicate README language in {name}");
        let bytes = read_limited(&entry.path(), readme::MAX_DOCUMENT)?;
        let text = std::str::from_utf8(&bytes).with_context(|| format!("{name} must be UTF-8"))?;
        ensure!(
            !text.trim_start_matches('\u{feff}').trim().is_empty() && !text.contains('\0'),
            "Invalid README text in {name}"
        );
        total += bytes.len();
        ensure!(
            total <= readme::MAX_TOTAL && files.len() < 64,
            "Too much plugin documentation"
        );
        files.insert(name, bytes);
    }
    ensure!(
        files.is_empty() || files.contains_key("README"),
        "Provide the default English README alongside translations"
    );
    Ok(files)
}

fn asset(root: &Path, name: &str, limit: u64) -> Result<Vec<u8>> {
    portable_path(name)?;
    let path = root
        .join(name)
        .canonicalize()
        .with_context(|| format!("Missing plugin asset {name}"))?;
    ensure!(
        path.starts_with(root) && path.is_file(),
        "Asset outside plugin directory: {name}"
    );
    read_limited(&path, limit)
}

/// The optional WASM directory holds Cargo artifacts. Other assets are relative to the manifest.
/// Successful publication is atomic and never overwrites an existing archive.
pub fn pack_plugin(source: &Path, wasm_dir: Option<&Path>, output: &Path) -> Result<()> {
    ensure!(
        output
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("zip")),
        "Output must be a ZIP"
    );
    let root = source.canonicalize()?;
    let wasm_dir = wasm_dir.map(Path::canonicalize).transpose()?;
    let content = asset(&root, MANIFEST, MAX_MANIFEST)?;
    let manifest: Manifest = toml::from_str(std::str::from_utf8(&content)?)?;
    let mut assets = BTreeMap::<String, PathBuf>::new();
    for parser in manifest
        .languages
        .iter()
        .filter_map(|lang| lang.parser.as_ref())
    {
        assets.insert(parser.wasm.clone(), root.clone());
    }
    for module in &manifest.modules {
        if let Some(wasm) = &module.wasm {
            assets.insert(wasm.clone(), wasm_dir.as_ref().unwrap_or(&root).clone());
        }
        if let Some(rule) = &module.rule {
            assets.insert(rule.clone(), root.clone());
        }
    }
    for name in manifest.keymaps.iter().chain(
        manifest
            .tools
            .values()
            .filter_map(|tool| tool.executable.as_ref()),
    ) {
        assets.insert(name.clone(), root.clone());
    }
    let mut files = documentation_files(&root)?;
    files.insert(MANIFEST.into(), content);
    let mut seen = BTreeSet::new();
    let mut hashes = BTreeMap::new();
    let mut total = 0;
    let mut out =
        tempfile::NamedTempFile::new_in(output.parent().context("Missing output folder")?)?;
    let mut zip = ZipWriter::new(out.as_file_mut());
    for item in files.into_iter().map(Ok).chain(
        assets
            .into_iter()
            .map(|(name, dir)| asset(&dir, &name, MAX_FILE).map(|bytes| (name, bytes))),
    ) {
        let (name, bytes) = item?;
        ensure!(
            seen.insert(name.to_ascii_lowercase()),
            "Duplicate plugin asset {name}"
        );
        total += bytes.len() as u64;
        ensure!(
            seen.len() <= 4096 && total <= MAX_UNPACKED,
            "Plugin package exceeds its size limit"
        );
        zip.start_file(&name, SimpleFileOptions::default())?;
        zip.write_all(&bytes)?;
        hashes.insert(name, hash_bytes(&bytes));
    }
    manifest.validate(&hashes)?;
    Keymaps::load(&root, &manifest)?;
    zip.finish()?.sync_all()?;
    ensure!(
        out.as_file().metadata()?.len() <= MAX_ARCHIVE,
        "ZIP too large"
    );
    out.persist_noclobber(output)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::package::{InstallStore, Readmes};
    #[test]
    fn package_preview_install_and_reload_only_verified_documentation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::write(
            root.join(MANIFEST),
            "name='Test'\nid='test'\nversion='1.0.0'\n[engines]\nnanobug='*'\n",
        )?;
        fs::write(root.join("README.md"), "Developer notes")?;
        let archive = root.join("plugin.zip");
        fs::write(root.join("README_zh"), "中文")?;
        assert!(pack_plugin(root, None, &archive).is_err());
        assert!(!archive.exists());
        fs::write(root.join("README"), "# English")?;
        fs::write(root.join("README_jp"), "日本語")?;
        pack_plugin(root, None, &archive)?;
        assert!(pack_plugin(root, None, &archive).is_err());
        let store = InstallStore::new(root.join("profile"));
        let package = store.prepare(&archive)?;
        let m = &package.release.manifest;
        let docs = Readmes::preview(&archive, &m.identity(), &m.version).unwrap();
        assert_eq!(docs.documents().len(), 3);
        assert_eq!(package.release.files.len(), 4);
        assert_eq!(
            &*package.release.readmes.select("ja-JP").unwrap().markdown,
            "日本語"
        );
        let record = store.install(package, &BTreeSet::new())?;
        assert_eq!(
            &*store.list_leased()?[0]
                .release
                .readmes
                .select("zh-CN")
                .unwrap()
                .markdown,
            "中文"
        );
        fs::write(
            store.object_path(&record.release)?.join("README_zh"),
            "Changed",
        )?;
        assert_eq!(
            &*store.list_leased()?[0]
                .release
                .readmes
                .select("zh-CN")
                .unwrap()
                .markdown,
            "# English"
        );
        Ok(())
    }
}
