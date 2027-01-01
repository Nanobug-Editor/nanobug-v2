//! 原生插件编辑窗的纯视图投影；占位行永远不会进入 Document。

use super::EditorWindow;
use super::wrap::VisualRows;
use crate::{
    grid::render::Rect,
    ui::text::{TextSpacing, UNITS_PER_COLUMN},
};
use nanobug::{
    animation::scroll::{GridScroll, ScrollInput},
    vim::Mode,
};
use nanobug_plugin_sdk::panel::{ChangeKind, GutterSide, LineMark, TextPresentation};
use std::{ops::Range, sync::Arc};

/// Immutable display rows plus a direct source-line index, rebuilt only when presentation/folds change.
#[derive(PartialEq, Eq)]
pub(super) struct NativeRows {
    runs: Vec<(Range<usize>, Option<usize>)>,
    source: Vec<(Range<usize>, Range<usize>)>,
    /// Older plugins may publish reordered/duplicate dense rows; preserve first-occurrence semantics.
    legacy_reverse: Option<Vec<usize>>,
    hidden: Vec<Range<usize>>,
    count: usize,
    lines: usize,
    /// Contiguous placeholder runs allow nearest-text lookup without walking a large deleted block.
    gaps: Vec<Range<usize>>,
}

impl NativeRows {
    /// Project `base` through sorted `hidden` physical ranges for a document with `lines` source rows.
    fn new(
        base: &[Option<usize>],
        spans: &[nanobug_plugin_sdk::panel::TextRowSpan],
        hidden: &[Range<usize>],
        lines: usize,
    ) -> Self {
        let mut result = Self {
            runs: Vec::new(),
            source: Vec::new(),
            legacy_reverse: None,
            hidden: hidden.to_vec(),
            count: 0,
            lines,
            gaps: Vec::new(),
        };
        let mut append = |start: Option<usize>, len: usize| {
            if len == 0 {
                return;
            }
            if let Some(start) = start {
                if start >= lines {
                    result.push(None, len);
                    return;
                }
                let end = (start + len).min(lines);
                let mut cursor = start;
                for range in hidden
                    .iter()
                    .skip(hidden.partition_point(|range| range.end <= start))
                    .take_while(|range| range.start < end)
                {
                    if cursor < range.start {
                        result.push(Some(cursor), range.start.min(end) - cursor);
                    }
                    cursor = range.end.max(cursor);
                }
                if cursor < end {
                    result.push(Some(cursor), end - cursor);
                }
                if start + len > end {
                    result.push(None, start + len - end);
                }
            } else {
                result.push(None, len);
            }
        };
        if spans.is_empty() {
            for line in base {
                append(*line, 1);
            }
        } else {
            for span in spans {
                append(span.start, span.len);
            }
        }
        if spans.is_empty()
            && result
                .source
                .windows(2)
                .any(|pair| pair[0].0.end > pair[1].0.start)
        {
            let mut reverse = vec![result.count; lines];
            for (physical, visual) in &result.source {
                for (line, row) in physical.clone().zip(visual.clone()) {
                    reverse[line] = reverse[line].min(row);
                }
            }
            result.legacy_reverse = Some(reverse);
        }
        result
    }

    /// Merge contiguous source/display runs once, rather than storing one slot per source line.
    fn push(&mut self, start: Option<usize>, len: usize) {
        let rows = self.count..self.count + len;
        if let Some((previous, source)) =
            self.runs
                .last_mut()
                .filter(|(previous, source)| match (*source, start) {
                    (Some(a), Some(b)) => a + previous.len() == b,
                    (None, None) => true,
                    _ => false,
                })
        {
            previous.end = rows.end;
            let _ = source;
        } else {
            self.runs.push((rows.clone(), start));
        }
        if let Some(start) = start {
            if let Some((physical, visual)) = self
                .source
                .last_mut()
                .filter(|(physical, visual)| physical.end == start && visual.end == rows.start)
            {
                physical.end += len;
                visual.end += len;
            } else {
                self.source.push((start..start + len, rows.clone()));
            }
        } else if let Some(gap) = self.gaps.last_mut().filter(|gap| gap.end == rows.start) {
            gap.end = rows.end;
        } else {
            self.gaps.push(rows);
        }
        self.count += len;
    }
    pub(super) fn len(&self) -> usize {
        self.count
    }
    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub(super) fn get(&self, row: usize) -> Option<Option<usize>> {
        let (range, start) = self
            .runs
            .get(self.runs.partition_point(|(range, _)| range.end <= row))?;
        Some(start.map(|start| start + row - range.start))
    }

    /// Locate a physical `line`, including lines hidden under a visible fold header.
    pub(super) fn first_row(&self, mut line: usize) -> usize {
        if let Some(hidden) = self
            .hidden
            .get(self.hidden.partition_point(|range| range.end <= line))
            .filter(|range| range.contains(&line))
        {
            line = hidden.start.saturating_sub(1);
        }
        if let Some(reverse) = &self.legacy_reverse {
            return reverse.get(line).copied().unwrap_or(self.count);
        }
        self.source
            .get(self.source.partition_point(|(range, _)| range.end <= line))
            .filter(|(range, _)| range.contains(&line))
            .map_or(self.count, |(range, rows)| rows.start + line - range.start)
    }

