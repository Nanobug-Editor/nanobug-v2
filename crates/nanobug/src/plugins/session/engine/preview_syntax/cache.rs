//! Bounded, rebuildable token caches. Keys contain content/provider digests, never caller IDs.
use super::{ProviderInput, SyntaxRequest, SyntaxResponse};
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, path::Path};
const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 32;

/// Memory and disk contain token offsets only; source text is not persisted here.
#[derive(Default)]
pub(super) struct Cache {
    entries: VecDeque<(String, SyntaxResponse, usize)>,
    bytes: usize,
}

/// Provider configuration/digest changes invalidate both successful and built-in fallback results.
pub(super) fn key<'a>(
    parsers: impl Iterator<Item = &'a str>,
    request: &SyntaxRequest,
    providers: &[ProviderInput],
    include_builtins: bool,
    embedded: bool,
) -> String {
    let mut hash = Sha256::new();
    hash.update(b"nanobug-syntax-v2");
    // Invalidate built-in token rules on host rebuilds even before the next application release.
    static RULES: std::sync::LazyLock<[u8; 32]> = std::sync::LazyLock::new(|| {
        let mut h = Sha256::new();
        h.update(include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/crates/syntax/src/markdown/mod.rs"
        )));
        h.update(include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/crates/syntax/src/markdown/code_blocks.rs"
        )));
        h.update(include_bytes!("markdown.rs"));
        h.update(include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/plugins/runtime/src/syntax/highlight.rs"
        )));
        h.update(include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/plugins/bundled/languages/src/colors.rs"
        )));
        h.update(include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/plugins/bundled/languages/filetypes.json"
        )));
        h.update(include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/Cargo.lock"
        )));
        h.finalize().into()
    });
    hash.update(*RULES);
    for digest in parsers {
        hash.update(digest);
    }
    hash.update([u8::from(include_builtins)]);
    hash.update([u8::from(embedded)]);
    hash.update(serde_json::to_vec(&(&request.document.path, &request.filetype)).unwrap());
    hash.update(request.document.text.as_bytes());
    for provider in providers {
        hash.update(
            serde_json::to_vec(&(
                &provider.record.release.digest,
                &provider.module,
                &provider.settings,
                &provider.profile,
                provider
                    .fence_profiles
                    .as_ref()
                    .and_then(|p| p.project.as_deref()),
            ))
            .unwrap(),
        );
    }
    format!("{:x}", hash.finalize())
}

impl Cache {
    pub(super) fn get(&mut self, root: &Path, key: &str) -> Option<SyntaxResponse> {
        if let Some(i) = self.entries.iter().position(|(k, _, _)| k == key) {
            let entry = self.entries.remove(i)?;
            let result = entry.1.clone();
            self.entries.push_back(entry);
            return Some(result);
        }
        let path = root.join("syntax-cache").join(format!("{key}.json"));
        let bytes = crate::plugins::package::read_limited(&path, (MAX_BYTES / 4) as u64).ok()?;
        let result: SyntaxResponse = serde_json::from_slice(&bytes).ok()?;
        if result.status != nanobug_plugin_sdk::syntax::SyntaxStatus::Ready
            || result.highlights.len() > nanobug_plugin_sdk::syntax::MAX_HIGHLIGHTS
        {
            return None;
        }
        self.remember(key.to_owned(), result.clone());
        Some(result)
    }
    pub(super) fn put(&mut self, root: &Path, key: String, result: &SyntaxResponse) {
        self.remember(key.clone(), result.clone());
        let dir = root.join("syntax-cache");
        let _ = (|| -> anyhow::Result<()> {
            std::fs::create_dir_all(&dir)?;
            let bytes = serde_json::to_vec(result)?;
            if bytes.len() > MAX_BYTES / 4 {
                return Ok(());
            }
            let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
            std::io::Write::write_all(&mut temp, &bytes)?;
            temp.persist(dir.join(format!("{key}.json")))?;
            let mut files: Vec<_> = std::fs::read_dir(&dir)?
                .filter_map(Result::ok)
                .filter_map(|f| {
                    let meta = f.metadata().ok()?;
                    (meta.is_file() && f.path().extension().is_some_and(|e| e == "json"))
                        .then_some((meta.modified().ok(), meta.len(), f.path()))
                })
                .collect();
            files.sort_by_key(|f| f.0);
            let mut size: u64 = files.iter().map(|f| f.1).sum();
            let mut count = files.len();
            for (_, bytes, path) in files {
                if count <= MAX_ENTRIES && size <= MAX_BYTES as u64 {
                    break;
                }
                if std::fs::remove_file(path).is_ok() {
                    count -= 1;
                    size = size.saturating_sub(bytes);
                }
            }
            Ok(())
        })();
    }
    fn remember(&mut self, key: String, response: SyntaxResponse) {
        if let Some(i) = self.entries.iter().position(|(k, _, _)| *k == key)
            && let Some((_, _, old)) = self.entries.remove(i)
        {
            self.bytes -= old;
        }
        let bytes = response.highlights.len()
            * std::mem::size_of::<nanobug_plugin_sdk::language::Highlight>();
        while self.entries.len() >= MAX_ENTRIES || self.bytes + bytes > MAX_BYTES {
            let Some((_, _, old)) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= old;
        }
        self.bytes += bytes;
        self.entries.push_back((key, response, bytes));
    }
}
