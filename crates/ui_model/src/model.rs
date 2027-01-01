//! Typed declarations and receipts; omitted patch fields retain their accepted values.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Authenticated by an in-memory adapter or runtime channel, never by a guest payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OwnerContext {
    pub id: u64,
    pub generation: u64,
}

impl OwnerContext {
    pub fn new(id: u64, generation: u64) -> Self {
        Self { id, generation }
    }
}

/// Granted for one opening of a surface within an authenticated owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceHandle {
    pub id: u64,
    pub opening: u64,
}

/// Stable semantic identity; large rows/documents remain dedicated resources.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Layout,
    Label,
    Button,
    Checkbox,
    List,
    Tree,
    Editor,
    Comparison,
    Terminal,
    Canvas,
    Image,
}

impl NodeKind {
    pub fn accepts_children(self) -> bool {
        self == Self::Layout
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Unchecked,
    Mixed,
    Checked,
}

/// Visual properties only: changing these cannot mutate a document or access a path.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct NodeProps {
    pub text: String,
    pub enabled: bool,
    pub selected: bool,
    pub checked: Option<CheckState>,
    pub action: Option<String>,
    /// Stable selected row identity for retained lists/trees; never an array index.
    pub selection: Option<String>,
}

impl Default for NodeProps {
    fn default() -> Self {
        Self {
            text: String::new(),
            enabled: true,
            selected: false,
            checked: None,
            action: None,
            selection: None,
        }
    }
}

/// Reset differs from Set(None); the containing Option distinguishes omission.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(tag = "op", content = "value", rename_all = "snake_case")]
pub enum Property<T> {
    Set(T),
    Reset,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct NodePropsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Property<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<Property<bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<Property<bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<Property<Option<CheckState>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<Property<Option<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<Property<Option<String>>>,
}

