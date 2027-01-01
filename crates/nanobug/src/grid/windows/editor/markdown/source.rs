//! Cache the Markdown source ranges used for coloring, wrapping and folding.

use nanobug::document::Document;
use nanobug_plugin_sdk::language::Highlight;
#[cfg(test)]
use nanobug_plugin_sdk::language::SyntaxKind;

use std::{
    cell::{Cell, Ref, RefCell},
    ops::Range,
    sync::{Arc, Mutex},
};

type ParsedPreview = ((u64, u64), Arc<super::parser::Markdown>);

/// Retain analysis of the editable Markdown source until the document changes.
#[derive(Default)]
pub(in crate::grid::windows::editor) struct MarkdownSource {
    cache: RefCell<SourceMarkup>,
    pending: Arc<Mutex<ParseJob>>,
    preview: RefCell<Option<ParsedPreview>>,
    /// Syntax completion only invalidates wrapping when list indentation actually changed.
    layout_changed: Cell<bool>,
}

/// Short sources retain the immediate path; large sources have at most one running parse per view.
pub(in crate::grid::windows::editor) const BACKGROUND_BYTES: usize = 64 * 1024;

#[derive(Default)]
struct ParseJob {
    wanted: Option<(u64, u64)>,
    running: bool,
    ready: Option<((u64, u64), SourceMarkup, Arc<super::parser::Markdown>)>,
}

/// Markdown markup positions produced by parsing one revision of an open document.
#[derive(Default)]
struct SourceMarkup {
    /// Opening identity and content revision represented by these ranges.
    version: Option<(u64, u64)>,
    /// Syntax spans sorted by source byte offset.
    spans: Vec<Highlight>,
    /// Source offsets after each Markdown list marker and its separating whitespace.
    list_bodies: Vec<usize>,
    /// Half-open byte ranges of sections and blocks, including their opening lines.
    folds: Vec<Range<usize>>,
}

impl MarkdownSource {
    /// Return the syntax for `doc`, reusing it across repaints and transient IME composition.
    pub(in crate::grid::windows::editor) fn highlights(
        &self,
        doc: &Document,
    ) -> Ref<'_, [Highlight]> {
        self.refresh(doc);
        Ref::map(self.cache.borrow(), |cached| cached.spans.as_slice())
    }

    /// Return the list body starts on marker lines in `doc`, in source order.
    pub(in crate::grid::windows::editor) fn list_bodies(&self, doc: &Document) -> Ref<'_, [usize]> {
        self.refresh(doc);
        Ref::map(self.cache.borrow(), |cached| cached.list_bodies.as_slice())
    }

    /// Return foldable source intervals for `doc`, ready to be projected onto physical lines.
    pub(in crate::grid::windows::editor) fn folds(
        &self,
        doc: &Document,
    ) -> Ref<'_, [Range<usize>]> {
        self.refresh(doc);
        Ref::map(self.cache.borrow(), |cached| cached.folds.as_slice())
    }

    /// Parse the source markup once per opening and revision of `doc`.
    fn refresh(&self, doc: &Document) {
        let version = Some((doc.opening, doc.revision));
        if self.cache.borrow().version != version {
            // Never parse an unbounded source from a paint, fold or navigation getter.
            let mut markup = if doc.text.len() < BACKGROUND_BYTES {
                parse(&doc.text)
            } else {
                let previous = self.cache.borrow();
                let mut markup = SourceMarkup::default();
                if let Some((opening, revision)) = previous.version
                    && opening == doc.opening
                    && let Some((range, inserted)) = doc.replacement_since(revision)
                {
                    // Preserve unaffected hanging indents while a fresh parse runs.
                    // The body at an insertion boundary still starts before the inserted text.
                    markup.list_bodies = previous
                        .list_bodies
                        .iter()
                        .filter_map(|&byte| {
                            if byte <= range.start {
                                Some(byte)
                            } else if byte >= range.end {
                                Some(byte - range.len() + inserted)
                            } else {
                                None
                            }
                        })
                        .collect();
                }
                markup
            };
            markup.version = version;
            self.cache.replace(markup);
        }
    }

    /// Consume only the requested revision, then schedule one background parse if still missing.
    pub(in crate::grid::windows::editor) fn prepare(
        &self,
        doc: &Document,
        cx: &mut gpui::App,
    ) -> bool {
        let version = (doc.opening, doc.revision);
        self.pending.lock().expect("Markdown parse state").wanted = Some(version);
        if doc.text.len() < BACKGROUND_BYTES {
            self.refresh(doc);
            return false;
        }
        let ready = self
            .pending
            .lock()
            .expect("Markdown parse state")
            .ready
            .take();
        let mut changed = false;
        if let Some((parsed_version, mut markup, preview)) = ready
            && parsed_version == version
        {
            markup.version = Some(version);
            self.layout_changed
                .set(self.cache.borrow().list_bodies != markup.list_bodies);
            self.cache.replace(markup);
            self.preview.replace(Some((version, preview)));
            changed = true;
        }
        if self
            .preview
            .borrow()
            .as_ref()
            .is_some_and(|(old, _)| *old == version)
            || self.pending.lock().expect("Markdown parse state").running
        {
            return changed;
        }
        self.pending.lock().expect("Markdown parse state").running = true;
        let snapshot = doc.content_snapshot();
        let weak = Arc::downgrade(&self.pending);
        let task = cx.background_executor().spawn(async move {
            // Copy on the worker and release the document pin before the expensive parsers.
            let text = snapshot.text.clone();
            drop(snapshot);
            (parse(&text), Arc::new(super::parser::parse(&text)))
        });
        cx.spawn(async move |cx| {
            let (markup, preview) = task.await;
            if let Some(pending) = weak.upgrade() {
                let mut pending = pending.lock().expect("Markdown parse state");
                pending.running = false;
                if pending.wanted == Some(version) {
                    pending.ready = Some((version, markup, preview));
                }
                drop(pending);
                cx.update(|cx| cx.refresh_windows());
            }
        })
        .detach();
        changed
    }

    /// Consume an indentation change without discarding a row map for syntax-only results.
    pub(in crate::grid::windows::editor) fn take_layout_changed(&self) -> bool {
        self.layout_changed.replace(false)
    }

    /// Share the already parsed preview without cloning its blocks on zoom or scroll.
    pub(super) fn preview(&self, version: (u64, u64)) -> Option<Arc<super::parser::Markdown>> {
        self.preview
            .borrow()
            .as_ref()
            .filter(|(old, _)| *old == version)
            .map(|(_, parsed)| parsed.clone())
    }
}

