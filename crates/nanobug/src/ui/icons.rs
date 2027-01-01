//! Shared SVG descriptors and native raster caching, independent of concrete grid windows.

use gpui::{
    App, Bounds, Corners, DevicePixels, Global, ObjectFit, Pixels, RenderImage, SvgRenderer,
    SvgSize, Window, point, px, size,
};
use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    hash::{Hash, Hasher},
    sync::Arc,
};

/// Immutable SVG source and its intrinsic aspect ratio, shared by frame and backdrop painters.
#[derive(Clone, Debug)]
pub(crate) struct Icon {
    /// Embedded source bytes; their stable address identifies the asset without hashing its contents.
    source: &'static [u8],
    /// Plugin-owned SVG bytes; shared frames retain them without leaking static allocations.
    owned: Option<Arc<[u8]>>,
    /// Precomputed content hash for owned SVGs; builtins retain their address-based identity.
    digest: u64,
    /// Intrinsic width divided by height.
    aspect: f32,
}

impl PartialEq for Icon {
    /// Compare builtin addresses or owned SVG contents and aspect with `other`.
    fn eq(&self, other: &Self) -> bool {
        self.aspect.to_bits() == other.aspect.to_bits()
            && match (&self.owned, &other.owned) {
                (Some(left), Some(right)) => self.digest == other.digest && left == right,
                (None, None) => std::ptr::eq(self.source, other.source),
                _ => false,
            }
    }
}
impl Eq for Icon {}
impl Hash for Icon {
    /// Feed the same source identity and aspect used by equality into the supplied `state`.
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.owned.is_some().hash(state);
        if self.owned.is_some() {
            self.digest.hash(state);
        } else {
            self.source.as_ptr().hash(state);
            self.source.len().hash(state);
        }
        self.aspect.to_bits().hash(state);
    }
}

impl Icon {
    /// Describe embedded SVG `source` with the original `aspect` ratio; malformed data fails at rasterization.
    pub(crate) const fn new(source: &'static [u8], aspect: f32) -> Self {
        Self {
            source,
            aspect,
            owned: None,
            digest: 0,
        }
    }

    /// Retain bounded plugin `source` as square SVG artwork; callers validate the wire size first.
    pub(crate) fn svg(source: &str) -> Self {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        source.hash(&mut hash);
        Self {
            source: &[],
            owned: Some(Arc::from(source.as_bytes())),
            digest: hash.finish(),
            aspect: 1.,
        }
    }

    /// Return the device-pixel width and height when the longer side is `edge`.
    pub(crate) fn raster_dimensions(&self, edge: i32) -> (i32, i32) {
        let width = (edge as f32 * self.aspect.min(1.)).round().max(1.) as i32;
        let height = (edge as f32 / self.aspect.max(1.)).round().max(1.) as i32;
        (width, height)
    }

    /// Rasterize with `svg`, fitting the original colors within `edge` device pixels.
    pub(crate) fn rasterize(&self, svg: &SvgRenderer, edge: i32) -> Option<Arc<RenderImage>> {
        let parsed = svg
            .parse_svg(self.owned.as_deref().unwrap_or(self.source))
            .ok()?;
        let (width, height) = self.raster_dimensions(edge);
        svg.render_parsed(
            &parsed,
            SvgSize::ExactSize(size(DevicePixels(width), DevicePixels(height))),
        )
        .ok()
    }
}

/// Visible height of a keyboard legend made of letters or digits, in logical pixels.
const TEXT_KEY_HEIGHT: f32 = 9.;
/// Visible height of a keyboard pictogram, in logical pixels.
const PICTOGRAM_KEY_HEIGHT: f32 = 12.;

/// SVG geometry for an inline keyboard hint aligned by its visible path.
#[derive(Clone)]
pub(crate) struct KeyIcon {
    /// The original SVG and its full canvas aspect ratio.
    pub(crate) image: Icon,
    /// Width of the scaled path in logical pixels, excluding transparent margins.
    pub(crate) visible_width: f32,
    /// Scaled canvas x, y, width and height relative to the path's left edge and vertical center.
    canvas: [f32; 4],
}

impl KeyIcon {
    /// Lettered Escape legend shared by the leader and language footers.
    pub(crate) const ESC: Self = Self::new(
        include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/assets/icons/leader-close.svg"
        )),
        [24., 24.],
        [1., 7., 22., 10.],
        TEXT_KEY_HEIGHT,
    );
    /// Backspace pictogram for returning to the parent leader group.
    pub(crate) const BACKSPACE: Self = Self::new(
        include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/assets/icons/leader-back.svg"
        )),
        [16., 16.],
        [1., 3., 13., 10.],
        PICTOGRAM_KEY_HEIGHT,
    );
    /// Return arrow retained as a reference pictogram for the grid renderer.
    #[cfg(test)]
    pub(crate) const ENTER: Self = Self::new(
        include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/assets/icons/key-enter.svg"
        )),
        [24., 24.],
        [1.5, 5.366, 21., 13.268],
        PICTOGRAM_KEY_HEIGHT,
    );

    /// Scale `source` to a visible `height` using its `canvas` size and canvas-relative `ink` bounds.
    const fn new(source: &'static [u8], canvas: [f32; 2], ink: [f32; 4], height: f32) -> Self {
        let [width, view_height] = canvas;
        let [left, top, ink_width, ink_height] = ink;
        let scale = height / ink_height;
        Self {
            image: Icon::new(source, width / view_height),
            visible_width: ink_width * scale,
            canvas: [
                -left * scale,
                -top * scale - height / 2.,
                width * scale,
                view_height * scale,
            ],
        }
    }

    /// Whole grid columns of `cell_width` needed for the visible path and trailing `gap`.
    pub(crate) fn columns(&self, cell_width: f32, gap: f32) -> usize {
        ((self.visible_width + gap) / cell_width).ceil() as usize
    }

    /// SVG canvas bounds with its visible left edge shifted by `offset` from the row anchor.
    pub(crate) fn canvas(&self, offset: f32) -> Bounds<Pixels> {
        let [x, y, w, h] = self.canvas;
        Bounds::new(point(px(x + offset), px(y)), size(px(w), px(h)))
    }
}