impl NodePropsPatch {
    pub(crate) fn apply(&self, props: &mut NodeProps) {
        fn put<T: Clone>(target: &mut T, patch: &Option<Property<T>>, default: T) {
            if let Some(patch) = patch {
                *target = match patch {
                    Property::Set(value) => value.clone(),
                    Property::Reset => default,
                };
            }
        }
        put(&mut props.text, &self.text, String::new());
        put(&mut props.enabled, &self.enabled, true);
        put(&mut props.selected, &self.selected, false);
        put(&mut props.checked, &self.checked, None);
        put(&mut props.action, &self.action, None);
        put(&mut props.selection, &self.selection, None);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NodeSpec {
    pub id: String,
    pub kind: NodeKind,
    #[serde(default)]
    pub props: NodeProps,
    #[serde(default)]
    pub children: Vec<NodeSpec>,
    #[serde(default)]
    pub resources: BTreeMap<ResourceSlot, ResourceRef>,
    #[serde(default, skip_serializing_if = "crate::RowStates::is_empty")]
    pub row_states: crate::RowStates,
}

impl NodeSpec {
    pub fn new(id: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            id: id.into(),
            kind,
            props: NodeProps::default(),
            children: Vec::new(),
            resources: BTreeMap::new(),
            row_states: crate::RowStates::default(),
        }
    }
    pub fn with_props(mut self, props: NodeProps) -> Self {
        self.props = props;
        self
    }
    pub fn with_children(mut self, children: Vec<NodeSpec>) -> Self {
        self.children = children;
        self
    }
    pub fn with_resource(mut self, slot: ResourceSlot, resource: ResourceRef) -> Self {
        self.resources.insert(slot, resource);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum UiOp {
    /// Splice immutable row data and bind its new version atomically. Other scenes keep the old data.
    PatchRows {
        node: String,
        base: ResourceRef,
        resource: ResourceRef,
        edits: Vec<RowEdit>,
    },
    /// Sparse state changes over the exact immutable row structure. Omission retains; Reset removes.
    PatchRowStates {
        node: String,
        rows_revision: u64,
        #[serde(deserialize_with = "decode_state_changes")]
        changes: BTreeMap<usize, Property<crate::panel::ListRowState>>,
    },
    Insert {
        parent: String,
        before: Option<String>,
        node: NodeSpec,
    },
    Remove {
        node: String,
    },
    Move {
        node: String,
        parent: String,
        before: Option<String>,
    },
    /// Explicit replacement retires local state even if the ID and kind happen to match.
    Replace {
        node: String,
        replacement: NodeSpec,
    },
    SetProps {
        node: String,
        patch: NodePropsPatch,
    },
    BindResource {
        node: String,
        slot: ResourceSlot,
        resource: ResourceRef,
    },
}

/// Conditions are checked against trusted current state, not values supplied by the publisher.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ViewGuard {
    pub stream: String,
    pub version: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SurfaceChange {
    Snapshot {
        root: NodeSpec,
    },
    Patch {
        base_sequence: u64,
        operations: Vec<UiOp>,
    },
    Hide,
    Dispose,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceUpdate {
    pub surface: SurfaceHandle,
    pub sequence: u64,
    #[serde(default)]
    pub guards: Vec<ViewGuard>,
    pub change: SurfaceChange,
}

/// Resource slots are validated against the node kind; they never encode host pointers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceSlot {
    Content,
    Presentation,
    Syntax,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    Text,
    Rows,
    Document,
    Comparison,
    Terminal,
    Canvas,
    Image,
    NativePanel,
    Frame,
    Syntax,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceRef {
    pub id: String,
    pub version: u64,
    pub kind: ResourceKind,
}

/// Managed resources can only be registered by a trusted adapter. Guest JSON cannot grant one.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum ResourceContent {
    Text(String),
    Rows(crate::panel::Rows),
    Document(std::sync::Arc<crate::panel::TextDocument>),
    Panel(std::sync::Arc<crate::panel::Panel>),
    /// Encoded SDK Canvas declaration; native assets are validated and decoded off the UI thread.
    Canvas(std::sync::Arc<String>),
    Managed {
        bytes: usize,
    },
}

/// Indexes are interpreted in order against the preceding edit's result; rows keep stable IDs.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RowEdit {
    pub at: usize,
    pub delete: usize,
    pub rows: Vec<crate::panel::Row>,
}

fn decode_state_changes<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<BTreeMap<usize, Property<crate::panel::ListRowState>>, D::Error> {
    let encoded = BTreeMap::<String, Property<crate::panel::ListRowState>>::deserialize(decoder)?;
    if encoded.len() > 100_000 {
        return Err(serde::de::Error::custom("row patch budget exceeded"));
    }
    encoded
        .into_iter()
        .map(|(key, value)| {
            let index: usize = key.parse().map_err(serde::de::Error::custom)?;
            if index >= 100_000 || index.to_string() != key {
                return Err(serde::de::Error::custom("invalid row index"));
            }
            Ok((index, value))
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResourceChange {
    Provide {
        resource: ResourceRef,
        content: ResourceContent,
    },
    Release {
        resource: ResourceRef,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub reference: ResourceRef,
    pub content: ResourceContent,
    pub bytes: usize,
    /// Trusted append provenance, never deserialized from a guest declaration.
    pub row_append: Option<(ResourceRef, usize)>,
}

/// An already validated host payload. Deliberately not deserializable from a plugin message.
/// The adapter retains the actual payload; the scene owns this versioned lifetime grant.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PreparedResource {
    pub reference: ResourceRef,
    pub bytes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UiTransaction {
    pub id: u64,
    pub surfaces: Vec<SurfaceUpdate>,
    #[serde(default)]
    pub resources: Vec<ResourceChange>,
}

impl UiTransaction {
    pub fn snapshot(id: u64, surface: SurfaceHandle, sequence: u64, root: NodeSpec) -> Self {
        Self {
            id,
            surfaces: vec![SurfaceUpdate {
                surface,
                sequence,
                guards: Vec::new(),
                change: SurfaceChange::Snapshot { root },
            }],
            resources: Vec::new(),
        }
    }
}

/// Accepted acknowledges the logical baseline only. Presentation is observed separately.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum UiReceipt {
    Accepted {
        id: u64,
        surfaces: Vec<(SurfaceHandle, u64)>,
    },
    Duplicate {
        id: u64,
        surfaces: Vec<(SurfaceHandle, u64)>,
    },
    NeedSnapshot {
        id: u64,
        surface: SurfaceHandle,
        accepted: u64,
    },
    Stale {
        id: u64,
    },
    Rejected {
        id: u64,
        reason: String,
    },
    Busy {
        id: u64,
    },
}

impl UiReceipt {
    /// Correlate a receipt without interpreting acceptance as painting or persistence.
    pub fn id(&self) -> u64 {
        match self {
            Self::Accepted { id, .. }
            | Self::Duplicate { id, .. }
            | Self::NeedSnapshot { id, .. }
            | Self::Stale { id }
            | Self::Rejected { id, .. }
            | Self::Busy { id } => *id,
        }
    }
}