    /// Resolve a display row to its nearest real row; equal distances prefer the preceding line.
    pub(super) fn nearest_text_row(&self, index: usize) -> Option<usize> {
        let index = index.min(self.count.checked_sub(1)?);
        let gap = self
            .gaps
            .get(self.gaps.partition_point(|gap| gap.end <= index));
        let Some(gap) = gap.filter(|gap| gap.contains(&index)) else {
            return Some(index);
        };
        match (
            gap.start.checked_sub(1),
            (gap.end < self.count).then_some(gap.end),
        ) {
            (Some(before), Some(after)) => Some(if index - before <= after - index {
                before
            } else {
                after
            }),
            (before, after) => before.or(after),
        }
    }
}

/// 窗口持有的共享行映射与装饰；滚动组协调仍属于工作区。
pub(super) struct NativePresentation {
    pub(super) comparison: bool,
    pub(super) gutter: GutterSide,
    /// Unaligned prose uses the ordinary editor's width-dependent visual rows.
    pub(super) soft_wrap: bool,
    pub(super) rows: Arc<NativeRows>,
    /// Full alignment remains available when folds are reopened, without querying the guest.
    base_rows: Arc<[Option<usize>]>,
    base_spans: Arc<[nanobug_plugin_sdk::panel::TextRowSpan]>,
    /// Last document folding geometry used to build the immutable projection.
    hidden: Vec<Range<usize>>,
    /// Only opted-in comparison panes expose host-owned unchanged-region folds.
    fold_unchanged: bool,
    pub(super) marks: Vec<LineMark>,
}

/// Horizontal input measured after advancing the projected rows for this frame.
pub(in crate::grid) struct NativeColumns {
    input: ScrollInput,
    caret: Option<Range<usize>>,
    width: usize,
    extent: Option<usize>,
}

impl NativeColumns {
    /// Compare overflow in grid columns, allowing panes with different text widths.
    pub(in crate::grid) fn include_peer(&mut self, peer: Self) {
        let overflow = peer.extent.unwrap_or(0).saturating_sub(peer.width);
        self.extent = Some(
            self.extent
                .unwrap_or(0)
                .max(self.width.saturating_add(overflow)),
        );
    }
}

impl EditorWindow {
    /// Coarse display buckets amortize viewport syntax requests; folded gaps keep physical context.
    pub(in crate::grid) fn comparison_syntax_ranges(&self) -> Vec<Range<usize>> {
        let doc = &self.vim().doc;
        let first = (self.buffer().scroll.y().target() / 128 * 128).saturating_sub(128);
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for row in first..first.saturating_add(512) {
            let line = match &self.native_presentation {
                Some(view) if !view.rows.is_empty() => view.rows.get(row).flatten(),
                _ => (row < doc.starts.len()).then_some(row),
            };
            let Some(line) = line.filter(|line| *line < doc.starts.len()) else {
                continue;
            };
            let range =
                doc.starts[line]..doc.starts.get(line + 1).copied().unwrap_or(doc.text.len());
            if let Some(previous) = ranges
                .last_mut()
                .filter(|previous| previous.end == range.start)
            {
                previous.end = range.end;
            } else if !range.is_empty() {
                ranges.push(range);
            }
        }
        ranges
    }
    /// Locate a source line in the live aligned/folded projection for adjacent hunk controls.
    pub(in crate::grid) fn comparison_line_row(&self, line: usize) -> usize {
        self.native_presentation.as_ref().map_or_else(
            || self.vim().doc.display_row(line),
            |view| view.rows.first_row(line),
        )
    }
    /// Capture the caret in the visible comparison alignment and measured text-column units.
    pub(in crate::grid) fn comparison_caret(
        &self,
        spacing: &TextSpacing,
    ) -> Option<(usize, usize)> {
        self.native_presentation
            .as_ref()
            .filter(|view| view.comparison)?;
        let rows = self.visual_rows(0, spacing);
        let (row, columns) = self.buffer().visual_caret(&rows, spacing, "");
        Some((row, columns.start))
    }

    /// Transfer a peer caret through the live fold projection, clamping columns to real characters.
    /// Placeholder-only documents keep their empty caret; focus changes never create source text.
    pub(in crate::grid) fn place_comparison_caret(
        &mut self,
        caret: (usize, usize),
        spacing: &TextSpacing,
    ) -> bool {
        if !self
            .native_presentation
            .as_ref()
            .is_some_and(|view| view.comparison)
        {
            return false;
        }
        let rows = self.visual_rows(0, spacing);
        let Some(row) = rows.nearest_row(caret.0) else {
            return false;
        };
        let offset = self.buffer().offset_in_visual_row(
            row,
            caret.1 as f64 / UNITS_PER_COLUMN as f64,
            spacing,
            "",
        );
        let buffer = &mut self.buffers[self.active];
        buffer.vim.cancel_pending();
        buffer.vim.set_cursor(offset);
        true
    }

