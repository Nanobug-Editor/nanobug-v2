//! Lifecycle of installed parser assets. A release change invalidates every worker cache.
//! All reads and compilations run on the syntax lanes, never the supervisor or UI thread.
use super::*;
use nanobug_plugin_sdk::language::registration::Parser;

#[derive(Default)]
pub(super) struct Parsers {
    providers: BTreeMap<String, (Arc<Release>, Parser)>,
    associations: BTreeMap<String, String>,
    store: Option<InstallStore>,
}

impl Engine {
    pub(in crate::plugins::session::engine) fn sync_parsers(&mut self) {
        let mut parsers = Parsers::default();
        for (namespace, record) in &self.records {
            if !self.enabled
                || !record.enabled
                || !record
                    .grants
                    .contains(&nanobug_plugin_sdk::Permission::ReadDocument)
                || self
                    .store
                    .compatibility()
                    .check(&record.release.manifest)
                    .is_err()
            {
                continue;
            }
            for declaration in &record.release.manifest.languages {
                let (Some(name), Some(parser)) = (&declaration.grammar, &declaration.parser) else {
                    continue;
                };
                if parsers.providers.contains_key(name) || parsers.providers.len() >= 32 {
                    continue;
                }
                parsers.providers.insert(
                    name.clone(),
                    (Arc::clone(&self.releases[namespace]), parser.clone()),
                );
                for selector in declaration.extensions.iter().chain([&declaration.filetype]) {
                    parsers
                        .associations
                        .entry(selector.to_ascii_lowercase())
                        .or_insert_with(|| name.clone());
                }
            }
        }
        if parsers.providers.is_empty() && !self.has_parsers {
            return;
        }
        self.has_parsers = !parsers.providers.is_empty();
        parsers.store = Some(self.store.clone());
        let registry = Arc::new(parsers);
        let lane = || Syntax {
            registry: registry.clone(),
            ..Default::default()
        };
        self.syntax = Arc::new(Mutex::new(lane()));
        self.preview_syntax = Arc::new(Mutex::new(preview_syntax::PreviewSyntax::with_parser(
            lane(),
        )));
        self.snapshot_syntax = Arc::new(Mutex::new(
            preview_syntax::large::LargeSyntax::with_parser(lane()),
        ));
    }
}

impl Syntax {
    pub(in crate::plugins::session::engine) fn digests(&self) -> impl Iterator<Item = &str> {
        self.registry
            .providers
            .values()
            .map(|(release, _)| release.digest.as_str())
    }
    pub(in crate::plugins::session::engine) fn contributed(
        &self,
        path: Option<&std::path::Path>,
        filetype: Option<&str>,
    ) -> Option<String> {
        let key = filetype.or_else(|| path?.extension()?.to_str())?;
        self.registry
            .associations
            .get(&key.to_ascii_lowercase())
            .cloned()
    }

    pub(super) fn ensure_parser(&mut self, language: &str) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.restart.ready(Instant::now()),
            "Syntax worker is recovering"
        );
        if self.worker.is_none() {
            self.loaded.clear();
            self.worker = Some(
                Worker::start("syntax", None)
                    .inspect_err(|_| self.restart.failed(Instant::now()))?,
            );
        }
        let Some((release, parser)) = self.registry.providers.get(language) else {
            return Ok(());
        };
        if self.loaded.contains(language) {
            return Ok(());
        }
        let bytes = self
            .registry
            .store
            .as_ref()
            .context("Missing parser store")?
            .verified_asset_bytes(release, &parser.wasm, 6 * 1024 * 1024)?;
        let worker = self.worker.as_ref().unwrap();
        let reply = worker
            .post(Request::LoadGrammar {
                id: 0,
                language: language.into(),
                symbol: parser.symbol.clone(),
                bytes,
                highlights: parser.highlights.clone(),
            })
            .and_then(|()| worker.wait(Duration::from_secs(8)));
        match reply {
            Ok(Reply::Parsed { id: 0, .. }) => {
                self.loaded.insert(language.into());
                Ok(())
            }
            Ok(Reply::Error { message, .. }) => anyhow::bail!(message),
            _ => {
                self.worker.take();
                self.restart.failed(Instant::now());
                anyhow::bail!("Unable to load grammar")
            }
        }
    }
}
