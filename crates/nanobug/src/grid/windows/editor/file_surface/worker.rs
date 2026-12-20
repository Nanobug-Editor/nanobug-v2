//! Background I/O for a single authorized source, shared by independent panes.
use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use nanobug::plugins::preview::{SurfaceClient, SurfaceProvider};
use nanobug::view::ViewContext;
use nanobug_plugin_sdk::preview::{Frame, MAX_SOURCE, Update};
use std::{
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub(super) struct Presentation {
    pub frame: Frame,
    pub texture: Arc<RenderImage>,
}

/// Held by visible scenes and in-flight jobs only, never by hidden file tabs.
pub(in crate::grid) type Lease = Arc<Mutex<Option<SurfaceClient>>>;
#[derive(Clone)]
pub(super) struct Source {
    pub path: PathBuf,
    pub context: ViewContext,
    pub snapshot: Option<Arc<Vec<u8>>>,
    /// A split may start before its sibling finishes loading. Only one worker receives the source.
    client: Arc<Mutex<std::sync::Weak<Mutex<Option<SurfaceClient>>>>>,
}

impl Source {
    pub fn file(path: PathBuf) -> Self {
        Self {
            path,
            context: ViewContext::Editor,
            snapshot: None,
            client: Default::default(),
        }
    }

    /// Acquire one shared worker without ever waiting for its binary pipe on the UI thread.
    pub fn lease(&self) -> Lease {
        let mut slot = self.client.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lease) = slot.upgrade() {
            return lease;
        }
        let lease = Lease::default();
        *slot = Arc::downgrade(&lease);
        lease
    }

    /// Never accept a path from a guest or read more than the binary contract permits.
    fn read(&self) -> Result<Arc<Vec<u8>>> {
        if let Some(data) = &self.snapshot {
            return Ok(data.clone());
        }
        let file = std::fs::File::open(&self.path)?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= MAX_SOURCE as u64,
            "invalid preview file or size over 128 MiB"
        );
        let mut data = Vec::with_capacity(meta.len() as usize);
        file.take(MAX_SOURCE as u64 + 1).read_to_end(&mut data)?;
        ensure!(data.len() <= MAX_SOURCE, "preview file grew over 128 MiB");
        Ok(Arc::new(data))
    }

    /// Materialize validated BGRA layers without interpreting the original file format.
    pub fn draw(
        &self,
        lease: Lease,
        provider: &SurfaceProvider,
        update: Update,
        retained: Option<Arc<RenderImage>>,
    ) -> Result<Presentation> {
        let mut guard = lease.lock().unwrap_or_else(|e| e.into_inner());
        let data = if guard.is_none() {
            let client = provider.connect_for(self.context, &self.path)?;
            let bytes = self.read()?;
            *guard = Some(client);
            Some(bytes)
        } else {
            None
        };
        let (frame, layers) = guard
            .as_mut()
            .unwrap()
            .update(update, data.as_ref().map(|v| v.as_slice()))?;
        drop(guard);
        let texture = if layers.is_empty() {
            retained.context("missing retained preview texture")?
        } else {
            let [w, h] = frame.texture.size;
            let frames = layers
                .into_iter()
                .map(|bytes| {
                    image::RgbaImage::from_raw(w, h, bytes)
                        .map(image::Frame::new)
                        .context("invalid preview layer")
                })
                .collect::<Result<smallvec::SmallVec<[image::Frame; 1]>>>()?;
            Arc::new(RenderImage::new(frames))
        };
        Ok(Presentation { frame, texture })
    }
}
