//! Control messages shared by the preview client and its isolated worker.
use nanobug_plugin_sdk::{preview::Update, view::ViewGrant};
use serde::{Deserialize, Serialize};

/// Only providers with a negotiated view contract accept the envelope.
/// Older providers require the exact serialized shape of an ordinary update.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum SurfaceInput {
    Negotiated { view: ViewGrant, update: Update },
    Legacy(Update),
}

impl SurfaceInput {
    pub fn update(&self) -> &Update {
        match self {
            Self::Negotiated { update, .. } | Self::Legacy(update) => update,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanobug_plugin_sdk::view::{ViewCapability, ViewContext};

    #[test]
    fn preview_worker_preserves_legacy_and_negotiated_control_messages() {
        let update = Update {
            viewport: [40., 20.],
            dpi: 1.,
            now: 0.,
            locale: "en".into(),
            extension: "csv".into(),
            embedded: true,
            events: Vec::new(),
            state: String::new(),
            retained: None,
            source_len: Some(0),
        };
        let legacy = serde_json::to_vec(&update).unwrap();
        let request: SurfaceInput = serde_json::from_slice(&legacy).unwrap();
        assert!(matches!(request, SurfaceInput::Legacy(_)));
        assert_eq!(serde_json::to_vec(&request).unwrap(), legacy);

        let view = ViewGrant {
            context: ViewContext::Diff,
            capabilities: [ViewCapability::CompareText].into(),
        };
        let request = SurfaceInput::Negotiated {
            view: view.clone(),
            update,
        };
        let wire = serde_json::to_vec(&request).unwrap();
        assert!(serde_json::from_slice::<Update>(&wire).is_err());
        let decoded: SurfaceInput = serde_json::from_slice(&wire).unwrap();
        assert_eq!(decoded.update().source_len, Some(0));
        assert!(matches!(decoded, SurfaceInput::Negotiated { view: actual, .. } if actual == view));
    }
}
