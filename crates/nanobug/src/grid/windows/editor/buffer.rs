//! One retained document viewport, including IME display text and measured caret positions.

use crate::ui::components::grid_view::GridView;

use super::markdown::{MarkdownSource, MarkdownViewport, is_markdown};
use crate::{
    grid::windows::terminal::Terminal,
    ui::text::{TextSpacing, UNITS_PER_COLUMN},
};
use nanobug::{
    document::Document,
    plugins::session::{DocumentDiagnostics, DocumentPresentation},
    vim::{ExMessageOutput, ExMessageSpan, HighlightStyle, Vim},
};
use nanobug_plugin_sdk::{
    Diagnostic, DiagnosticSeverity,
    language::{Highlight, Symbol},
};
use std::{
    borrow::Cow,
    cell::{Ref, RefCell},
    ops::Range,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

/// Workspace-wide buffer identity, retained when a buffer moves to another tab.
static NEXT_BUFFER_ID: AtomicU64 = AtomicU64::new(1);

/// Project a half-open byte `range` onto physical rows indexed by `lines`.
fn fold_rows(lines: &[usize], range: Range<usize>) -> Range<usize> {
    let first = lines.partition_point(|&start| start <= range.start) - 1;
    let end = lines.partition_point(|&start| start < range.end);
    first..end
}

#[cfg(test)]
mod highlight_tests {
    use super::*;
    use nanobug::plugins::session::Key;
    use nanobug_plugin_sdk::{
        Instance,
        language::{ByteRange, DocumentFeatures, SyntaxKind},
    };

    #[test]
    fn comparison_folds_survive_provider_and_builtin_refresh() {
        let mut doc = Document::new("# Title\nfirst\nsecond\nthird\n# End\n");
        doc.path = Some("example.md".into());
        doc.set_view_folds(&[(0..3, true)]);
        let original = doc.hidden_rows().to_vec();
        assert!(!original.is_empty());
        let mut buffer = Buffer::with_view(
            Vim::new(doc.shared_view()),
            nanobug::view::ViewContext::Diff,
        );
        assert!(buffer.vim.doc.hidden_rows().is_empty());
        buffer.vim.doc.set_view_folds(&[(1..4, true)]);
        let aligned = buffer.vim.doc.hidden_rows().to_vec();
        assert_ne!(aligned, original);
        buffer.set_presentation(Some((
            Key {
                namespace: "provider".into(),
                instance: Instance {
                    project: 1,
                    module: "language".into(),
                },
            },
            Arc::new(DocumentPresentation {
                version: (buffer.vim.doc.opening, buffer.vim.doc.revision),
                generation: 1,
                features: DocumentFeatures {
                    highlights: vec![Highlight {
                        range: ByteRange { start: 0, end: 1 },
                        kind: SyntaxKind::Keyword,
                        modifiers: Default::default(),
                    }],
                    folds: vec![ByteRange { start: 0, end: 20 }],
                    ..DocumentFeatures::default()
                },
            }),
        )));
        assert_eq!(buffer.highlights().len(), 1);
        assert_eq!(buffer.vim.doc.hidden_rows(), aligned);
        buffer.set_presentation(None);
        buffer.refresh_markdown_folds();
        assert_eq!(buffer.vim.doc.hidden_rows(), aligned);
        assert_eq!(doc.hidden_rows(), original);
    }

    #[test]
    fn typing_keeps_untouched_colors_before_the_parser_replies() {
        let mut buffer = Buffer::new(Document::new("fn\nα\ntrue"));
        let opening = buffer.vim.doc.opening;
        buffer.set_presentation(Some((
            Key {
                namespace: "language".into(),
                instance: Instance {
                    project: 1,
                    module: "language".into(),
                },
            },
            Arc::new(DocumentPresentation {
                version: (opening, 0),
                generation: 1,
                features: DocumentFeatures {
                    highlights: vec![
                        Highlight {
                            range: ByteRange { start: 0, end: 2 },
                            kind: SyntaxKind::Keyword,
                            modifiers: Default::default(),
                        },
                        Highlight {
                            range: ByteRange { start: 6, end: 10 },
                            kind: SyntaxKind::Constant,
                            modifiers: Default::default(),
                        },
                    ],
                    ..DocumentFeatures::default()
                },
            }),
        )));
        for (start, insertion, literal_start) in [(3, "x", 7), (4, "é", 9)] {
            buffer.vim.doc.replace(start..start, insertion, true);
            buffer.retain_highlights();
            let spans = buffer.highlights();
            assert_eq!(spans[0].range, ByteRange { start: 0, end: 2 });
            assert_eq!(spans[1].range.start, literal_start);
            assert_eq!(
                &buffer.vim.doc.text[spans[1].range.start..spans[1].range.end],
                "true"
            );
        }
        buffer.vim.doc.undo(false);
        buffer.retain_highlights();
        assert!(buffer.highlights().is_empty());
    }
}

/// Extra text columns on either side for fractional scrolling and wide glyphs.
pub(in crate::grid) const TEXT_OVERSCAN: usize = 4;

/// Virtual placeholder preceding the closing brace of a folded code block.
pub(super) const FOLD_ELLIPSIS: &str = " ... ";

/// Display text for one logical line, with byte ranges for IME and synthetic fold cells.
pub(super) struct PaintedLine<'a> {
    /// Source text plus any preedit and rendered fold placeholder.
    pub(super) text: Cow<'a, str>,
    /// Byte range occupied by preedit text in `text`.
    pub(super) preedit: Option<Range<usize>>,
    /// Byte mapping for the synthesized ellipsis and closing brace.
    pub(super) fold_suffix: Option<FoldSuffix>,
}