/// Retains color sprites across frames, shared by the workspace panels.
#[derive(Default)]
pub(crate) struct IconCache(RefCell<IconRasters>);

impl Global for IconCache {}

/// One window's icon rasters at its current display scale.
#[derive(Default)]
struct IconRasters {
    /// Scale at which the cached sprites were rasterized.
    scale: f32,
    /// Successful or failed rasters keyed by icon and longest edge in device pixels.
    images: HashMap<(Icon, i32), Option<IconRaster>>,
    /// Images invalidated by measurement, released from the GPU on the next paint.
    retired: Vec<Arc<RenderImage>>,
}

/// One SVG raster and its lazily measured nontransparent pixels.
struct IconRaster {
    /// Original sprite shared by measurement and painting.
    image: Arc<RenderImage>,
    /// Device-pixel ink rectangle; a transparent sprite has no visible bounds.
    ink: OnceCell<Option<Bounds<DevicePixels>>>,
}

impl IconRaster {
    /// Return the cached nonzero-alpha rectangle of the first image frame.
    fn ink(&self) -> Option<Bounds<DevicePixels>> {
        *self.ink.get_or_init(|| {
            let pixels = self.image.as_bytes(0)?;
            let dimensions = self.image.size(0);
            let width = usize::try_from(dimensions.width.0).ok()?;
            let height = usize::try_from(dimensions.height.0).ok()?;
            if width == 0 || height == 0 {
                return None;
            }
            let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
            for (offset, pixel) in pixels
                .as_chunks::<4>()
                .0
                .iter()
                .take(width * height)
                .enumerate()
            {
                if pixel[3] == 0 {
                    continue;
                }
                let x = offset % width;
                let y = offset / width;
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
            (left < right && top < bottom).then(|| {
                Bounds::from_corners(
                    point(DevicePixels(left as i32), DevicePixels(top as i32)),
                    point(DevicePixels(right as i32), DevicePixels(bottom as i32)),
                )
            })
        })
    }
}

impl IconRasters {
    /// Switch to display `scale`, retaining old images until a mutable window can release them.
    fn set_scale(&mut self, scale: f32) {
        if self.scale != scale {
            self.retired.extend(
                self.images
                    .drain()
                    .filter_map(|(_, raster)| raster.map(|raster| raster.image)),
            );
            self.scale = scale;
        }
    }

    /// Reuse or rasterize `icon` with longest device-pixel `edge` through `svg`.
    fn raster(&mut self, icon: Icon, edge: i32, svg: &SvgRenderer) -> Option<&IconRaster> {
        // Dynamic palettes and plugin reloads must not retain an unbounded raster history.
        if self.images.len() >= 512 {
            self.retired.extend(
                self.images
                    .drain()
                    .filter_map(|(_, raster)| raster.map(|r| r.image)),
            );
        }
        self.images
            .entry((icon.clone(), edge))
            .or_insert_with(|| {
                icon.rasterize(svg, edge).map(|image| IconRaster {
                    image,
                    ink: OnceCell::new(),
                })
            })
            .as_ref()
    }
}

impl IconCache {
    /// Return `icon`'s visible ink inside logical `bounds`, using the same fitting and
    /// DPI as painting in `window`; `cx` supplies the SVG renderer on a cache miss.
    pub(crate) fn ink_bounds(
        &self,
        icon: Icon,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &App,
    ) -> Option<Bounds<Pixels>> {
        let scale = window.scale_factor();
        let edge = (f32::from(bounds.size.width.max(bounds.size.height)) * scale)
            .round()
            .max(1.) as i32;
        let mut rasters = self.0.borrow_mut();
        rasters.set_scale(scale);
        let raster = rasters.raster(icon, edge, &cx.svg_renderer())?;
        let ink = raster.ink()?;
        let dimensions = raster.image.size(0);
        let fitted = ObjectFit::Contain.get_bounds(bounds, dimensions);
        let x_scale = fitted.size.width / dimensions.width.0 as f32;
        let y_scale = fitted.size.height / dimensions.height.0 as f32;
        Some(Bounds::new(
            fitted.origin
                + point(
                    x_scale * ink.origin.x.0 as f32,
                    y_scale * ink.origin.y.0 as f32,
                ),
            size(
                x_scale * ink.size.width.0 as f32,
                y_scale * ink.size.height.0 as f32,
            ),
        ))
    }

    /// Paint `icon` within logical `bounds`, using `window`'s current DPI and `cx`'s SVG renderer.
    pub(crate) fn paint(&self, icon: Icon, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let scale = window.scale_factor();
        let edge = (f32::from(bounds.size.width.max(bounds.size.height)) * scale)
            .round()
            .max(1.) as i32;
        let mut rasters = self.0.borrow_mut();
        rasters.set_scale(scale);
        for image in rasters.retired.drain(..) {
            let _ = window.drop_image(image);
        }
        if let Some(raster) = rasters.raster(icon, edge, &cx.svg_renderer()) {
            let image = &raster.image;
            let image_bounds = ObjectFit::Contain.get_bounds(bounds, image.size(0));
            let _ = window.paint_image(
                bounds,
                image_bounds,
                Corners::default(),
                image.clone(),
                0,
                false,
            );
        }
    }
}
