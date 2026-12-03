//! Per-pane SVG texture quality, independent of logical image geometry and file decoding.

use super::decode::rasterize_svg;
use gpui::{App, RenderImage};
use resvg::usvg;
use std::sync::{Arc, Mutex};

/// Keep one completed texture and at most one background rasterization per pane.
#[derive(Default)]
pub(super) struct SvgRaster {
    /// Completion mailbox shared only with this pane's worker.
    job: Arc<Mutex<Job>>,
    /// Current texture and its physical dimensions; obsolete textures are released by the workspace.
    current: Option<([u32; 2], Arc<RenderImage>)>,
    /// Failed dimensions are not retried on every repaint.
    failed: Option<([u32; 2], String)>,
}

/// A bounded asynchronous request; the UI consumes its result on the next preparation.
#[derive(Default)]
struct Job {
    /// Whether a rasterization is currently executing.
    pending: bool,
    /// Dimensions and result of the last completed request.
    completed: Option<([u32; 2], Result<Arc<RenderImage>, String>)>,
}

/// Quantize requested physical size upward, limiting each texture to 64 MiB and 16384 per edge.
fn dimensions(source: [u32; 2], scale: f32, dpi: f32) -> [u32; 2] {
    let [w, h] = source.map(|v| v as f64);
    let requested = f64::from(scale) * f64::from(dpi);
    let requested = if requested.is_finite() && requested > 0. {
        requested
    } else {
        1.
    };
    let bucket = (w.max(h) * requested / 64.).ceil().max(1.) * 64.;
    let factor = (bucket / w.max(h))
        .min(16384. / w.max(h))
        .min((16_777_216. / (w * h)).sqrt());
    // Flooring at the allocation ceiling keeps rounding from exceeding the memory budget.
    [
        (w * factor).floor().max(1.) as u32,
        (h * factor).floor().max(1.) as u32,
    ]
}

impl SvgRaster {
    /// Request `tree` at logical `scale` and screen `dpi`; return the last ready texture through `cx`.
    pub(super) fn prepare(
        &mut self,
        tree: &Arc<usvg::Tree>,
        source: [u32; 2],
        scale: f32,
        dpi: f32,
        cx: &mut App,
    ) -> Result<Option<Arc<RenderImage>>, String> {
        let wanted = dimensions(source, scale, dpi);
        let mut job = self.job.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((size, result)) = job.completed.take() {
            match result {
                Ok(image) => {
                    self.current = Some((size, image));
                    self.failed = None;
                }
                Err(error) => self.failed = Some((size, error)),
            }
        }
        if let Some((size, error)) = &self.failed
            && *size == wanted
        {
            return Err(error.clone());
        }
        if !job.pending
            && self
                .current
                .as_ref()
                .is_none_or(|(size, _)| *size != wanted)
        {
            job.pending = true;
            let tree = Arc::clone(tree);
            let weak = Arc::downgrade(&self.job);
            let task = cx.background_executor().spawn(async move {
                rasterize_svg(&tree, wanted).map_err(|error| format!("{error:#}"))
            });
            cx.spawn(async move |cx| {
                let result = task.await;
                if let Some(job) = weak.upgrade() {
                    let mut job = job.lock().unwrap_or_else(|e| e.into_inner());
                    job.pending = false;
                    job.completed = Some((wanted, result));
                    drop(job);
                    cx.update(|cx| cx.refresh_windows());
                }
            })
            .detach();
        }
        Ok(self.current.as_ref().map(|(_, image)| Arc::clone(image)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_quality_tracks_zoom_and_dpi_with_bounded_allocations() {
        assert_eq!(dimensions([12, 12], 20., 1.), [256, 256]);
        assert_eq!(dimensions([12, 12], 20., 2.), [512, 512]);
        for source in [[12, 12], [16000, 1], [1, 16000], [800, 600]] {
            let [w, h] = dimensions(source, 256., 4.);
            assert!(w > 0 && h > 0 && w <= 16384 && h <= 16384);
            assert!(u64::from(w) * u64::from(h) * 4 <= 64 * 1024 * 1024);
        }
    }
}