    /// 更新同一原生文本窗的投影，不改写缓冲区内容、撤销记录或 Vim 模式。
    pub(in crate::grid) fn set_native_presentation(&mut self, presentation: TextPresentation) {
        if let Some(labels) = &presentation.annotations {
            self.set_line_annotations((!labels.is_empty()).then(|| {
                nanobug_plugin_sdk::panel::DocumentAnnotations {
                    opening: self.vim().doc.opening,
                    revision: self.vim().doc.revision,
                    rows: labels.clone(),
                }
            }));
        }
        let fold_unchanged = presentation.unchanged_folding.is_some();
        if !fold_unchanged
            && self
                .native_presentation
                .as_ref()
                .is_some_and(|view| view.fold_unchanged)
        {
            self.buffers[self.active].vim.doc.set_view_folds(&[]);
        }
        let doc = &self.buffers[self.active].vim.doc;
        let hidden = if fold_unchanged {
            doc.hidden_rows().to_vec()
        } else {
            Vec::new()
        };
        let policy = self.buffer().policy.for_presentation(&presentation);
        let comparison = policy.is_comparison();
        let soft_wrap =
            presentation.soft_wrap && policy.allows(nanobug::view::ViewCapability::SoftWrap);
        let active = soft_wrap || comparison || !matches!(presentation.gutter, GutterSide::Left);
        // A resolved plugin publication may repeat full text/presentation for a checkbox update.
        // Preserve the projection identity so native scrolling and paint caches remain reusable.
        let previous = self.native_presentation.take();
        let same_base = previous.as_ref().is_some_and(|view| {
            view.base_rows.as_ref() == presentation.rows
                && view.base_spans.as_ref() == presentation.row_spans
        });
        let same = previous.as_ref().is_some_and(|view| {
            active
                && same_base
                && view.gutter == presentation.gutter
                && view.soft_wrap == soft_wrap
                && view.comparison == comparison
                && view.marks == presentation.marks
                && view.fold_unchanged == fold_unchanged
                && view.hidden == hidden
                && view.rows.lines == doc.starts.len()
        });
        if !(same || previous.is_none() && !active) {
            self.projection_generation += 1;
        }
        self.native_presentation = active.then(|| {
            let rows = previous
                .as_ref()
                .filter(|view| {
                    same_base && view.hidden == hidden && view.rows.lines == doc.starts.len()
                })
                .map(|view| view.rows.clone())
                .unwrap_or_else(|| {
                    Arc::new(NativeRows::new(
                        &presentation.rows,
                        &presentation.row_spans,
                        &hidden,
                        doc.starts.len(),
                    ))
                });
            let base_spans = if same_base {
                previous.as_ref().unwrap().base_spans.clone()
            } else {
                presentation.row_spans.into()
            };
            let base_rows: Arc<[Option<usize>]> = if same_base {
                previous.unwrap().base_rows
            } else {
                presentation.rows.into()
            };
            NativePresentation {
                comparison,
                gutter: presentation.gutter,
                soft_wrap,
                rows,
                base_rows,
                base_spans,
                hidden,
                fold_unchanged,
                marks: presentation.marks,
            }
        });
    }

    /// Apply `folds`, using a shared display `top` for peers or remapping the owner's source anchor.
    pub(in crate::grid) fn set_comparison_folds(
        &mut self,
        folds: &[(Range<usize>, bool)],
        top: Option<usize>,
    ) {
        let buffer = &self.buffers[self.active];
        let anchor = self.native_presentation.as_ref().and_then(|view| {
            VisualRows::projected(&buffer.vim.doc, view.rows.clone())
                .nearest_row(buffer.scroll.y().target())
                .map(|row| row.line)
        });
        let buffer = &mut self.buffers[self.active];
        if buffer.vim.mode == Mode::Normal {
            buffer.vim.cancel_pending();
        }
        buffer.vim.doc.set_view_folds(folds);
        let row = buffer.cursor_row();
        let visible = buffer.vim.doc.document_row(buffer.vim.doc.display_row(row));
        if visible != row {
            buffer.vim.move_to_row(visible);
        }
        self.refresh_native_folds();
        let top = top.or_else(|| {
            anchor.and_then(|anchor| {
                self.native_presentation
                    .as_ref()
                    .map(|view| view.rows.first_row(anchor))
            })
        });
        if let Some(top) = top {
            // A projection change remaps coordinates; subsequent navigation still uses smooth scrolling.
            self.rebase_comparison_top(top, 0.);
        }
    }

    /// Finish a structural fold remap at shared `top`; later scrolling resumes the usual animation.
    pub(in crate::grid) fn rebase_comparison_top(&mut self, top: usize, now: f64) {
        self.buffers[self.active].scroll.y_mut().snap(top, now);
    }

    /// Refresh the cached projection after native Vim folding/search changes; ordinary input reuses it.
    pub(in crate::grid) fn refresh_native_folds(&mut self) {
        let Some(view) = &mut self.native_presentation else {
            return;
        };
        let doc = &self.buffers[self.active].vim.doc;
        if view.fold_unchanged && view.hidden != doc.hidden_rows() {
            self.projection_generation += 1;
            view.hidden = doc.hidden_rows().to_vec();
            view.rows = Arc::new(NativeRows::new(
                &view.base_rows,
                &view.base_spans,
                &view.hidden,
                doc.starts.len(),
            ));
        }
    }

    /// Count source rows represented by a comparison fold header at `line`.
    pub(super) fn native_folded_lines(&self, line: usize) -> Option<usize> {
        self.native_presentation
            .as_ref()
            .filter(|view| view.fold_unchanged)?;
        self.vim()
            .doc
            .folded_end_row(line)
            .map(|end| end - line + 1)
    }

    /// 右侧行号槽让左右对比的行号朝向中间。
    pub(super) fn right_gutter(&self) -> bool {
        self.native_presentation
            .as_ref()
            .is_some_and(|view| matches!(view.gutter, GutterSide::Right))
    }

    /// Prose panes reclaim every gutter column, including the sign and fold reserve.
    pub(super) fn hidden_gutter(&self) -> bool {
        self.native_presentation
            .as_ref()
            .is_some_and(|view| matches!(view.gutter, GutterSide::Hidden))
    }

