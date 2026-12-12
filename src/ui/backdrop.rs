//! Rasterize retained workspace layers for a popup's transparent Gaussian backdrop.
use crate::ui::{icons::Icon, path::Path};
use gpui::{
    Bounds, DevicePixels, ObjectFit, Pixels, PlatformTextSystem, Point, RenderGlyphParams,
    RenderImage, Size, SvgRenderer, point, size,
};
use image::{GrayImage, ImageBuffer, Luma, Pixel, Rgba, RgbaImage, imageops};
use std::{collections::HashMap, sync::Arc};

/// Blur radius in logical pixels.
const BLUR_SIGMA: f32 = 4.5;
/// Keep the cached texture small even on a large or high-DPI window.
const MAX_RASTER_EDGE: f32 = 1280.;
/// Subpixel sample positions on both axes for each downsampled path pixel.
const PATH_SAMPLES: [f32; 4] = [0.125, 0.375, 0.625, 0.875];

/// Coverage bitmap, optional native emoji colors, and offset from a text glyph's baseline.
struct Mask {
    /// Offset in raster pixels.
    origin: Point<DevicePixels>,
    /// Per-pixel alpha coverage.
    pixels: GrayImage,
    /// Straight-alpha RGBA native emoji pixels; monochrome glyphs use the requested text color.
    colors: Option<RgbaImage>,
}

/// Composes the existing grid's ink and fills into one transparent image.
pub(crate) struct BackdropRaster<'a> {
    /// Straight-alpha RGBA workspace layer.
    pixels: RgbaImage,
    /// Raster pixels per logical pixel.
    scale: f32,
    /// Native font rasterizer used by the normal editor.
    text: &'a dyn PlatformTextSystem,
    /// Rasterized glyphs reused across panes for this snapshot.
    glyphs: HashMap<RenderGlyphParams, Option<Mask>>,
    /// SVG renderer for the built-in file icons.
    svg: SvgRenderer,
    /// BGRA file icons at the snapshot's scale and shared grid font size.
    icons: HashMap<Icon, Option<Arc<RenderImage>>>,
}

impl<'a> BackdropRaster<'a> {
    /// Allocate a downsampled raster for `viewport` using the editor's `text` and `svg` renderers.
    pub(crate) fn new(
        viewport: Size<Pixels>,
        text: &'a dyn PlatformTextSystem,
        svg: SvgRenderer,
    ) -> Self {
        let width = f32::from(viewport.width);
        let height = f32::from(viewport.height);
        let scale = 0.5_f32.min(MAX_RASTER_EDGE / width.max(height).max(1.));
        Self {
            pixels: RgbaImage::new(
                (width * scale).ceil().max(1.) as u32,
                (height * scale).ceil().max(1.) as u32,
            ),
            scale,
            text,
            glyphs: HashMap::new(),
            svg,
            icons: HashMap::new(),
        }
    }

    /// Convert logical `bounds` to raster pixels clipped to the allocated image.
    fn pixel_clip(&self, bounds: Bounds<Pixels>) -> Bounds<DevicePixels> {
        let from = bounds
            .origin
            .map(|v| DevicePixels((f32::from(v) * self.scale).round() as i32));
        let to = bounds
            .bottom_right()
            .map(|v| DevicePixels((f32::from(v) * self.scale).round() as i32));
        Bounds::from_corners(from, to).intersect(&Bounds::new(
            point(DevicePixels(0), DevicePixels(0)),
            size(
                DevicePixels(self.pixels.width() as i32),
                DevicePixels(self.pixels.height() as i32),
            ),
        ))
    }

    /// Blend a retained `color` fill into the visible part of `bounds`.
    pub(crate) fn fill(&mut self, bounds: Bounds<Pixels>, color: u32) {
        let area = self.pixel_clip(bounds);
        let source = Rgba(color.to_be_bytes());
        for y in area.top().0..area.bottom().0 {
            for x in area.left().0..area.right().0 {
                self.pixels.get_pixel_mut(x as u32, y as u32).blend(&source);
            }
        }
    }

