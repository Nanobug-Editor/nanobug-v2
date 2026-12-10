//! Immutable syntax snapshots travel with preview shaping jobs, never with a separate plugin call.
use crate::ui::theme::{Style, TEXT, syntax_color};
use nanobug::{plugins::session::DocumentSyntax, vim::HighlightStyle};
use nanobug_plugin_sdk::language::{Highlight, SyntaxKind, SyntaxModifiers};
use std::sync::Arc;

/// Version-checked source colors and the same resolved style table used by the source editor.
#[derive(Clone, Default)]
pub(super) struct CodeSyntax {
    /// Shared lexical result for the Markdown revision being laid out.
    pub(super) document: Option<Arc<DocumentSyntax>>,
    /// Palette and Ex overrides captured before dispatching background shaping.
    pub(super) styles: Arc<[Option<HighlightStyle>]>,
}

impl CodeSyntax {
    /// Resolve `span` and its modifiers against the captured styles and fallback `theme`.
    pub(super) fn style(&self, span: Highlight, theme: Style) -> HighlightStyle {
        let configured = self.styles.get(span.kind as usize).copied().flatten();
        let mut result = configured.unwrap_or_default();
        // Explicitly cleared syntax groups retain ordinary text ink, just as in the source editor.
        let fallback = if configured.is_some() {
            TEXT
        } else {
            syntax_color(span.kind)
        };
        result
            .foreground
            .get_or_insert_with(|| theme.foreground(fallback));
        for (bit, kind) in SyntaxModifiers::FLAGS {
            if span.modifiers.0 & bit == 0 {
                continue;
            }
            let modifier = self
                .styles
                .get(kind as usize)
                .copied()
                .flatten()
                .unwrap_or_else(|| {
                    let mut style = HighlightStyle::default();
                    style.attributes.strikethrough = kind == SyntaxKind::Deprecated;
                    style
                });
            if modifier.attributes.nocombine {
                result.attributes = Default::default();
            }
            result.foreground = modifier.foreground.or(result.foreground);
            result.special = modifier.special.or(result.special);
            result.attributes.bold |= modifier.attributes.bold;
            result.attributes.italic |= modifier.attributes.italic;
            result.attributes.underline |= modifier.attributes.underline;
            result.attributes.undercurl |= modifier.attributes.undercurl;
            result.attributes.strikethrough |= modifier.attributes.strikethrough;
        }
        result
    }
}
