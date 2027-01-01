//! Retained-grid regressions for measured text, clipping and row-cache reuse.

use super::*;

#[test]
fn blank_grid_shares_storage_and_preserves_graphemes_on_overwrite() {
    use super::super::write_grapheme;

    let mut frame = Frame::new(8, 2);
    let blank = frame.rows[0].cells[0].text.as_ptr();
    assert!(
        frame
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .all(|cell| cell.text.as_ptr() == blank)
    );
    let cells = &mut frame.rows[0].cells;
    write_grapheme(&mut cells[..2], "中", |cell| cell.paint);
    write_grapheme(&mut cells[2..3], "e\u{301}", |cell| cell.paint);
    write_grapheme(&mut cells[3..5], "👨‍👩‍👧‍👦", |cell| {
        cell.paint
    });
    write_grapheme(&mut cells[5..], "\t", |cell| cell.paint);
    assert!(cells[1].text.is_empty() && cells[4].text.is_empty());
    assert_eq!(frame.row_text(0), "中e\u{301}👨‍👩‍👧‍👦   ");
    let previous = frame.clone();
    write_grapheme(&mut frame.rows[0].cells, "\t", |cell| cell.paint);
    assert_eq!(frame.row_text(0), "        ");
    assert_eq!(frame.row_text(1), "        ");
    assert_eq!(previous.row_text(0), "中e\u{301}👨‍👩‍👧‍👦   ");
}

#[test]
fn document_bindings_survive_a_b_a_empty_and_comparison_transitions() {
    let metrics = Metrics {
        cw: 10.,
        lh: 20.,
        font_size: 16.,
        origin: point(px(0.), px(0.)),
    };
    let mut panel = Panel::new(metrics);
    for binding in [
        Some((1, false)),
        Some((2, false)),
        Some((1, false)),
        None,
        Some((1, true)),
        Some((1, false)),
    ] {
        let mut frame = Frame::new(20, 2);
        if let Some((opening, comparison)) = binding {
            frame.bind_document(super::super::DocumentBinding {
                opening,
                revision: 0,
                syntax: 0,
                comparison: comparison.then_some(1),
            });
        }
        panel.data.borrow_mut().set_frame(frame);
        panel.publication.publish(&panel.data.borrow());
        panel.publication.begin_frame().unwrap().finish();
        assert_eq!(
            panel
                .publication
                .displayed()
                .unwrap()
                .frame
                .document
                .map(|b| b.opening),
            binding.map(|(id, _)| id)
        );
    }
}
use crate::ui::{
    text::TextSpacing,
    theme::{ACCENT, CURRENT, GOLD, GRID_FONT_SIZE, SELECTION, TEXT},
};
use std::sync::Arc;

/// Rapid dialog replacement must not move an already painted title's click target early.
#[test]
fn published_grid_pins_content_and_title_until_the_replacement_is_painted() {
    let metrics = Metrics {
        cw: 10.,
        lh: 20.,
        font_size: 16.,
        origin: point(px(0.), px(0.)),
    };
    let mut panel = Panel::new(metrics);
    let mut first = Frame::new(30, 2);
    first.title_columns = 1..5;
    first.text(0, 1, "第一项", TEXT, 20);
    panel.data.borrow_mut().set_frame(first);
    let old = panel.publication.publish(&panel.data.borrow());
    let first_paint = panel.publication.begin_frame().unwrap();
    first_paint.finish();
    let same = panel.publication.publish(&panel.data.borrow());
    assert!(Arc::ptr_eq(&old, &same));
    assert!(panel.publication.begin_frame().is_none());
    let mut next = Frame::new(30, 2);
    next.title_columns = 12..18;
    next.text(0, 1, "第二项", TEXT, 20);
    panel.data.borrow_mut().set_frame(next);
    let new = panel.publication.publish(&panel.data.borrow());
    let area = Rect {
        x: 0,
        y: 0,
        w: 30,
        h: 2,
    };
    assert!(panel.title_at(area, point(px(25.), px(10.)), metrics));
    assert!(!panel.title_at(area, point(px(145.), px(10.)), metrics));
    assert!(old.frame.row_text(1).starts_with("第一项"));
    assert!(new.frame.row_text(1).starts_with("第二项"));
    let next_paint = panel.publication.begin_frame().unwrap();
    next_paint.finish();
    first_paint.finish();
    assert!(!panel.title_at(area, point(px(25.), px(10.)), metrics));
    assert!(panel.title_at(area, point(px(145.), px(10.)), metrics));
}

