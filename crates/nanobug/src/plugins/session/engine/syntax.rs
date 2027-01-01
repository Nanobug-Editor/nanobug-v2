//! Recoverable syntax worker, separate from plugin execution and installation.
use super::*;
#[derive(Default)]
pub(super) struct Syntax {
    pub(super) worker: Option<Worker>,
    registry: Arc<Parsers>,
    loaded: BTreeSet<String>,
    pub(super) restart: Backoff,
}

mod parsers;
use parsers::Parsers;

impl Syntax {
    /// Only the host can submit private snapshot paths; guests never obtain filesystem access.
    pub(super) fn viewport(
        &mut self,
        id: u64,
        language: String,
        path: PathBuf,
        opening: u64,
        revision: u64,
        ranges: Vec<nanobug_plugin_sdk::language::ByteRange>,
    ) -> anyhow::Result<serde_json::Value> {
        self.ensure_parser(&language)?;
        let worker = self.worker.as_ref().unwrap();
        let result = worker
            .post(Request::SyntaxViewport {
                id,
                language,
                path,
                opening,
                revision,
                ranges,
            })
            .and_then(|()| worker.wait(Duration::from_secs(7)));
        match result {
            Ok(Reply::Parsed { id: actual, value }) if actual == id => Ok(value),
            Ok(Reply::Error {
                id: actual,
                message,
                ..
            }) if actual == id => anyhow::bail!(message),
            _ => {
                self.worker.take();
                anyhow::bail!("Large syntax worker stopped")
            }
        }
    }
    pub(super) fn parse(
        &mut self,
        id: u64,
        language: String,
        document: nanobug_plugin_sdk::DocumentSnapshot,
        query: Option<String>,
    ) -> anyhow::Result<serde_json::Value> {
        anyhow::ensure!(language.len() <= 32, "Invalid grammar name");
        self.ensure_parser(&language)?;
        self.request(id, document, |document| match query {
            Some(query) => Request::QuerySyntax {
                id,
                language,
                query,
                document,
            },
            None => Request::Parse {
                id,
                language,
                document,
            },
        })
    }

    /// Read named node ranges for a native editor operation on `document` in `language`.
    pub(super) fn node_ranges(
        &mut self,
        id: u64,
        language: &str,
        document: DocumentSnapshot,
    ) -> anyhow::Result<Vec<std::ops::Range<usize>>> {
        self.ensure_parser(language)?;
        let value = self.request(id, document, |document| Request::SyntaxNodes {
            id,
            language: language.into(),
            document,
        })?;
        let ranges: Vec<nanobug_plugin_sdk::language::ByteRange> = serde_json::from_value(value)?;
        Ok(ranges
            .into_iter()
            .map(|range| range.start..range.end)
            .collect())
    }

    /// Send a syntax request with identifier `id`, constructing it from pathless `document` bytes.
    fn request(
        &mut self,
        id: u64,
        mut document: DocumentSnapshot,
        request: impl FnOnce(Box<DocumentSnapshot>) -> Request,
    ) -> anyhow::Result<serde_json::Value> {
        // Parsing only needs bytes and version identity. Keep paths out of the worker message.
        document.path = None;
        let worker = self.worker.as_ref().expect("syntax worker started");
        let document = Box::new(document);
        let response = worker
            .post(request(document))
            .and_then(|()| worker.wait(Duration::from_secs(2)));
        match response {
            Ok(Reply::Parsed { id: actual, value }) if actual == id => Ok(value),
            Ok(Reply::Error {
                id: actual,
                message,
                ..
            }) if actual == id => Err(anyhow::anyhow!(message)),
            _ => {
                self.worker.take();
                self.restart.failed(Instant::now());
                anyhow::bail!("Syntax worker stopped");
            }
        }
    }
}
