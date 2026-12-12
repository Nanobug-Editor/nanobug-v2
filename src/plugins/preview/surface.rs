//! Host side of the read-only surface lane. All calls and pipe I/O run off the UI thread.
use super::super::{
    package::{InstallStore, Release},
    pipe::runtime_path,
};
use anyhow::{Context, Result, ensure};
use nanobug_plugin_wire::{receive, send};
use nanobug_plugin_sdk::{preview::{Frame, MAX_CONTROL, MAX_EVENTS, MAX_SOURCE, Update}};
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
    /// Apply the same manifest filter to embedded snapshots and opened files.
    pub fn accepts_snapshot(&self, path: &Path) -> bool {
        self.release.manifest.modules.iter().any(|m| {
            m.id == self.module
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|format| m.document_filetypes.contains(format))
        })
    }

    /// Start an import-free instance of the exact package that owns the current grant.
    pub fn connect(&self) -> Result<SurfaceClient> {
        let module = self
            .release
            .manifest
            .modules
            .iter()
            .find(|m| m.id == self.module)
            .context("missing surface module")?;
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
        })
    }
}

/// Serialized access to a single immutable source. Each view keeps its opaque state separately.
pub struct SurfaceClient {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    initial: bool,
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
            update.source_len.unwrap_or_default() <= MAX_SOURCE,
            "preview exceeds 128 MiB"
        );
        ensure!(
            update.events.len() <= MAX_EVENTS && serde_json::to_vec(&update)?.len() <= MAX_CONTROL,
            "preview input limit"
        );
        send(&mut self.input, &update)?;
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
        if Some(frame.texture) != update.retained {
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