/// Every visible file icon, including its left edge, belongs to the tab painted underneath it.
#[test]
fn editor_title_icon_clicks_follow_painted_bounds() {
    use crate::grid::windows::{
        WindowFrame,
        editor::{EditorWindow, HeaderTarget},
    };
    use nanobug::{document::Document, vim::InputMappings};
    let document = |name: &str| {
        let mut doc = Document::new("");
        doc.path = Some(name.into());
        doc
    };
    let mut editor = EditorWindow::new(document("需求总结.md"));
    editor.retain_document(document("keys.rs"));
    let area = Rect {
        x: 5,
        y: 2,
        w: 80,
        h: 12,
    };
    let ids: Vec<_> = editor.visible_buffers().map(|buffer| buffer.id).collect();
    for zoom in [1., 1.25, 1.75] {
        let metrics = Metrics {
            cw: 9. * zoom,
            lh: 22. * zoom,
            font_size: 16. * zoom,
            origin: point(px(5.), px(7.)),
        };
        let spacing = TextSpacing::new(
            Arc::new(gpui::NoopTextSystem::new()),
            FontId(0),
            metrics.font_size,
            metrics.cw,
        );
        let chrome = editor
            .frames(
                WindowFrame {
                    area,
                    selected: true,
                    modal_open: false,
                    controls_hovered: false,
                    spacing: &spacing,
                },
                100,
                &InputMappings::default(),
            )
            .chrome;
        let header = editor.header(area, &spacing, 100);
        assert_eq!(chrome.icons.len(), ids.len());
        for scale in [1., 1.5, 2.] {
            for (icon, &id) in chrome.icons.iter().zip(&ids) {
                let bounds = icon.bounds(area.pixels(metrics).origin, metrics, scale);
                for x in [
                    bounds.left() + px(1. / scale),
                    bounds.center().x,
                    bounds.right() - px(1. / scale),
                ] {
                    let position = point(x, bounds.center().y);
                    assert_eq!(
                        header.target_at_position(position, metrics),
                        Some(HeaderTarget::Buffer(id)),
                        "icon at {position:?}, zoom={zoom}, scale={scale}"
                    );
                }
            }
        }
    }
}

/// Identical frames reuse a backdrop snapshot, while text and decoration changes invalidate it.
#[test]
fn backdrop_revision_tracks_retained_content_without_cache_preparation() {
    let panel = Panel::new(Metrics {
        cw: 8.,
        lh: 20.,
        font_size: 16.,
        origin: Point::default(),
    });
    assert_eq!(panel.backdrop_revision(), 0);
    let mut frame = Frame::new(8, 2);
    frame.text(0, 0, "before", TEXT, 8);
    panel.data.borrow_mut().set_frame(frame.clone());
    let initial = panel.backdrop_revision();
    assert!(initial > 0);
    assert!(!panel.data.borrow_mut().set_frame(frame.clone()));
    assert_eq!(panel.backdrop_revision(), initial);

    let glyphs = Arc::new(gpui::NoopTextSystem::new());
    let text_system = WindowTextSystem::new(Arc::new(gpui::TextSystem::new(glyphs)));
    panel.data.borrow_mut().prepare_row(0, &text_system);
    assert_eq!(panel.backdrop_revision(), initial);

    frame.text(0, 0, "after", TEXT, 8);
    panel.data.borrow_mut().set_frame(frame.clone());
    let text_revision = panel.backdrop_revision();
    assert!(text_revision > initial);
    frame.tree_guide(1, 1, false, Some(2));
    panel.data.borrow_mut().set_frame(frame.clone());
    let decoration_revision = panel.backdrop_revision();
    assert!(decoration_revision > text_revision);
    assert!(!panel.data.borrow_mut().set_frame(frame));
    assert_eq!(panel.backdrop_revision(), decoration_revision);
}

/// Backdrop geometry and resolved style invalidate snapshots even when retained text is unchanged.
#[test]
fn backdrop_revision_tracks_appearance_and_clip_translation() {
    let metrics = Metrics {
        cw: 8.,
        lh: 20.,
        font_size: 16.,
        origin: Point::default(),
    };
    let panel = Panel::new(metrics);
    let mut data = panel.data.borrow_mut();
    let style = Style::default();
    assert!(!data.set_appearance(metrics, style));
    assert!(!data.set_layout_translation(Point::default()));
    assert_eq!(data.backdrop_revision, 0);

    let mut changed_style = style;
    changed_style.light = !changed_style.light;
    assert!(data.set_style(changed_style));
    let palette_revision = data.backdrop_revision;
    assert!(palette_revision > 0);
    assert!(!data.set_style(changed_style));
    assert_eq!(data.backdrop_revision, palette_revision);

    let changed_metrics = Metrics { cw: 9., ..metrics };
    assert!(data.set_appearance(changed_metrics, changed_style));
    let geometry_revision = data.backdrop_revision;
    assert!(geometry_revision > palette_revision);
    assert!(!data.set_appearance(changed_metrics, changed_style));
    assert_eq!(data.backdrop_revision, geometry_revision);

    let offset = point(px(1.5), px(-3.));
    assert!(data.set_layout_translation(offset));
    let clip_revision = data.backdrop_revision;
    assert!(clip_revision > geometry_revision);
    assert!(!data.set_layout_translation(offset));
    assert_eq!(data.backdrop_revision, clip_revision);
    assert!(data.set_layout_translation(Point::default()));
    assert!(data.backdrop_revision > clip_revision);
}

