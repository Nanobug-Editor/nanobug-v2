//! Native frame demand uses GPUI's existing window clock, never a timer or plugin callback.
use gpui::{App, Window};

/// One owning component may have at most one next-frame callback in flight.
#[derive(Default)]
pub(crate) struct FrameRequest {
    queued: bool,
}

impl FrameRequest {
    pub fn pending(&self) -> bool {
        self.queued
    }
    pub fn schedule(
        &mut self,
        window: &Window,
        apply: impl FnOnce(&mut Window, &mut App) + 'static,
    ) {
        if self.queued {
            return;
        }
        self.queued = true;
        window.on_next_frame(apply);
    }
    /// Called at the start of the existing clock callback, allowing remaining work to rearm once.
    pub fn begin(&mut self) {
        self.queued = false;
    }
}
