//! Replay retained plugin drawing into the shared transparent dialog backdrop.

use super::*;
use crate::ui::backdrop::BackdropRaster;
use gpui::{LineLayout, RenderGlyphParams, WrapBoundary};

/// Identify the immutable scene and its prepared assets without hashing every drawing command.
pub(in crate::grid) fn backdrop_revision(surface: &Surface) -> (u64, u64, usize) {
    (
        surface.generation,
        surface.revision,
        surface
            .drawing
            .as_ref()
            .map_or(0, |drawing| Arc::as_ptr(drawing) as usize),
    )
}

/// Replay this surface's existing ink at `bounds`, retaining its native text shaping and assets.
pub(in crate::grid) fn stamp_backdrop(
    surface: &Surface,
    bounds: Bounds<Pixels>,
    raster: &mut BackdropRaster<'_>,
    window: &Window,
    cx: &App,
) {
    let (Some(scene), Some(resources)) = (&surface.frame.canvas, &surface.drawing) else {
        return;
    };
    let mut painter = Painter {
        resources,
        path: 0,
        origin: bounds.origin,
        canvas_origin: bounds.origin,
        underlines: None,
    };
    painter.stamp(&scene.draw, bounds, 1., raster, window, cx);
}

impl Painter<'_> {
    /// Walk the same command order and prepared-path cursor as the native painter.
    fn stamp(
        &mut self,
        draw: &[Draw],
        clip: Bounds<Pixels>,
        opacity: f32,
        raster: &mut BackdropRaster<'_>,
        window: &Window,
        cx: &App,
    ) {
        for command in draw {
            match command {
                Draw::Quad {
                    bounds,
                    fill,
                    corners,
                    borders,
                    border,
                    dashed,
                } => {
                    let bounds = self.rect(*bounds);
                    raster.sampled_fill(bounds, clip, |at| {
                        if !rounded_contains(at, bounds, *corners) {
                            return 0;
                        }
                        let [top, right, bottom, left] = *borders;
                        let x = at.x - f32::from(bounds.left());
                        let y = at.y - f32::from(bounds.top());
                        let edge = x < left
                            || y < top
                            || x >= f32::from(bounds.size.width) - right
                            || y >= f32::from(bounds.size.height) - bottom;
                        if edge && (!dashed || (x + y).rem_euclid(8.) < 4.) {
                            alpha(*border, opacity)
                        } else {
                            alpha(fill_color(fill, bounds, at), opacity)
                        }
                    });
                }
                Draw::Path { .. } | Draw::PackageText { .. } => {
                    let mut path = self.resources.paths[self.path].clone();
                    self.path += 1;
                    path.bounds.origin += self.origin;
                    for vertex in &mut path.vertices {
                        vertex.xy_position += self.origin;
                    }
                    match command {
                        Draw::Path { fill, .. } => raster.path_sampled(&path, clip, |at| {
                            alpha(fill_color(fill, path.bounds, at), opacity)
                        }),
                        Draw::PackageText { color, .. } => {
                            raster.path(&path, clip, alpha(*color, opacity))
                        }
                        _ => unreachable!(),
                    }
                }
                Draw::Shadows {
                    bounds,
                    corners,
                    values,
                    inset,
                } => {
                    let bounds = self.rect(*bounds);
                    for shadow in values {
                        let spread = if *inset {
                            -shadow.spread
                        } else {
                            shadow.spread
                        };
                        let shadow_bounds = Bounds::new(
                            bounds.origin + p(shadow.offset) - point(px(spread), px(spread)),
                            bounds.size + size(px(spread * 2.), px(spread * 2.)),
                        );
                        let margin = px(shadow.blur * 3.);
                        let paint = if *inset {
                            bounds
                        } else {
                            Bounds::from_corners(
                                shadow_bounds.origin - point(margin, margin),
                                shadow_bounds.bottom_right() + point(margin, margin),
                            )
                        };
                        raster.sampled_fill(paint, clip, |at| {
                            if *inset && !rounded_contains(at, bounds, *corners) {
                                return 0;
                            }
                            let distance = rounded_distance(at, shadow_bounds, *corners);
                            let coverage = if shadow.blur > 0. {
                                1. / (1. + (distance * 2.4 / shadow.blur).exp())
                            } else if distance <= 0. {
                                1.
                            } else {
                                0.
                            };
                            alpha(
                                shadow.color,
                                opacity * if *inset { 1. - coverage } else { coverage },
                            )
                        });
                    }
                }
                Draw::Text {
                    origin,
                    text,
                    size,
                    line_height,
                    wrap,
                    runs,
                    layout,
                } => {
                    let runs = self.text_runs(text, runs, cx);
                    let layout = layout.unwrap_or_default();
                    if let Ok(lines) = window.text_system().shape_text(
                        text.clone().into(),
                        px(*size),
                        &runs,
                        wrap.map(px),
                        Some(usize::from(layout.max_lines.unwrap_or(64))),
                    ) {
                        let mut at = self.at(*origin);
                        let mut offset = 0;
                        for line in lines {
                            stamp_line(
                                &line.unwrapped_layout,
                                &runs,
                                offset,
                                line.wrap_boundaries(),
                                at,
                                px(*line_height),
                                layout.align,
                                layout.width.or(*wrap),
                                clip,
                                opacity,
                                raster,
                            );
                            at.y += px(*line_height) * (line.wrap_boundaries().len() + 1) as f32;
                            offset += line.text.len();
                            if text.as_bytes().get(offset) == Some(&b'\n') {
                                offset += 1;
                            }
                        }
                    }
                }
                Draw::ShapedLine {
                    origin,
                    text,
                    size,
                    line_height,
                    runs,
                    layout,
                    ..
                } => {
                    let runs = self.text_runs(text, runs, cx);
                    let line = window.text_system().shape_line(
                        text.clone().into(),
                        px(*size),
                        &runs,
                        None,
                    );
                    let layout = layout.unwrap_or_default();
                    stamp_line(
                        &line,
                        &runs,
                        0,
                        &[],
                        self.at(*origin),
                        px(*line_height),
                        layout.align,
                        layout.width,
                        clip,
                        opacity,
                        raster,
                    );
                }
                Draw::Glyphs {
                    baseline,
                    text,
                    font,
                    font_options,
                    size,
                    color,
                } => {
                    let runs = [TextRun {
                        len: text.len(),
                        font: native_font(font.as_deref(), font_options.as_ref(), style(cx).font),
                        color: self.ink(*color),
                        ..TextRun::default()
                    }];
                    let line = window.text_system().shape_line(
                        text.clone().into(),
                        px(*size),
                        &runs,
                        None,
                    );
                    let at = self.at(*baseline) - point(px(0.), line.ascent);
                    stamp_line(
                        &line,
                        &runs,
                        0,
                        &[],
                        at,
                        line.ascent + line.descent,
                        TextAlignment::Left,
                        None,
                        clip,
                        opacity,
                        raster,
                    );
                }
                Draw::Underline {
                    origin,
                    width,
                    style,
                    exclusions,
                } => {
                    stamp_decoration(
                        self.at(*origin),
                        *width,
                        style.thickness,
                        style.wavy,
                        exclusions,
                        alpha(style.color.unwrap_or((style_color(cx) << 8) | 255), opacity),
                        clip,
                        raster,
                    );
                }
                Draw::Strike {
                    origin,
                    width,
                    style,
                } => {
                    stamp_decoration(
                        self.at(*origin),
                        *width,
                        style.thickness,
                        false,
                        &[],
                        alpha(style.color.unwrap_or((style_color(cx) << 8) | 255), opacity),
                        clip,
                        raster,
                    );
                }
                Draw::Image {
                    bounds,
                    image_bounds,
                    asset,
                    frame,
                    corners,
                    grayscale,
                } => {
                    let Some(Asset::Image(image)) = self.resources.assets.get(asset) else {
                        continue;
                    };
                    let Some(bytes) = image.as_bytes(*frame) else {
                        continue;
                    };
                    let dimensions = image.size(*frame);
                    let source = self.rect(image_bounds.unwrap_or(*bounds));
                    let bounds = self.rect(*bounds);
                    raster.sampled_fill(bounds.intersect(&source), clip, |at| {
                        if !rounded_contains(at, bounds, *corners) {
                            return 0;
                        }
                        let x = (((at.x - f32::from(source.left())) / f32::from(source.size.width))
                            * dimensions.width.0 as f32)
                            .floor() as i32;
                        let y = (((at.y - f32::from(source.top())) / f32::from(source.size.height))
                            * dimensions.height.0 as f32)
                            .floor() as i32;
                        if x < 0 || y < 0 || x >= dimensions.width.0 || y >= dimensions.height.0 {
                            return 0;
                        }
                        let index = (y as usize * dimensions.width.0 as usize + x as usize) * 4;
                        let [b, g, r, a] = bytes[index..index + 4].try_into().unwrap();
                        let [r, g, b] = if *grayscale {
                            let gray = (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32)
                                .round() as u8;
                            [gray; 3]
                        } else {
                            [r, g, b]
                        };
                        alpha(u32::from_be_bytes([r, g, b, a]), opacity)
                    });
                }
                Draw::Svg {
                    bounds,
                    asset,
                    color,
                    scale,
                    rotation,
                    offset,
                    transform,
                } => {
                    let Some(Asset::Svg { bytes, .. }) = self.resources.assets.get(asset) else {
                        continue;
                    };
                    stamp_svg(
                        bytes,
                        self.rect(*bounds),
                        *color,
                        *scale,
                        *rotation,
                        *offset,
                        *transform,
                        clip,
                        opacity,
                        raster,
                    );
                }
                Draw::Group {
                    clip: inner,
                    offset,
                    absolute_offset,
                    opacity: group_opacity,
                    draw,
                    ..
                } => {
                    let origin = self.origin;
                    self.origin = absolute_offset.map_or_else(
                        || origin + p(offset.unwrap_or([0., 0.])),
                        |offset| self.canvas_origin + p(offset),
                    );
                    let clip = inner.map_or(clip, |inner| clip.intersect(&self.rect(inner)));
                    self.stamp(
                        draw,
                        clip,
                        opacity * group_opacity.unwrap_or(1.),
                        raster,
                        window,
                        cx,
                    );
                    self.origin = origin;
                }
                // Apple native planes have no CPU pixels on the Windows/Linux host.
                Draw::AppleSurface { .. } => {}
            }
        }
    }
}