    /// Blend colors from logical pixel-center `sample` inside `bounds` and pane `clip`.
    pub(crate) fn sampled_fill(
        &mut self,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        sample: impl Fn(Point<f32>) -> u32,
    ) {
        let area = self.pixel_clip(bounds.intersect(&clip));
        for y in area.top().0..area.bottom().0 {
            for x in area.left().0..area.right().0 {
                let at = point((x as f32 + 0.5) / self.scale, (y as f32 + 0.5) / self.scale);
                self.pixels
                    .get_pixel_mut(x as u32, y as u32)
                    .blend(&Rgba(sample(at).to_be_bytes()));
            }
        }
    }

    /// Blend a rounded fill in logical `bounds` with `radius`, RGBA `color`, and pane `clip`.
    pub(crate) fn rounded_fill(
        &mut self,
        bounds: Bounds<Pixels>,
        radius: Pixels,
        clip: Bounds<Pixels>,
        color: u32,
    ) {
        let area = self.pixel_clip(bounds.intersect(&clip));
        let radius = f32::from(
            radius
                .min(bounds.size.width / 2.)
                .min(bounds.size.height / 2.),
        );
        let mut source = color.to_be_bytes();
        let alpha = f32::from(source[3]);
        for y in area.top().0..area.bottom().0 {
            for x in area.left().0..area.right().0 {
                let at = point((x as f32 + 0.5) / self.scale, (y as f32 + 0.5) / self.scale);
                source[3] =
                    (alpha * (1. - rounded_exterior(at, bounds, radius, self.scale))).round() as u8;
                self.pixels
                    .get_pixel_mut(x as u32, y as u32)
                    .blend(&Rgba(source));
            }
        }
    }

    /// Scale BGRA `image` pixels from `frame` into logical `bounds`, blending only inside `clip`.
    /// Sampling uses premultiplied alpha so transparent source colors cannot tint image edges.
    pub(crate) fn image(
        &mut self,
        image: &RenderImage,
        frame: usize,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
    ) {
        let Some(bytes) = image.as_bytes(frame) else {
            return;
        };
        let source = image.size(frame);
        if source.width.0 <= 0 || source.height.0 <= 0 || bounds.is_empty() {
            return;
        }
        let area = self.pixel_clip(bounds.intersect(&clip));
        let scale_x = source.width.0 as f32 / f32::from(bounds.size.width);
        let scale_y = source.height.0 as f32 / f32::from(bounds.size.height);
        for y in area.top().0..area.bottom().0 {
            let source_y =
                ((y as f32 + 0.5) / self.scale - f32::from(bounds.top())) * scale_y - 0.5;
            for x in area.left().0..area.right().0 {
                let source_x =
                    ((x as f32 + 0.5) / self.scale - f32::from(bounds.left())) * scale_x - 0.5;
                let color = image_sample(bytes, source, source_x, source_y);
                self.pixels.get_pixel_mut(x as u32, y as u32).blend(&color);
            }
        }
    }

    /// Blend the tessellated `path` into the raster in RGBA `color`, within the panel `clip`.
    pub(crate) fn path(&mut self, path: &Path, clip: Bounds<Pixels>, color: u32) {
        self.path_sampled(path, clip, |_| color);
    }