/// Resizing moves only the full chrome's right and bottom edges, keeping nested strokes fixed.
#[test]
fn pane_outline_follows_pixel_size_without_stretching_inner_geometry() {
    use super::super::outline::OutlineStyle;
    use gpui::size;

    let metrics = Metrics {
        cw: 8.,
        lh: 20.,
        font_size: 16.,
        origin: point(px(13.25), px(7.5)),
    };
    let panel = Panel::new(metrics);
    let mut data = panel.data.borrow_mut();
    let mut frame = Frame::new(20, 8);
    frame.outline(
        Rect {
            x: 0,
            y: 0,
            w: 20,
            h: 8,
        },
        TEXT,
        OutlineStyle::Solid,
        [],
    );
    frame.offset_pane_borders(px(-2.5), px(3.));
    frame.outline(
        Rect {
            x: 2,
            y: 2,
            w: 6,
            h: 4,
        },
        TEXT,
        OutlineStyle::Dashed,
        [],
    );
    data.set_frame(frame);
    let original = data.frame_area().pixels(metrics);
    let path_bounds = |index: usize, bounds: Bounds<Pixels>| {
        let outline = &data.frame.outlines[index];
        outline
            .path(
                bounds.origin,
                metrics,
                None,
                data.outline_pixel_size(outline, bounds),
            )
            .expect("visible outline")
            .bounds
    };
    let outer = path_bounds(0, original);
    let inner = path_bounds(1, original);
    for delta in [size(px(33.5), px(-22.75)), size(px(-19.25), px(31.5))] {
        let resized = Bounds::new(
            original.origin,
            size(
                original.size.width + delta.width,
                original.size.height + delta.height,
            ),
        );
        let changed = path_bounds(0, resized);
        assert_eq!(changed.origin, outer.origin);
        assert!((changed.right() - outer.right() - delta.width).abs() < px(0.01));
        assert!((changed.bottom() - outer.bottom() - delta.height).abs() < px(0.01));
        assert_eq!(path_bounds(1, resized), inner);
    }
}

/// Chrome backgrounds keep the same four insets while their viewport grows or shrinks.
#[test]
fn pane_background_hole_preserves_insets_and_handles_tiny_sizes() {
    use super::super::outline::OutlineStyle;
    use gpui::size;

    let metrics = Metrics {
        cw: 8.,
        lh: 20.,
        font_size: 16.,
        origin: point(px(11.5), px(9.25)),
    };
    let panel = Panel::new(metrics);
    let mut data = panel.data.borrow_mut();
    let mut frame = Frame::new(20, 8);
    frame.outline(
        Rect {
            x: 0,
            y: 0,
            w: 20,
            h: 8,
        },
        TEXT,
        OutlineStyle::Solid,
        [],
    );
    data.set_frame(frame);
    let interior = Rect {
        x: 1,
        y: 1,
        w: 18,
        h: 6,
    };
    for pixels in [size(px(193.5), px(137.25)), size(px(140.75), px(191.5))] {
        let bounds = Bounds::new(metrics.origin, pixels);
        let hole = data.background_interior(interior, bounds);
        assert_eq!(hole.origin - bounds.origin, point(px(8.), px(20.)));
        assert_eq!(
            bounds.bottom_right() - hole.bottom_right(),
            point(px(8.), px(20.))
        );
    }
    let tiny = Bounds::new(metrics.origin, size(px(10.), px(30.)));
    let hole = data.background_interior(interior, tiny);
    assert_eq!(hole.size, size(px(0.), px(0.)));
    assert_eq!(exposed_regions(tiny, hole)[0], tiny);
}