/// Replay a host-owned semantic field using the same glyph positions as its native painter.
pub(in crate::grid::windows::plugin_surface) fn stamp_native_line(
    line: &gpui::ShapedLine,
    origin: Point<Pixels>,
    height: Pixels,
    color: Hsla,
    clip: Bounds<Pixels>,
    raster: &mut BackdropRaster<'_>,
) {
    let runs = [TextRun {
        len: line.len(),
        color,
        ..TextRun::default()
    }];
    stamp_line(
        line,
        &runs,
        0,
        &[],
        origin,
        height,
        TextAlignment::Left,
        None,
        clip,
        1.,
        raster,
    );
}

/// Match native glyph positions, line wrapping, colors and text-run decorations.
#[allow(clippy::too_many_arguments)]
fn stamp_line(
    line: &LineLayout,
    runs: &[TextRun],
    byte_offset: usize,
    wraps: &[WrapBoundary],
    origin: Point<Pixels>,
    height: Pixels,
    align: TextAlignment,
    width: Option<f32>,
    clip: Bounds<Pixels>,
    opacity: f32,
    raster: &mut BackdropRaster<'_>,
) {
    let glyphs = line
        .runs
        .iter()
        .enumerate()
        .flat_map(|(run_ix, run)| {
            run.glyphs
                .iter()
                .enumerate()
                .map(move |(glyph_ix, glyph)| (run_ix, glyph_ix, run.font_id, glyph))
        })
        .collect::<Vec<_>>();
    let mut starts = vec![0];
    starts.extend(wraps.iter().filter_map(|wrap| {
        glyphs
            .iter()
            .position(|(run, glyph, _, _)| *run == wrap.run_ix && *glyph == wrap.glyph_ix)
    }));
    starts.push(glyphs.len());
    for (row, indices) in starts.windows(2).enumerate() {
        let range = indices[0]..indices[1];
        if range.is_empty() {
            continue;
        }
        let left = glyphs[range.start].3.position.x;
        let right = glyphs
            .get(range.end)
            .map_or(line.width, |(_, _, _, glyph)| glyph.position.x);
        let extra = width.map_or(px(0.), |width| (px(width) - (right - left)).max(px(0.)));
        let align = match align {
            TextAlignment::Left => px(0.),
            TextAlignment::Center => extra / 2.,
            TextAlignment::Right => extra,
        };
        let top = origin + point(align, height * row as f32);
        let baseline = top + point(px(0.), (height + line.ascent - line.descent) / 2.);
        for index in range {
            let (_, _, font_id, glyph) = glyphs[index];
            let mut end = 0;
            let Some(run) = runs.iter().find(|run| {
                end += run.len;
                byte_offset + glyph.index < end
            }) else {
                continue;
            };
            let position = glyph.position - point(left, px(0.));
            let next = glyphs
                .get(index + 1)
                .map_or(line.width, |(_, _, _, glyph)| glyph.position.x)
                .min(right);
            let advance = (next - glyph.position.x).max(px(0.));
            let at = top + point(position.x, px(0.));
            if let Some(background) = run.background_color {
                raster.fill(
                    Bounds::new(at, size(advance, height)).intersect(&clip),
                    alpha(pack(background), opacity),
                );
            }
            raster.glyph(
                baseline + position,
                RenderGlyphParams {
                    font_id,
                    glyph_id: glyph.id,
                    font_size: line.font_size,
                    subpixel_variant: point(0, 0),
                    scale_factor: 1.,
                    is_emoji: glyph.is_emoji,
                    subpixel_rendering: false,
                    dilation: 0,
                },
                alpha(pack(run.color), opacity),
                clip,
            );
            if let Some(underline) = run.underline {
                stamp_decoration(
                    point(at.x, baseline.y + line.descent / 2.),
                    f32::from(advance),
                    f32::from(underline.thickness),
                    underline.wavy,
                    &[],
                    alpha(pack(underline.color.unwrap_or(run.color)), opacity),
                    clip,
                    raster,
                );
            }
            if let Some(strike) = run.strikethrough {
                stamp_decoration(
                    point(at.x, baseline.y - line.ascent / 3.),
                    f32::from(advance),
                    f32::from(strike.thickness),
                    false,
                    &[],
                    alpha(pack(strike.color.unwrap_or(run.color)), opacity),
                    clip,
                    raster,
                );
            }
        }
    }
}

