//! Large immutable sources share the syntax worker without repeating source text on every scroll.
use super::*;
use crate::plugins::session::SnapshotSyntax;
use std::io::Write;

/// Private spools and Markdown parses retain at most two document identities, with a byte budget.
#[derive(Default)]
pub(in crate::plugins::session::engine) struct LargeSyntax {
    parser: Syntax,
    sources: std::collections::VecDeque<Source>,
}
struct Source {
    content: Arc<crate::document::DocumentContent>,
    opening: u64,
    file: tempfile::NamedTempFile,
    markdown: Option<Vec<Highlight>>,
}

impl Engine {
    pub(in crate::plugins::session::engine) fn highlight_snapshot(
        &mut self,
        request: SnapshotSyntax,
        reply: async_channel::Sender<SyntaxResponse>,
    ) {
        let id = self.next();
        let job = Arc::new(Mutex::new(Some((request, reply))));
        let queued = Arc::clone(&job);
        let service = Arc::clone(&self.snapshot_syntax);
        if !self.snapshot_syntax_io.submit(move || {
            let (request, reply) = queued.lock().unwrap().take().unwrap();
            if reply.is_closed() {
                return;
            }
            let response = service.lock().unwrap().highlight(id, request);
            let _ = reply.try_send(response);
        }) {
            let (request, reply) = job.lock().unwrap().take().unwrap();
            let _ = reply.try_send(response(&request, SyntaxStatus::Busy));
        }
    }
}

fn response(request: &SnapshotSyntax, status: SyntaxStatus) -> SyntaxResponse {
    SyntaxResponse::empty(
        &DocumentSnapshot {
            path: None,
            opening: request.opening,
            revision: request.source.revision,
            text: String::new(),
        },
        status,
    )
}

impl LargeSyntax {
    pub(in crate::plugins::session::engine) fn with_parser(parser: Syntax) -> Self {
        Self {
            parser,
            ..Default::default()
        }
    }

    fn highlight(&mut self, id: u64, request: SnapshotSyntax) -> SyntaxResponse {
        let mut response = response(&request, SyntaxStatus::Unavailable);
        if request.source.text.len() > crate::comparison_service::MAX_SOURCE_BYTES
            || request.ranges.len() > 512
            || request
                .ranges
                .iter()
                .any(|r| r.start > r.end || r.end > request.source.text.len())
        {
            response.status = SyntaxStatus::TooLarge;
            return response;
        }
        let markdown = request.filetype.as_deref().map_or_else(
            || {
                request
                    .path
                    .as_deref()
                    .is_some_and(crate::syntax::markdown::is_markdown)
            },
            |t| matches!(t, "markdown" | "md"),
        );
        let custom = self
            .parser
            .contributed(request.path.as_deref(), request.filetype.as_deref());
        let grammar = custom.as_deref().or_else(|| {
            crate::plugins::session::builtin_syntax_grammar(
                request.path.as_deref(),
                request.filetype.as_deref(),
            )
        });
        if !markdown && grammar.is_none() {
            return response;
        }
        let result = (|| -> anyhow::Result<Vec<Highlight>> {
            let index = self.sources.iter().position(|s| {
                s.opening == request.opening && Arc::ptr_eq(&s.content, &request.source)
            });
            let mut source = if let Some(index) = index {
                self.sources.remove(index).unwrap()
            } else {
                while self.sources.len() >= 2
                    || self
                        .sources
                        .iter()
                        .map(|s| s.content.text.len())
                        .sum::<usize>()
                        + request.source.text.len()
                        > 96 * 1024 * 1024
                {
                    if self.sources.pop_front().is_none() {
                        break;
                    }
                }
                let mut file = tempfile::NamedTempFile::new()?;
                file.write_all(request.source.text.as_bytes())?;
                file.flush()?;
                Source {
                    content: Arc::clone(&request.source),
                    opening: request.opening,
                    file,
                    markdown: None,
                }
            };
            let result = if markdown {
                let spans = source.markdown.get_or_insert_with(|| {
                    crate::syntax::markdown::parse(&source.content.text).spans
                });
                Ok(spans
                    .iter()
                    .filter(|s| {
                        request
                            .ranges
                            .iter()
                            .any(|r| s.range.start < r.end && s.range.end > r.start)
                    })
                    .cloned()
                    .collect())
            } else {
                self.parser
                    .viewport(
                        id,
                        grammar.unwrap().into(),
                        source.file.path().to_owned(),
                        request.opening,
                        request.source.revision,
                        request
                            .ranges
                            .iter()
                            .map(|r| nanobug_plugin_sdk::language::ByteRange {
                                start: r.start,
                                end: r.end,
                            })
                            .collect(),
                    )
                    .and_then(|value| {
                        let query: nanobug_plugin_sdk::language::SyntaxQuery =
                            serde_json::from_value(value)?;
                        response.truncated = !query.complete;
                        Ok(
                            nanobug_plugin_sdk::language::DocumentFeatures::from_captures(
                                &source.content.text,
                                query.captures,
                            )
                            .highlights,
                        )
                    })
            };
            self.sources.push_back(source);
            result
        })();
        match result {
            Ok(spans) => {
                response.highlights = Highlight::flatten(spans);
                response.status = SyntaxStatus::Ready;
                response.provider = Some(format!(
                    "builtin:{}",
                    if markdown {
                        "markdown"
                    } else {
                        grammar.unwrap()
                    }
                ));
            }
            Err(error) => {
                response.status = SyntaxStatus::Failed;
                response.message = Some(error.to_string());
            }
        }
        response
    }
}