/// Keyboard SVG ink is sized in logical pixels and centered at common Windows scale factors.
#[test]
fn keyboard_icons_use_visible_path_heights() {
    use crate::ui::icons::KeyIcon;
    use gpui::{ObjectFit, SvgRenderer};

    let metrics = Metrics {
        cw: 9.,
        lh: 21.,
        font_size: GRID_FONT_SIZE,
        origin: point(px(0.), px(0.)),
    };
    let mut frame = Frame::new(16, 1);
    let icon = crate::ui::icons::Icon::new(b"", 1.8);
    frame.icon(0, 0, icon);
    let default = frame.icons[0].bounds(metrics.origin, metrics, 1.);
    assert_eq!(default.size.width, px(GRID_FONT_SIZE));
    assert_eq!(default.size.height, px(GRID_FONT_SIZE));

    let svg = SvgRenderer::new(Arc::new(()));
    for (key, target_height) in [
        (KeyIcon::ESC, 9.),
        (KeyIcon::BACKSPACE, 12.),
        (KeyIcon::ENTER, 12.),
    ] {
        frame.key_icon(2, 0, key.clone(), 0.);
        let bounds = frame
            .icons
            .last()
            .unwrap()
            .bounds(metrics.origin, metrics, 1.);
        for scale in [1., 1.25, 1.5] {
            let edge =
                (f32::from(bounds.size.width.max(bounds.size.height)) * scale).round() as i32;
            let raster = key.image.rasterize(&svg, edge).unwrap();
            let size = raster.size(0);
            let mut ink_rows = raster
                .as_bytes(0)
                .unwrap()
                .chunks_exact(size.width.0 as usize * 4)
                .enumerate()
                .filter_map(|(index, row)| {
                    let alpha = row.iter().skip(3).step_by(4).copied().max()?;
                    (alpha > 0).then_some((index as f32, f32::from(alpha) / 255.))
                });
            // Account for the partially covered rows at the antialiased edges.
            let (first, first_coverage) = ink_rows.next().unwrap();
            let (last, last_coverage) = ink_rows.next_back().unwrap();
            let top = first + 1. - first_coverage;
            let bottom = last + last_coverage;
            let fitted = ObjectFit::Contain.get_bounds(bounds, size);
            let pixel = f32::from(fitted.size.height) / size.height.0 as f32;
            let height = (bottom - top) * pixel;
            let center = f32::from(fitted.origin.y) + (top + bottom) * pixel / 2.;
            assert!(
                (height - target_height).abs() * scale <= 1.,
                "expected {target_height}px at scale {scale}, got {height}px (raster rows {top}..{bottom})",
            );
            assert!(
                (center - metrics.lh / 2.).abs() * scale <= 1.,
                "ink center {center}px at scale {scale}",
            );
        }
    }
}

/// A right-aligned fold arrow and a vertical rule reach the same pixel-snapped grid edge.
#[test]
fn fold_arrow_and_vertical_rule_align_to_the_grid_edge() {
    use crate::ui::{
        icons::Icon,
        theme::{MUTED, ThemeComponent},
    };
    use gpui::SvgRenderer;

    let svg = SvgRenderer::new(Arc::new(()));
    let mut frame = Frame::new(6, 3);
    for (row, asset) in [
        include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/assets/icons/fold-chevron.svg"
        ))
        .as_slice(),
        include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/assets/icons/fold-chevron-warning.svg"
        ))
        .as_slice(),
    ]
    .into_iter()
    .enumerate()
    {
        frame.right_aligned_icon(4, row, Icon::new(asset, 8.8 / 13.4), 56);
    }
    frame.vertical_rule(5, 2, MUTED);
    let guide = frame.guides[0];
    let style = Style::default().for_component(ThemeComponent::Gutter);
    assert_eq!(guide.color(style), (style.foreground(MUTED) << 8) | 0x80);

    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let metrics = Metrics {
            cw: (9.6f32 * scale).round() / scale,
            lh: 21.,
            font_size: GRID_FONT_SIZE,
            origin: point(px(14.), px(-7.4)),
        };
        let rule = guide.bounds(metrics.origin, metrics, scale);
        assert!((f32::from(rule.size.width) * scale - 1.).abs() < 0.001);
        for arrow in &frame.icons {
            let bounds = arrow.bounds(metrics.origin, metrics, scale);
            assert!((f32::from(bounds.right() - rule.right()) * scale).abs() < 0.001);
            let edge = (f32::from(bounds.size.height) * scale).round() as i32;
            let raster = arrow.icon.rasterize(&svg, edge).unwrap();
            let width = raster.size(0).width.0 as usize;
            assert!(
                raster
                    .as_bytes(0)
                    .unwrap()
                    .chunks_exact(width * 4)
                    .any(|row| row[width * 4 - 1] > 0),
                "the arrow tip should reach the last raster column at scale {scale}"
            );
        }
    }
}

