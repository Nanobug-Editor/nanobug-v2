//! Cross-thread immutable frame lease; locks never cover native layout or drawing.
use crate::{FrameSnapshot, Presentation, UiRuntime};
use std::sync::{Arc, Mutex, OnceLock};

/// The prepared payload and this lease must travel together through the host view.
/// The final reference dropping before paint records Superseded and releases resource pins.
pub struct PublishedFrame {
    observation: Arc<OnceLock<Presentation>>,
    snapshot: FrameSnapshot,
}
impl std::fmt::Debug for PublishedFrame {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PublishedFrame")
            .field("epoch", &self.snapshot.epoch)
            .finish()
    }
}
impl PublishedFrame {
    pub fn capture(runtime: &Arc<Mutex<UiRuntime>>) -> Option<Arc<Self>> {
        let mut runtime = runtime.lock().expect("UI runtime lock");
        let snapshot = runtime.take_frame()?;
        let observation = runtime.observe_external(&snapshot);
        Some(Arc::new(Self {
            observation,
            snapshot,
        }))
    }
    pub fn snapshot(&self) -> &FrameSnapshot {
        &self.snapshot
    }
    /// Diagnostic observation used by native acceptance tests; this does not request a redraw.
    pub fn is_presented(&self) -> bool {
        matches!(self.observation.get(), Some(Presentation::Presented { .. }))
    }
    /// Invoked by the actual paint callback, never by a successful protocol reply.
    pub fn finish(&self) {
        let _ = self.observation.set(Presentation::Presented {
            epoch: self.snapshot.epoch,
        });
    }
}
impl Drop for PublishedFrame {
    fn drop(&mut self) {
        let _ = self.observation.set(Presentation::Superseded);
    }
}
