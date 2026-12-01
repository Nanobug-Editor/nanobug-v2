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
    pub(super) rows: Arc<[Option<usize>]>,
    pub(super) marks: Vec<LineMark>,
}

impl EditorWindow {
    /// 更新同一原生文本窗的投影，不改写缓冲区内容、撤销记录或 Vim 模式。
    pub(in crate::grid) fn set_native_presentation(&mut self, presentation: TextPresentation) {
        let active = !presentation.rows.is_empty()
            || !presentation.marks.is_empty()
            || presentation.scroll_group.is_some()
            || matches!(presentation.gutter, GutterSide::Right);
        self.native_presentation = active.then(|| NativePresentation {
            gutter: presentation.gutter,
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
        let before = (buffer.scroll.first_cell(), buffer.columns.first_cell());
        let map = VisualRows::projected(&buffer.vim.doc, projection.clone());
        let line = buffer.cursor_row();
        let mapped = map.first_row(line);
        // 仅编辑/导航主动显露光标。自动推进和被同步窗不能用旧光标夹回对齐位置。
        let caret_row = (focused
            && matches!(row_input, ScrollInput::Reveal)
            && !matches!(buffer.vim.mode, Mode::Command | Mode::Search)
            && map.row(mapped).is_some())
        .then_some(mapped);
        let total = map.len();
        let (_, row_delta) = buffer
            .scroll
            .track_rows_with_margin(row_input, caret_row, text.h, total, now, margin);
        let displayed = buffer.displayed_line(line, composition).0;
        let caret =
            (focused && matches!(column_input, ScrollInput::Reveal) && text.w > 0).then(|| {
                let span = buffer.caret_span(line, &displayed, spacing);
                span.start / UNITS_PER_COLUMN..span.end.div_ceil(UNITS_PER_COLUMN)
            });
        let map = VisualRows::projected(&buffer.vim.doc, projection);
        let first = buffer.scroll.first_cell();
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
        let column_delta = buffer
            .columns
            .track_columns(column_input, caret, text.w, extent, now);
        let after = (buffer.scroll.first_cell(), buffer.columns.first_cell());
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
        assert_eq!(editor.buffer().scroll.target(), 7);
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
            editor.buffer().scroll.target(),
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
        assert!((editor.buffer().scroll.position() - 6.).abs() < 0.01);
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