/// Fractional caption widths must not turn into padding before a shortcut or a bracket.
#[test]
fn shortcut_spans_follow_the_measured_caption_until_the_whole_label_is_fitted() {
    use crate::ui::components::grid_shortcut::GridShortcut;
    let spacing = TextSpacing::new(Arc::new(gpui::NoopTextSystem::new()), FontId(0), 16., 6.4);
    let mut frame = Frame::new(40, 6);
    let start = 3;
    for (row, shortcut) in [
        GridShortcut::numbered("已安装", 1),
        GridShortcut::numbered("市场", 2),
        GridShortcut::numbered("README", 3),
        GridShortcut::localized("设置项(&S)").button(),
        GridShortcut::localized("从 &ZIP 安装").button(),
    ]
    .into_iter()
    .enumerate()
    {
        let end = start + shortcut.columns(&spacing);
        assert_eq!(
            shortcut.draw(&mut frame, row, start..end, TEXT, &spacing),
            end
        );
        let labels = &frame.labels[row];
        assert!(
            labels
                .iter()
                .any(|label| { matches!(label.style, LabelStyle::Superscript | LabelStyle::Key) })
        );
        for pair in labels.windows(2) {
            assert_eq!(pair[1].x, pair[0].x + pair[0].width(), "row {row}");
        }
    }
    assert_ne!(frame.labels[0][0].width() % UNITS_PER_COLUMN, 0);

    // Two columns of caption space only fit one 1.5-column grapheme.
    let clipped = GridShortcut::numbered("激活规则", 5);
    assert_eq!(clipped.draw(&mut frame, 5, 0..3, TEXT, &spacing), 3);
    let [caption, key] = frame.labels[5].as_slice() else {
        panic!("expected clipped caption and shortcut");
    };
    assert_eq!(caption.width(), 3 * UNITS_PER_COLUMN / 2);
    assert_eq!(key.x, caption.width());
    assert!(key.style == LabelStyle::Superscript);
}

/// A cropped row uses the measured advances for original-size glyphs and selection.
#[test]
fn measured_chinese_keeps_glyph_and_selection_positions_when_panned() {
    let glyphs = Arc::new(gpui::NoopTextSystem::new());
    let text_system = WindowTextSystem::new(Arc::new(gpui::TextSystem::new(glyphs.clone())));
    let spacing = crate::ui::text::TextSpacing::new(glyphs.clone(), FontId(0), GRID_FONT_SIZE, 6.4);
    let panel = Panel::new(Metrics {
        cw: 6.4,
        lh: 21.,
        font_size: GRID_FONT_SIZE,
        origin: point(px(0.), px(0.)),
    });
    let mut frame = Frame::new(8, 1);
    frame.viewport_line(0, spacing.cells("A中文汉，B"), 2..10, 0, |byte| {
        (TEXT, if byte == "A中".len() { SELECTION } else { 0 }, false)
    });
    assert_eq!(
        frame.rows[0].column_at(UNITS_PER_COLUMN as isize / 2),
        Some(2)
    );

    let mut data = panel.data.borrow_mut();
    data.set_frame(frame);
    let row = data.prepare_row(0, &text_system).unwrap();
    let positions: Vec<_> = row
        .runs
        .iter()
        .flat_map(|run| {
            assert_eq!(run.line.font_size, px(GRID_FONT_SIZE));
            run.line
                .runs
                .iter()
                .flat_map(|shaped| &shaped.glyphs)
                .filter(|glyph| !run.line.text[glyph.index..].starts_with(' '))
                .map(move |glyph| run.x + run.position(glyph, run.cluster(glyph.index)).x)
        })
        .collect();
    let expected = [-6.4, 3.2, 12.8, 22.4, 32.];
    assert_eq!(positions.len(), expected.len());
    for (x, expected) in positions.into_iter().zip(expected) {
        assert!((f32::from(x) - expected).abs() < 0.001);
    }
    let [(x, width, tint)] = row.backgrounds.as_slice() else {
        panic!("expected the middle Han character to be selected");
    };
    assert_eq!(*tint, Style::default().tint(SELECTION));
    assert!((f32::from(*x) - 3.2).abs() < 0.001);
    assert!((f32::from(*width) - 9.6).abs() < 0.001);
    let first = data
        .glyph_width(0, 0, &text_system, glyphs.as_ref())
        .unwrap();
    let second = data
        .glyph_width(0, 2, &text_system, glyphs.as_ref())
        .unwrap();
    assert!((first - second).abs() < 0.01);
}

/// Fractional panning reveals a wide cell only once its whole advance fits.
#[test]
fn grapheme_viewport_requires_whole_advance_on_both_horizontal_edges() {
    let clip = px(12.)..px(48.);
    for (x, fits) in [(11.75, false), (12., true), (32., true), (32.25, false)] {
        assert_eq!(graphemes_fit(Some(&clip), px(x), 16.), fits);
    }
}