    /// Blend the tessellated `path` inside `clip`, sampling RGBA color at logical pixel centers.
    pub(crate) fn path_sampled(
        &mut self,
        path: &Path,
        clip: Bounds<Pixels>,
        sample: impl Fn(Point<f32>) -> u32,
    ) {
        let visible = self.pixel_clip(clip);
        let area = triangle_bounds(&[
            path.bounds
                .origin
                .map(|value| f32::from(value) * self.scale),
            path.bounds
                .bottom_right()
                .map(|value| f32::from(value) * self.scale),
        ])
        .intersect(&visible);
        if area.is_empty() {
            return;
        }
        let mut coverage = ImageBuffer::<Luma<u16>, Vec<u16>>::new(
            area.size.width.0 as u32,
            area.size.height.0 as u32,
        );
        // Combine samples across triangles before blending once so shared edges stay seamless.
        for triangle in path.vertices.as_chunks::<3>().0 {
            let triangle = triangle.each_ref().map(|vertex| {
                vertex
                    .xy_position
                    .map(|value| f32::from(value) * self.scale)
            });
            let [a, b, c] = triangle;
            let winding = edge(a, b, c);
            if winding == 0. {
                continue;
            }
            let winding = winding.signum();
            let bounds = triangle_bounds(&triangle).intersect(&area);
            for y in bounds.top().0..bounds.bottom().0 {
                for x in bounds.left().0..bounds.right().0 {
                    let pixel = coverage
                        .get_pixel_mut((x - area.left().0) as u32, (y - area.top().0) as u32);
                    pixel[0] |= triangle_samples(triangle, winding, x, y);
                }
            }
        }
        let samples = PATH_SAMPLES.len().pow(2) as u32;
        for (x, y, pixel) in coverage.enumerate_pixels() {
            if pixel[0] != 0 {
                let at = point(
                    (x as f32 + area.left().0 as f32 + 0.5) / self.scale,
                    (y as f32 + area.top().0 as f32 + 0.5) / self.scale,
                );
                let mut source = sample(at).to_be_bytes();
                let opacity = u32::from(source[3]);
                source[3] = ((opacity * pixel[0].count_ones() + samples / 2) / samples) as u8;
                self.pixels
                    .get_pixel_mut(x + area.left().0 as u32, y + area.top().0 as u32)
                    .blend(&Rgba(source));
            }
        }
    }

    /// Blend a triangular badge tip of RGBA `color` in `bounds`, pointing left when `points_left` is set.
    /// Only samples inside `clip` are written.
    pub(crate) fn chevron(
        &mut self,
        bounds: Bounds<Pixels>,
        clip: Bounds<Pixels>,
        points_left: bool,
        color: u32,
    ) {
        let area = self.pixel_clip(bounds.intersect(&clip));
        let source = Rgba(color.to_be_bytes());
        let base = if points_left {
            bounds.right()
        } else {
            bounds.left()
        };
        let base = f32::from(base) * self.scale;
        let center = f32::from(bounds.center().y) * self.scale;
        let half_height = f32::from(bounds.size.height) * self.scale * 0.5;
        let width = f32::from(bounds.size.width) * self.scale;
        for y in area.top().0..area.bottom().0 {
            let reach = width * (1. - (y as f32 + 0.5 - center).abs() / half_height);
            for x in area.left().0..area.right().0 {
                if (x as f32 + 0.5 - base).abs() <= reach {
                    self.pixels.get_pixel_mut(x as u32, y as u32).blend(&source);
                }
            }
        }
    }

