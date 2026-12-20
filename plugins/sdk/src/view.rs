//! View contracts are independent of file types, module identities and repository permissions.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Chosen by the host for each view, including multiple views of one document.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewContext {
    Editor,
    Preview,
    Diff,
    Merge,
    Embedded,
}

impl ViewContext {
    /// Comparison sources must keep their text identities even when a viewer claims the extension.
    pub fn is_comparison(self) -> bool {
        matches!(self, Self::Diff | Self::Merge)
    }
}

/// Display features that may be requested from a host-owned viewport.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewCapability {
    SyntaxHighlight,
    Diagnostics,
    Split,
    SoftWrap,
    Folding,
    CustomScroll,
    FilePreview,
    ReplaceText,
    /// Render an immutable text comparison snapshot in the assigned rectangle.
    CompareText,
}

/// Optional module manifest declaration. Missing declarations retain the legacy wire format.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ViewRequest {
    pub contexts: BTreeSet<ViewContext>,
    pub capabilities: BTreeSet<ViewCapability>,
}

/// The effective features for one binding. This grants no document or filesystem access.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ViewGrant {
    pub context: ViewContext,
    pub capabilities: BTreeSet<ViewCapability>,
}
