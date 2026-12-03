//! Versioned, syntax-only highlighting for arbitrary in-memory source; never starts a language server.
use crate::{DocumentSnapshot, language::Highlight};
use serde::{Deserialize, Serialize};

/// Separate from ordinary editor/diagnostic snapshot limits.
pub const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
/// Bounded UTF-8 spans; a truncated reply must be reported as such by the caller.
pub const MAX_HIGHLIGHTS: usize = 96 * 1024;

/// Source owned by the caller. Paths select a language and are never read from disk.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SyntaxRequest {
    /// Immutable UTF-8 source and caller-owned revision identity.
    pub document: DocumentSnapshot,
    /// Explicit filetype wins over the path extension; absent means automatic recognition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filetype: Option<String>,
}

impl SyntaxRequest {
    /// Validate source/metadata before queueing or increasing a wire budget.
    pub fn valid(&self) -> bool {
        self.document.text.len() <= MAX_TEXT_BYTES
            && self
                .document
                .path
                .as_ref()
                .is_none_or(|p| p.as_os_str().len() <= 4096)
            && self
                .filetype
                .as_ref()
                .is_none_or(|v| !v.is_empty() && v.len() <= 64)
    }
}

/// Ready with no spans is a successful parse, distinct from missing or failed providers.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyntaxStatus {
    /// Valid result, including source containing no syntax tokens.
    Ready,
    /// No enabled installed or built-in provider recognizes the language.
    Unavailable,
    /// Source or metadata exceeded the documented request budget.
    TooLarge,
    /// Bounded queue is full; retry with backoff if the snapshot is still relevant.
    Busy,
    /// The provider failed; message contains diagnostic text suitable for a toast/log.
    Failed,
}

/// Theme-independent UTF-8 byte spans for exactly one caller snapshot.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SyntaxResponse {
    /// Copied caller identity; never identifies another caller's cache entry.
    pub opening: u64,
    /// Exact source revision that the caller must recheck before applying colors.
    pub revision: u64,
    /// Successful, unsupported, deferred or failed processing state.
    pub status: SyntaxStatus,
    /// Installed namespace/module or `builtin:<language>` identifier.
    pub provider: Option<String>,
    /// Sorted, disjoint UTF-8 byte ranges with theme-independent syntax roles.
    pub highlights: Vec<Highlight>,
    /// Processing or span budget prevented complete highlighting.
    pub truncated: bool,
    /// Diagnostic text for logs/toasts, never source-pane content.
    pub message: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Output, Service, ServiceRequest};

    /// Large caller-owned source gets an isolated budget without widening arbitrary fields.
    #[test]
    fn syntax_wire_budget_does_not_allow_large_messages_or_invalid_requests() {
        let request = SyntaxRequest {
            document: DocumentSnapshot {
                path: None,
                opening: 1,
                revision: 0,
                text: "x".repeat(700_000),
            },
            filetype: Some("markdown".into()),
        };
        let mut output = Output {
            services: vec![ServiceRequest {
                token: 1,
                operation: Service::HighlightSyntax { request },
            }],
            ..Default::default()
        };
        let size = serde_json::to_vec(&output).unwrap().len();
        assert_eq!(output.validate_syntax_wire_budget(false, size), Ok(true));
        output.message = "x".repeat(600_000);
        let size = serde_json::to_vec(&output).unwrap().len();
        assert!(output.validate_syntax_wire_budget(false, size).is_err());
        assert_eq!(
            output.services.len(),
            1,
            "validation must restore borrowed fields"
        );
        output.message.clear();
        if let Service::HighlightSyntax { request } = &mut output.services[0].operation {
            request.document.text = "x".repeat(MAX_TEXT_BYTES + 1);
        }
        let size = serde_json::to_vec(&output).unwrap().len();
        assert_eq!(output.validate_syntax_wire_budget(false, size), Ok(false));
        assert!(output.validate_wire_budget(false, size).is_err());
    }
}

impl SyntaxResponse {
    /// Create an empty, version-bound result for an unavailable or failed request.
    pub fn empty(document: &DocumentSnapshot, status: SyntaxStatus) -> Self {
        Self {
            opening: document.opening,
            revision: document.revision,
            status,
            provider: None,
            highlights: Vec::new(),
            truncated: false,
            message: None,
        }
    }
}
