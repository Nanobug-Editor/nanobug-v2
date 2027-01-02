//! Read-only file surfaces. The guest owns the drawing and the host clips it to the pane.
#[cfg(any(test, target_arch = "wasm32"))]
use crate::view::ViewGrant;
use serde::{Deserialize, Serialize};

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod guest;

/// A provider opts the exact opening in to its isolated surface entry point.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FilePreview {
    /// Versioned binary entry point exported by `export_preview!`.
    Surface { version: u32 },
}
pub const VERSION: u32 = 1;
pub const MAX_SOURCE: usize = 128 << 20;
pub const MAX_PIXELS: usize = 256 << 20;
pub const MAX_CONTROL: usize = 128 << 10;
pub const MAX_EVENTS: usize = 256;

impl FilePreview {
    pub fn validate(&self) -> bool {
        matches!(self, Self::Surface { version: VERSION })
    }
}

/// `[[commands]].preview` binds a local command to this module's focused surface.
/// Once a module declares one, the host no longer forwards physical keys to it.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Command {
    pub keys: Vec<String>,
    pub scope: Scope,
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[default]
    Both,
    Editor,
    Embedded,
}

impl Scope {
    pub fn accepts(self, embedded: bool) -> bool {
        self == Self::Both || (self == Self::Embedded) == embedded
    }
}

/// Input coordinates and wheel deltas are logical pixels relative to the clipped viewport.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Event {
    /// Legacy surfaces only. New providers should declare preview commands.
    Key(String),
    /// Authorized local command ID for this particular opening, never a key.
    Command(String),
    /// Effective labels for declared local commands. Empty lists mean unbound.
    Shortcuts(std::collections::BTreeMap<String, Vec<String>>),
    Wheel([f32; 2]),
    Press([f32; 2]),
    Drag([f32; 2]),
    Release,
}

/// One pane update. The first call for a document includes its immutable bytes separately.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub viewport: [f32; 2],
    pub dpi: f32,
    /// Monotonic seconds, independent of wall clock and presentation latency.
    pub now: f64,
    pub locale: String,
    pub extension: String,
    /// True for a read-only embedded resource supplied by another view.
    pub embedded: bool,
    pub events: Vec<Event>,
    /// Last pane-local guest state. The editor never interprets it.
    pub state: String,
    /// A matching texture can be drawn again without sending pixels.
    pub retained: Option<Texture>,
    /// Some only on initial delivery, including empty files.
    pub source_len: Option<usize>,
}

/// Decode both guest input formats without exposing transport details to plugin authors.
#[cfg(any(test, target_arch = "wasm32"))]
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum SurfaceInput {
    Negotiated { view: ViewGrant, update: Update },
    Legacy(Update),
}

#[cfg(any(test, target_arch = "wasm32"))]
impl SurfaceInput {
    fn into_parts(self) -> (Update, Option<ViewGrant>) {
        match self {
            Self::Negotiated { update, view } => (update, Some(view)),
            Self::Legacy(update) => (update, None),
        }
    }
}

/// The guest assigns a stable id to each immutable set of straight-alpha BGRA layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Texture {
    pub id: u64,
    pub size: [u32; 2],
    pub layers: u32,
}

impl Texture {
    /// Validate both atlas dimensions and aggregate memory before reading any pixel data.
    pub fn layer_bytes(self) -> Option<usize> {
        let [w, h] = self.size;
        if !(1..=16384).contains(&w)
            || !(1..=16384).contains(&h)
            || !(1..=512).contains(&self.layers)
        {
            return None;
        }
        let bytes = w as usize * h as usize * 4;
        (bytes <= MAX_PIXELS / self.layers as usize).then_some(bytes)
    }
}

/// A clipped draw command. Only the plugin chooses placement, layer, controls and timing.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub texture: Texture,
    pub layer: u32,
    /// Left, top, width, height, in viewport-local logical pixels.
    pub rect: [f32; 4],
    pub next_frame: bool,
    pub hint: String,
    pub state: String,
}

impl Frame {
    /// Bound geometry and guest-owned text before publication or native allocation.
    pub fn valid(&self) -> bool {
        self.texture.layer_bytes().is_some()
            && self.layer < self.texture.layers
            && self
                .rect
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 16_777_216.)
            && self.rect[2] > 0.
            && self.rect[3] > 0.
            && self.hint.len() <= 2048
            && !self.hint.contains(char::is_control)
            && self.state.len() <= 16384
    }
}

/// Guest output. Omit layers only when the texture matches the retained resource.
pub struct Drawing {
    pub frame: Frame,
    pub pixels: Vec<std::sync::Arc<Vec<u8>>>,
}

/// Export alongside `export_plugin!`. The runtime never instantiates arbitrary native imports.
#[macro_export]
macro_rules! export_preview {
    ($handler:path) => {
        $crate::export_preview!(@render |update, bytes, _| $handler(update, bytes));
    };
    ($handler:path, with_view) => {
        $crate::export_preview!(@render $handler);
    };
    (@render $handler:expr) => {
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub extern "C" fn nb_surface_alloc(len: u32) -> u32 {
            $crate::preview::guest::allocate(len)
        }
        #[cfg(target_arch = "wasm32")]
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nb_surface_v1(ptr: u32, len: u32, source: u32, size: u32) -> u64 {
            unsafe { $crate::preview::guest::render(ptr, len, source, size, $handler) }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn negotiated_preview_preserves_legacy_update_wire_shape() {
        use crate::view::{ViewCapability, ViewContext};
        let update = Update {
            viewport: [40., 20.],
            dpi: 1.,
            now: 0.,
            locale: "en".into(),
            extension: "csv".into(),
            embedded: true,
            events: vec![],
            state: String::new(),
            retained: None,
            source_len: Some(0),
        };
        let legacy = serde_json::to_vec(&update).unwrap();
        let input = serde_json::from_slice::<SurfaceInput>(&legacy).unwrap();
        let (decoded, grant) = input.into_parts();
        assert_eq!(serde_json::to_vec(&decoded).unwrap(), legacy);
        assert!(grant.is_none());
        let view = ViewGrant {
            context: ViewContext::Diff,
            capabilities: [ViewCapability::CompareText].into(),
        };
        let wire =
            serde_json::to_vec(&serde_json::json!({ "view": view, "update": update })).unwrap();
        let (decoded, grant) = serde_json::from_slice::<SurfaceInput>(&wire)
            .unwrap()
            .into_parts();
        assert_eq!(decoded.source_len, Some(0));
        assert_eq!(grant, Some(view));
        assert!(serde_json::from_slice::<Update>(&wire).is_err());
    }

    #[test]
    fn reject_invalid_dimensions_layers_and_overbudget_textures() {
        for (size, layers) in [
            ([0, 1], 1),
            ([1, 16385], 1),
            ([2, 2], 513),
            ([8192, 8192], 2),
            ([1, 1], 0),
        ] {
            assert_eq!(
                Texture {
                    id: 1,
                    size,
                    layers
                }
                .layer_bytes(),
                None
            );
        }
        assert_eq!(
            Texture {
                id: 1,
                size: [8192, 8192],
                layers: 1
            }
            .layer_bytes(),
            Some(MAX_PIXELS)
        );
    }
}
