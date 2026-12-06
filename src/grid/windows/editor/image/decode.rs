//! Decode local image files off the UI thread into bounded, native BGRA frames.

use anyhow::{Context, Result, bail, ensure};
use gpui::RenderImage;
use image::{
    AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits,
};
use resvg::{tiny_skia, usvg};
use std::{
    fs::File,
    io::{BufReader, Cursor, Read},
    path::Path,
    sync::{Arc, OnceLock},
    time::Duration,
};

/// Largest encoded local image accepted by the viewer, including a growing file.
const ENCODED_BYTES: u64 = 128 * 1024 * 1024;
/// Maximum RGBA storage for one frame or all retained animation frames.
const DECODED_BYTES: u64 = 256 * 1024 * 1024;
/// Match the Windows atlas texture limit before a frame reaches native GPU allocation.
const MAX_EDGE: u32 = 16_384;
/// Bound animation bookkeeping as well as its decoded pixel storage.
const MAX_FRAMES: usize = 512;
/// Font discovery is shared by background SVG requests, without loading image references.
static SVG_FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();

/// Native image storage and its dimensions and frame timing, shared by split views.
#[derive(Clone, Debug)]
pub(super) struct Decoded {
    /// Straight-alpha BGRA pixels in the format expected by GPUI's image atlas.
    pub(super) image: Arc<RenderImage>,
    /// Display width in pixels, after applying a raster's EXIF orientation.
    pub(super) width: u32,
    /// Display height in pixels, after applying a raster's EXIF orientation.
    pub(super) height: u32,
    /// Per-frame durations, with zero animation delays normalized to 100 milliseconds.
    pub(super) delays: Vec<Duration>,
    /// Parsed vector source, retained for display-resolution rasterization without more file reads.
    pub(super) svg: Option<Arc<usvg::Tree>>,
}

/// Read and decode the local `path`; errors are suitable for the preview's status message.
pub(super) fn decode(path: &Path) -> std::result::Result<Decoded, String> {
    decode_file(path).map_err(|error| format!("{error:#}"))
}

/// Decode a bounded immutable plugin snapshot without interpreting any external path.
pub(super) fn snapshot(bytes:&[u8],svg:bool)->std::result::Result<Decoded,String>{
    if bytes.len()>1024*1024{return Err("Image snapshot exceeds 1 MiB".into());}
    if svg {decode_svg(bytes)}else{decode_raster(bytes)}.map_err(|error|format!("{error:#}"))
}

/// Read a bounded snapshot of `path`, choosing SVG by extension and rasters by their signature.
fn decode_file(path: &Path) -> Result<Decoded> {
    let file = File::open(path).context("Could not open image")?;
    let metadata = file.metadata().context("Could not inspect image")?;
    ensure!(metadata.is_file(), "Image path is not a regular file");
    ensure!(
        metadata.len() <= ENCODED_BYTES,
        "Image exceeds the 128 MiB file limit"
    );
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(ENCODED_BYTES + 1)
        .read_to_end(&mut bytes)
        .context("Could not read image")?;
    ensure!(
        bytes.len() as u64 <= ENCODED_BYTES,
        "Image exceeds the 128 MiB file limit"
    );
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
    {
        decode_svg(&bytes)
    } else {
        decode_raster(&bytes)
    }
}

/// Configure decoder limits before reading pixel data.
fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(DECODED_BYTES);
    limits
}

/// Reject empty or oversized `width` by `height` images before allocating RGBA pixels.
fn check_dimensions(width: u32, height: u32) -> Result<()> {
    ensure!(width > 0 && height > 0, "Image dimensions are empty");
    ensure!(
        width <= MAX_EDGE && height <= MAX_EDGE,
        "Image edge exceeds the 16384-pixel texture limit"
    );
    ensure!(
        u64::from(width) * u64::from(height) * 4 <= DECODED_BYTES,
        "Image exceeds the 256 MiB decoded pixel limit"
    );
    Ok(())
}

/// Construct a limited raster reader over `bytes` using the recognized `format`.
fn raster_reader(bytes: &[u8], format: ImageFormat) -> ImageReader<Cursor<&[u8]>> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits());
    reader
}

/// Decode all GIF/WebP animation frames or one oriented still image from `bytes`.
fn decode_raster(bytes: &[u8]) -> Result<Decoded> {
    let format = image::guess_format(bytes).context("Unrecognized or damaged image")?;
    ensure!(
        matches!(
            format,
            ImageFormat::Png
                | ImageFormat::Jpeg
                | ImageFormat::Gif
                | ImageFormat::WebP
                | ImageFormat::Bmp
                | ImageFormat::Ico
                | ImageFormat::Tiff
        ),
        "Unsupported image format"
    );
    let (width, height) = raster_reader(bytes, format).into_dimensions()?;
    check_dimensions(width, height)?;
    let reader = || BufReader::new(Cursor::new(bytes));
    if format == ImageFormat::Gif {
        let mut decoder = image::codecs::gif::GifDecoder::new(reader())?;
        decoder.set_limits(limits())?;
        return decode_frames(decoder.into_frames());
    }
    if format == ImageFormat::WebP {
        let mut decoder = image::codecs::webp::WebPDecoder::new(reader())?;
        decoder.set_limits(limits())?;
        if decoder.has_animation() {
            return decode_frames(decoder.into_frames());
        }
    }
    let mut decoder = raster_reader(bytes, format).into_decoder()?;
    ensure!(
        decoder.total_bytes() <= DECODED_BYTES,
        "Image exceeds the 256 MiB decoded pixel limit"
    );
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    decode_frames(std::iter::once(Ok(Frame::new(image.into_rgba8()))))
}