/// Map the fold placeholder's synthetic bytes to the displayed line and source document.
pub(super) struct FoldSuffix {
    /// First byte of the synthetic ellipsis on the displayed line.
    pub(super) start_byte: usize,
    /// First displayed byte of the synthetic closing brace.
    pub(super) closing_byte: usize,
    /// Actual document byte offset of the closing brace.
    pub(super) closing_offset: usize,
}

/// Read displayed text from either a retained buffer or the Vim state during a replay.
#[derive(Clone, Copy)]
pub(super) struct LineSource<'a>(pub(super) &'a Vim);

/// One open file and its retained viewport, displayed through the single editing area.
pub(in crate::grid) struct Buffer {
    /// Local to this viewport, never written through to a shared document.
    pub(super) policy: nanobug::view::ViewPolicy,
    /// Stable identity retained when the buffer moves between tabs.
    pub(in crate::grid) id: u64,
    /// Local to this view. Other splits of the same document have their own pin state.
    pub(super) pinned: bool,
    /// Document and modal state.
    pub(in crate::grid) vim: Vim,
    /// Terminal screen and process when this buffer is backed by a PTY.
    pub(super) terminal: Option<Terminal>,
    /// Plugin-owned preview with this pane's opaque state.
    pub(super) file_surface: Option<super::file_surface::FileSurface>,
    /// List shown by this read-only buffer and the pane used for jumps.
    pub(super) results: Option<(super::ResultList, usize)>,
    /// Shared two-axis viewport with independent whole-row and whole-column targets.
    pub(in crate::grid) scroll: GridView,
    /// Last bound target and the requested row before clamping at a document boundary.
    pub(super) bound_scroll: Option<(usize, isize)>,
    /// Markdown mode and scroll position materialized from the current Tabpage.
    pub(super) markdown: MarkdownViewport,
    /// Most recently measured Markdown source rows and their layout inputs.
    pub(super) wraps: RefCell<Option<super::wrap::WrappedRows>>,
    /// Incremental grapheme positions for long unwrapped lines; independent of viewport movement.
    long_lines: RefCell<super::line_metrics::LineMetrics>,
    /// Source byte of the saved viewport's top fragment, awaiting native layout on restore.
    pub(super) restored_wrap_byte: Option<usize>,
    /// Validated syntax data from the selected language provider for this buffer.
    presentation: Option<(nanobug::plugins::session::Key, Arc<DocumentPresentation>)>,
    /// Unchanged syntax spans remapped to the current revision while the parser catches up.
    retained_highlights: Option<(u64, Vec<Highlight>)>,
    /// Native grammar and language-server spans, independently bound to a text snapshot.
    pub(super) syntax_layers: [Option<Arc<nanobug::plugins::session::DocumentSyntax>>; 2],
    /// Isolated preview colors do not attach a filename, provider folds or language-server state.
    pub(super) preview_syntax: Option<Arc<nanobug::plugins::session::DocumentSyntax>>,
    /// Advances only when a foreground provider publishes or clears its immutable result.
    pub(super) syntax_generation: u64,
    /// Native Markdown markup cached independently of optional language providers.
    pub(super) markdown_source: MarkdownSource,
    /// Opening and revision whose built-in Markdown folds are installed in the document.
    markdown_fold_version: Option<(u64, u64)>,
    /// Styles captured with the text of an immutable Ex message listing.
    message_spans: Vec<ExMessageSpan>,
    /// Latest diagnostic sets received for this buffer from live language providers.
    diagnostics: Vec<Arc<DocumentDiagnostics>>,
    /// Shared buffer number at delivery, so reopening a file cannot inherit stale ranges.
    diagnostic_buffer: Option<u64>,
    /// Changes whenever a provider replaces the diagnostics, including within one text revision.
    diagnostic_epoch: u64,
    /// Ephemeral language profile override shared by the views of this open buffer.
    language_profile: Arc<Mutex<Option<String>>>,
}

