//! Paint retained workspace layers behind dialogs and rounded outlines around detail popovers.

use super::{
    BORDER_LABEL_INSET, GridLayer, Metrics, OutlineStyle, Rect,
    outline::{cell_center_bounds, outline_path},
};
use crate::ui::{
    backdrop::BackdropRaster,
    components::grid_dialog::DialogBackdrop,
    theme::{MUTED, style},
};
use gpui::{
    AnyElement, App, Bounds, IntoElement, Pixels, PlatformTextSystem, Styled, Window, canvas, rgb,
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

/// Blur visible `layers` outside `outline`, using `glyphs` in `window` and the palette in `cx`.
/// `extra` pairs the non-grid content revision with its stamper; unchanged sources reuse `backdrop`.
pub(in crate::grid) fn dialog_backdrop<'a>(
    backdrop: &mut DialogBackdrop,
    layers: impl IntoIterator<Item = &'a GridLayer>,
    outline: Bounds<Pixels>,
    glyphs: &dyn PlatformTextSystem,
    extra: (u64, impl FnOnce(&mut BackdropRaster<'_>, &mut Window)),
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let layers = layers.into_iter().collect::<Vec<_>>();
    let mut source = DefaultHasher::new();
    extra.0.hash(&mut source);
    window.scale_factor().to_bits().hash(&mut source);
    for layer in &layers {
        layer.panel.entity_id().hash(&mut source);
        layer.panel.read(cx).backdrop_revision().hash(&mut source);
        for bounds in [layer.bounds, layer.clip.unwrap_or(layer.bounds)] {
            for value in [
                bounds.left(),
                bounds.top(),
                bounds.size.width,
                bounds.size.height,
            ] {
                f32::from(value).to_bits().hash(&mut source);
            }
        }
    }
    backdrop.element(
        outline,
        source.finish(),
        glyphs,
        window,
        cx,
        |raster, window| {
            for layer in layers {
                let clip = layer.clip.unwrap_or(layer.bounds);
                if !clip.is_empty() {
                    layer
                        .panel
                        .read(cx)
                        .stamp_backdrop(layer.bounds, clip, raster, window, cx);
                }
            }
            extra.1(raster, window);
        },
    )
}

/// Place a dashed outline along `area`'s edge cells using `metrics`.
/// `title` is the visible span in local columns, with a cell of padding added on each side.
pub(in crate::grid) fn dashed_outline_element(
    area: Rect,
    metrics: Metrics,
    title: Range<usize>,
) -> AnyElement {
    let bounds = cell_center_bounds(area.pixels(metrics), metrics);
    let title_gap = (!title.is_empty()).then(|| {
        let column = |local| metrics.at((area.x + local) as f32 - 0.5, 0.).x;
        column(BORDER_LABEL_INSET)..column(title.end + 2)
    });
    canvas(
        |_, _, _| (),
        move |_, _, window, cx| paint_dashed_outline(bounds, title_gap, window, cx),
    )
    .absolute()
    .left_0()
    .top_0()
    .size_full()
    .into_any_element()
}

/// Paint equal-length dashes around rounded `bounds` using the palette from `cx`.
/// `title_gap` optionally interrupts the top edge of the path drawn in `window`.
pub(in crate::grid) fn paint_dashed_outline(
    bounds: Bounds<Pixels>,
    title_gap: Option<Range<Pixels>>,
    window: &mut Window,
    cx: &App,
) {
    let gaps = title_gap.as_slice();
    if let Some(path) = outline_path(bounds, OutlineStyle::Dashed, 0., gaps, &[]) {
        window.paint_path(path.to_gpui(Default::default()), rgb(style(cx).foreground(MUTED)));
    }
}