/// Paint a straight or wavy rule, preserving explicitly excluded spans.
#[allow(clippy::too_many_arguments)]
fn stamp_decoration(
    origin: Point<Pixels>,
    width: f32,
    thickness: f32,
    wavy: bool,
    exclusions: &[[f32; 2]],
    color: u32,
    clip: Bounds<Pixels>,
    raster: &mut BackdropRaster<'_>,
) {
    let amplitude = if wavy { thickness.max(1.) } else { 0. };
    let bounds = Bounds::new(
        origin - point(px(0.), px(amplitude)),
        size(px(width), px(thickness + amplitude * 2.)),
    );
    raster.sampled_fill(bounds, clip, |at| {
        let x = at.x - f32::from(origin.x);
        if exclusions
            .iter()
            .any(|[left, right]| x >= *left && x < *right)
        {
            return 0;
        }
        let y = f32::from(origin.y)
            + if wavy {
                (x / thickness.max(1.) * 1.5).sin() * amplitude
            } else {
                0.
            };
        if at.y >= y && at.y < y + thickness {
            color
        } else {
            0
        }
    });
}

/// Keep the guest's SVG alpha geometry and affine transform with its native monochrome tint.
#[allow(clippy::too_many_arguments)]
fn stamp_svg(
    bytes: &[u8],
    bounds: Bounds<Pixels>,
    color: u32,
    scale: Option<[f32; 2]>,
    rotation: Option<f32>,
    offset: Option<[f32; 2]>,
    transform: Option<[f32; 6]>,
    clip: Bounds<Pixels>,
    opacity: f32,
    raster: &mut BackdropRaster<'_>,
) {
    use resvg::{tiny_skia, usvg};
    let Ok(tree) = usvg::Tree::from_data(bytes, &usvg::Options::default()) else {
        return;
    };
    let width = f32::from(bounds.size.width).ceil().clamp(1., 2048.) as u32;
    let height = f32::from(bounds.size.height).ceil().clamp(1., 2048.) as u32;
    let Some(mut pixels) = tiny_skia::Pixmap::new(width, height) else {
        return;
    };
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(
            width as f32 / tree.size().width(),
            height as f32 / tree.size().height(),
        ),
        &mut pixels.as_mut(),
    );
    let [a, b, c, d, tx, ty] = transform.unwrap_or_else(|| {
        let [x, y] = scale.unwrap_or([1., 1.]);
        let (sin, cos) = rotation.unwrap_or(0.).sin_cos();
        let [tx, ty] = offset.unwrap_or([0., 0.]);
        [cos * x, sin * x, -sin * y, cos * y, tx, ty]
    });
    let determinant = a * d - b * c;
    if determinant.abs() < f32::EPSILON {
        return;
    }
    let center = bounds.center().map(f32::from);
    raster.sampled_fill(clip, clip, |at| {
        let x = at.x - center.x - tx;
        let y = at.y - center.y - ty;
        let local_x = (d * x - c * y) / determinant + f32::from(bounds.size.width) / 2.;
        let local_y = (-b * x + a * y) / determinant + f32::from(bounds.size.height) / 2.;
        let x = local_x;
        let y = local_y;
        let x = (x / f32::from(bounds.size.width) * width as f32).floor() as i32;
        let y = (y / f32::from(bounds.size.height) * height as f32).floor() as i32;
        if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
            return 0;
        }
        alpha(
            color,
            opacity * f32::from(pixels.pixels()[y as usize * width as usize + x as usize].alpha())
                / 255.,
        )
    });
}

