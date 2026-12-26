//! Binary payloads stay outside JSON. Pinned buffers live until the next guest entry.
use super::*;
use std::{cell::RefCell, sync::Arc};

thread_local! {
    static PINNED: RefCell<Vec<Arc<Vec<u8>>>> = const { RefCell::new(Vec::new()) };
}

/// Allocate a bounded read-only input. The runtime releases it through nb_free.
pub fn allocate(len: u32) -> u32 {
    if len as usize > MAX_SOURCE {
        return 0;
    }
    Box::into_raw(vec![0u8; len as usize].into_boxed_slice()) as *mut u8 as u32
}

/// Rendering entry point supplied by the preview plugin.
type RenderHandler = fn(Update, Option<&[u8]>, Option<ViewGrant>) -> Result<Drawing, String>;

/// # Safety
/// Both regions must be live inputs created by the runtime using the module's allocators.
pub unsafe fn render(ptr: u32, len: u32, source: u32, size: u32, handler: RenderHandler) -> u64 {
    if ptr == 0 || len as usize > MAX_CONTROL || size as usize > MAX_SOURCE {
        return 0;
    }
    let control = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
    let Ok(input) = serde_json::from_slice::<SurfaceInput>(control) else {
        return 0;
    };
    let (update, view) = input.into_parts();
    let bytes = match update.source_len {
        Some(n) if n == size as usize && source != 0 => {
            Some(unsafe { std::slice::from_raw_parts(source as *const u8, n) })
        }
        None if size == 0 => None,
        _ => return 0,
    };
    PINNED.with(|p| p.borrow_mut().clear());
    let retained = update.retained;
    let result = handler(update, bytes, view).and_then(|drawing| {
        let Drawing { frame, pixels } = drawing;
        let texture = frame.texture;
        let expected = if retained == Some(texture) {
            0
        } else {
            texture.layers as usize
        };
        if !frame.valid()
            || pixels.len() != expected
            || pixels
                .iter()
                .any(|p| Some(p.len()) != texture.layer_bytes())
        {
            return Err("Invalid preview drawing".into());
        }
        let offsets: Vec<u32> = pixels.iter().map(|p| p.as_ptr() as u32).collect();
        PINNED.with(|p| p.replace(pixels));
        Ok((frame, offsets))
    });
    let Ok(out) = serde_json::to_vec(&result) else {
        return 0;
    };
    if out.len() > MAX_CONTROL {
        return 0;
    }
    let n = out.len() as u64;
    let address = Box::into_raw(out.into_boxed_slice()) as *mut u8 as u64;
    (address << 32) | n
}
