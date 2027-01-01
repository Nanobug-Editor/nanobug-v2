//! Negotiated UI transactions. The host authenticates ownership; guest data never names an owner.
pub use crate::panel;
pub use nanobug_ui_model::{
    CONTRACT, CheckState, NodeKind, NodeProps, NodePropsPatch, NodeSpec, Presentation, Property,
    ResourceChange, ResourceContent, ResourceKind, ResourceRef, ResourceSlot, RowEdit,
    SurfaceChange, SurfaceHandle, SurfaceUpdate, UiBatch, UiOp, UiPublisher, UiReceipt,
    UiTransaction, ViewGuard,
};

pub mod menu {
    pub use nanobug_ui_model::menu::{
        ContextMenu, MAX_MENU_DEPTH, MAX_MENU_ITEMS, MenuAnchor, MenuEntry, MenuKind, MenuLevel,
        MenuTree,
    };
}

pub mod reactive {
    pub use nanobug_ui_model::reactive::{Computed, Edit, Error, Read, State, batch};
}
use serde::{Deserialize, Serialize};

/// Register a bounded, complete Canvas scene. Unchanged resources can be rebound without decoding;
/// hits, drawing and verified package images advance together when this resource is accepted.
pub fn canvas_content(canvas: &crate::canvas::Canvas) -> Result<ResourceContent, String> {
    if !canvas.validate() {
        return Err("invalid Canvas declaration".into());
    }
    let encoded = serde_json::to_string(canvas).map_err(|error| error.to_string())?;
    if encoded.len() > 8 * 1024 * 1024 {
        return Err("canvas declaration budget exceeded".into());
    }
    Ok(ResourceContent::Canvas(std::sync::Arc::new(encoded)))
}

/// Host-granted openings, scoped to one module incarnation. A new session resets the publisher.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub contract: String,
    pub session: u64,
    pub surfaces: Vec<SurfaceHandle>,
    pub guards: Vec<ViewGuard>,
}

/// One atomic publication; presentation observation is opt-in, not an every-frame callback.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Publication {
    pub transaction: UiTransaction,
    #[serde(default)]
    pub observe_presented: bool,
}

/// Acceptance and physical presentation deliberately have different wire variants.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Notice {
    Receipt {
        receipt: UiReceipt,
    },
    Presentation {
        id: u64,
        observation: Presentation,
    },
    /// One requested resource-cleanup step under the unchanged ordinary execution budget.
    Maintenance,
    /// Capacity is available for one previously Busy transaction. This is not acceptance.
    Ready {
        id: u64,
    },
}

/// Gate both publishers before any legacy or new declaration can escape a negotiated invocation.
pub fn validate_output(grant: Option<&Grant>, output: &crate::Output) -> Result<(), String> {
    if output.ui_maintenance && grant.is_none_or(|grant| grant.contract != CONTRACT) {
        return Err("UI maintenance requires ui-update-1".into());
    }
    if output.ui.is_some() {
        if grant.is_none_or(|grant| grant.contract != CONTRACT) {
            return Err("UI publication requires ui-update-1".into());
        }
        if output.surface.is_some() || output.canvas_delta.is_some() {
            return Err("one active UI publisher per invocation".into());
        }
    } else if grant.is_some() && (output.surface.is_some() || output.canvas_delta.is_some()) {
        return Err("a negotiated UI publisher cannot silently fall back to legacy frames".into());
    }
    Ok(())
}