/// Partially scrolled text keeps the dimmed and full-opacity runs in separate positions.
#[test]
fn viewport_dims_only_the_marked_glyph_run() {
    let glyphs = Arc::new(gpui::NoopTextSystem::new());
    let text_system = WindowTextSystem::new(Arc::new(gpui::TextSystem::new(glyphs.clone())));
    let metrics = Metrics {
        cw: 9.,
        lh: 21.,
        font_size: GRID_FONT_SIZE,
        origin: point(px(0.), px(0.)),
    };
    let spacing = TextSpacing::new(glyphs, FontId(0), metrics.font_size, metrics.cw);
    let panel = Panel::new(metrics);
    let mut frame = Frame::new(5, 1);
    // Give both parts the same foreground so the run boundary must come from opacity.
    frame.viewport_line(0, spacing.cells("x{ ... }"), 3..8, 0, |byte| {
        (0xffffff, CURRENT, (3..6).contains(&byte))
    });
    let mut data = panel.data.borrow_mut();
    data.set_frame(frame);
    let [dots, brace] = data.prepare_row(0, &text_system).unwrap().runs.as_slice() else {
        panic!("expected separate runs for the dots and closing brace");
    };
    assert_eq!(dots.line.text.as_ref(), "...");
    assert_eq!(dots.color, 0xffffff);
    assert_eq!(dots.opacity, 0.5);
    assert_eq!(brace.line.text.as_ref(), " }");
    assert_eq!(brace.opacity, 1.);
    assert_eq!(dots.x, px(0.));
    assert_eq!(brace.x, px(27.));
}

/// Styled labels retain run offsets and paint decorations inside the visible span.
#[test]
fn highlighted_labels_keep_byte_styles_and_clipped_decorations() {
    use nanobug::vim::{HighlightAttributes, HighlightStyle};

    let glyphs = Arc::new(gpui::NoopTextSystem::new());
    let text_system = WindowTextSystem::new(Arc::new(gpui::TextSystem::new(glyphs.clone())));
    let metrics = Metrics {
        cw: 9.,
        lh: 21.,
        font_size: GRID_FONT_SIZE,
        origin: point(px(0.), px(0.)),
    };
    let spacing = TextSpacing::new(glyphs, FontId(0), metrics.font_size, metrics.cw);
    let panel = Panel::new(metrics);
    let mut frame = Frame::new(12, 1);
    let highlighted = HighlightStyle {
        foreground: Some(0x102030),
        background: Some(0x203040),
        special: Some(0x304050),
        attributes: HighlightAttributes {
            underline: true,
            strikethrough: true,
            ..Default::default()
        },
        ..Default::default()
    };
    frame.highlighted_label(0, 2..12, "X Y", TEXT, &spacing, |byte| {
        (byte > 0).then_some(highlighted)
    });
    let mut data = panel.data.borrow_mut();
    data.set_frame(frame);
    let row = data.prepare_row(0, &text_system).unwrap();
    assert_eq!(row.label_backgrounds, [(px(27.), px(18.), 0x203040ff)]);
    assert_eq!(row.label_runs.len(), 2);
    let run = &row.label_runs[1];
    let mut marks = Vec::new();
    run.paint_decorations(
        point(run.x, px(0.)),
        metrics.lh,
        Some(&(px(36.)..px(45.))),
        |bounds, color| {
            marks.push((bounds.left(), bounds.size.width, color));
        },
    );
    assert_eq!(
        marks,
        [(px(36.), px(9.), 0x102030ff), (px(36.), px(9.), 0x304050ff)]
    );
}

/// Wavy decorations resolve palette roles and clip to complete measured cells.
#[test]
fn diagnostic_waves_draw_in_the_scoped_palette_within_the_clip() {
    use crate::ui::theme::{ERROR_UNDERLINE, WARNING_UNDERLINE};
    let glyphs = Arc::new(gpui::NoopTextSystem::new());
    let text_system = WindowTextSystem::new(Arc::new(gpui::TextSystem::new(glyphs.clone())));
    let metrics = Metrics {
        cw: 9.,
        lh: 21.,
        font_size: GRID_FONT_SIZE,
        origin: point(px(0.), px(0.)),
    };
    let spacing = TextSpacing::new(glyphs, FontId(0), metrics.font_size, metrics.cw);
    let panel = Panel::new(metrics);
    let mut frame = Frame::new(6, 1);
    frame.styled_viewport_line(
        0,
        spacing.cells("ab cd"),
        0..6,
        0,
        Default::default(),
        |bytes| {
            let color = if bytes.start < 2 {
                WARNING_UNDERLINE
            } else {
                ERROR_UNDERLINE
            };
            CellPaint::new(TEXT, 0, false).with_undercurl(color)
        },
    );
    let mut data = panel.data.borrow_mut();
    data.set_frame(frame);
    let style = data.style;
    let row = data.prepare_row(0, &text_system).unwrap();
    let clip = px(4.)..px(37.);
    let mut marks = Vec::new();
    for run in &row.runs {
        run.paint_decorations(
            point(run.x, px(0.)),
            metrics.lh,
            Some(&clip),
            |bounds, color| {
                marks.push((bounds, color >> 8));
            },
        );
    }
    assert_eq!(marks.first().unwrap().0.left(), px(9.));
    assert_eq!(marks.last().unwrap().0.right(), px(36.));
    assert!(
        marks
            .iter()
            .any(|(bounds, _)| bounds.top() != marks[0].0.top())
    );
    for (bounds, color) in marks {
        let role = if bounds.left() < px(18.) {
            WARNING_UNDERLINE
        } else {
            ERROR_UNDERLINE
        };
        assert_eq!(color, style.foreground(role));
    }
}

