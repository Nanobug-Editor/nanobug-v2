//! Decoder checks use generated files, avoiding dependencies on external image fixtures.

use super::*;
use image::{Delay, Rgb, RgbImage, Rgba, RgbaImage, codecs::gif::GifEncoder};
use std::fs;

#[test]
fn supported_still_formats_preserve_dimensions_and_native_channel_order() {
    let temporary = tempfile::tempdir().unwrap();
    for (extension, format) in [
        ("png", ImageFormat::Png),
        ("webp", ImageFormat::WebP),
        ("bmp", ImageFormat::Bmp),
        ("ico", ImageFormat::Ico),
        ("tiff", ImageFormat::Tiff),
    ] {
        let path = temporary.path().join(format!("sample.{extension}"));
        RgbaImage::from_pixel(3, 2, Rgba([201, 33, 19, 255]))
            .save_with_format(&path, format)
            .unwrap();
        let decoded = decode(&path).unwrap();
        assert_eq!((decoded.width, decoded.height), (3, 2), "{extension}");
        assert_eq!(decoded.image.frame_count(), 1);
        assert_eq!(
            &decoded.image.as_bytes(0).unwrap()[..4],
            &[19, 33, 201, 255],
            "{extension}"
        );
    }
    let path = temporary.path().join("sample.jpeg");
    RgbImage::from_pixel(3, 2, Rgb([201, 33, 19]))
        .save_with_format(&path, ImageFormat::Jpeg)
        .unwrap();
    let decoded = decode(&path).unwrap();
    assert_eq!((decoded.width, decoded.height), (3, 2));
    let pixel = decoded.image.as_bytes(0).unwrap();
    assert!((i16::from(pixel[2]) - 201).abs() <= 5);
    assert!((i16::from(pixel[0]) - 19).abs() <= 5);
}

#[test]
fn gif_retains_composited_frames_and_individual_delays() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("animated.gif");
    {
        let mut encoder = GifEncoder::new(File::create(&path).unwrap());
        for (color, delay) in [([255, 0, 0, 255], 70), ([0, 0, 255, 255], 160)] {
            encoder
                .encode_frame(Frame::from_parts(
                    RgbaImage::from_pixel(4, 2, Rgba(color)),
                    0,
                    0,
                    Delay::from_numer_denom_ms(delay, 1),
                ))
                .unwrap();
        }
    }
    let decoded = decode(&path).unwrap();
    assert_eq!((decoded.width, decoded.height), (4, 2));
    assert_eq!(decoded.image.frame_count(), 2);
    assert_eq!(
        decoded.delays,
        [Duration::from_millis(70), Duration::from_millis(160)]
    );
    assert_eq!(&decoded.image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
    assert_eq!(&decoded.image.as_bytes(1).unwrap()[..4], &[255, 0, 0, 255]);
}

/// Append a padded RIFF `kind` chunk containing `data` to `output` for generated WebP fixtures.
fn webp_chunk(output: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    output.extend_from_slice(kind);
    output.extend_from_slice(&(data.len() as u32).to_le_bytes());
    output.extend_from_slice(data);
    if data.len() % 2 != 0 {
        output.push(0);
    }
}

#[test]
fn animated_webp_retains_both_frames_and_timing() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("animated.webp");
    let mut chunks = Vec::new();
    // VP8X declares a 4 by 2 opaque animation; ANMF contains complete lossless frames.
    webp_chunk(&mut chunks, b"VP8X", &[2, 0, 0, 0, 3, 0, 0, 1, 0, 0]);
    webp_chunk(&mut chunks, b"ANIM", &[0; 6]);
    for (color, delay) in [([255, 0, 0, 255], 70u32), ([0, 0, 255, 255], 160)] {
        let mut encoded = Cursor::new(Vec::new());
        RgbaImage::from_pixel(4, 2, Rgba(color))
            .write_to(&mut encoded, ImageFormat::WebP)
            .unwrap();
        let encoded = encoded.into_inner();
        assert_eq!(&encoded[12..16], b"VP8L");
        let mut frame = vec![0, 0, 0, 0, 0, 0, 3, 0, 0, 1, 0, 0];
        frame.extend_from_slice(&delay.to_le_bytes()[..3]);
        frame.push(2); // Replace the previous canvas rather than alpha-blending.
        frame.extend_from_slice(&encoded[12..]);
        webp_chunk(&mut chunks, b"ANMF", &frame);
    }
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&((chunks.len() + 4) as u32).to_le_bytes());
    bytes.extend_from_slice(b"WEBP");
    bytes.extend(chunks);
    fs::write(&path, bytes).unwrap();
    let decoded = decode(&path).unwrap();
    assert_eq!(decoded.image.frame_count(), 2);
    assert_eq!(
        decoded.delays,
        [Duration::from_millis(70), Duration::from_millis(160)]
    );
    assert_eq!(&decoded.image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
    assert_eq!(&decoded.image.as_bytes(1).unwrap()[..4], &[255, 0, 0, 255]);
}