    /// Use the full shared alignment for digit columns so folds and differing source lengths
    /// cannot give paired panes different text widths; ordinary editors use their source count.
    pub(super) fn line_number_rows(&self) -> usize {
        self.vim()
            .line_count()
            .max(self.native_presentation.as_ref().map_or(0, |view| {
                if view.base_spans.is_empty() {
                    view.base_rows.len()
                } else {
                    view.base_spans.iter().map(|span| span.len).sum()
                }
            }))
    }

    /// 28% 不透明度使增删改在深色背景上可辨，同时保留语法文字与窗口材质。
    pub(super) fn native_line_tint(&self, line: usize) -> Option<u32> {
        self.native_presentation
            .as_ref()?
            .marks
            .iter()
            .find(|mark| mark.start <= line && line < mark.end)
            .map(|mark| match mark.kind {
                ChangeKind::Added => 0x58d68d48,
                ChangeKind::Deleted => 0xff7b8848,
                ChangeKind::Modified => 0xffdf8048,
            })
    }

    /// A snapshot may still be waiting for its native projection.
    pub(in crate::grid) fn has_comparison_view(&self) -> bool {
        self.native_presentation
            .as_ref()
            .is_some_and(|view| view.comparison)
            && !self.is_file_surface()
    }

    /// Follow the owner's display-row motion without moving the source caret.
    pub(in crate::grid) fn synchronize_comparison_scroll(&mut self, source: &GridScroll) {
        self.buffers[self.active].scroll.y_mut().synchronize(source);
    }

    /// Adopt the owner's full horizontal spring, including its target and reversal state.
    pub(in crate::grid) fn synchronize_comparison_columns(&mut self, source: &GridScroll) {
        self.buffers[self.active].scroll.x_mut().synchronize(source);
    }

    /// Apply the horizontal input once, after the paired view has contributed its overflow.
    pub(in crate::grid) fn track_native_columns(
        &mut self,
        columns: NativeColumns,
        now: f64,
    ) -> f32 {
        let NativeColumns {
            input,
            caret,
            width,
            extent,
        } = columns;
        self.buffers[self.active]
            .scroll
            .x_mut()
            .track_columns(input, caret, width, extent, now)
    }

    /// 在显示行上推进共享滚动模型；显式滚动允许越过没有源字符的空占位。
    pub(super) fn track_native_view(
        &mut self,
        text: Rect,
        focused: bool,
        spacing: &TextSpacing,
        inputs: [ScrollInput; 2],
        now: f64,
    ) -> (bool, f32, f32) {
        let cells = |view: &Self| {
            let scroll = &view.buffer().scroll;
            (scroll.y().first_cell(), scroll.x().first_cell())
        };
        let before = cells(self);
        let (row_delta, columns) = self.prepare_native_view(text, focused, spacing, inputs, now);
        let column_delta = self.track_native_columns(columns, now);
        (before != cells(self), row_delta, column_delta)
    }

