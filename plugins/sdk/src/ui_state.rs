//! Host-owned, project-scoped UI checkpoints; values never grant permission to execute actions.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Explicit package/host agreement for durable interactive-module state.
pub const CONTRACT: &str = "ui-state-1";
/// Maximum serialized checkpoint for one plugin/project/module slot.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Separate small navigation values from large immutable data without unbounded file counts.
pub const MAX_KEYS: usize = 64;

/// Delivered once on Open, including an empty map for a supported but uncached instance.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub values: BTreeMap<String, Value>,
}

/// Validate a bounded update; null deletes a key. The host also checks the merged slot size.
pub fn validate_patch(values: &BTreeMap<String, Value>) -> Result<(), String> {
    validate_keys(values)?;
    serde_json::to_writer(
        super::BudgetWriter {
            remaining: MAX_BYTES,
        },
        values,
    )
    .map_err(|_| "Plugin UI state exceeds its limit".into())
}

/// Validate identities when a canonical enclosing serialization has already bounded the values.
pub(crate) fn validate_keys(values: &BTreeMap<String, Value>) -> Result<(), String> {
    if values.len() > MAX_KEYS
        || values.keys().any(|key| {
            key.is_empty()
                || key.len() > 128
                || !key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        })
    {
        return Err("Invalid plugin UI state keys".into());
    }
    Ok(())
}