impl Buffer {
    /// Create an immutable view of an Ex listing, keeping captured message colors.
    pub(super) fn message_output(output: ExMessageOutput) -> Self {
        let mut buffer = Self::with_vim(Vim::read_only(Document::new(&output.text)));
        buffer.message_spans = output.spans;
        buffer
    }

    /// Read the retained presentation at this byte in a message listing.
    pub(super) fn message_highlight(&self, offset: usize) -> Option<HighlightStyle> {
        ExMessageOutput::style_at(&self.message_spans, offset)
    }
    /// Create a listed placeholder for a file that has not been loaded yet.
    pub(in crate::grid) fn unloaded(doc: Document) -> Self {
        Self::new(doc)
    }

    /// Create the Session's terminal buffer with a stable Ex number.
    pub(in crate::grid) fn terminal_view(terminal: Terminal) -> Self {
        let mut view = Self::with_vim(Vim::read_only(Document::new("")));
        view.terminal = Some(terminal);
        view
    }

    /// Access this buffer's local terminal input state and shared process.
    pub(in crate::grid) fn terminal(&self) -> Option<&Terminal> {
        self.terminal.as_ref()
    }

    /// Create a scratch Options view that applies its commands in `pane`.
    pub(in crate::grid) fn options_sheet(doc: Document, pane: usize) -> Self {
        let mut view = Self::new(doc);
        view.vim.mark_ex_options_editor(pane);
        view
    }

    /// Open a historical `doc` with the ordinary editor's read-only Vim navigation.
    pub(in crate::grid) fn read_only_document(doc: Document) -> Self {
        Self::with_view(Vim::read_only(doc), nanobug::view::ViewContext::Preview)
    }

    /// An editable comparison source can coexist with a registered viewer for the same path.
    pub(in crate::grid) fn matches_editor_path(&self, path: &std::path::Path) -> bool {
        self.vim.doc.path.as_deref() == Some(path)
            && !(self.policy.is_comparison() && nanobug::document::is_preview_path(path))
    }

    pub(in crate::grid) fn pinned(&self) -> bool {
        self.pinned
    }

    /// Whether this buffer represents editable text that other panes can display.
    pub(in crate::grid) fn supports_shared_view(&self) -> bool {
        self.terminal.is_none() && !self.vim.is_read_only()
    }

    /// Whether this text or preview buffer can retain independent file views across panes.
    pub(in crate::grid) fn supports_file_view(&self) -> bool {
        self.supports_shared_view() || self.vim.doc.is_file_surface()
    }

    /// Open a fresh caret and viewport onto this buffer's shared document.
    pub(in crate::grid) fn shared_view(&self) -> Self {
        let mut view = Self::new(self.vim.doc.shared_view());
        view.share_buffer_options(self);
        view.file_surface = self
            .file_surface
            .as_ref()
            .map(super::file_surface::FileSurface::shared_view);
        view
    }

    /// Point this view at `source`'s live options after both share the same document.
    pub(super) fn share_buffer_options(&mut self, source: &Self) {
        self.vim.share_buffer_options(&source.vim);
        self.language_profile = Arc::clone(&source.language_profile);
    }

    /// Create an independent preview while preserving editability and any PTY backing.
    pub(in crate::grid) fn preview_view(&self) -> Self {
        if !self.vim.is_read_only() {
            return self.shared_view();
        }
        let doc = self.vim.doc.shared_view();
        let mut view = Self::with_vim(if self.vim.is_help() {
            Vim::help(doc)
        } else {
            Vim::read_only(doc)
        });
        view.terminal = self.terminal.as_ref().map(Terminal::shared_view);
        view.file_surface = self
            .file_surface
            .as_ref()
            .map(super::file_surface::FileSurface::shared_view);
        if view.terminal.is_some() || view.file_surface.is_some() {
            view.share_buffer_options(self);
        }
        view
    }

    /// Share text, preview data or a PTY in a new pane with its own local input state.
    pub(in crate::grid) fn split_view(&self) -> Option<Self> {
        (self.supports_file_view() || self.terminal.is_some()).then(|| self.preview_view())
    }

    /// Incorporate changes from another view, invalidating derived presentation for old text.
    pub(super) fn refresh_shared_document(&mut self) {
        let prior_path = self.vim.doc.path.clone();
        if self.vim.refresh_shared_document() {
            self.set_presentation(None);
        }
        if self.vim.doc.is_file_surface()
            && (self.vim.doc.path != prior_path || self.file_surface.is_none())
        {
            self.reset_file_surface();
        }
        self.refresh_markdown_folds();
    }

