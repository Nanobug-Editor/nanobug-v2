//! A source-scoped WASM lane. Files and texture layers never enter the JSON message queue.
use super::{Guest, compile};
use anyhow::{Context, Result, ensure};
use nanobug_plugin_sdk::preview::{Frame, MAX_CONTROL, MAX_EVENTS, MAX_SOURCE};
use nanobug_plugin_wire::{SurfaceInput, receive, send};
use std::{
    io::{BufRead, Write},
    path::Path,
};
use wasmtime::Engine;

/// Large file operations run outside ordinary interactive and background plugin budgets.
const MEMORY: usize = 1024 << 20;
const RENDER_FUEL: u64 = 32_000_000_000;

/// Run exactly one document per guest. Closing the pipe releases all retained WASM data.
pub(crate) fn serve(
    engine: &Engine,
    path: &Path,
    mut input: impl BufRead,
    mut out: impl Write,
) -> Result<()> {
    let module = compile(engine, path)?;
    let mut guest = Guest::new(engine, &module, 60_000_000, MEMORY)?;
    let mut first = true;
    while let Some(update) = receive::<SurfaceInput>(&mut input)? {
        ensure!(
            first == update.update().source_len.is_some(),
            "invalid source lifetime"
        );
        first = false;
        match draw(&mut guest, &update, &mut input) {
            Ok((frame, offsets)) => {
                send(&mut out, &Ok::<_, String>(&frame))?;
                let bytes = frame.texture.layer_bytes().unwrap();
                for offset in offsets {
                    let start = offset as usize;
                    out.write_all(&guest.memory.data(&guest.store)[start..start + bytes])?;
                }
                out.flush()?;
            }
            Err(error) => {
                send(
                    &mut out,
                    &Err::<Frame, _>(format!("{error:#}").chars().take(1024).collect::<String>()),
                )?;
                break;
            }
        }
    }
    Ok(())
}

/// Validate all guest ranges before sending a header or exposing any part of a failed frame.
fn draw(
    guest: &mut Guest,
    request: &SurfaceInput,
    input: &mut impl BufRead,
) -> Result<(Frame, Vec<u32>)> {
    let update = request.update();
    let control = serde_json::to_vec(request)?;
    ensure!(
        control.len() <= MAX_CONTROL && update.events.len() <= MAX_EVENTS,
        "preview control limit"
    );
    let n = update.source_len.unwrap_or(0);
    ensure!(n <= MAX_SOURCE, "preview source limit");
    let store = &mut guest.store;
    store.set_fuel(RENDER_FUEL)?;
    let alloc = guest
        .instance
        .get_typed_func::<i32, i32>(&mut *store, "nb_surface_alloc")?;
    let run = guest
        .instance
        .get_typed_func::<(i32, i32, i32, i32), i64>(&mut *store, "nb_surface_v1")?;
    let size = control.len() as i32;
    let ptr = guest.alloc.call(&mut *store, size)?;
    ensure!(ptr > 0, "preview control allocation failed");
    guest.memory.write(&mut *store, ptr as usize, &control)?;
    let data = if update.source_len.is_some() {
        let addr = alloc.call(&mut *store, n as i32)?;
        ensure!(addr > 0, "preview source allocation failed");
        let start = addr as usize;
        input.read_exact(
            guest
                .memory
                .data_mut(&mut *store)
                .get_mut(start..start + n)
                .context("invalid source buffer")?,
        )?;
        addr
    } else {
        0
    };
    let reply = run.call(&mut *store, (ptr, size, data, n as i32))? as u64;
    let (start, len) = ((reply >> 32) as usize, reply as u32 as usize);
    ensure!(len <= MAX_CONTROL && start != 0, "invalid preview output");
    let bytes = guest
        .memory
        .data(&*store)
        .get(start..start + len)
        .context("invalid output range")?;
    let (frame, offsets) = serde_json::from_slice::<Result<(Frame, Vec<u32>), String>>(bytes)?
        .map_err(anyhow::Error::msg)?;
    guest.free.call(&mut *store, (ptr, size))?;
    if data != 0 {
        guest.free.call(&mut *store, (data, n as i32))?;
    }
    guest.free.call(&mut *store, (start as i32, len as i32))?;
    let bytes = frame
        .texture
        .layer_bytes()
        .context("invalid preview texture")?;
    let count = if update.retained == Some(frame.texture) {
        0
    } else {
        frame.texture.layers as usize
    };
    ensure!(
        frame.valid() && offsets.len() == count,
        "invalid preview frame"
    );
    ensure!(
        offsets
            .iter()
            .all(|&p| p as usize + bytes <= guest.memory.data_size(&*store)),
        "invalid preview pixels"
    );
    Ok((frame, offsets))
}
