//! Optional, display-only UTF-8 Markdown at the package root.
use super::{
    Identity, MANIFEST, MAX_ARCHIVE, MAX_MANIFEST, Manifest, Version, ZipArchive, read_limited,
};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path, sync::Arc};

pub(super) const MAX_DOCUMENT: u64 = 256 * 1024;
pub(super) const MAX_TOTAL: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Readme {
    pub filename: String,
    pub language: String,
    pub markdown: Arc<str>,
}

#[derive(Clone, Debug, Default)]
pub struct Readmes(Arc<[Readme]>);

pub(super) fn language(filename: &str) -> Option<String> {
    if filename == "README" {
        return Some("en".into());
    }
    let tag = filename.strip_prefix("README_")?;
    let mut parts = tag.split('-');
    let primary = parts.next()?;
    if !(2..=3).contains(&primary.len())
        || !primary.bytes().all(|b| b.is_ascii_lowercase())
        || tag.len() > 32
        || !parts
            .all(|p| (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return None;
    }
    Some(normalize(tag))
}

fn normalize(tag: &str) -> String {
    let tag = tag.to_ascii_lowercase();
    if tag == "jp" { "ja".into() } else { tag }
}

impl Readmes {
    pub(super) fn staged(files: &BTreeMap<String, String>, root: &Path) -> Self {
        Self::load(files.keys(), |name, limit| {
            read_limited(&root.join(name), limit).ok()
        })
    }

    pub(super) fn load<'a>(
        names: impl Iterator<Item = &'a String>,
        mut read: impl FnMut(&str, u64) -> Option<Vec<u8>>,
    ) -> Self {
        let mut docs = Vec::<Readme>::new();
        let mut remaining = MAX_TOTAL;
        for name in names.filter(|n| language(n).is_some()).take(64) {
            let Some(language) = language(name) else {
                continue;
            };
            if docs.iter().any(|doc| doc.language == language) {
                continue;
            }
            let limit = MAX_DOCUMENT.min(remaining as u64);
            let Some(bytes) = read(name, limit).filter(|v| v.len() as u64 <= limit) else {
                continue;
            };
            remaining -= bytes.len();
            let Ok(text) = std::str::from_utf8(&bytes) else {
                continue;
            };
            let text = text.trim_start_matches('\u{feff}').trim();
            if text.is_empty() || text.contains('\0') {
                continue;
            }
            docs.push(Readme {
                filename: name.clone(),
                language,
                markdown: Arc::from(text),
            });
        }
        docs.sort_by_key(|doc| match doc.language.as_str() {
            "en" => 0,
            "zh" => 1,
            "ja" => 2,
            _ => 3,
        });
        Self(docs.into())
    }

    pub fn documents(&self) -> &[Readme] {
        &self.0
    }

    /// Prefer an exact language, then its base, English and finally the first usable document.
    pub fn select(&self, locale: &str) -> Option<&Readme> {
        let tag = normalize(locale);
        let base = tag.split('-').next().unwrap_or_default();
        [tag.as_str(), base, "en"]
            .into_iter()
            .find_map(|key| self.0.iter().find(|doc| doc.language == key))
            .or_else(|| self.0.first())
    }

    /// Read a selected marketplace preview off the UI thread. No extraction or code execution.
    /// Actual installation still performs the full package review independently.
    pub fn preview(path: &Path, identity: &Identity, version: &Version) -> Option<Self> {
        let file = File::open(path).ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > MAX_ARCHIVE {
            return None;
        }
        let mut zip = ZipArchive::new(file).ok()?;
        if zip.len() > 4096 {
            return None;
        }
        let mut names = zip.file_names().map(str::to_owned).collect::<Vec<_>>();
        names.sort();
        let mut read = |name: &str, limit: u64| {
            let entry = zip.by_name(name).ok()?;
            if !entry.is_file() || entry.size() > limit {
                return None;
            }
            let mut bytes = Vec::new();
            entry.take(limit + 1).read_to_end(&mut bytes).ok()?;
            (bytes.len() as u64 <= limit).then_some(bytes)
        };
        let data = read(MANIFEST, MAX_MANIFEST)?;
        let manifest: Manifest = toml::from_str(std::str::from_utf8(&data).ok()?).ok()?;
        if manifest.identity() != *identity || manifest.version != *version {
            return None;
        }
        Some(Self::load(names.iter(), read))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_localized_assets_are_bounded_and_match_editor_language() {
        let files = BTreeMap::from([
            ("README".to_string(), b"English".to_vec()),
            ("README_zh".to_string(), "\u{feff}中文".as_bytes().to_vec()),
            ("README_jp".to_string(), "日本語".as_bytes().to_vec()),
            ("README_fr".to_string(), b"fr".to_vec()),
            ("README_de".to_string(), vec![0xff]),
            ("README_es".to_string(), b" \r\n".to_vec()),
            ("README_it".to_string(), vec![1; MAX_DOCUMENT as usize + 1]),
            ("README.md".to_string(), b"dev".to_vec()),
            ("sub/README".to_string(), b"nested".to_vec()),
            ("README_../x".to_string(), b"path".to_vec()),
        ]);
        let docs = Readmes::load(files.keys(), |path, _| files.get(path).cloned());
        assert_eq!(docs.documents().len(), 4);
        assert_eq!(&*docs.select("zh-CN").unwrap().markdown, "中文");
        assert_eq!(docs.select("ja-JP").unwrap().filename, "README_jp");
        assert_eq!(docs.select("jp").unwrap().filename, "README_jp");
        assert_eq!(docs.select("fr-CA").unwrap().filename, "README_fr");
        assert_eq!(docs.select("de").unwrap().filename, "README");
        assert!(Readmes::default().select("en").is_none());
    }
}