    /// Materialize a listed file while preserving its stable document number and read-only status.
    pub(in crate::grid) fn load_file_contents(&mut self) -> anyhow::Result<()> {
        self.vim.doc.load_file_contents()?;
        if self.vim.doc.is_file_surface() {
            self.reset_file_surface();
        }
        Ok(())
    }

    /// Release retained file contents and preview resources while preserving the buffer number.
    pub(in crate::grid) fn unload_file_contents(&mut self) {
        self.vim.doc.unload_file_contents();
        self.file_surface = None;
    }

    /// Recreate a lazy file preview after its backing filename changes or is reloaded.
    pub(super) fn reset_file_surface(&mut self) {
        if self.vim.doc.is_file_surface() && !self.vim.is_read_only() {
            let document = std::mem::replace(&mut self.vim.doc, Document::new(""));
            self.vim = Vim::read_only(document);
        }
        self.file_surface = self
            .vim
            .doc
            .path
            .clone()
            .filter(|_| self.vim.doc.is_file_surface())
            .map(|path| {
                let mut surface = super::file_surface::FileSurface::new(path);
                surface.set_context(self.policy.0);
                surface
            });
    }

    /// Start editing `doc` with a fresh Vim state and viewport.
    pub(super) fn new(doc: Document) -> Self {
        Self::with_vim(Vim::new(doc))
    }

    /// Put `vim` in a fresh viewport with a unique buffer identity.
    pub(super) fn with_vim(vim: Vim) -> Self {
        Self::with_view(vim, nanobug::view::ViewContext::Editor)
    }

    pub(in crate::grid) fn with_view(vim: Vim, context: nanobug::view::ViewContext) -> Self {
        let vim = if vim.doc.is_file_surface() && !vim.is_read_only() {
            Vim::read_only(vim.doc)
        } else {
            vim
        };
        let file_surface = vim
            .doc
            .path
            .clone()
            .filter(|_| vim.doc.is_file_surface())
            .map(|path| {
                let mut surface = super::file_surface::FileSurface::new(path);
                surface.set_context(context);
                surface
            });
        let mut buffer = Self {
            policy: nanobug::view::ViewPolicy(context),
            id: NEXT_BUFFER_ID.fetch_add(1, Ordering::Relaxed),
            pinned: false,
            vim,
            terminal: None,
            file_surface,
            results: None,
            scroll: GridView::default()
                .scroll_x(crate::ui::components::grid_view::ScrollMode::Auto),
            bound_scroll: None,
            markdown: MarkdownViewport::default(),
            wraps: RefCell::new(None),
            long_lines: RefCell::default(),
            restored_wrap_byte: None,
            presentation: None,
            retained_highlights: None,
            markdown_source: MarkdownSource::default(),
            markdown_fold_version: None,
            syntax_layers: Default::default(),
            preview_syntax: None,
            syntax_generation: 0,
            message_spans: Vec::new(),
            diagnostics: Vec::new(),
            diagnostic_buffer: None,
            diagnostic_epoch: 0,
            language_profile: Arc::default(),
        };
        if buffer.policy.is_comparison() {
            // A shared view inherits the editor's current folds, but alignment owns these rows.
            buffer.vim.doc.set_view_folds(&[]);
        } else {
            buffer.refresh_markdown_folds();
        }
        buffer
    }

    pub(super) fn change_policy(&mut self, policy: nanobug::view::ViewPolicy) {
        if self.policy == policy {
            return;
        }
        self.policy = policy;
        self.set_diagnostics(Vec::new());
        self.set_presentation(None);
        if let Some(surface) = &mut self.file_surface {
            surface.set_context(policy.0);
        }
        self.wraps.get_mut().take();
        self.markdown_fold_version = None;
        self.vim.doc.set_view_folds(&[]);
        self.refresh_markdown_folds();
    }

    /// Return the explicit language profile for this buffer, if one was chosen.
    pub(in crate::grid) fn language_profile(&self) -> Option<String> {
        self.language_profile.lock().unwrap().clone()
    }

    /// Replace the buffer's temporary language profile and discard the prior provider's presentation.
    pub(super) fn set_language_profile(&mut self, profile: Option<String>) {
        let old = std::mem::replace(&mut *self.language_profile.lock().unwrap(), profile.clone());
        if old != profile {
            self.set_presentation(None);
        }
    }

