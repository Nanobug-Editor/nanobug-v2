//! Shared Markdown source parsing for editor views, plugin previews and syntax requests.
mod code_blocks;
mod folds;
pub use code_blocks::{CodeBlock, code_blocks, code_extension};
use folds::SourceFolds;
use nanobug_plugin_sdk::language::{ByteRange, Highlight, SyntaxKind};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
use regex::Regex;
use std::{ops::Range, sync::LazyLock};

/// Match the editor preview dialect everywhere source highlighting is requested.
pub const MARKDOWN_OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_FOOTNOTES)
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_GFM);

/// Markdown file names recognized without opening the path.
pub fn is_markdown(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["md", "markdown", "mdown", "mkd", "mkdn", "mdwn"]
                .iter()
                .any(|v| ext.eq_ignore_ascii_case(v))
        })
}

/// Source analysis reusable for colors, list wrapping and structural folds.
#[derive(Default)]
pub struct SourceMarkup {
    /// Disjoint themed ranges in original UTF-8 source.
    pub spans: Vec<Highlight>,
    /// Text starts after each list marker, used for hanging indentation.
    pub list_bodies: Vec<usize>,
    /// Structural section/block ranges for source folding.
    pub folds: Vec<Range<usize>>,
}

/// Find HTML tags/comments without coloring ordinary prose.
static HTML_MARKUP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<!--.*?(?:-->|\z)|</?[A-Za-z](?:[^\x27"<>]|"[^"]*"|\x27[^\x27]*\x27)*>"#)
        .expect("HTML pattern")
});
/// Derive markup positions from the same Markdown `source` dialect as the preview.
pub fn parse(source: &str) -> SourceMarkup {
    let parser = Parser::new_ext(source, MARKDOWN_OPTIONS);
    let mut folds = SourceFolds::new(source);
    let mut regions = Vec::new();
    let mut list_bodies = Vec::new();
    for (_, definition) in parser.reference_definitions().iter() {
        let range = definition.span.clone();
        add(&mut regions, range.clone(), SyntaxKind::MarkupLink);
        if let Some(split) = source[range.clone()].find("]:") {
            add_link_url(&mut regions, source, range.start + split + 2..range.end);
        }
    }
    for (event, range) in parser.into_offset_iter() {
        folds.observe(&event, &range);
        let kind = match event {
            Event::Start(Tag::Heading { .. }) => SyntaxKind::MarkupHeading,
            Event::Start(Tag::Emphasis) => SyntaxKind::MarkupEmphasis,
            Event::Start(Tag::Strong) => SyntaxKind::MarkupStrong,
            Event::Start(Tag::Strikethrough) => SyntaxKind::MarkupStrike,
            Event::Start(Tag::Link { link_type, .. } | Tag::Image { link_type, .. }) => {
                if matches!(link_type, LinkType::Autolink | LinkType::Email) {
                    SyntaxKind::MarkupUrl
                } else {
                    if link_type == LinkType::Inline
                        && let Some(start) = inline_destination(&source[range.clone()])
                    {
                        add_link_url(&mut regions, source, range.start + start..range.end);
                    }
                    SyntaxKind::MarkupLink
                }
            }
            Event::Start(Tag::CodeBlock(_)) => SyntaxKind::MarkupCodeBlock,
            Event::Code(_) => SyntaxKind::MarkupCode,
            Event::Start(Tag::BlockQuote(_)) => SyntaxKind::MarkupQuote,
            Event::TaskListMarker(_) => SyntaxKind::MarkupList,
            Event::FootnoteReference(_) | Event::Rule => SyntaxKind::MarkupMarker,
            Event::Start(Tag::TableHead) => {
                let divider = &source[range.end..];
                let end = divider.find('\n').unwrap_or(divider.len());
                add(
                    &mut regions,
                    range.end..range.end + end,
                    SyntaxKind::MarkupMarker,
                );
                SyntaxKind::MarkupTable
            }
            Event::Start(Tag::Item) => {
                let item = source[range.clone()].trim_start_matches([' ', '\t']);
                let start = range.end - item.len();
                let marker = item.find(char::is_whitespace).unwrap_or(item.len());
                add(&mut regions, start..start + marker, SyntaxKind::MarkupList);
                let first_line = item.split('\n').next().unwrap_or(item);
                let body =
                    first_line[marker.min(first_line.len())..].trim_start_matches([' ', '\t']);
                let body = task_body(body);
                if !body.is_empty() {
                    list_bodies.push(start + first_line.len() - body.len());
                }
                continue;
            }
            Event::Start(Tag::FootnoteDefinition(_)) => {
                if let Some(marker) = source[range.clone()].find("]:") {
                    add(
                        &mut regions,
                        range.start..range.start + marker + 2,
                        SyntaxKind::MarkupMarker,
                    );
                }
                continue;
            }
            Event::Start(Tag::HtmlBlock) | Event::InlineHtml(_) => {
                for markup in HTML_MARKUP.find_iter(&source[range.clone()]) {
                    let kind = if markup.as_str().starts_with("<!--") {
                        SyntaxKind::Comment
                    } else {
                        SyntaxKind::Tag
                    };
                    add(
                        &mut regions,
                        range.start + markup.start()..range.start + markup.end(),
                        kind,
                    );
                }
                continue;
            }
            _ => continue,
        };
        add(&mut regions, range, kind);
    }
    list_bodies.sort_unstable();
    SourceMarkup {
        spans: Highlight::flatten(regions),
        list_bodies,
        folds: folds.finish(),
    }
}

/// Resolve the text after an optional task checkbox at the start of a list `body`.
fn task_body(body: &str) -> &str {
    body.strip_prefix("[ ]")
        .or_else(|| body.strip_prefix("[x]"))
        .or_else(|| body.strip_prefix("[X]"))
        .filter(|tail| tail.starts_with([' ', '\t']))
        .map_or(body, |tail| tail.trim_start_matches([' ', '\t']))
}

/// Record a nonempty source `range` and its theme `kind` in `spans`.
fn add(spans: &mut Vec<Highlight>, range: Range<usize>, kind: SyntaxKind) {
    if !range.is_empty() {
        spans.push(Highlight::new(
            ByteRange {
                start: range.start,
                end: range.end,
            },
            kind,
        ));
    }
}

/// Locate the destination after the matching label bracket, including nested images.
fn inline_destination(link: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut chars = link.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && link[i + 1..].starts_with('(') {
                    return Some(i + 2);
                }
            }
            _ => {}
        }
    }
    None
}

/// Highlight the destination only, preserving the link label and optional title.
fn add_link_url(spans: &mut Vec<Highlight>, source: &str, range: Range<usize>) {
    let value = source[range.clone()].trim_start();
    let start = range.end - value.len();
    let angled = value.starts_with('<');
    let mut depth = 0usize;
    let mut chars = value.char_indices().skip(usize::from(angled));
    let mut end = value.len();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '>' if angled => {
                end = i;
                break;
            }
            '(' if !angled => depth += 1,
            ')' if !angled && depth > 0 => depth -= 1,
            c if !angled && (c == ')' || c.is_whitespace()) => {
                end = i;
                break;
            }
            _ => {}
        }
    }
    add(
        spans,
        start + usize::from(angled)..start + end,
        SyntaxKind::MarkupUrl,
    );
}