/// Selection recolors names without changing the glyph coordinates used to paint them.
#[test]
fn tree_names_keep_glyph_positions_when_selected() {
    let glyphs = Arc::new(gpui::NoopTextSystem::new());
    let text_system = WindowTextSystem::new(Arc::new(gpui::TextSystem::new(glyphs.clone())));
    let metrics = Metrics {
        cw: 10.,
        lh: 21.,
        font_size: 16.,
        origin: point(px(0.), px(0.)),
    };
    let spacing = TextSpacing::new(glyphs, FontId(0), metrics.font_size, metrics.cw);
    let name = "目录example.txt";
    let positions = |color, marked| {
        let mut frame = Frame::new(24, 1);
        if marked {
            frame.text(0, 0, "●", GOLD, 1);
        }
        frame.label(0, 5..23, name, color, &spacing);
        let mut data = PanelData {
            frame: Arc::new(frame),
            metrics,
            style: Style::default(),
            cache: vec![None],
            waves: Vec::new(),
            layout_translation: Point::default(),
            backdrop_revision: 0,
        };
        data.prepare_row(0, &text_system)
            .unwrap()
            .label_runs
            .iter()
            .flat_map(|run| {
                assert_eq!(run.color, Style::default().foreground(color));
                run.line
                    .runs
                    .iter()
                    .flat_map(|shaped| &shaped.glyphs)
                    .map(move |glyph| run.x + run.position(glyph, run.cluster(glyph.index)).x)
            })
            .collect::<Vec<_>>()
    };
    for marked in [false, true] {
        assert_eq!(positions(TEXT, marked), positions(ACCENT, marked));
    }
}

/// Chinese labels fit by measured width while border and right-aligned fields stay anchored.
#[test]
fn shell_labels_use_measured_widths_with_fixed_anchors() {
    let glyphs = Arc::new(gpui::NoopTextSystem::new());
    let text_system = WindowTextSystem::new(Arc::new(gpui::TextSystem::new(glyphs.clone())));
    let metrics = Metrics {
        cw: 6.4,
        lh: 21.,
        font_size: GRID_FONT_SIZE,
        origin: point(px(0.), px(0.)),
    };
    let spacing = TextSpacing::new(glyphs, FontId(0), metrics.font_size, metrics.cw);
    let mut frame = Frame::new(25, 3);
    frame.border("中文.txt", true, true, &spacing);
    assert_eq!(frame.outlines.len(), 1);
    assert_eq!(frame.outlines[0].title, 4..11);
    assert_eq!(
        frame.outlines[0].title_shift,
        -(UNITS_PER_COLUMN as isize / 2)
    );
    assert_eq!(frame.labels[0][0].x, 7 * UNITS_PER_COLUMN / 2);
    assert_eq!(
        frame.outlines[0].top.as_slice(),
        std::slice::from_ref(&(17..23))
    );
    let gap = super::super::outline::title_gap(
        frame.outlines[0].title.clone(),
        Metrics {
            origin: point(px(-0.5 * metrics.cw), px(0.)),
            ..metrics
        },
    )
    .expect("visible title gap");
    assert!((gap.start - px(2.5 * metrics.cw)).abs() < px(0.001));
    assert!((gap.end - px(11.5 * metrics.cw)).abs() < px(0.001));
    assert_eq!(frame.rows[0].cells[18].text, "?");
    assert_eq!(frame.label(1, 1..4, "中文X", TEXT, &spacing), 4);
    assert_eq!(frame.right_label(1, 24, "余 UTF-8", GOLD, &spacing), 16);
    assert_eq!(
        frame.labels[1][1].x + frame.labels[1][1].width(),
        24 * UNITS_PER_COLUMN
    );
    let mut data = PanelData {
        frame: Arc::new(frame),
        metrics,
        style: Style::default(),
        cache: vec![None, None, None],
        waves: Vec::new(),
        layout_translation: Point::default(),
        backdrop_revision: 0,
    };
    let runs = &data.prepare_row(1, &text_system).unwrap().label_runs;
    assert_eq!(runs[0].line.text.as_str(), "中文");
    let glyphs = &runs[0].line.runs[0].glyphs;
    let second = runs[0].x + runs[0].position(&glyphs[1], 1).x;
    assert!((f32::from(second) - 16.).abs() < 0.001);
    assert!((f32::from(runs[1].x) - 16.5 * metrics.cw).abs() < 0.001);
}