    /// Stamp the glyph in `params` at baseline `at` in RGBA `color`, inside the pane's `clip`.
    pub(crate) fn glyph(
        &mut self,
        at: Point<Pixels>,
        mut params: RenderGlyphParams,
        color: u32,
        clip: Bounds<Pixels>,
    ) {
        params.scale_factor = self.scale;
        let visible = self.pixel_clip(clip);
        let mask = self.glyphs.entry(params.clone()).or_insert_with(|| {
            let bounds = self.text.glyph_raster_bounds(&params).ok()?;
            let (size, bytes) = self.text.rasterize_glyph(&params, bounds).ok()?;
            let (alpha, colors) = if params.is_emoji {
                let alpha = bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|pixel| pixel[3])
                    .collect();
                let mut colors =
                    RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes)?;
                for pixel in colors.pixels_mut() {
                    pixel.0.swap(0, 2); // Native color glyphs use straight-alpha BGRA, like images.
                }
                (alpha, Some(colors))
            } else {
                (bytes, None)
            };
            let pixels = GrayImage::from_raw(size.width.0 as u32, size.height.0 as u32, alpha)?;
            Some(Mask {
                origin: bounds.origin,
                pixels,
                colors,
            })
        });
        if let Some(mask) = mask {
            stamp(&mut self.pixels, self.scale, at, visible, mask, color);
        }
    }

    /// Blend the original colors of `icon` into its logical `bounds`, clipped to its pane.
    pub(crate) fn icon(&mut self, icon: Icon, bounds: Bounds<Pixels>, clip: Bounds<Pixels>) {
        let visible = self.pixel_clip(clip);
        let edge = (f32::from(bounds.size.width) * self.scale).round().max(1.) as i32;
        let image = self
            .icons
            .entry(icon.clone())
            .or_insert_with(|| icon.rasterize(&self.svg, edge));
        let Some(image) = image else { return };
        let pixels = image
            .as_bytes(0)
            .expect("file icon has one frame")
            .as_chunks::<4>()
            .0;
        let image_size = image.size(0);
        let origin = ObjectFit::Contain
            .get_bounds(bounds, image_size)
            .origin
            .map(|v| DevicePixels((f32::from(v) * self.scale).round() as i32));
        let area = Bounds::new(origin, image_size).intersect(&visible);
        let width = image_size.width.0 as usize;
        for y in area.top().0..area.bottom().0 {
            for x in area.left().0..area.right().0 {
                let offset = (y - origin.y.0) as usize * width + (x - origin.x.0) as usize;
                let [b, g, r, a] = pixels[offset];
                self.pixels
                    .get_pixel_mut(x as u32, y as u32)
                    .blend(&Rgba([r, g, b, a]));
            }
        }
    }

    /// Gaussian-blur the workspace ink without a tint or mask fill, leaving the rounded
    /// `popup` of logical-pixel `radius` transparent for the dialog's own content.
    pub(crate) fn finish(mut self, popup: Bounds<Pixels>, radius: f32) -> Arc<RenderImage> {
        for pixel in self.pixels.pixels_mut() {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
        let mut blurred = imageops::blur(&self.pixels, BLUR_SIGMA * self.scale);
        for (x, y, pixel) in blurred.enumerate_pixels_mut() {
            // Premultiplied color is zero at transparent pixels.
            let alpha = u16::from(pixel[3]).max(1);
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
            let at = point((x as f32 + 0.5) / self.scale, (y as f32 + 0.5) / self.scale);
            let outside = rounded_exterior(at, popup, radius, self.scale);
            pixel[3] = (f32::from(pixel[3]) * outside).round() as u8;
            pixel.0.swap(0, 2); // GPUI's color sprite atlas takes BGRA.
        }
        Arc::new(RenderImage::new(vec![image::Frame::new(blurred)]))
    }
}

/// Bilinearly sample BGRA `bytes` of `dimensions` at source pixel-center coordinates `(x, y)`.
fn image_sample(bytes: &[u8], dimensions: Size<DevicePixels>, x: f32, y: f32) -> Rgba<u8> {
    let width = dimensions.width.0 as usize;
    let height = dimensions.height.0 as usize;
    let x = x.clamp(0., (width - 1) as f32);
    let y = y.clamp(0., (height - 1) as f32);
    let left = x.floor() as usize;
    let top = y.floor() as usize;
    let right = (left + 1).min(width - 1);
    let bottom = (top + 1).min(height - 1);
    let dx = x - left as f32;
    let dy = y - top as f32;
    let mut premultiplied = [0.; 4];
    for (x, y, weight) in [
        (left, top, (1. - dx) * (1. - dy)),
        (right, top, dx * (1. - dy)),
        (left, bottom, (1. - dx) * dy),
        (right, bottom, dx * dy),
    ] {
        let pixel = &bytes[(y * width + x) * 4..][..4];
        let alpha = f32::from(pixel[3]) * weight;
        for channel in 0..3 {
            premultiplied[channel] += f32::from(pixel[2 - channel]) * alpha;
        }
        premultiplied[3] += alpha;
    }
    let alpha = premultiplied[3];
    if alpha <= 0. {
        return Rgba([0; 4]);
    }
    Rgba([
        (premultiplied[0] / alpha).round() as u8,
        (premultiplied[1] / alpha).round() as u8,
        (premultiplied[2] / alpha).round() as u8,
        alpha.round() as u8,
    ])
}