    /// Measure only projected viewport rows. A pair resolves one shared column range afterwards.
    pub(in crate::grid) fn prepare_native_view(
        &mut self,
        text: Rect,
        focused: bool,
        spacing: &TextSpacing,
        inputs: [ScrollInput; 2],
        now: f64,
    ) -> (f32, NativeColumns) {
        let [row_input, column_input] = inputs;
        let projection = self
            .native_presentation
            .as_ref()
            .expect("native view")
            .rows
            .clone();
        let margin = self.vim().scrolloff(&self.register);
        let composition = if focused {
            self.composition.text.as_str()
        } else {
            ""
        };
        let buffer = &mut self.buffers[self.active];
        buffer
            .scroll
            .set_scroll_x(crate::ui::components::grid_view::ScrollMode::Auto, now);
        let map = VisualRows::projected(&buffer.vim.doc, projection.clone());
        let mut line = buffer.cursor_row();
        let mapped = map.first_row(line);
        // A wheel-owned focused view carries its real caret; passive peers never clamp alignment.
        let wheel = matches!(row_input, ScrollInput::Wheel(_)) || buffer.scroll.y().wheel_active();
        let caret_row = (focused
            && (matches!(row_input, ScrollInput::Reveal) || wheel)
            && !matches!(buffer.vim.mode, Mode::Command | Mode::Search)
            && map.row(mapped).is_some())
        .then_some(mapped);
        let total = map.len();
        let (next, row_delta) = buffer
            .scroll
            .y_mut()
            .track_rows_with_margin(row_input, caret_row, text.h, total, now, margin);
        if let Some(next) = next.filter(|next| wheel && *next != mapped) {
            let first = buffer.scroll.y().position().ceil() as usize;
            let end = (buffer.scroll.y().first_cell() + text.h).min(total);
            // Alignment spacers have no source cursor. Choose the closest real visible row,
            // scanning only this viewport rather than a potentially large entire diff.
            let source = (first..end)
                .filter_map(|row| map.row(row).map(|source| (row.abs_diff(next), source.line)))
                .min_by_key(|(distance, _)| *distance)
                .map(|(_, line)| line);
            if let Some(source) = source {
                buffer.vim.move_to_row(source);
                line = buffer.cursor_row();
            }
        }
        let displayed = buffer.displayed_line(line, composition).0;
        let caret =
            (focused && matches!(column_input, ScrollInput::Reveal) && text.w > 0).then(|| {
                let span = buffer.caret_span(line, &displayed, spacing);
                span.start / UNITS_PER_COLUMN..span.end.div_ceil(UNITS_PER_COLUMN)
            });
        let map = VisualRows::projected(&buffer.vim.doc, projection);
        let first = buffer.scroll.y().first_cell();
        let end = (first + text.h + 1).min(map.len());
        let frontier = buffer
            .scroll
            .x()
            .target()
            .saturating_add(text.w.saturating_mul(4).max(256));
        let extent = (first..end)
            .filter_map(|row| map.row(row))
            .map(|row| {
                buffer.viewport_columns(
                    row.line,
                    &buffer.displayed_line(row.line, composition).0,
                    spacing,
                    frontier,
                ) + 1
            })
            .max();
        let extent = if matches!(column_input, ScrollInput::Reveal) {
            Some(
                extent
                    .unwrap_or(0)
                    .max(buffer.viewport_columns(line, &displayed, spacing, frontier) + 1),
            )
        } else {
            extent
        };
        (
            row_delta,
            NativeColumns {
                input: column_input,
                caret,
                width: text.w,
                extent,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        grid::{
            render::{Metrics, Rect},
            windows::WindowFrame,
        },
        ui::text::TextSpacing,
    };
    use gpui::{FontId, NoopTextSystem, point, px};
    use nanobug::{animation::scroll::ScrollInput, document::Document};
    use nanobug_plugin_sdk::panel::ChangeKind;

    #[test]
    fn comparison_long_lines_measure_and_paint_only_the_viewport() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let mut editor = EditorWindow::read_only(Document::new(&"ab\t中文".repeat(500_000)));
        editor.set_native_presentation(TextPresentation {
            rows: vec![Some(0)],
            scroll_group: Some("long".into()),
            ..Default::default()
        });
        let area = Rect {
            w: 80,
            h: 12,
            ..Default::default()
        };
        let started = std::time::Instant::now();
        for tick in 0..80 {
            editor.track_view(
                area,
                true,
                &spacing,
                [
                    ScrollInput::Advance,
                    ScrollInput::Wheel(if tick < 40 { 8 } else { -8 }),
                ],
                tick as f64 * 0.02,
            );
            let context = WindowFrame {
                area,
                selected: true,
                modal_open: false,
                controls_hovered: false,
                spacing: &spacing,
            };
            let _ = editor.frames(context, 80, editor.register.input_mappings());
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "long line redraw: {:?}",
            started.elapsed()
        );
        eprintln!(
            "80 frames with a 4.5 MiB Unicode/tab line: {:?}",
            started.elapsed()
        );
        editor.buffers[editor.active].vim.doc.cursor = editor.vim().doc.text.len() - 3;
        editor.track_view(area, true, &spacing, [ScrollInput::Reveal; 2], 2.);
        assert!(
            editor.buffer().scroll.x().target() > 1_000_000,
            "revealing a late caret must extend the lazy horizontal frontier"
        );
        let started = std::time::Instant::now();
        for tick in 0..80 {
            editor.track_view(
                area,
                true,
                &spacing,
                [ScrollInput::Advance; 2],
                2. + tick as f64 * 0.02,
            );
            let context = WindowFrame {
                area,
                selected: true,
                modal_open: false,
                controls_hovered: false,
                spacing: &spacing,
            };
            let _ = editor.frames(context, 80, editor.register.input_mappings());
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "long line end-caret redraw: {:?}",
            started.elapsed()
        );
        eprintln!(
            "80 frames at the end of a 4.5 MiB line: {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn legacy_reordered_projection_keeps_first_physical_occurrence() {
        let rows = NativeRows::new(&[Some(2), Some(0), Some(1), Some(0)], &[], &[], 3);
        assert_eq!(rows.first_row(0), 1);
        assert_eq!(rows.first_row(1), 2);
        assert_eq!(rows.first_row(2), 0);
    }

    /// A huge removed block resolves to its two real boundaries without scanning its empty rows.
    #[test]
    fn comparison_caret_crosses_large_placeholder_runs_and_handles_empty_side() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let mut editor = EditorWindow::read_only(Document::new("first\nlast"));
        let mut rows = vec![None; 100_001];
        rows[0] = Some(0);
        rows[100_000] = Some(1);
        editor.set_native_presentation(TextPresentation {
            rows,
            scroll_group: Some("diff".into()),
            ..Default::default()
        });
        let started = std::time::Instant::now();
        for _ in 0..2_000 {
            for (row, expected) in [(49_999, 0), (50_000, 0), (50_001, 1), (usize::MAX, 1)] {
                assert!(editor.place_comparison_caret((row, 2 * UNITS_PER_COLUMN), &spacing));
                assert_eq!(
                    editor.vim().doc.location(editor.vim().doc.cursor),
                    (expected, 2)
                );
            }
        }
        eprintln!(
            "8,000 comparison caret transfers across 100k placeholders: {:?}",
            started.elapsed()
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "large gaps must use indexed boundaries"
        );
        let mut empty = EditorWindow::read_only(Document::new(""));
        empty.set_native_presentation(TextPresentation {
            rows: vec![None; 100_000],
            scroll_group: Some("diff".into()),
            ..Default::default()
        });
        assert!(!empty.place_comparison_caret((50_000, 100), &spacing));
        assert_eq!(empty.vim().doc.cursor, 0);
        assert!(empty.vim().doc.text.is_empty());
    }

    #[test]
    fn offscreen_diff_change_advances_projection_without_replacing_document() {
        let mut editor = EditorWindow::read_only(Document::new(&"line\n".repeat(100)));
        let mut presentation = TextPresentation {
            rows: (0..100).map(Some).collect(),
            scroll_group: Some("diff".into()),
            ..Default::default()
        };
        editor.set_native_presentation(presentation.clone());
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let context = WindowFrame {
            area: Rect {
                w: 80,
                h: 20,
                ..Default::default()
            },
            selected: true,
            modal_open: false,
            controls_hovered: false,
            spacing: &spacing,
        };
        let render = |editor: &EditorWindow| {
            editor
                .frames(context, 80, editor.register.input_mappings())
                .text
        };
        let before = render(&editor);
        let document = (editor.vim().doc.opening, editor.vim().doc.revision);
        presentation.marks.push(LineMark {
            start: 90,
            end: 91,
            kind: ChangeKind::Modified,
        });
        editor.set_native_presentation(presentation.clone());
        let after = render(&editor);
        assert!(
            before != after,
            "offscreen comparison metadata must advance its own resource version"
        );
        assert_eq!(
            (editor.vim().doc.opening, editor.vim().doc.revision),
            document
        );
        editor.set_native_presentation(presentation);
        assert!(
            after == render(&editor),
            "repeated publication must reuse the projection"
        );
    }

    /// Resolved plugin frames repeat full view data when an unrelated checkbox changes.
    #[test]
    fn repeated_diff_publications_reuse_folded_projection() {
        let mut editor = EditorWindow::read_only(Document::new(&"line\n".repeat(50_000)));
        let presentation = TextPresentation {
            rows: (0..50_000).map(Some).collect(),
            scroll_group: Some("diff".into()),
            unchanged_folding: Some(nanobug_plugin_sdk::panel::UnchangedFolding {
                key: "Alt+z".into(),
                context: 3,
            }),
            ..Default::default()
        };
        editor.set_native_presentation(presentation.clone());
        editor.set_comparison_folds(&[(4..24_996, true), (25_004..49_996, true)], None);
        let projection = editor.native_presentation.as_ref().unwrap().rows.clone();
        let started = std::time::Instant::now();
        for _ in 0..12 {
            editor.set_native_presentation(presentation.clone());
        }
        eprintln!(
            "12 repeated 50k-line folded presentations: {:?}",
            started.elapsed()
        );
        assert!(
            Arc::ptr_eq(
                &projection,
                &editor.native_presentation.as_ref().unwrap().rows
            ),
            "unchanged alignment/folds must not invalidate the native display-row cache"
        );
        let mut recolored = presentation.clone();
        recolored.marks.push(LineMark {
            start: 25_000,
            end: 25_001,
            kind: ChangeKind::Added,
        });
        editor.set_native_presentation(recolored);
        assert!(Arc::ptr_eq(
            &projection,
            &editor.native_presentation.as_ref().unwrap().rows
        ));
        assert_eq!(editor.native_presentation.as_ref().unwrap().marks.len(), 1);
        let mut changed = presentation;
        changed.rows.insert(0, None);
        editor.set_native_presentation(changed);
        assert!(!Arc::ptr_eq(
            &projection,
            &editor.native_presentation.as_ref().unwrap().rows
        ));
    }

    /// Aligned Git text follows wheel motion without leaving its native Vim caret offscreen.
    #[test]
    fn native_diff_wheel_keeps_focused_caret_visible() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let area = Rect {
            x: 0,
            y: 0,
            w: 60,
            h: 22,
        };
        let mut editor = EditorWindow::read_only(Document::new(
            &(0..200).map(|i| format!("line {i}\n")).collect::<String>(),
        ));
        editor.set_native_presentation(TextPresentation {
            rows: (0..200).map(Some).collect(),
            scroll_group: Some("diff".into()),
            ..Default::default()
        });
        for tick in 0..180 {
            let rows = if tick < 20 {
                ScrollInput::Wheel(3)
            } else {
                ScrollInput::Advance
            };
            editor.track_view(
                area,
                true,
                &spacing,
                [rows, ScrollInput::Advance],
                tick as f64 / 120.,
            );
        }
        let caret = editor.body_caret(area, &spacing);
        assert!(
            caret.4,
            "focused Git diff caret must remain visible after a wheel burst: {caret:?}"
        );
        assert_eq!(caret.1, (editor.text_area(area).y + 3) as f32);
    }