/// One-pixel tree strokes meet at row and elbow joins even during fractional scrolling.
#[test]
fn tree_guides_snap_to_single_device_pixels() {
    let origin = point(px(14.2), px(27.35));
    let metrics = Metrics {
        cw: 10.,
        lh: 21.,
        font_size: 16.,
        origin,
    };
    let mut frame = Frame::new(8, 2);
    frame.tree_guide(1, 0, true, None);
    frame.tree_guide(1, 1, false, Some(2));

    for scale in [1., 1.25, 1.5, 2.] {
        let trunk = frame.guides[0].bounds(origin, metrics, scale);
        let end = frame.guides[1].bounds(origin, metrics, scale);
        let arm = frame.guides[2].bounds(origin, metrics, scale);
        let device = |value: Pixels| f32::from(value) * scale;
        assert!((device(trunk.size.width) - 1.).abs() < 0.001);
        assert!((device(arm.size.height) - 1.).abs() < 0.001);
        assert!(device(trunk.bottom() - end.top()).abs() < 0.001);
        assert!(device(end.bottom() - arm.top()).abs() < 0.001);
        assert_eq!(trunk.left(), arm.left());
    }
}

/// Scrolling one row should only prepare the newly exposed row and any changed content.
#[test]
fn scrolled_panel_keeps_prepared_rows_that_stay_visible() {
    let height = 40;
    let make_frame = |first| {
        let mut frame = Frame::viewport(24, height, first);
        for row in 0..height {
            frame.text(0, row, &format!("Line {}", first + row), TEXT, 24);
        }
        frame
    };
    let glyphs = Arc::new(gpui::NoopTextSystem::new());
    let text_system = WindowTextSystem::new(Arc::new(gpui::TextSystem::new(glyphs)));
    let panel = Panel::new(Metrics {
        cw: 8.,
        lh: 20.,
        font_size: 16.,
        origin: point(px(0.), px(0.)),
    });
    let mut data = panel.data.borrow_mut();
    data.set_frame(make_frame(0));
    for row in 0..height {
        data.prepare_row(row, &text_system).unwrap();
    }

    let mut rebound = data.frame.as_ref().clone();
    rebound.bind_document(super::super::DocumentBinding {
        opening: 7,
        revision: 2,
        syntax: 1,
        comparison: None,
    });
    let retained = data.cache[0].as_ref().unwrap().clone();
    assert!(data.set_frame(rebound));
    assert_eq!(data.cache.iter().flatten().count(), height);
    assert!(
        Arc::ptr_eq(&retained, data.cache[0].as_ref().unwrap()),
        "new source binding must retain unchanged glyphs"
    );

    let mut next = make_frame(1);
    next.tint(3, 0, 24, CURRENT);
    data.set_frame(next);
    assert_eq!(data.cache.iter().flatten().count(), height - 2);
    assert!(data.cache[3].is_none());
    assert!(data.cache[height - 1].is_none());
    assert!(
        data.cache[0].as_ref().unwrap().runs[0]
            .line
            .text
            .starts_with("Line 1 ")
    );

    for row in 0..height {
        data.prepare_row(row, &text_system).unwrap();
    }
    data.set_frame(make_frame(0));
    assert_eq!(data.cache.iter().flatten().count(), height - 2);
    assert!(data.cache[0].is_none());
    assert!(data.cache[4].is_none());
}

/// Wide cells use the cached glyph's ink extent, including later glyphs in the same run.
#[test]
fn wide_cursor_uses_ink_without_counting_grid_padding() {
    let glyphs = Arc::new(gpui::NoopTextSystem::new());
    let text_system = WindowTextSystem::new(Arc::new(gpui::TextSystem::new(glyphs.clone())));
    let metrics = Metrics {
        cw: 8.,
        lh: 20.,
        font_size: 16.,
        origin: point(px(0.), px(0.)),
    };
    let mut frame = Frame::new(7, 1);
    frame.text(0, 0, "a定位\u{3000}", TEXT, 7);
    let mut data = PanelData {
        frame: Arc::new(frame),
        metrics,
        style: Style::default(),
        cache: vec![None],
        waves: Vec::new(),
        layout_translation: Point::default(),
        backdrop_revision: 0,
    };
    for column in [1, 3] {
        let ink = data
            .glyph_width(0, column, &text_system, glyphs.as_ref())
            .unwrap();
        assert!(
            (ink - 7.136).abs() < 0.01,
            "unexpected width {ink} at column {column}"
        );
    }
    assert_eq!(data.glyph_width(0, 0, &text_system, glyphs.as_ref()), None);
    assert_eq!(data.glyph_width(0, 5, &text_system, glyphs.as_ref()), None);
}