    /// Replace the current provider result, using built-in Markdown folds when it supplies none.
    pub(in crate::grid) fn set_presentation(
        &mut self,
        presentation: Option<(nanobug::plugins::session::Key, Arc<DocumentPresentation>)>,
    ) -> bool {
        self.retained_highlights = None;
        if self
            .presentation
            .as_ref()
            .zip(presentation.as_ref())
            .is_some_and(|((old_key, old), (new_key, new))| {
                old_key == new_key && Arc::ptr_eq(old, new)
            })
            || self.presentation.is_none() && presentation.is_none()
        {
            return false;
        }
        let same_provider = self.presentation_owner()
            == presentation
                .as_ref()
                .map(|(key, data)| (key, data.generation));
        self.presentation = presentation;
        self.syntax_generation += 1;
        if !self.policy.allows(nanobug::view::ViewCapability::Folding) {
            return true;
        }
        let provider_folds = self
            .presentation
            .as_ref()
            .map_or(&[][..], |(_, data)| data.features.folds.as_slice());
        if provider_folds.is_empty() && self.markdown_document_version().is_some() {
            self.refresh_markdown_folds();
        } else {
            let lines = &self.vim.doc.starts;
            let folds = provider_folds
                .iter()
                .map(|range| fold_rows(lines, range.start..range.end))
                .collect();
            self.vim.doc.set_provider_folds(folds, same_provider);
            self.markdown_fold_version = None;
        }
        true
    }

    /// Apply folds from the current Markdown revision whenever no language provider owns them.
    pub(super) fn refresh_markdown_folds(&mut self) {
        if !self.policy.allows(nanobug::view::ViewCapability::Folding) {
            return;
        }
        if self
            .presentation
            .as_ref()
            .is_some_and(|(_, data)| !data.features.folds.is_empty())
        {
            return;
        }
        let version = self.markdown_document_version();
        if self.markdown_fold_version == version {
            return;
        }
        let doc = &self.vim.doc;
        let folds = version.map_or_else(Vec::new, |_| {
            self.markdown_source
                .folds(doc)
                .iter()
                .map(|range| fold_rows(&doc.starts, range.clone()))
                .collect()
        });
        self.vim.doc.set_builtin_folds(folds);
        self.markdown_fold_version = version;
    }

    /// Adopt a prepared Markdown revision before publishing its source and preview together.
    pub(super) fn prepare_markdown_source(&mut self, cx: &mut gpui::App) -> bool {
        if self
            .vim
            .doc
            .path
            .as_deref()
            .is_none_or(|path| !is_markdown(path))
        {
            return false;
        }
        if !self.markdown_source.prepare(&self.vim.doc, cx) {
            return false;
        }
        self.syntax_generation += 1;
        if self.markdown_source.take_layout_changed() {
            self.wraps.replace(None);
        }
        self.markdown_fold_version = None;
        self.refresh_markdown_folds();
        true
    }

    /// Identify the opening and revision of an editable Markdown file by its path extension.
    fn markdown_document_version(&self) -> Option<(u64, u64)> {
        let doc = &self.vim.doc;
        (!self.vim.is_read_only() && doc.path.as_deref().is_some_and(is_markdown))
            .then_some((doc.opening, doc.revision))
    }

    /// Provider that owns the retained folds while this buffer awaits fresh presentation data.
    pub(in crate::grid) fn presentation_owner(
        &self,
    ) -> Option<(&nanobug::plugins::session::Key, u64)> {
        self.presentation
            .as_ref()
            .map(|(key, data)| (key, data.generation))
    }

    /// Syntax data applies only to the exact revision of the visible buffer.
    fn presentation(&self) -> Option<&DocumentPresentation> {
        self.presentation
            .as_ref()
            .map(|(_, data)| data.as_ref())
            .filter(|data| data.version == (self.vim.doc.opening, self.vim.doc.revision))
    }

    /// Remap only unchanged syntax while waiting for an updated result from the same provider.
    pub(super) fn retain_highlights(&mut self) {
        let doc = &self.vim.doc;
        let Some((_, data)) = self.presentation.as_ref() else {
            return;
        };
        if data.version.0 != doc.opening {
            self.retained_highlights = None;
            return;
        }
        let revision = self
            .retained_highlights
            .as_ref()
            .map_or(data.version.1, |(revision, _)| *revision);
        if revision == doc.revision {
            return;
        }
        let Some((old, inserted)) = doc.replacement_since(revision) else {
            self.retained_highlights = None;
            return;
        };
        let (_, mut spans) = self
            .retained_highlights
            .take()
            .unwrap_or_else(|| (revision, data.features.highlights.clone()));
        let mut split_suffix = None;
        spans.retain_mut(|span| {
            let range = &mut span.range;
            if range.end <= old.start {
                return true;
            }
            if range.start >= old.end {
                range.start = range.start - old.end + old.start + inserted;
                range.end = range.end - old.end + old.start + inserted;
                return true;
            }
            if range.start < old.start {
                if range.end > old.end {
                    let mut suffix = *span;
                    suffix.range.start = old.start + inserted;
                    suffix.range.end = suffix.range.end - old.end + old.start + inserted;
                    split_suffix = Some(suffix);
                }
                span.range.end = old.start;
                return true;
            }
            if range.end > old.end {
                range.start = old.start + inserted;
                range.end = range.end - old.end + old.start + inserted;
                return true;
            }
            false
        });
        if let Some(suffix) = split_suffix {
            let index = spans.partition_point(|span| span.range.start < suffix.range.start);
            spans.insert(index, suffix);
        }
        self.retained_highlights = Some((doc.revision, spans));
    }