/// Reuse the same parser as the public host/plugin syntax channel.
fn parse(source: &str) -> SourceMarkup {
    let shared = nanobug::syntax::markdown::parse(source);
    SourceMarkup {
        version: None,
        spans: shared.spans,
        list_bodies: shared.list_bodies,
        folds: shared.folds,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Mixed Markdown constructs resolve to themed roles and retain their exact UTF-8 bounds.
    #[test]
    fn builtin_markdown_highlights_nested_and_gfm_syntax() {
        let text = concat!(
            "# 标题 **强调**\n\n",
            "[链接](page.md) 和 `代码`\n\n",
            "- [x] 待办\n\n",
            "<p align=\"center\">正文</p>\n\n",
            "```rust\nfn main() {}\n```\n\n",
            "| 标头 |\n| --- |\n| 内容 |\n"
        );
        let spans = parse(text).spans;
        for (token, expected) in [
            ("# 标题", Some(SyntaxKind::MarkupHeading)),
            ("**强调**", Some(SyntaxKind::MarkupStrong)),
            ("[链接]", Some(SyntaxKind::MarkupLink)),
            ("page.md", Some(SyntaxKind::MarkupUrl)),
            ("`代码`", Some(SyntaxKind::MarkupCode)),
            ("[x]", Some(SyntaxKind::MarkupList)),
            ("<p align", Some(SyntaxKind::Tag)),
            ("正文", None),
            ("fn main", Some(SyntaxKind::MarkupCodeBlock)),
            ("标头", Some(SyntaxKind::MarkupTable)),
            ("| --- |", Some(SyntaxKind::MarkupMarker)),
            ("内容", None),
        ] {
            let offset = text.find(token).expect(token);
            let actual = spans
                .iter()
                .find(|span| (span.range.start..span.range.end).contains(&offset))
                .map(|span| span.kind);
            assert_eq!(actual, expected, "{token}");
        }
        assert!(spans.iter().all(|span| {
            text.is_char_boundary(span.range.start) && text.is_char_boundary(span.range.end)
        }));
        assert!(
            spans
                .windows(2)
                .all(|pair| pair[0].range.end <= pair[1].range.start)
        );
    }

    /// Reparse after an edit rather than leaving a stale span on plain source.
    #[test]
    fn builtin_markdown_highlight_cache_follows_document_revision() {
        let mut doc = Document::new("# Heading");
        let cached = MarkdownSource::default();
        assert_eq!(cached.highlights(&doc)[0].kind, SyntaxKind::MarkupHeading);
        doc.replace(0..2, "", true);
        assert!(cached.highlights(&doc).is_empty());
    }

    /// Check that built-in syntax reaches the source frame and explicit provider colors win.
    #[test]
    fn builtin_markdown_highlights_reach_the_source_view() {
        use crate::{
            grid::{
                render::Rect,
                windows::{WindowFrame, editor::EditorWindow},
            },
            ui::{
                text::TextSpacing,
                theme::{GOLD, syntax_color},
            },
        };
        use gpui::{FontId, NoopTextSystem};
        use std::sync::Arc;

        let source = "# Heading\n\n[Link](page.md)\n";
        let mut doc = Document::new(source);
        doc.path = Some("README.MD".into());
        let editor = EditorWindow::new(doc);
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let context = WindowFrame {
            area: Rect {
                w: 88,
                h: 8,
                ..Rect::default()
            },
            selected: false,
            modal_open: false,
            controls_hovered: false,
            spacing: &spacing,
        };
        let (_, actual) = editor.content_frames(context, |_| None);
        let (_, expected) = editor.content_frames(context, |offset| {
            (offset < 9)
                .then(|| syntax_color(SyntaxKind::MarkupHeading))
                .or_else(|| {
                    (18..25)
                        .contains(&offset)
                        .then(|| syntax_color(SyntaxKind::MarkupUrl))
                        .or_else(|| {
                            (11..26)
                                .contains(&offset)
                                .then(|| syntax_color(SyntaxKind::MarkupLink))
                        })
                })
        });
        assert!(actual == expected);
        let (_, overridden) =
            editor.content_frames(context, |offset| (offset == 0).then_some(GOLD));
        assert!(actual != overridden);
    }
}