fn style_color(cx: &App) -> u32 {
    style(cx).foreground(TEXT)
}
fn pack(color: Hsla) -> u32 {
    let color = gpui::Rgba::from(color);
    u32::from_be_bytes(
        [color.r, color.g, color.b, color.a]
            .map(|value| (value.clamp(0., 1.) * 255.).round() as u8),
    )
}
fn alpha(color: u32, opacity: f32) -> u32 {
    (color & 0xffffff00) | (((color & 255) as f32 * opacity.clamp(0., 1.)).round() as u32)
}

/// Sample the guest's retained fill; transparent pattern gaps stay transparent.
fn fill_color(fill: &Fill, bounds: Bounds<Pixels>, at: Point<f32>) -> u32 {
    let x = at.x - f32::from(bounds.left());
    let y = at.y - f32::from(bounds.top());
    match fill {
        Fill::Solid { color } => *color,
        Fill::Linear {
            angle, from, to, ..
        } => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let extent = sin.abs() * w + cos.abs() * h;
            let position = ((x - w / 2.) * sin - (y - h / 2.) * cos) / extent.max(1.) + 0.5;
            let weight = ((position - from.1) / (to.1 - from.1).max(f32::EPSILON)).clamp(0., 1.);
            let a = from.0.to_be_bytes();
            let b = to.0.to_be_bytes();
            u32::from_be_bytes(std::array::from_fn(|i| {
                (a[i] as f32 * (1. - weight) + b[i] as f32 * weight).round() as u8
            }))
        }
        Fill::Slash {
            color,
            width,
            interval,
        } => {
            if (x + y).rem_euclid(*interval) < *width {
                *color
            } else {
                0
            }
        }
        Fill::Checkerboard { color, size } => {
            if ((x / size).floor() + (y / size).floor()).rem_euclid(2.) < 1. {
                *color
            } else {
                0
            }
        }
    }
}