#[test]
fn jpeg_exif_orientation_swaps_the_display_dimensions() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("portrait.jpeg");
    let mut encoded = Cursor::new(Vec::new());
    RgbImage::from_pixel(3, 2, Rgb([201, 33, 19]))
        .write_to(&mut encoded, ImageFormat::Jpeg)
        .unwrap();
    // Little-endian EXIF with Orientation=6 rotates the stored 3 by 2 raster clockwise.
    let exif = [
        b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0,
        0, 6, 0, 0, 0, 0, 0, 0, 0,
    ];
    let original = encoded.into_inner();
    let mut bytes = original[..2].to_vec();
    bytes.extend_from_slice(&[0xff, 0xe1]);
    bytes.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    bytes.extend_from_slice(&exif);
    bytes.extend_from_slice(&original[2..]);
    fs::write(&path, bytes).unwrap();
    let decoded = decode(&path).unwrap();
    assert_eq!((decoded.width, decoded.height), (2, 3));
}

#[test]
fn svg_preserves_color_and_straight_alpha_without_reading_referenced_files() {
    let temporary = tempfile::tempdir().unwrap();
    let external = temporary.path().join("external.png");
    RgbaImage::from_pixel(3, 2, Rgba([0, 255, 0, 255]))
        .save(&external)
        .unwrap();
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="6" height="2">
        <rect width="2" height="2" fill="red" fill-opacity="0.5"/>
        <rect x="2" width="2" height="2" fill="blue"/>
        <image x="4" width="2" height="2" href="{}"/>
        </svg>"#,
        external.to_string_lossy().replace('\\', "/")
    );
    let path = temporary.path().join("colors.SVG");
    fs::write(&path, svg).unwrap();
    let decoded = decode(&path).unwrap();
    assert_eq!((decoded.width, decoded.height), (6, 2));
    let pixels = decoded.image.as_bytes(0).unwrap();
    assert_eq!(&pixels[..4], &[0, 0, 255, 128]);
    assert_eq!(&pixels[8..12], &[255, 0, 0, 255]);
    assert_eq!(&pixels[16..20], &[0, 0, 0, 0]);
}

#[test]
fn damaged_and_oversized_images_fail_without_partial_frames() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("broken.png");
    fs::write(&path, b"not an image").unwrap();
    assert!(decode(&path).is_err());
    let path = temporary.path().join("oversized.svg");
    fs::write(
        &path,
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="16385" height="1"/>"#,
    )
    .unwrap();
    assert!(decode(&path).unwrap_err().contains("16384"));
    let frame = Frame::new(RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 255])));
    assert!(
        decode_frames((0..MAX_FRAMES + 1).map(|_| Ok(frame.clone())))
            .unwrap_err()
            .to_string()
            .contains("512 frames")
    );
}

#[test]
fn enlarged_svg_renders_vector_edges_instead_of_scaling_thumbnail_pixels() {
    let decoded = decode_svg(br#"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><rect x="3.025" y="0" width="6" height="12" fill="red"/></svg>"#).unwrap();
    let image = rasterize_svg(decoded.svg.as_ref().unwrap(), [240, 240]).unwrap();
    let pixels = image.as_bytes(0).unwrap();
    let row = &pixels[120 * 240 * 4..121 * 240 * 4];
    let soft_pixels = row
        .chunks_exact(4)
        .filter(|p| p[3] > 0 && p[3] < 255)
        .count();
    assert!(
        soft_pixels <= 2,
        "vector edges must not spread across enlarged source pixels"
    );
    assert_eq!(&row[100 * 4..101 * 4], &[0, 0, 255, 255]);
    assert_eq!(row[10 * 4 + 3], 0);
    assert_eq!((decoded.width, decoded.height), (12, 12));
}

#[test]
fn large_photos_are_not_restricted_to_the_markdown_thumbnail_limit() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("wide.png");
    RgbaImage::from_pixel(6000, 2, Rgba([20, 30, 40, 255]))
        .save(&path)
        .unwrap();
    let decoded = decode(&path).unwrap();
    assert_eq!((decoded.width, decoded.height), (6000, 2));
}