/// Round the bounds of nonempty `points` in raster space outward so thin strokes retain coverage.
fn triangle_bounds(points: &[Point<f32>]) -> Bounds<DevicePixels> {
    let mut top_left = points[0];
    let mut bottom_right = points[0];
    for p in &points[1..] {
        top_left = point(top_left.x.min(p.x), top_left.y.min(p.y));
        bottom_right = point(bottom_right.x.max(p.x), bottom_right.y.max(p.y));
    }
    Bounds::from_corners(
        top_left.map(|value| DevicePixels(value.floor() as i32)),
        bottom_right.map(|value| DevicePixels(value.ceil() as i32)),
    )
}

/// Return the sample mask in raster pixel `(x, y)` covered by `triangle` with the given `winding`.
fn triangle_samples([a, b, c]: [Point<f32>; 3], winding: f32, x: i32, y: i32) -> u16 {
    let mut samples = 0;
    for (row, dy) in PATH_SAMPLES.into_iter().enumerate() {
        for (col, dx) in PATH_SAMPLES.into_iter().enumerate() {
            let at = point(x as f32 + dx, y as f32 + dy);
            if [edge(a, b, at), edge(b, c, at), edge(c, a, at)]
                .into_iter()
                .all(|distance| winding * distance >= 0.)
            {
                samples |= 1 << (row * PATH_SAMPLES.len() + col);
            }
        }
    }
    samples
}

/// Return the signed area of the triangle whose directed side is `a` to `b` and third point is `at`.
fn edge(a: Point<f32>, b: Point<f32>, at: Point<f32>) -> f32 {
    (b.x - a.x) * (at.y - a.y) - (b.y - a.y) * (at.x - a.x)
}

/// Blend a glyph `mask` at logical `at` in RGBA `color`, using `scale` to map into `pixels` and `clip`.
fn stamp(
    pixels: &mut RgbaImage,
    scale: f32,
    at: Point<Pixels>,
    clip: Bounds<DevicePixels>,
    mask: &Mask,
    color: u32,
) {
    let origin = at.map(|v| DevicePixels((f32::from(v) * scale).round() as i32)) + mask.origin;
    let area = Bounds::new(
        origin,
        size(
            DevicePixels(mask.pixels.width() as i32),
            DevicePixels(mask.pixels.height() as i32),
        ),
    )
    .intersect(&clip);
    let mut rgba = color.to_be_bytes();
    let opacity = u16::from(rgba[3]);
    for y in area.top().0..area.bottom().0 {
        for x in area.left().0..area.right().0 {
            let coverage = mask
                .pixels
                .get_pixel((x - origin.x.0) as u32, (y - origin.y.0) as u32)[0];
            if let Some(colors) = &mask.colors {
                let color = colors.get_pixel((x - origin.x.0) as u32, (y - origin.y.0) as u32);
                rgba[..3].copy_from_slice(&color.0[..3]);
            }
            rgba[3] = ((u16::from(coverage) * opacity + 127) / 255) as u8;
            if rgba[3] > 0 {
                pixels.get_pixel_mut(x as u32, y as u32).blend(&Rgba(rgba));
            }
        }
    }
}