fn rounded_contains(at: Point<f32>, bounds: Bounds<Pixels>, corners: [f32; 4]) -> bool {
    rounded_distance(at, bounds, corners) <= 0.
}

/// Signed distance to independently rounded corners, also used by retained soft shadows.
fn rounded_distance(at: Point<f32>, bounds: Bounds<Pixels>, corners: [f32; 4]) -> f32 {
    let half = bounds.size.map(|value| f32::from(value) / 2.);
    let center = bounds.center().map(f32::from);
    let index = match (at.x < center.x, at.y < center.y) {
        (true, true) => 0,
        (false, true) => 1,
        (false, false) => 2,
        (true, false) => 3,
    };
    let radius = corners[index].min(half.width).min(half.height).max(0.);
    let x = (at.x - center.x).abs() - half.width + radius;
    let y = (at.y - center.y).abs() - half.height + radius;
    x.max(0.).hypot(y.max(0.)) + x.max(y).min(0.) - radius
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn surface() -> Surface {
        Surface {
            publication: None,
            generation: 1,
            revision: 2,
            frame: Arc::new(nanobug_plugin_sdk::GridSurface::default()),
            drawing: Some(Arc::new(PreparedCanvas {
                paths: Vec::new(),
                assets: BTreeMap::new(),
                resource_bytes: 0,
                reports_underlines: false,
            })),
            draft: String::new(),
        }
    }

    /// A scene copy shares its cached pixels; replacement publications and assets do not.
    #[test]
    fn canvas_backdrop_revision_tracks_publication_and_prepared_assets() {
        let first = surface();
        let mut next = first.clone();
        assert_eq!(backdrop_revision(&first), backdrop_revision(&next));
        next.revision += 1;
        assert_ne!(backdrop_revision(&first), backdrop_revision(&next));
        next = first.clone();
        next.generation += 1;
        assert_ne!(backdrop_revision(&first), backdrop_revision(&next));
        next = first.clone();
        next.drawing = surface().drawing;
        assert_ne!(backdrop_revision(&first), backdrop_revision(&next));
    }

    /// Native glyphs and images survive nested translated clips in the transparent blurred layer.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires the Windows DirectWrite and DirectX renderer"]
    fn native_canvas_backdrop_preserves_text_images_and_nested_clips() -> anyhow::Result<()> {
        use anyhow::{Context as _, ensure};
        use gpui::{AppContext, Platform, SvgRenderer};
        use std::{cell::RefCell, rc::Rc};
        let mut surface = surface();
        let frame: nanobug_plugin_sdk::GridSurface = serde_json::from_value(serde_json::json!({
            "canvas": { "draw": [
                { "op": "group", "offset": [20,20], "clip": [0,0,40,40], "draw": [
                    { "op": "group", "offset": [5,5], "clip": [0,0,20,20], "draw": [
                        { "op": "image", "asset": "sample.png", "bounds": [0,0,60,60] }
                    ] }
                ] },
                { "op": "glyphs", "baseline": [70,42], "text": "Text", "size": 24, "color": 4294967295u32 }
            ] }
        }))?;
        surface.frame = Arc::new(frame);
        Arc::get_mut(surface.drawing.as_mut().unwrap())
            .unwrap()
            .assets
            .insert(
                "sample.png".into(),
                Asset::Image(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
                    image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 255, 0, 255])),
                )]))),
            );
        let platform = Rc::new(gpui_windows::WindowsPlatform::new(false)?);
        let text = platform.text_system();
        let result = Rc::new(RefCell::new(None));
        let saved = result.clone();
        gpui::Application::new_inaccessible(platform).run(move |cx| {
            cx.spawn(async move |cx| {
                let check = async {
                    let handle = cx
                        .open_window(
                            gpui::WindowOptions {
                                show: false,
                                focus: false,
                                ..Default::default()
                            },
                            |_, cx| cx.new(|_| gpui::Empty),
                        )
                        .await?;
                    handle.update(cx, |_, window, cx| -> anyhow::Result<()> {
                        let viewport = Bounds::new(point(px(0.), px(0.)), size(px(160.), px(96.)));
                        let mut raster = BackdropRaster::new(
                            viewport.size,
                            text.as_ref(),
                            SvgRenderer::new(Arc::new(())),
                        );
                        stamp_backdrop(&surface, viewport, &mut raster, window, cx);
                        let image = raster.finish(
                            Bounds::new(point(px(1000.), px(1000.)), size(px(1.), px(1.))),
                            0.,
                        );
                        let bytes = image.as_bytes(0).context("missing raster frame")?;
                        let width = image.size(0).width.0 as usize;
                        let pixel = |x: usize, y: usize| {
                            &bytes[(y * width + x) * 4..(y * width + x + 1) * 4]
                        };
                        ensure!(
                            pixel(17, 17)[1] > 240 && pixel(17, 17)[3] > 200,
                            "nested image was lost"
                        );
                        ensure!(
                            pixel(4, 4)[3] == 0 && pixel(30, 17)[3] == 0,
                            "nested clip or translation was lost"
                        );
                        let text_alpha: u32 = (9..27)
                            .flat_map(|y| (35..78).map(move |x| (x, y)))
                            .map(|(x, y)| u32::from(pixel(x, y)[3]))
                            .sum();
                        ensure!(text_alpha > 1500, "native text was lost from the backdrop");
                        Ok(())
                    })??;
                    Ok(())
                }
                .await;
                *saved.borrow_mut() = Some(check);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        result
            .borrow_mut()
            .take()
            .context("native backdrop test did not run")?
    }
}
