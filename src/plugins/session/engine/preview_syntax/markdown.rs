//! Compose embedded language colors on the existing bounded syntax worker.
use super::*;
use crate::syntax::markdown::{code_blocks, code_extension};

/// Recognize a Markdown `request` with the same explicit-type precedence as provider matching.
pub(super) fn matches(request: &SyntaxRequest) -> bool {
    request.filetype.as_deref().map_or_else(
        || {
            request
                .document
                .path
                .as_deref()
                .is_some_and(crate::syntax::markdown::is_markdown)
        },
        |kind| matches!(kind, "markdown" | "md"),
    )
}

impl PreviewSyntax {
    /// Project fenced colors into `response`, returning whether a transient failure forbids caching.
    /// Children share `id`, provider settings, the `deadline` and cancellation of their parent `request`.
    pub(super) fn markdown_fences(
        &mut self,
        id: &mut u64,
        store: &InstallStore,
        providers: &[ProviderInput],
        request: &SyntaxRequest,
        reply: &Answer,
        deadline: Instant,
        response: &mut SyntaxResponse,
    ) -> bool {
        let mut failed = false;
        let blocks = code_blocks(&request.document.text);
        for (index, block) in blocks
            .iter()
            .filter(|block| block.language.is_some())
            .enumerate()
        {
            if index >= 128 || Instant::now() >= deadline || reply.is_closed() {
                response.truncated = true;
                return true;
            }
            let language = block.language.as_deref().unwrap();
            // The name only selects a grammar. Never turn fence text into a real file operation.
            if !language
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || b"_+-".contains(&ch))
                || language.len() > 64
            {
                continue;
            }
            let child = SyntaxRequest {
                document: DocumentSnapshot {
                    path: Some(PathBuf::from(format!(
                        "__nanobug_fence.{}",
                        code_extension(language)
                    ))),
                    opening: request.document.opening,
                    revision: request.document.revision,
                    text: block.text.clone(),
                },
                filetype: Some(language.to_owned()),
            };
            let colors = self.highlight(id, store, providers, child, reply, deadline, false);
            failed |= matches!(
                colors.status,
                SyntaxStatus::Failed | SyntaxStatus::Busy | SyntaxStatus::TooLarge
            );
            response.truncated |= colors.truncated;
            response
                .highlights
                .extend(block.source_highlights(&colors.highlights));
        }
        failed
    }
}
