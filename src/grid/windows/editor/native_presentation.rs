//! 原生插件编辑窗的纯视图投影；占位行永远不会进入 Document。

use super::EditorWindow;
use super::wrap::VisualRows;
use crate::{
    grid::render::Rect,
    ui::text::{TextSpacing, UNITS_PER_COLUMN},
};
use nanobug::{animation::scroll::ScrollInput, vim::Mode};
use nanobug_plugin_sdk::panel::{ChangeKind, GutterSide, LineMark, TextPresentation};
use std::sync::Arc;

/// 窗口持有的共享行映射与装饰；滚动组协调仍属于工作区。
pub(super) struct NativePresentation {
    pub(super) gutter: GutterSide,
    /// Unaligned prose uses the ordinary editor's width-dependent visual rows.
    pub(super) soft_wrap: bool,
    pub(super) rows: Arc<[Option<usize>]>,
    pub(super) marks: Vec<LineMark>,
}

impl EditorWindow {
    /// 更新同一原生文本窗的投影，不改写缓冲区内容、撤销记录或 Vim 模式。
    pub(in crate::grid) fn set_native_presentation(&mut self, presentation: TextPresentation) {
        let active = presentation.soft_wrap
            || !presentation.rows.is_empty()
            || !presentation.marks.is_empty()
            || presentation.scroll_group.is_some()
            || matches!(presentation.gutter, GutterSide::Right);
        self.native_presentation = active.then(|| NativePresentation {
            gutter: presentation.gutter,
            soft_wrap: presentation.soft_wrap
                && presentation.rows.is_empty()
                && presentation.scroll_group.is_none(),
            rows: presentation.rows.into(),
            marks: presentation.marks,
        });
    }

    /// 右侧行号槽让左右对比的行号朝向中间。
    pub(super) fn right_gutter(&self) -> bool {
        self.native_presentation
            .as_ref()
            .is_some_and(|view| matches!(view.gutter, GutterSide::Right))
    }

    /// 14% 不透明度保留主题背景；修改的浅黄色区别于新增和删除。
    pub(super) fn native_line_tint(&self, line: usize) -> Option<u32> {
        self.native_presentation
            .as_ref()?
            .marks
            .iter()
            .find(|mark| mark.start <= line && line < mark.end)
            .map(|mark| match mark.kind {
                ChangeKind::Added => 0x32a85224,
                ChangeKind::Deleted => 0xe35d6a24,
                ChangeKind::Modified => 0xf4d35e24,
            })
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
        let before = (
            buffer.scroll.y().first_cell(),
            buffer.scroll.x().first_cell(),
        );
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
        let extent = (first..end)
            .filter_map(|row| map.row(row))
            .map(|row| {
                buffer.display_columns(
                    row.line,
                    &buffer.displayed_line(row.line, composition).0,
                    spacing,
                ) + 1
            })
            .max();
        let extent = if matches!(column_input, ScrollInput::Reveal) {
            Some(
                extent
                    .unwrap_or(0)
                    .max(buffer.display_columns(line, &displayed, spacing) + 1),
            )
        } else {
            extent
        };
        let column_delta =
            buffer
                .scroll
                .x_mut()
                .track_columns(column_input, caret, text.w, extent, now);
        let after = (
            buffer.scroll.y().first_cell(),
            buffer.scroll.x().first_cell(),
        );
        (before != after, row_delta, column_delta)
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

    /// Aligned Git text follows wheel motion without leaving its native Vim caret offscreen.
    #[test]
    fn native_diff_wheel_keeps_focused_caret_visible() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let area = Rect { x: 0, y: 0, w: 60, h: 22 };
        let mut editor = EditorWindow::read_only(Document::new(&(0..200).map(|i| format!("line {i}\n")).collect::<String>()));
        editor.set_native_presentation(TextPresentation {
            rows: (0..200).map(Some).collect(), scroll_group: Some("diff".into()), ..Default::default()
        });
        for tick in 0..180 {
            let rows = if tick < 20 { ScrollInput::Wheel(3) } else { ScrollInput::Advance };
            editor.track_view(area, true, &spacing, [rows, ScrollInput::Advance], tick as f64 / 120.);
        }
        let caret = editor.body_caret(area, &spacing);
        assert!(caret.4, "focused Git diff caret must remain visible after a wheel burst: {caret:?}");
        assert_eq!(caret.1, (editor.text_area(area).y + 3) as f32);
    }

    /// Prose wrapping keeps the document unchanged while pointer navigation follows visual rows.
    #[test]
    fn native_prose_wraps_with_viewport_and_keeps_source_coordinates() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let metrics = Metrics { origin: point(px(0.), px(0.)), cw: 9., lh: 20., font_size: 16. };
        let area = Rect { x: 0, y: 0, w: 24, h: 8 };
        let original = "The complete commit message includes a long explanation and Unicode 中文内容 without changing source lines.";
        let mut editor = EditorWindow::read_only(Document::new(original));
        editor.set_native_presentation(TextPresentation { soft_wrap: true, ..Default::default() });
        let text = editor.text_area(area);
        let rows = editor.visual_rows(text.w, &spacing);
        let count = rows.len();
        assert!(count > 2);
        let continuation = rows.row(1).unwrap().segment.unwrap().bytes.start;
        assert!(continuation > 0);
        assert!(editor.visual_rows(text.w * 2, &spacing).len() < count);
        let pointer = metrics.at(text.x as f32, text.y as f32 + 1.5);
        assert_eq!(editor.offset(pointer, area, metrics, &spacing), continuation);
        editor.edit(|vim, register| vim.key("$", register));
        editor.track_view(area, true, &spacing, [ScrollInput::Reveal, ScrollInput::Reveal], 0.);
        assert_eq!(editor.buffer().scroll.x().target(), 0);
        assert_eq!(editor.vim().doc.text, original);
        editor.set_native_presentation(TextPresentation::default());
        assert!(!editor.wraps_source());
        assert_eq!(editor.visual_rows(text.w, &spacing).len(), 1);
    }

    /// Even a directly supplied incompatible hint cannot wrap projected diff rows.
    #[test]
    fn aligned_native_rows_keep_geometry_when_wrap_is_requested() {
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let mut editor = EditorWindow::read_only(Document::new("a very long line in a tiny diff pane"));
        editor.set_native_presentation(TextPresentation {
            soft_wrap: true, rows: vec![Some(0), None], ..Default::default()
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
        assert_eq!(content.cell_paint_at(0, 0).background, 0x32a85224);
        assert_eq!(content.cell_paint_at(1, 0).background, 0);
        assert_eq!(content.cell_paint_at(3, 0).background, 0xe35d6a24);
        assert_eq!(content.cell_paint_at(4, 0).background, 0xf4d35e24);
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
