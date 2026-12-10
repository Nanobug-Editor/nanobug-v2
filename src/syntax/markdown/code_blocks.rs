//! Fenced code and reversible UTF-8 coordinates shared by source syntax and native previews.
use super::MARKDOWN_OPTIONS;
use nanobug_plugin_sdk::language::Highlight;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use std::ops::Range;

/// One fenced block, with Markdown indentation and CRLF removed by the Markdown parser.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeBlock {
    /// Zero-based physical row of the opening fence.
    pub row: usize,
    /// Normalized first info-string word, absent for unlabelled fences.
    pub language: Option<String>,
    /// The exact code shown by the rendered preview.
    pub text: String,
    /// Equal-length byte slices connecting code to original Markdown; synthetic spaces are unmapped.
    pieces: Vec<(Range<usize>, Range<usize>)>,
}

impl CodeBlock {
    /// Map sorted code `spans` back into the Markdown source without coloring quote/list markers.
    pub fn source_highlights(&self, spans: &[Highlight]) -> Vec<Highlight> {
        self.map(spans, false)
    }

    /// Map sorted Markdown `spans` to the rendered code, excluding fences and indentation markers.
    pub fn code_highlights(&self, spans: &[Highlight]) -> Vec<Highlight> {
        self.map(spans, true)
    }

    /// Intersect `spans` with corresponding slices; `reverse` selects source-to-code projection.
    fn map(&self, spans: &[Highlight], reverse: bool) -> Vec<Highlight> {
        let mut result = Vec::new();
        for (code, source) in &self.pieces {
            let (from, to) = if reverse {
                (source, code)
            } else {
                (code, source)
            };
            let first = spans.partition_point(|span| span.range.end <= from.start);
            for span in spans[first..]
                .iter()
                .take_while(|span| span.range.start < from.end)
            {
                let mut mapped = *span;
                mapped.range.start = to.start + span.range.start.max(from.start) - from.start;
                mapped.range.end = to.start + span.range.end.min(from.end) - from.start;
                result.push(mapped);
            }
        }
        Highlight::flatten(result)
    }

    /// Append parser `text` from `range` in `source`, retaining only byte-identical source slices.
    fn append(&mut self, source: &str, text: &str, range: Range<usize>) {
        let base = self.text.len();
        self.text.push_str(text);
        let raw = &source[range.clone()];
        if raw == text {
            self.pieces.push((base..self.text.len(), range));
            return;
        }
        // CRLF normalization can split one parser event; partial-tab padding has no source bytes.
        let mut original = raw.char_indices().peekable();
        for (offset, character) in text.char_indices() {
            while original.peek().is_some_and(|(_, ch)| *ch == '\r') && character != '\r' {
                original.next();
            }
            if let Some((index, ch)) = original.peek().copied().filter(|(_, ch)| *ch == character) {
                original.next();
                let code = base + offset..base + offset + ch.len_utf8();
                let source = range.start + index..range.start + index + ch.len_utf8();
                if let Some((previous_code, previous_source)) = self.pieces.last_mut()
                    && previous_code.end == code.start
                    && previous_source.end == source.start
                {
                    previous_code.end = code.end;
                    previous_source.end = source.end;
                } else {
                    self.pieces.push((code, source));
                }
            }
        }
    }
}

/// Extract labelled and unlabelled fences from `source`, including list/quote-nested fences.
pub fn code_blocks(source: &str) -> Vec<CodeBlock> {
    let mut blocks = Vec::new();
    let mut current: Option<CodeBlock> = None;
    let mut row = 0;
    let mut previous = 0;
    for (event, range) in Parser::new_ext(source, MARKDOWN_OPTIONS).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                row += source[previous..range.start]
                    .bytes()
                    .filter(|b| *b == b'\n')
                    .count();
                previous = range.start;
                current = Some(CodeBlock {
                    row,
                    language: info.split_whitespace().next().map(normalize_language),
                    text: String::new(),
                    pieces: Vec::new(),
                });
            }
            Event::Text(text) => {
                if let Some(block) = &mut current {
                    block.append(source, &text, range);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(block) = current.take() {
                    blocks.push(block);
                }
            }
            _ => {}
        }
    }
    blocks
}

/// Translate common Markdown fence aliases to language-plugin filetype names.
fn normalize_language(info: &str) -> String {
    let lower = info.to_ascii_lowercase();
    match lower.as_str() {
        "rs" => "rust",
        "py" | "python3" => "python",
        "js" | "node" | "nodejs" => "javascript",
        "ts" => "typescript",
        "c++" => "cpp",
        "cs" | "c#" => "csharp",
        "sh" | "shell" => "bash",
        "yml" => "yaml",
        "md" => "markdown",
        "ps1" => "powershell",
        _ => &lower,
    }
    .to_owned()
}

/// A synthetic extension for legacy providers that match paths instead of explicit filetypes.
pub fn code_extension(language: &str) -> &str {
    match language {
        "rust" => "rs",
        "python" => "py",
        "javascript" => "js",
        "typescript" => "ts",
        "csharp" => "cs",
        "bash" => "sh",
        "powershell" => "ps1",
        "markdown" => "md",
        other => other,
    }
}
