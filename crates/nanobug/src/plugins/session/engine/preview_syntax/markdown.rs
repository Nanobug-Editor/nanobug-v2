//! Compose embedded language colors on the existing bounded syntax worker.
use super::*;
use crate::syntax::markdown::{code_blocks, code_extension};

/// A fenced snippet has a virtual filename and no directory or buffer override.
/// Capture the project preference once, then resolve each child by its own suffix.
#[derive(Clone)]
pub(super) struct FenceProfiles {
    pub(super) definition: Arc<nanobug_plugin_sdk::profiles::Profiles>,
    pub(super) project: Option<String>,
}

impl FenceProfiles {
    pub(super) fn select(&self, path: Option<&std::path::Path>) -> Option<String> {
        self.definition
            .select(path?, None, None, self.project.as_deref())
            .map(|(id, _)| id.to_owned())
    }
}

#[test]
fn fence_profiles_resolve_each_child_independently_of_the_markdown_path() {
    use std::path::Path;

    let mut profiles = FenceProfiles {
        definition: Arc::new(
            crate::plugins::profiles::PREVIOUS.packages["sql"]
                .profiles
                .clone(),
        ),
        project: Some("sqlite".to_owned()),
    };
    let choose = |profiles: &FenceProfiles, name: &str| profiles.select(Some(Path::new(name)));
    assert_eq!(choose(&profiles, "README.md"), None);
    assert_eq!(choose(&profiles, "example.sql").as_deref(), Some("sqlite"));
    assert_eq!(
        choose(&profiles, "example.pgsql").as_deref(),
        Some("postgresql")
    );
    profiles.project = None;
    assert_eq!(choose(&profiles, "example.sql").as_deref(), Some("generic"));
}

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