    /// Sorted current syntax spans, including revalidated ranges pending a fresh parse.
    pub(super) fn highlights(&self) -> &[Highlight] {
        if let Some(data) = self
            .preview_syntax
            .as_ref()
            .filter(|data| data.version == (self.vim.doc.opening, self.vim.doc.revision))
        {
            return &data.highlights;
        }
        if let Some(data) = self.presentation() {
            &data.features.highlights
        } else {
            self.retained_highlights
                .as_ref()
                .filter(|(revision, _)| *revision == self.vim.doc.revision)
                .map_or(&[], |(_, spans)| spans)
        }
    }

    /// Return built-in syntax ranges for the current Markdown revision.
    pub(super) fn markdown_highlights(&self) -> Option<Ref<'_, [Highlight]>> {
        let doc = &self.vim.doc;
        doc.path.as_deref().filter(|path| is_markdown(path))?;
        Some(self.markdown_source.highlights(doc))
    }

    /// Outline entries in source order for the currently displayed revision.
    pub(in crate::grid) fn symbols(&self) -> &[Symbol] {
        self.presentation()
            .map_or(&[], |data| &data.features.symbols)
    }

    /// Replace the live diagnostics and report whether their snapshots changed.
    pub(in crate::grid) fn set_diagnostics(
        &mut self,
        incoming: Vec<Arc<DocumentDiagnostics>>,
    ) -> bool {
        let incoming = if self
            .policy
            .allows(nanobug::view::ViewCapability::Diagnostics)
        {
            incoming
        } else {
            Vec::new()
        };
        let number = (!incoming.is_empty()).then(|| self.vim.doc.buffer_number());
        if self.diagnostic_buffer == number
            && self.diagnostics.len() == incoming.len()
            && self
                .diagnostics
                .iter()
                .zip(&incoming)
                .all(|(old, new)| Arc::ptr_eq(old, new))
        {
            return false;
        }
        self.diagnostics = incoming;
        self.diagnostic_buffer = number;
        self.diagnostic_epoch += 1;
        true
    }

    /// Identify the data used by a diagnostic popup while the caret stays still.
    pub(in crate::grid) fn diagnostic_epoch(&self) -> u64 {
        self.diagnostic_epoch
    }

    /// Share a provider's ranges across views of the same buffer, path and revision.
    pub(super) fn diagnostics(&self) -> impl Iterator<Item = &Diagnostic> {
        let doc = &self.vim.doc;
        self.diagnostics
            .iter()
            .filter(move |data| {
                self.diagnostic_buffer == Some(doc.buffer_number())
                    && data.version.1 == doc.revision
                    && doc.path == data.path
            })
            .flat_map(|data| &data.diagnostics)
    }

    /// Return all diagnostics touching displayed `line`, including points at the end of the file.
    pub(in crate::grid) fn line_diagnostics(
        &self,
        line: usize,
    ) -> impl Iterator<Item = &Diagnostic> {
        let mut range = self.vim.doc.line_range(line);
        if line + 1 == self.vim.line_count() {
            range.end = self.vim.doc.text.len();
        }
        self.diagnostics().filter(move |item| {
            item.start <= range.end
                && (range.start < item.end || item.start == item.end && item.start >= range.start)
        })
    }

    /// Resolve a diagnostic offset `count` positions in the `forward` direction.
    /// With `edge`, choose the first or last position directly. `severity` filters before counting.
    pub(in crate::grid) fn diagnostic_target(
        &self,
        forward: bool,
        edge: bool,
        count: usize,
        severity: Option<DiagnosticSeverity>,
    ) -> Option<usize> {
        use unicode_segmentation::UnicodeSegmentation;
        let doc = &self.vim.doc;
        let mut positions: Vec<_> = self
            .diagnostics()
            .filter(|item| severity.is_none_or(|level| level == item.severity))
            .map(|item| {
                // Count attainable Normal-mode positions, including diagnostics inside a grapheme
                // or at an insertion point just beyond the last character.
                let row = doc
                    .starts
                    .partition_point(|&start| start <= item.start)
                    .saturating_sub(1)
                    .min(self.vim.line_count() - 1);
                let start = doc.starts[row];
                doc.line(row)
                    .grapheme_indices(true)
                    .map(|(byte, _)| start + byte)
                    .take_while(|&byte| byte <= item.start)
                    .last()
                    .unwrap_or(start)
            })
            .collect();
        positions.sort_unstable();
        positions.dedup();
        let len = positions.len();
        if len == 0 {
            return None;
        }
        if edge {
            return Some(positions[if forward { len - 1 } else { 0 }]);
        }
        let offset = self.vim.doc.cursor;
        let steps = count.saturating_sub(1) % len;
        let index = if forward {
            (positions.partition_point(|&position| position <= offset) + steps) % len
        } else {
            (positions.partition_point(|&position| position < offset) + len - 1 - steps) % len
        };
        Some(positions[index])
    }

    /// Toggle the innermost available fold around the cursor.
    pub(in crate::grid) fn toggle_fold(&mut self) -> bool {
        self.vim.toggle_fold()
    }

    /// Return the active byte cursor's document row without scanning graphemes.
    pub(in crate::grid) fn cursor_row(&self) -> usize {
        self.vim
            .doc
            .starts
            .partition_point(|&start| start <= self.vim.doc.cursor)
            - 1
    }

    /// Return document `row` with inline `composition` for editing or a literal argument.
    /// The optional byte range marks the temporary text in the returned line.
    pub(in crate::grid) fn displayed_line(
        &self,
        row: usize,
        composition: &str,
    ) -> (Cow<'_, str>, Option<Range<usize>>) {
        LineSource(&self.vim).displayed_line(row, composition)
    }

    /// Assemble the displayed logical `row` with current IME `composition` and any virtual fold suffix.
    pub(super) fn painted_line(&self, row: usize, composition: &str) -> PaintedLine<'_> {
        LineSource(&self.vim).painted_line(row, composition)
    }

    /// Borrow the closing brace and adjacent terminator of a folded block, with their source offset.
    pub(super) fn folded_brace(&self, row: usize) -> Option<(usize, &str)> {
        LineSource(&self.vim).folded_brace(row)
    }

    /// Fit the fold suffix next to its opening brace, retaining source space for editing.
    pub(super) fn fold_header<'a>(&self, row: usize, line: &'a str) -> &'a str {
        LineSource(&self.vim).fold_header(row, line)
    }

    /// Measure the rendered line and its virtual fold suffix for horizontal scrolling.
    pub(super) fn display_columns(&self, row: usize, line: &str, spacing: &TextSpacing) -> usize {
        let columns = |line| {
            spacing
                .buffer_cells(line, 0, 0, self.vim.doc.tabstop())
                .last()
                .map_or(0, |cell| cell.end.div_ceil(UNITS_PER_COLUMN))
        };
        if let Some((_, brace)) = self.folded_brace(row) {
            columns(self.fold_header(row, line)) + FOLD_ELLIPSIS.len() + brace.len()
        } else {
            columns(line)
        }
    }

    /// Return the last complete glyph before the horizontal target without rescanning the prefix.
    pub(super) fn line_checkpoint(
        &self,
        row: usize,
        line: &str,
        spacing: &TextSpacing,
        target: usize,
    ) -> super::line_metrics::Checkpoint {
        self.long_lines.borrow_mut().checkpoint(
            row,
            line,
            self.vim.doc.revision,
            spacing,
            self.vim.doc.tabstop(),
            target,
        )
    }

    /// Discover horizontal extent lazily; a long line grows the scrollable frontier with the viewport.
    pub(super) fn viewport_columns(
        &self,
        row: usize,
        line: &str,
        spacing: &TextSpacing,
        frontier: usize,
    ) -> usize {
        if line.len() <= 4096 || self.folded_brace(row).is_some() {
            return self.display_columns(row, line, spacing);
        }
        let point = self.line_checkpoint(
            row,
            line,
            spacing,
            frontier.saturating_mul(UNITS_PER_COLUMN),
        );
        if point.byte == line.len() {
            point.units.div_ceil(UNITS_PER_COLUMN)
        } else {
            frontier
        }
    }
    /// Measure the three visible dots in spacing units on a folded preview line.
    pub(super) fn fold_ellipsis_span(
        &self,
        row: usize,
        line: &str,
        spacing: &TextSpacing,
    ) -> Range<usize> {
        let header = self.fold_header(row, line);
        let end = spacing
            .buffer_cells(header, 0, 0, self.vim.doc.tabstop())
            .last()
            .map_or(0, |cell| cell.end);
        end + UNITS_PER_COLUMN..end + (FOLD_ELLIPSIS.len() - 1) * UNITS_PER_COLUMN
    }

    /// Locate the caret on displayed `line` of `row` using the editor's `spacing` units.
    /// Insert carets, tabs and line endings reserve one column.
    pub(in crate::grid) fn caret_span(
        &self,
        row: usize,
        line: &str,
        spacing: &TextSpacing,
    ) -> Range<usize> {
        if self.vim.fold_cursor_on_closing_brace() {
            let start = self.fold_ellipsis_span(row, line, spacing).end + UNITS_PER_COLUMN;
            return start..start + UNITS_PER_COLUMN;
        }
        let offset = self.vim.doc.cursor - self.vim.doc.starts[row];
        let checkpoint = if line.len() > 4096 {
            self.long_lines.borrow_mut().byte_checkpoint(
                row,
                line,
                self.vim.doc.revision,
                spacing,
                self.vim.doc.tabstop(),
                offset,
            )
        } else {
            super::line_metrics::Checkpoint::default()
        };
        let mut end = checkpoint.units;
        for cell in spacing.buffer_cells(
            &line[checkpoint.byte..],
            checkpoint.byte,
            checkpoint.column,
            self.vim.doc.tabstop(),
        ) {
            if cell.byte + cell.text.len() > offset {
                let width = if self.vim.mode.is_insert() || cell.text == "\t" {
                    UNITS_PER_COLUMN
                } else {
                    cell.end - cell.start
                };
                return checkpoint.units + cell.start..checkpoint.units + cell.start + width;
            }
            end = checkpoint.units + cell.end;
        }
        end..end + UNITS_PER_COLUMN
    }

    /// Number of retained columns before the first visible text column.
    pub(in crate::grid) fn left_padding(&self) -> usize {
        self.scroll.x().first_cell().min(TEXT_OVERSCAN)
    }

    /// Text panel's horizontal displacement from its clip, in base grid columns.
    pub(in crate::grid) fn text_displacement(&self) -> f32 {
        self.left_padding() as f32 + self.scroll.x().fraction()
    }
}

