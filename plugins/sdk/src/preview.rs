//! Declarative file views rendered by the host in ordinary editor tabs.

use serde::{Deserialize, Serialize};

/// A read-only presentation of the exact file supplied in a Preview request.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FilePreview {
    /// Decode the local image and provide native zoom, pan and reset controls.
    Image {
        /// Desired initial short edge in logical pixels, capped by the viewport fit.
        minimum_short_edge: f32,
    },
}

impl FilePreview {
    /// Reject non-finite or excessive dimensions before native layout consumes the policy.
    pub fn validate(&self) -> bool {
        match self {
            Self::Image { minimum_short_edge } => {
                minimum_short_edge.is_finite() && (1.0..=4096.0).contains(minimum_short_edge)
            }
        }
    }
}
