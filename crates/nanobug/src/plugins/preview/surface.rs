//! Host side of the read-only surface lane. All calls and pipe I/O run off the UI thread.
use super::super::{
    package::{InstallStore, Release},
    pipe::runtime_path,
};
use crate::view::{ViewContext, ViewGrant, ViewPolicy};
use anyhow::{Context, Result, ensure};
use nanobug_plugin_sdk::preview::{Frame, MAX_CONTROL, MAX_EVENTS, MAX_SOURCE, Update};
use nanobug_plugin_wire::{SurfaceInput, receive, send};
use std::{
    io::{BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::Arc,
};

/// Created only for an authorized, enabled preview module in a live project generation.
pub struct SurfaceProvider {
    pub(crate) store: InstallStore,
    pub(crate) release: Arc<Release>,
    pub(crate) module: String,
    pub(crate) generation: u64,
}

impl SurfaceProvider {
    /// The wire protocol is selected per module, never from a key supplied by a guest.
    pub fn declares_commands(&self) -> bool {
        self.release
            .manifest
            .commands
            .iter()
            .any(|command| command.module == self.module && command.preview.is_some())
    }

    /// Only advertise formats that this module can actually display in a comparison.
    pub(crate) fn snapshot_extensions(&self) -> impl Iterator<Item = &String> {
        self.release
            .manifest
            .modules
            .iter()
            .filter(|m| m.id == self.module)
            .flat_map(|m| {
                m.document_extensions.iter().filter(move |ext| {
                    ViewPolicy(ViewContext::Diff).accepts_surface(ext, m.view.as_ref())
                })
            })
    }

    /// Apply the same manifest filter to embedded snapshots and opened files.
    pub fn accepts_snapshot(&self, path: &Path) -> bool {
        self.accepts_view(ViewContext::Embedded, path)
    }

    pub fn accepts_view(&self, context: ViewContext, path: &Path) -> bool {
        self.release.manifest.modules.iter().any(|m| {
            m.id == self.module
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|format| {
                        (m.document_filetypes.contains(format)
                            || m.document_extensions.contains(&format.to_ascii_lowercase()))
                            && ViewPolicy(context).accepts_surface(format, m.view.as_ref())
                    })
        })
    }

    /// Existing non-view-aware callers may only open a legacy provider.
    pub fn connect(&self) -> Result<SurfaceClient> {
        self.start(None)
    }

    /// Recheck the exact binding on the worker before accessing the source or starting WASM.
    pub fn connect_for(&self, context: ViewContext, path: &Path) -> Result<SurfaceClient> {
        ensure!(
            self.accepts_view(context, path),
            "preview not granted for this view"
        );
        self.start(Some((context, path)))
    }

    fn start(&self, binding: Option<(ViewContext, &Path)>) -> Result<SurfaceClient> {
        let module = self
            .release
            .manifest
            .modules
            .iter()
            .find(|m| m.id == self.module)
            .context("missing surface module")?;
        let view = match &module.view {
            None => None,
            Some(request) => {
                let (context, _) = binding.context("preview requires a view context")?;
                Some(
                    ViewPolicy(context)
                        .negotiate(request)
                        .context("no compatible view capabilities")?,
                )
            }
        };
        let wasm = self.store.verified_asset(
            &self.release,
            module.wasm.as_deref().context("missing surface program")?,
        )?;
        let mut command = Command::new(runtime_path()?);
        command.arg("preview").arg(wasm);
        if let Ok(cache) = self.store.cache_config() {
            command.arg(cache);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().context("preview stdin")?;
        let output = BufReader::new(child.stdout.take().context("preview stdout")?);
        Ok(SurfaceClient {
            child,
            input,
            output,
            initial: true,
            view,
            extension: binding.and_then(|(_, path)| path.extension()?.to_str().map(str::to_owned)),
        })
    }
}

/// Serialized access to a single immutable source. Each view keeps its opaque state separately.
pub struct SurfaceClient {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    initial: bool,
    view: Option<ViewGrant>,
    extension: Option<String>,
}

impl SurfaceClient {
    /// Write the source once. Only a changed texture incurs a binary transfer on the return path.
    pub fn update(
        &mut self,
        mut update: Update,
        source: Option<&[u8]>,
    ) -> Result<(Frame, Vec<Vec<u8>>)> {
        ensure!(
            self.initial == source.is_some(),
            "invalid preview source lifetime"
        );
        update.source_len = source.map(<[u8]>::len);
        ensure!(
            self.extension
                .as_ref()
                .is_none_or(|ext| ext == &update.extension),
            "preview extension changed during binding"
        );
        ensure!(
            update.source_len.unwrap_or_default() <= MAX_SOURCE,
            "preview exceeds 128 MiB"
        );
        ensure!(update.events.len() <= MAX_EVENTS, "preview input limit");
        let retained = update.retained;
        let request = match &self.view {
            Some(view) => SurfaceInput::Negotiated {
                view: view.clone(),
                update,
            },
            None => SurfaceInput::Legacy(update),
        };
        ensure!(
            serde_json::to_vec(&request)?.len() <= MAX_CONTROL,
            "preview input limit"
        );
        send(&mut self.input, &request)?;
        if let Some(data) = source {
            self.input.write_all(data)?;
            self.input.flush()?;
        }
        self.initial = false;
        let frame = receive::<Result<Frame, String>>(&mut self.output)?
            .context("preview worker stopped")?
            .map_err(anyhow::Error::msg)?;
        ensure!(frame.valid(), "invalid preview drawing");
        let mut layers = Vec::new();
        if Some(frame.texture) != retained {
            let len = frame
                .texture
                .layer_bytes()
                .context("invalid texture length")?;
            for _ in 0..frame.texture.layers {
                let mut pixels = vec![0; len];
                self.output.read_exact(&mut pixels)?;
                layers.push(pixels);
            }
        }
        Ok((frame, layers))
    }
}

impl Drop for SurfaceClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
