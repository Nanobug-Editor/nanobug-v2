//! Paint the narrow feather transition using only retained canvas ink.

use super::FeatherClip;
use crate::ui::backdrop::BackdropRaster;
use gpui::{
    AnyElement, App, Bounds, Corners, IntoElement, Pixels, PlatformTextSystem, Styled, Window,
    canvas,
};

impl FeatherClip {
    /// Stamp only the actual ink within this device-aligned strip. No overlay color
    /// is drawn over the existing native window material.
    pub(crate) fn element(
        &self,
        clip: Bounds<Pixels>,
        glyphs: &dyn PlatformTextSystem,
        window: &Window,
        cx: &App,
        stamp: impl FnOnce(&mut BackdropRaster<'_>),
    ) -> Option<AnyElement> {
        let bounds = Bounds::from_corners(
            window.pixel_snap_point(clip.origin),
            window.pixel_snap_point(clip.bottom_right()),
        );
        if bounds.is_empty() {
            return None;
        }
        let mut raster =
            BackdropRaster::strip(bounds, window.scale_factor(), glyphs, cx.svg_renderer());
        stamp(&mut raster);
        let image = raster.finish_strip(self)?;
        Some(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let _ = window.paint_image(
                        bounds,
                        bounds,
                        Corners::default(),
                        image.clone(),
                        0,
                        false,
                    );
                    // GPUI defers retirement while the current or previous scene still uses this image.
                    let _ = window.drop_image(image);
                },
            )
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .into_any_element(),
        )
    }
}