/// Convert the decoder's composited `frames` to BGRA, rejecting oversized animations intact.
fn decode_frames(frames: impl IntoIterator<Item = image::ImageResult<Frame>>) -> Result<Decoded> {
    let mut output = smallvec::SmallVec::<[Frame; 1]>::new();
    let mut delays = Vec::new();
    let mut allocated = 0u64;
    for frame in frames {
        ensure!(
            output.len() < MAX_FRAMES,
            "Image animation exceeds 512 frames"
        );
        let frame = frame?;
        let delay = frame.delay();
        let mut pixels = frame.into_buffer();
        let (width, height) = pixels.dimensions();
        check_dimensions(width, height)?;
        if let Some(first) = output.first() {
            ensure!(
                first.buffer().dimensions() == (width, height),
                "Image animation has inconsistent frame sizes"
            );
        }
        allocated += pixels.as_raw().len() as u64;
        ensure!(
            allocated <= DECODED_BYTES,
            "Image animation exceeds the 256 MiB decoded pixel limit"
        );
        let delay = if Duration::from(delay).is_zero() {
            image::Delay::from_numer_denom_ms(100, 1)
        } else {
            delay
        };
        delays.push(Duration::from(delay));
        // GPUI's texture upload consumes straight-alpha BGRA, rather than image's RGBA.
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        output.push(Frame::from_parts(pixels, 0, 0, delay));
    }
    let Some(first) = output.first() else {
        bail!("Image contains no frames");
    };
    let (width, height) = first.buffer().dimensions();
    Ok(Decoded {
        image: Arc::new(RenderImage::new(output)),
        width,
        height,
        delays,
        svg: None,
    })
}

/// Rasterize the complete colored SVG `bytes`, denying filesystem and network image references.
fn decode_svg(bytes: &[u8]) -> Result<Decoded> {
    let default_data = usvg::ImageHrefResolver::default_data_resolver();
    let options = usvg::Options {
        fontdb: SVG_FONTS
            .get_or_init(|| {
                let mut fonts = usvg::fontdb::Database::new();
                fonts.load_system_fonts();
                Arc::new(fonts)
            })
            .clone(),
        image_href_resolver: usvg::ImageHrefResolver {
            // An SVG may contain its own embedded images, but cannot read adjacent files.
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(move |mime, data, options| {
                if data.len() as u64 > ENCODED_BYTES {
                    return None;
                }
                let kind = default_data(mime, data, options)?;
                let dimensions = match &kind {
                    usvg::ImageKind::SVG(tree) => {
                        let size = tree.size().to_int_size();
                        (size.width(), size.height())
                    }
                    usvg::ImageKind::JPEG(bytes)
                    | usvg::ImageKind::PNG(bytes)
                    | usvg::ImageKind::GIF(bytes)
                    | usvg::ImageKind::WEBP(bytes) => {
                        raster_reader(bytes, image::guess_format(bytes).ok()?)
                            .into_dimensions()
                            .ok()?
                    }
                };
                check_dimensions(dimensions.0, dimensions.1).ok()?;
                Some(kind)
            }),
        },
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_data(bytes, &options).context("Could not parse SVG")?;
    let size = tree.size().to_int_size();
    check_dimensions(size.width(), size.height())?;
    let image = rasterize_svg(&tree, [size.width(), size.height()])?;
    Ok(Decoded {
        image,
        width: size.width(),
        height: size.height(),
        delays: vec![Duration::from_millis(100)],
        svg: Some(Arc::new(tree)),
    })
}

/// Render retained `tree` directly into physical-pixel `dimensions`, preserving colors and alpha.
pub(super) fn rasterize_svg(tree: &usvg::Tree, dimensions: [u32; 2]) -> Result<Arc<RenderImage>> {
    let [width, height] = dimensions;
    check_dimensions(width, height)?;
    let mut pixmap =
        tiny_skia::Pixmap::new(width, height).context("Could not allocate SVG image")?;
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(
            width as f32 / tree.size().width(),
            height as f32 / tree.size().height(),
        ),
        &mut pixmap.as_mut(),
    );
    let mut pixels = pixmap.take();
    // tiny-skia returns premultiplied RGBA; raster frames and GPUI require straight alpha.
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        if alpha > 0 && alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    let rgba = image::RgbaImage::from_raw(width, height, pixels)
        .context("SVG renderer returned invalid pixels")?;
    Ok(decode_frames(std::iter::once(Ok(Frame::new(rgba))))?.image)
}

#[cfg(test)]
mod tests;