    /// Prose wrapping keeps the document unchanged while pointer navigation follows visual rows.
    #[test]
    fn native_prose_wraps_with_viewport_and_keeps_source_coordinates() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let metrics = Metrics {
            origin: point(px(0.), px(0.)),
            cw: 9.,
            lh: 20.,
            font_size: 16.,
        };
        let area = Rect {
            x: 0,
            y: 0,
            w: 24,
            h: 8,
        };
        let original = "The complete commit message includes a long explanation and Unicode 中文内容 without changing source lines.";
        let mut editor = EditorWindow::read_only(Document::new(original));
        editor.set_native_presentation(TextPresentation {
            soft_wrap: true,
            ..Default::default()
        });
        let text = editor.text_area(area);
        let rows = editor.visual_rows(text.w, &spacing);
        let count = rows.len();
        assert!(count > 2);
        let continuation = rows.row(1).unwrap().segment.unwrap().bytes.start;
        assert!(continuation > 0);
        assert!(editor.visual_rows(text.w * 2, &spacing).len() < count);
        let pointer = metrics.at(text.x as f32, text.y as f32 + 1.5);
        assert_eq!(
            editor.offset(pointer, area, metrics, &spacing),
            continuation
        );
        editor.edit(|vim, register| vim.key("$", register));
        editor.track_view(
            area,
            true,
            &spacing,
            [ScrollInput::Reveal, ScrollInput::Reveal],
            0.,
        );
        assert_eq!(editor.buffer().scroll.x().target(), 0);
        assert_eq!(editor.vim().doc.text, original);
        editor.set_native_presentation(TextPresentation::default());
        assert!(!editor.wraps_source());
        assert_eq!(editor.visual_rows(text.w, &spacing).len(), 1);
    }

    /// Hidden gutters give both editing and wrapped prose the complete body without shifting hits.
    #[test]
    fn hidden_native_gutter_reclaims_columns_and_keeps_pointer_and_caret_aligned() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let metrics = Metrics {
            origin: point(px(0.), px(0.)),
            cw: 9.,
            lh: 20.,
            font_size: 16.,
        };
        let area = Rect {
            x: 5,
            y: 3,
            w: 24,
            h: 8,
        };
        let original =
            "first line\nA complete commit message with enough words to wrap across several rows.";
        for soft_wrap in [false, true] {
            let mut editor = if soft_wrap {
                EditorWindow::read_only(Document::new(original))
            } else {
                EditorWindow::new(Document::new(original))
            };
            let old_width = editor.text_area(area).w;
            editor.set_native_presentation(TextPresentation {
                gutter: GutterSide::Hidden,
                soft_wrap,
                ..Default::default()
            });
            let body = EditorWindow::body(area);
            let text = editor.text_area(area);
            assert_eq!((text.x, text.w), (body.x, body.w));
            assert!(text.w > old_width);
            assert_eq!(editor.gutter_area(area).w, 0);
            let pointer = metrics.at(text.x as f32, (text.y + 1) as f32 + 0.5);
            assert_eq!(
                editor.offset(pointer, area, metrics, &spacing),
                "first line\n".len()
            );
            editor.edit(|vim, register| vim.key("j", register));
            editor.track_view(
                area,
                true,
                &spacing,
                [ScrollInput::Reveal, ScrollInput::Reveal],
                0.,
            );
            let caret = editor.body_caret(area, &spacing);
            assert_eq!((caret.0, caret.1), (body.x as f32, (body.y + 1) as f32));
            let context = WindowFrame {
                area,
                selected: true,
                modal_open: false,
                controls_hovered: false,
                spacing: &spacing,
            };
            editor.content_frames(context, |_| None);
            assert_eq!(editor.vim().doc.text, original);
            if soft_wrap {
                assert!(editor.visual_rows(text.w, &spacing).len() > 2);
            }
            editor.set_native_presentation(TextPresentation::default());
            assert_eq!(editor.text_area(area).w, old_width);
            assert!(editor.gutter_area(area).w > 0);
        }
    }

    #[test]
    fn marked_source_rejects_layout_overrides_before_alignment() {
        let mut doc = Document::new("# Title\na very long line in a tiny diff pane");
        doc.path = Some("article.md".into());
        let mut editor = EditorWindow::new(doc);
        assert!(editor.markdown_view_mode().is_some());
        editor.set_native_presentation(TextPresentation {
            soft_wrap: true,
            marks: vec![LineMark {
                start: 1,
                end: 2,
                kind: ChangeKind::Modified,
            }],
            ..Default::default()
        });
        assert!(!editor.wraps_source());
        assert!(editor.markdown_view_mode().is_none());
        editor.set_native_presentation(TextPresentation::default());
        assert!(editor.markdown_view_mode().is_some());
        assert!(editor.wraps_source());
    }

    /// Even a directly supplied incompatible hint cannot wrap projected diff rows.
    #[test]
    fn aligned_native_rows_keep_geometry_when_wrap_is_requested() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let mut editor =
            EditorWindow::read_only(Document::new("a very long line in a tiny diff pane"));
        editor.set_native_presentation(TextPresentation {
            soft_wrap: true,
            rows: vec![Some(0), None],
            ..Default::default()
        });
        assert!(!editor.wraps_source());
        assert_eq!(editor.visual_rows(4, &spacing).len(), 2);
    }

    /// 对齐占位只影响屏幕坐标；真实 Vim 导航、指针和低透明差异色仍对应源行。
    #[test]
    fn projected_native_diff_keeps_real_text_coordinates_and_inward_gutter() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let metrics = Metrics {
            origin: point(px(0.), px(0.)),
            cw: 9.,
            lh: 20.,
            font_size: 16.,
        };
        let area = Rect {
            x: 5,
            y: 3,
            w: 30,
            h: 10,
        };
        let mut editor = EditorWindow::read_only(Document::new("one\ntwo\nthree"));
        editor.set_native_presentation(TextPresentation {
            gutter: GutterSide::Right,
            rows: vec![Some(0), None, None, Some(1), Some(2)],
            marks: vec![
                LineMark {
                    start: 0,
                    end: 1,
                    kind: ChangeKind::Added,
                },
                LineMark {
                    start: 1,
                    end: 2,
                    kind: ChangeKind::Deleted,
                },
                LineMark {
                    start: 2,
                    end: 3,
                    kind: ChangeKind::Modified,
                },
            ],
            scroll_group: Some("diff".into()),
            ..Default::default()
        });
        let body = EditorWindow::body(area);
        let text = editor.text_area(area);
        assert_eq!(
            text.x, body.x,
            "right gutter must not reserve left-side columns"
        );
        assert!(text.w < body.w);
        editor.edit(|vim, register| vim.key("j", register));
        assert_eq!(editor.body_caret(area, &spacing).1, (body.y + 3) as f32);
        let context = WindowFrame {
            area,
            selected: false,
            modal_open: false,
            controls_hovered: false,
            spacing: &spacing,
        };
        let (numbers, content) = editor.content_frames(context, |_| None);
        assert_eq!(content.cell_paint_at(0, 0).background, 0x58d68d48);
        assert_eq!(content.cell_paint_at(1, 0).background, 0);
        assert_eq!(content.cell_paint_at(3, 0).background, 0xff7b8848);
        assert_eq!(content.cell_paint_at(4, 0).background, 0xffdf8048);
        assert_eq!(numbers.cell_paint_at(1, 0).background, 0);
        let pointer = metrics.at(text.x as f32, (text.y + 2) as f32 + 0.5);
        assert_eq!(
            editor
                .vim()
                .doc
                .location(editor.offset(pointer, area, metrics, &spacing))
                .0,
            1
        );
        editor.track_view(
            area,
            true,
            &spacing,
            [ScrollInput::Reveal, ScrollInput::Advance],
            0.,
        );
        assert_eq!(editor.vim().doc.text, "one\ntwo\nthree");
    }

    /// Both inward gutters count navigable rows: one per fold, none for alignment spacers.
    #[test]
    fn comparison_relative_numbers_count_folds_once_and_hatch_only_alignment_gaps() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let area = Rect {
            x: 5,
            y: 3,
            w: 40,
            h: 24,
        };
        let source = (0..20)
            .map(|line| {
                if line == 1 {
                    String::new()
                } else {
                    format!("line {line}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        for side in [GutterSide::Left, GutterSide::Right] {
            let mut editor = EditorWindow::read_only(Document::new(&source));
            let mut rows = vec![Some(0), None, None];
            rows.extend((1..20).map(Some));
            editor.set_native_presentation(TextPresentation {
                gutter: side,
                rows,
                scroll_group: Some("diff".into()),
                unchanged_folding: Some(nanobug_plugin_sdk::panel::UnchangedFolding {
                    key: "Alt+z".into(),
                    context: 3,
                }),
                ..Default::default()
            });
            editor.set_comparison_folds(&[(3..12, true)], None);
            editor.edit(|vim, _| {
                vim.move_to_row(13);
                nanobug::vim::Action::None
            });
            let context = WindowFrame {
                area,
                selected: true,
                modal_open: false,
                controls_hovered: false,
                spacing: &spacing,
            };
            let (numbers, text) = editor.content_frames(context, |_| None);
            let actual: Vec<_> = (0..9)
                .map(|row| numbers.row_text(row).trim().to_owned())
                .collect();
            assert_eq!(actual, ["5", "", "", "4", "3", "2", "1", "14", "1"]);
            assert_eq!(text.hatched_rows(), std::slice::from_ref(&(1..3)));
            assert!(
                text.row_text(3).trim().is_empty(),
                "real empty lines remain ordinary content"
            );
            assert!(text.row_text(5).starts_with("⋯ 9 ⋯"));
            editor.edit(|vim, register| {
                vim.move_to_row(3);
                vim.key("j", register)
            });
            assert_eq!(editor.vim().doc.location(editor.vim().doc.cursor).0, 12);
            // Visual mode exposes actual source coordinates for line selections.
            editor.edit(|vim, register| vim.key("V", register));
            let (numbers, _) = editor.content_frames(context, |_| None);
            assert_eq!(numbers.row_text(5).trim(), "4");
            assert_eq!(numbers.row_text(6).trim(), "13");
            assert_eq!(editor.vim().doc.text, source);
        }
    }

    /// 占位行计入真实滚动范围；被同步的另一窗不因旧光标位置拒绝对齐。
    #[test]
    fn projected_diff_scroll_reveals_mapped_caret_and_retains_peer_cursor() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let area = Rect {
            x: 0,
            y: 0,
            w: 25,
            h: 8,
        };
        let mut editor = EditorWindow::read_only(Document::new("one\ntwo\nthree"));
        let mut rows = vec![Some(0)];
        rows.extend(std::iter::repeat_n(None, 10));
        rows.extend([Some(1), Some(2)]);
        editor.set_native_presentation(TextPresentation {
            rows,
            scroll_group: Some("diff".into()),
            ..Default::default()
        });
        editor.edit(|vim, register| vim.key("G", register));
        editor.track_view(
            area,
            true,
            &spacing,
            [ScrollInput::Reveal, ScrollInput::Advance],
            0.,
        );
        assert_eq!(editor.buffer().scroll.y().target(), 7);
        editor.edit(|vim, register| {
            vim.key("g", register);
            vim.key("g", register)
        });
        let cursor = editor.vim().doc.cursor;
        editor.track_view(
            area,
            false,
            &spacing,
            [ScrollInput::Position(6), ScrollInput::Advance],
            0.1,
        );
        assert_eq!(
            editor.buffer().scroll.y().target(),
            6,
            "peer cursor must not clamp synchronized scroll"
        );
        assert_eq!(editor.vim().doc.cursor, cursor);
        editor.track_view(
            area,
            false,
            &spacing,
            [ScrollInput::Advance, ScrollInput::Advance],
            1.,
        );
        assert!((editor.buffer().scroll.y().position() - 6.).abs() < 0.01);
        editor.track_view(
            area,
            false,
            &spacing,
            [ScrollInput::Position(0), ScrollInput::Advance],
            1.1,
        );
        let key = gpui::Keystroke::parse("pagedown").unwrap();
        let result = editor
            .key(&key, area, &spacing, std::path::Path::new("."), false)
            .unwrap();
        assert_eq!(
            result.view_top,
            Some(4),
            "PageDown advances visual rows including alignment spacers"
        );
    }
}