impl<'a> LineSource<'a> {
    /// Return the source line with pending IME text inserted at the caret.
    pub(super) fn displayed_line(
        self,
        row: usize,
        composition: &str,
    ) -> (Cow<'a, str>, Option<Range<usize>>) {
        let doc = &self.0.doc;
        let range = doc.line_range(row);
        let line = &doc.text[range.clone()];
        if composition.is_empty()
            || !(self.0.mode.is_insert() || self.0.awaits_literal_argument())
            || !(range.start..=range.end).contains(&doc.cursor)
        {
            return (Cow::Borrowed(line), None);
        }
        let offset = doc.cursor - range.start;
        let mut displayed = String::with_capacity(line.len() + composition.len());
        displayed.push_str(&line[..offset]);
        displayed.push_str(composition);
        displayed.push_str(&line[offset..]);
        (
            Cow::Owned(displayed),
            Some(offset..offset + composition.len()),
        )
    }

    /// Append the virtual ellipsis and closing brace of a collapsed source line.
    pub(super) fn painted_line(self, row: usize, composition: &str) -> PaintedLine<'a> {
        let (mut text, preedit) = self.displayed_line(row, composition);
        let fold_suffix = self.folded_brace(row).map(|(closing_offset, brace)| {
            let start_byte = self.fold_header(row, &text).len();
            let text = text.to_mut();
            text.truncate(start_byte);
            text.push_str(FOLD_ELLIPSIS);
            text.push_str(brace);
            FoldSuffix {
                start_byte,
                closing_byte: start_byte + FOLD_ELLIPSIS.len(),
                closing_offset,
            }
        });
        PaintedLine {
            text,
            preedit,
            fold_suffix,
        }
    }

    /// Find the real source offset and text of a folded line's closing brace.
    pub(super) fn folded_brace(self, row: usize) -> Option<(usize, &'a str)> {
        let doc = &self.0.doc;
        let (_, closing) = doc.folded_braces(row)?;
        let end = closing + 1 + usize::from(doc.text[closing + 1..].starts_with([',', ';']));
        Some((closing, &doc.text[closing..end]))
    }

    /// Trim trailing space from a fold header unless the caret can edit that space.
    pub(super) fn fold_header(self, row: usize, line: &str) -> &str {
        let prefix = line.trim_end();
        let doc = &self.0.doc;
        let range = doc.line_range(row);
        if (range.start..=range.end).contains(&doc.cursor)
            && (self.0.mode.is_insert() || doc.cursor >= range.start + prefix.len())
        {
            line
        } else {
            prefix
        }
    }
}