/// Coverage outside the rounded `popup` at logical point `at`, smoothed over one raster pixel.
fn rounded_exterior(at: Point<f32>, popup: Bounds<Pixels>, radius: f32, scale: f32) -> f32 {
    let center = popup.center();
    let x = (at.x - f32::from(center.x)).abs() - f32::from(popup.size.width) * 0.5 + radius;
    let y = (at.y - f32::from(center.y)).abs() - f32::from(popup.size.height) * 0.5 + radius;
    let distance = x.max(0.).hypot(y.max(0.)) + x.max(y).min(0.) - radius;
    (distance * scale + 0.5).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::path::PathBuilder;
    use gpui::px;

    /// Colored glyph pixels retain their native palette while honoring text opacity and clipping.
    #[test]
    fn backdrop_emoji_keeps_native_color() {
        let mut target = RgbaImage::new(4, 4);
        let mask = Mask {
            origin: point(DevicePixels(0), DevicePixels(0)),
            pixels: GrayImage::from_pixel(2, 1, Luma([128])),
            colors: Some(RgbaImage::from_pixel(2, 1, Rgba([12, 170, 240, 128]))),
        };
        stamp(
            &mut target,
            1.,
            point(px(1.), px(1.)),
            Bounds::new(
                point(DevicePixels(1), DevicePixels(1)),
                size(DevicePixels(1), DevicePixels(1)),
            ),
            &mask,
            0xff000080,
        );
        for (actual, expected) in target.get_pixel(1, 1).0.into_iter().zip([12, 170, 240, 64]) {
            assert!(actual.abs_diff(expected) <= 1);
        }
        assert_eq!(target.get_pixel(2, 1).0, [0; 4]);
    }

    /// Retained image snapshots select the visible frame, scale it, clip it, and blend BGRA alpha.
    #[test]
    fn backdrop_image_preserves_frame_colors_clip_and_alpha() {
        let text = gpui::NoopTextSystem::new();
        let mut raster = BackdropRaster::new(
            size(px(16.), px(16.)),
            &text,
            SvgRenderer::new(Arc::new(())),
        );
        let viewport = Bounds::new(point(px(0.), px(0.)), size(px(16.), px(16.)));
        raster.fill(viewport, 0x0000ffff);
        let image = RenderImage::new(vec![
            image::Frame::new(RgbaImage::from_pixel(1, 1, Rgba([0, 255, 0, 255]))),
            image::Frame::new(RgbaImage::from_pixel(1, 1, Rgba([0, 0, 255, 128]))),
        ]);
        let bounds = Bounds::new(point(px(4.), px(4.)), size(px(8.), px(8.)));
        let clip = Bounds::new(point(px(6.), px(0.)), size(px(4.), px(16.)));
        raster.image(&image, 1, bounds, clip);
        let blended = raster.pixels.get_pixel(3, 3).0;
        assert!(blended[0].abs_diff(128) <= 1 && blended[2].abs_diff(127) <= 1);
        assert_eq!(blended[1], 0);
        assert!(blended[3].abs_diff(255) <= 1);
        assert_eq!(raster.pixels.get_pixel(4, 5).0, blended);
        for (x, y) in [(2, 3), (5, 3), (3, 1), (3, 6)] {
            assert_eq!(raster.pixels.get_pixel(x, y).0, [0, 0, 255, 255]);
        }
        raster.image(&image, 2, viewport, viewport);
        assert_eq!(raster.pixels.get_pixel(3, 3).0, blended);
    }

    /// Transparent source RGB must not bleed into the interpolated visible edge.
    #[test]
    fn backdrop_image_sampling_keeps_transparent_edges_colorless() {
        let bytes = [0, 0, 255, 255, 255, 0, 0, 0];
        assert_eq!(
            image_sample(&bytes, size(DevicePixels(2), DevicePixels(1)), 0.5, 0.).0,
            [255, 0, 0, 128]
        );
        assert_eq!(
            image_sample(&bytes, size(DevicePixels(2), DevicePixels(1)), 1., 0.).0,
            [0, 0, 0, 0]
        );
    }

    /// Downsample tessellated outlines without seams or blending beyond the panel clip.
    #[test]
    fn backdrop_path_keeps_thin_strokes_and_respects_clip() {
        let text = gpui::NoopTextSystem::new();
        let mut raster = BackdropRaster::new(
            size(px(30.), px(30.)),
            &text,
            SvgRenderer::new(Arc::new(())),
        );
        let mut builder = PathBuilder::stroke(px(2.));
        builder.add_polygon(&[point(px(4.), px(8.)), point(px(20.), px(8.))], false);
        let path = builder.build().unwrap();
        let clip = Bounds::new(point(px(8.), px(0.)), size(px(8.), px(30.)));
        raster.path(&path, clip, 0xffffffc0);

        for y in [3, 4] {
            assert_eq!(raster.pixels.get_pixel(3, y)[3], 0);
            for x in 4..8 {
                assert_eq!(raster.pixels.get_pixel(x, y)[3], 96);
            }
            assert_eq!(raster.pixels.get_pixel(8, y)[3], 0);
        }
        assert_eq!(raster.pixels.get_pixel(5, 2)[3], 0);
    }

    /// Empty workspace pixels stay transparent instead of acquiring a window-colored wash.
    #[test]
    fn gaussian_backdrop_keeps_empty_pixels_transparent() {
        let text = gpui::NoopTextSystem::new();
        let raster = BackdropRaster::new(
            size(px(100.), px(100.)),
            &text,
            SvgRenderer::new(Arc::new(())),
        );
        let popup = Bounds::new(point(px(28.), px(28.)), size(px(44.), px(44.)));
        let image = raster.finish(popup, 12.);
        assert!(
            image
                .as_bytes(0)
                .unwrap()
                .iter()
                .all(|&channel| channel == 0)
        );
    }

    /// Premultiplied filtering spreads alpha without darkening translucent colored edges.
    #[test]
    fn gaussian_backdrop_spreads_ink_and_preserves_its_color() {
        let text = gpui::NoopTextSystem::new();
        let mut raster = BackdropRaster::new(
            size(px(100.), px(100.)),
            &text,
            SvgRenderer::new(Arc::new(())),
        );
        raster.fill(
            Bounds::new(point(px(20.), px(20.)), size(px(12.), px(12.))),
            0x00ffff80,
        );
        let popup = Bounds::new(point(px(60.), px(60.)), size(px(30.), px(30.)));
        let image = raster.finish(popup, 6.);
        let pixels = image.as_bytes(0).unwrap();
        let alpha = |x: usize, y: usize| pixels[(y * 50 + x) * 4 + 3];
        assert!(
            alpha(9, 12) > 0,
            "ink must reach outside the original rectangle"
        );
        assert!(alpha(12, 12) > alpha(9, 12));
        assert!(
            alpha(12, 12) < 128,
            "the small pattern must soften at its center too"
        );
        assert_eq!(
            alpha(1, 1),
            0,
            "distant empty space must remain transparent"
        );
        for pixel in pixels.chunks_exact(4).filter(|pixel| pixel[3] > 0) {
            assert_eq!(
                &pixel[..3],
                &[255, 255, 0],
                "the cyan ink retains its BGRA color at every alpha"
            );
        }
    }

    /// The rounded opening clears actual ink while leaving its exterior corners visible.
    #[test]
    fn blurred_backdrop_keeps_the_rounded_popup_clear() {
        let text = gpui::NoopTextSystem::new();
        let mut raster = BackdropRaster::new(
            size(px(100.), px(100.)),
            &text,
            SvgRenderer::new(Arc::new(())),
        );
        raster.fill(
            Bounds::new(point(px(0.), px(0.)), size(px(100.), px(100.))),
            0x3691dbff,
        );
        let popup = Bounds::new(point(px(28.), px(28.)), size(px(44.), px(44.)));
        let image = raster.finish(popup, 12.);
        let pixels = image.as_bytes(0).unwrap();
        let alpha = |x: usize, y: usize| pixels[(y * 50 + x) * 4 + 3];
        assert_eq!(alpha(11, 4), 255);
        assert_eq!(alpha(25, 25), 0);
        assert_eq!(alpha(25, 14), 0);
        assert_eq!(alpha(14, 14), 255);
    }
}
