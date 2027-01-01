//! Verify plugin-owned SVGs through the editor's actual icon rasterizer without opening a window.
#[allow(dead_code)]
#[path = "../src/ui/icons.rs"]
mod icons;

use std::{path::PathBuf, sync::Arc};

/// Read a plugin icon directory and optional PNG destination, checking color and all preview sizes.
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let directory = PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("Expected plugin assets/icons directory"))?,
    );
    let destination = args.next().map(PathBuf::from);
    let renderer = gpui::SvgRenderer::new(Arc::new(()));
    let mut preview = image::RgbaImage::from_pixel(240, 100, image::Rgba([17, 29, 42, 255]));
    for (index, (name, color)) in [("tag", "#e7bd6f"), ("git-branch", "#8ddac0")]
        .into_iter()
        .enumerate()
    {
        let source = std::fs::read_to_string(directory.join(format!("{name}.svg")))?
            .replace("currentColor", color);
        let icon = icons::Icon::svg(&source);
        anyhow::ensure!(
            icon == icons::Icon::svg(&source),
            "Identical SVGs must reuse cache identity"
        );
        for edge in [16, 24, 48] {
            let raster = icon
                .rasterize(&renderer, edge)
                .ok_or_else(|| anyhow::anyhow!("Cannot rasterize {name} at {edge}px"))?;
            let data = raster
                .as_bytes(0)
                .ok_or_else(|| anyhow::anyhow!("Missing icon pixels"))?;
            anyhow::ensure!(
                data.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0),
                "Empty icon: {name}"
            );
            if edge == 48 {
                let rgba: Vec<u8> = data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| [p[2], p[1], p[0], p[3]])
                    .collect();
                let image = image::RgbaImage::from_raw(48, 48, rgba).unwrap();
                image::imageops::overlay(&mut preview, &image, (index * 120 + 36) as i64, 26);
            }
        }
        println!("{name}: rendered at 16, 24 and 48 px");
    }
    if let Some(destination) = destination {
        preview.save(destination)?;
    }
    Ok(())
}
