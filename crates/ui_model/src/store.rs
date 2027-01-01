//! Accepted scenes are immutable. Validation works on a candidate and never edits the baseline.

use crate::structure::{find, find_mut};
use crate::*;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Weak},
};

/// An accepted declaration, independent from the renderer's currently displayed epoch.
#[derive(Clone, Debug)]
pub struct SurfaceScene {
    pub sequence: u64,
    pub root: NodeSpec,
    pub hidden: bool,
    resources: BTreeMap<ResourceRef, Arc<Resource>>,
    instances: BTreeMap<String, (NodeKind, u64)>,
}

impl SurfaceScene {
    /// Stable local-state key. Explicit replacement or a kind change allocates a new instance.
    pub fn instance(&self, id: &str) -> Option<u64> {
        self.instances.get(id).map(|(_, instance)| *instance)
    }
    pub fn node(&self, id: &str) -> Option<&NodeSpec> {
        find(&self.root, id)
    }
    /// Retained scenes pin their own resource versions after the publisher releases them.
    pub fn resource(&self, reference: &ResourceRef) -> Option<&Arc<Resource>> {
        self.resources.get(reference)
    }
}

/// The receipt needed to recognize an identical retry of an accepted transaction.
struct AcceptedTransaction {
    id: u64,
    fingerprint: [u8; 32],
    surfaces: Vec<(SurfaceHandle, u64)>,
}

#[derive(Default)]
struct Owner {
    openings: BTreeMap<u64, u64>,
    scenes: BTreeMap<SurfaceHandle, Arc<SurfaceScene>>,
    guards: BTreeMap<String, u64>,
    resources: BTreeMap<ResourceRef, Arc<Resource>>,
    /// A released version cannot be rebound to different content, even after frames retire.
    versions: BTreeMap<String, (u64, ResourceKind)>,
    /// Release removes a publisher binding; scenes and paint leases keep consuming the same budget.
    retained: BTreeMap<ResourceRef, Weak<Resource>>,
    dedupe: VecDeque<AcceptedTransaction>,
}

/// Pure reconciliation and authorization state shared by host and runtime adapters.
#[derive(Default)]
pub struct SceneStore {
    owners: BTreeMap<OwnerContext, Owner>,
    next_opening: u64,
    next_instance: u64,
}

impl SceneStore {
    /// The trusted adapter grants a new opening. Repeated calls retain the same live handle.
    pub fn open(&mut self, owner: OwnerContext, id: u64) -> Result<SurfaceHandle, String> {
        if owner.generation == 0 {
            return Err("owner generation must be nonzero".into());
        }
        let state = self.owners.entry(owner).or_default();
        if let Some(&opening) = state.openings.get(&id) {
            return Ok(SurfaceHandle { id, opening });
        }
        if state.openings.len() >= 128 {
            return Err("owner surface capacity exceeded".into());
        }
        self.next_opening = self
            .next_opening
            .checked_add(1)
            .ok_or("opening exhausted")?;
        state.openings.insert(id, self.next_opening);
        Ok(SurfaceHandle {
            id,
            opening: self.next_opening,
        })
    }

    pub fn surface(
        &self,
        owner: OwnerContext,
        surface: SurfaceHandle,
    ) -> Option<&Arc<SurfaceScene>> {
        self.owners.get(&owner)?.scenes.get(&surface)
    }

    pub fn resource(&self, owner: OwnerContext, reference: &ResourceRef) -> Option<&Arc<Resource>> {
        self.owners.get(&owner)?.resources.get(reference)
    }

    /// Independent request streams, document versions and layout guards share exact-match semantics.
    pub fn set_guard(&mut self, owner: OwnerContext, stream: String, version: u64) {
        if let Some(state) = self.owners.get_mut(&owner) {
            state.guards.insert(stream, version);
        }
    }

    /// Invalid entries, resource changes and surfaces leave all prior baselines untouched.
    pub fn apply(&mut self, owner: OwnerContext, transaction: &UiTransaction) -> UiReceipt {
        self.apply_prepared(owner, transaction, &[])
    }

    /// Host grants and the visual declaration share one validation/commit boundary. A rejected
    /// candidate never consumes a resource version and can be corrected and retried safely.
    pub fn apply_prepared(
        &mut self,
        owner: OwnerContext,
        transaction: &UiTransaction,
        prepared: &[PreparedResource],
    ) -> UiReceipt {
        self.apply_checked(owner, transaction, prepared, |_| Ok(()))
    }

    /// The adapter validates and prepares its supported components before any candidate is committed.
    /// It sees the entire resulting owner scene, so a multi-surface failure cannot publish partly.
    pub fn apply_checked(
        &mut self,
        owner: OwnerContext,
        transaction: &UiTransaction,
        prepared: &[PreparedResource],
        prepare: impl FnOnce(&BTreeMap<SurfaceHandle, Arc<SurfaceScene>>) -> Result<(), String>,
    ) -> UiReceipt {
        let id = transaction.id;
        let reject = |reason: &str| UiReceipt::Rejected {
            id,
            reason: reason.into(),
        };
        let Some(state) = self.owners.get_mut(&owner) else {
            return UiReceipt::Stale { id };
        };
        if let Err(reason) = preflight(transaction, prepared) {
            return reject(reason);
        }
        let fingerprint = crate::fingerprint::transaction(&(transaction, prepared));
        if let Some(previous) = state.dedupe.iter().find(|entry| entry.id == id) {
            return if previous.fingerprint == fingerprint {
                UiReceipt::Duplicate {
                    id,
                    surfaces: previous.surfaces.clone(),
                }
            } else {
                reject("transaction id reused with different content")
            };
        }
        if id == 0 || transaction.surfaces.is_empty() || transaction.surfaces.len() > 64 {
            return reject("invalid transaction size or identity");
        }
        if transaction.resources.len() > 4096 {
            return reject("resource count exceeded");
        }
        let mut resources = state.resources.clone();
        let mut versions = state.versions.clone();
        let mut resource_bytes = 0usize;
        for grant in prepared {
            if let Err(reason) = provide(
                &mut resources,
                &mut versions,
                &grant.reference,
                &ResourceContent::Managed { bytes: grant.bytes },
            ) {
                return reject(reason);
            }
        }
        for change in &transaction.resources {
            match change {
                ResourceChange::Provide { resource, content } => {
                    if resource.id.is_empty() || resource.id.len() > 256 || resource.version == 0 {
                        return reject("invalid resource identity");
                    }
                    let size = match content_bytes(resource, content) {
                        Ok(size) => size,
                        Err(reason) => return reject(reason),
                    };
                    resource_bytes = resource_bytes.saturating_add(size);
                    if resource_bytes > 16 * 1024 * 1024 {
                        return reject("resource kind or budget invalid");
                    }
                    if let Err(reason) = provide(&mut resources, &mut versions, resource, content) {
                        return reject(reason);
                    }
                }
                ResourceChange::Release { resource } => {
                    resources.remove(resource);
                }
            }
        }
        let retained_bytes = retained_charge(resources.values());
        if resources.len() > 4096 || versions.len() > 4096 || retained_bytes > 64 * 1024 * 1024 {
            return reject("owner resource budget exceeded");
        }
        let mut seen = BTreeSet::new();
        let mut candidates = Vec::new();
        let mut next_instance = self.next_instance;
        for update in &transaction.surfaces {
            if !seen.insert(update.surface) {
                return reject("surface repeated in transaction");
            }
            if state.openings.get(&update.surface.id) != Some(&update.surface.opening) {
                return UiReceipt::Stale { id };
            }
            if update
                .guards
                .iter()
                .any(|guard| state.guards.get(&guard.stream) != Some(&guard.version))
            {
                return UiReceipt::Stale { id };
            }
            let current = state.scenes.get(&update.surface);
            let sequence = current.map_or(0, |scene| scene.sequence);
            if update.sequence <= sequence || (sequence == 0 && update.sequence != 1) {
                return reject("sequence must advance without wrapping; first snapshot is 1");
            }
            let mut retired = BTreeSet::new();
            let mut candidate = match &update.change {
                SurfaceChange::Snapshot { root } => SurfaceScene {
                    sequence: update.sequence,
                    root: root.clone(),
                    hidden: false,
                    resources: BTreeMap::new(),
                    instances: BTreeMap::new(),
                },
                SurfaceChange::Patch {
                    base_sequence,
                    operations,
                } => {
                    if *base_sequence != sequence || current.is_none() {
                        return UiReceipt::NeedSnapshot {
                            id,
                            surface: update.surface,
                            accepted: sequence,
                        };
                    }
                    if operations.len() > 4096 {
                        return reject("operation budget exceeded");
                    }
                    let mut scene = current.unwrap().as_ref().clone();
                    for op in operations {
                        match op {
                            UiOp::PatchRows {
                                node,
                                base,
                                resource,
                                edits,
                            } => {
                                let Some(target) = find_mut(&mut scene.root, node) else {
                                    return reject("unknown row patch target");
                                };
                                if target.resources.get(&ResourceSlot::Content) != Some(base)
                                    || base.kind != ResourceKind::Rows
                                    || resource.kind != ResourceKind::Rows
                                    || resource.id != base.id
                                    || resource.version <= base.version
                                {
                                    return reject("row patch baseline or new version mismatch");
                                }
                                let Some(previous) =
                                    resources.get(base).or_else(|| scene.resources.get(base))
                                else {
                                    return reject("missing row patch baseline");
                                };
                                let ResourceContent::Rows(previous_rows) = &previous.content else {
                                    return reject("row patch needs row data");
                                };
                                let old_len = previous_rows.len();
                                let mut rows = previous_rows.clone();
                                for edit in edits {
                                    let Some(end) = edit
                                        .at
                                        .checked_add(edit.delete)
                                        .filter(|end| *end <= rows.len())
                                    else {
                                        return reject("row splice is outside baseline");
                                    };
                                    if rows
                                        .len()
                                        .saturating_sub(edit.delete)
                                        .saturating_add(edit.rows.len())
                                        > 100_000
                                    {
                                        return reject("row count budget exceeded");
                                    }
                                    rows.splice(edit.at, end, &edit.rows);
                                }
                                // Preserve state by stable row ID across structural changes.
                                if !target.row_states.is_empty() {
                                    let previous_states: BTreeMap<_, _> = target
                                        .row_states
                                        .iter()
                                        .filter_map(|(index, state)| {
                                            previous_rows
                                                .get(*index)
                                                .map(|row| (row.id.as_str(), state.clone()))
                                        })
                                        .collect();
                                    target.row_states = RowStates::from_map(
                                        rows.iter()
                                            .enumerate()
                                            .filter_map(|(index, row)| {
                                                previous_states
                                                    .get(row.id.as_str())
                                                    .map(|state| (index, state.clone()))
                                            })
                                            .collect(),
                                    );
                                }
                                if let Err(reason) = provide(
                                    &mut resources,
                                    &mut versions,
                                    resource,
                                    &ResourceContent::Rows(rows),
                                ) {
                                    return reject(reason);
                                }
                                if edits.len() == 1
                                    && edits[0].at == old_len
                                    && edits[0].delete == 0
                                {
                                    Arc::make_mut(resources.get_mut(resource).unwrap())
                                        .row_append = Some((base.clone(), old_len));
                                }
                                target
                                    .resources
                                    .insert(ResourceSlot::Content, resource.clone());
                            }
                            UiOp::PatchRowStates {
                                node,
                                rows_revision,
                                changes,
                            } => {
                                let Some(target) = find_mut(&mut scene.root, node) else {
                                    return reject("unknown row state target");
                                };
                                let Some(reference) = target
                                    .resources
                                    .get(&ResourceSlot::Content)
                                    .filter(|reference| {
                                        reference.kind == ResourceKind::Rows
                                            && reference.version == *rows_revision
                                    })
                                else {
                                    return reject("row structure baseline mismatch");
                                };
                                let Some(resource) = resources
                                    .get(reference)
                                    .or_else(|| scene.resources.get(reference))
                                else {
                                    return reject("missing row resource");
                                };
                                let ResourceContent::Rows(rows) = &resource.content else {
                                    return reject("row state target requires rows");
                                };
                                target.row_states = match target
                                    .row_states
                                    .patched_with(|index| rows.get(index), changes)
                                {
                                    Ok(states) => states,
                                    Err(reason) => return reject(reason),
                                };
                            }
                            UiOp::SetProps { node, patch } => {
                                let Some(target) = find_mut(&mut scene.root, node) else {
                                    return reject("unknown node");
                                };
                                patch.apply(&mut target.props);
                            }
                            UiOp::BindResource {
                                node,
                                slot,
                                resource,
                            } => {
                                let Some(target) = find_mut(&mut scene.root, node) else {
                                    return reject("unknown resource target");
                                };
                                target.resources.insert(*slot, resource.clone());
                            }
                            _ => {
                                if let Err(reason) =
                                    crate::structure::apply(&mut scene.root, op, &mut retired)
                                {
                                    return reject(reason);
                                }
                            }
                        }
                    }
                    scene
                }
                SurfaceChange::Hide | SurfaceChange::Dispose => {
                    let Some(current) = current else {
                        return UiReceipt::NeedSnapshot {
                            id,
                            surface: update.surface,
                            accepted: 0,
                        };
                    };
                    let mut scene = current.as_ref().clone();
                    scene.hidden = true;
                    scene
                }
            };
            candidate.sequence = update.sequence;
            if let Err(error) = validate(&candidate.root, &mut BTreeSet::new(), 0) {
                return reject(error);
            }
            let mut bindings = BTreeMap::new();
            if let Err(error) = bind(
                &candidate.root,
                &resources,
                &candidate.resources,
                &mut bindings,
            ) {
                return reject(error);
            }
            candidate.resources = bindings;
            candidate.instances.clear();
            let mut stack = vec![&candidate.root];
            while let Some(node) = stack.pop() {
                let retained = current
                    .filter(|_| !retired.contains(&node.id))
                    .and_then(|scene| scene.instances.get(&node.id))
                    .filter(|(kind, _)| *kind == node.kind)
                    .map(|(_, instance)| *instance);
                let instance = match retained {
                    Some(id) => id,
                    None => {
                        let Some(id) = next_instance.checked_add(1) else {
                            return reject("instance identity exhausted");
                        };
                        next_instance = id;
                        id
                    }
                };
                candidate
                    .instances
                    .insert(node.id.clone(), (node.kind, instance));
                stack.extend(&node.children);
            }
            candidates.push((
                update.surface,
                Arc::new(candidate),
                matches!(update.change, SurfaceChange::Dispose),
            ));
        }
        if resources.len() > 4096
            || versions.len() > 4096
            || retained_charge(resources.values()) > 64 * 1024 * 1024
        {
            return reject("owner resource budget exceeded");
        }
        let accepted: Vec<_> = candidates
            .iter()
            .map(|(surface, scene, _)| (*surface, scene.sequence))
            .collect();
        let mut resulting = state.scenes.clone();
        for (surface, scene, disposed) in &candidates {
            if *disposed {
                resulting.remove(surface);
            } else {
                resulting.insert(*surface, scene.clone());
            }
        }
        state
            .retained
            .retain(|_, resource| resource.strong_count() > 0);
        let mut retained: BTreeMap<_, _> = state
            .retained
            .iter()
            .filter_map(|(key, value)| value.upgrade().map(|value| (key.clone(), value)))
            .collect();
        retained.extend(
            resources
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        for scene in resulting.values() {
            retained.extend(
                scene
                    .resources
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
        }
        if retained.len() > 4096 || retained_charge(retained.values()) > 64 * 1024 * 1024 {
            return reject("owner retained resource budget exceeded");
        }
        if let Err(reason) = prepare(&resulting) {
            return UiReceipt::Rejected { id, reason };
        }
        for (surface, scene, disposed) in candidates {
            if disposed {
                state.scenes.remove(&surface);
                state.openings.remove(&surface.id);
            } else {
                state.scenes.insert(surface, scene);
            }
        }
        state.resources = resources;
        state.retained = retained
            .into_iter()
            .map(|(key, value)| (key, Arc::downgrade(&value)))
            .collect();
        state.versions = versions;
        self.next_instance = next_instance;
        state.dedupe.push_back(AcceptedTransaction {
            id: transaction.id,
            fingerprint,
            surfaces: accepted.clone(),
        });
        if state.dedupe.len() > 256 {
            state.dedupe.pop_front();
        }
        UiReceipt::Accepted {
            id,
            surfaces: accepted,
        }
    }

    /// Teardown invalidates every opening and pending stream of one authenticated incarnation.
    pub fn close_owner(&mut self, owner: OwnerContext) {
        self.owners.remove(&owner);
    }
}

/// Size and depth are bounded before hashing or cloning a publisher-controlled declaration.
fn preflight(tx: &UiTransaction, prepared: &[PreparedResource]) -> Result<(), &'static str> {
    let mut row_bytes = 0usize;
    if tx.id == 0
        || tx.surfaces.is_empty()
        || tx.surfaces.len() > 64
        || tx.resources.len() + prepared.len() > 4096
    {
        return Err("transaction budget exceeded");
    }
    for update in &tx.surfaces {
        if update.guards.len() > 64 || update.guards.iter().any(|guard| guard.stream.len() > 256) {
            return Err("guard budget exceeded");
        }
        match &update.change {
            SurfaceChange::Snapshot { root } => validate(root, &mut BTreeSet::new(), 0)?,
            SurfaceChange::Patch { operations, .. } => {
                if operations.len() > 4096 {
                    return Err("operation budget exceeded");
                }
                for op in operations {
                    match op {
                        UiOp::PatchRows { node, base, resource, edits } => {
                            if node.len() > 256 || edits.len() > 1024 || edits.iter().any(|edit| edit.rows.len()>100_000 || edit.at>100_000 || edit.delete>100_000) { return Err("row edit budget exceeded"); }
                            resource_identity(base)?;
                            resource_identity(resource)?;
                            row_bytes = row_bytes.saturating_add(bounded_size(edits)?);
                            if row_bytes > 16*1024*1024 { return Err("row edit transfer budget exceeded"); }
                        }
                        UiOp::PatchRowStates { node, changes, .. } => {
                            if node.len() > 256 || changes.len() > 100_000 || changes.iter().any(|(index, change)|
                                *index >= 100_000 || matches!(change, Property::Set(state) if state.decoration.as_ref().is_some_and(|text| text.len() > 256))) {
                                return Err("row patch budget exceeded");
                            }
                        }
                        UiOp::Insert { parent, before, node } => {
                            if parent.len() > 256 || before.as_ref().is_some_and(|id| id.len() > 256) { return Err("identity budget exceeded"); }
                            validate(node, &mut BTreeSet::new(), 0)?;
                        }
                        UiOp::Replace { node, replacement } => {
                            if node.len() > 256 { return Err("identity budget exceeded"); }
                            validate(replacement, &mut BTreeSet::new(), 0)?;
                        }
                        UiOp::Remove { node } => if node.len() > 256 { return Err("identity budget exceeded"); },
                        UiOp::Move { node, parent, before } => {
                            if node.len() > 256 || parent.len() > 256 || before.as_ref().is_some_and(|id| id.len() > 256) { return Err("identity budget exceeded"); }
                        }
                        UiOp::SetProps { node, patch } => {
                            let mut props = NodeProps::default();
                            patch.apply(&mut props);
                            if node.len() > 256
                                || props.text.len() > 8192
                                || props
                                    .action
                                    .as_ref()
                                    .is_some_and(|action| action.len() > 256)
                            {
                                return Err("property budget exceeded");
                            }
                        }
                        UiOp::BindResource { node, resource, .. } => {
                            if node.len() > 256 {
                                return Err("node identity budget exceeded");
                            }
                            resource_identity(resource)?;
                        }
                    }
                }
            }
            SurfaceChange::Hide | SurfaceChange::Dispose => {}
        }
    }
    let mut bytes = row_bytes;
    for grant in prepared {
        resource_identity(&grant.reference)?;
        bytes = bytes.saturating_add(grant.bytes);
    }
    for change in &tx.resources {
        match change {
            ResourceChange::Provide { resource, content } => {
                resource_identity(resource)?;
                bytes = bytes.saturating_add(content_bytes(resource, content)?);
            }
            ResourceChange::Release { resource } => resource_identity(resource)?,
        }
    }
    if bytes > 16 * 1024 * 1024 {
        return Err("resource transfer budget exceeded");
    }
    Ok(())
}

/// Bound guest resources before hashing or allocation; complex component context is checked by its adapter.
fn content_bytes(
    reference: &ResourceRef,
    content: &ResourceContent,
) -> Result<usize, &'static str> {
    match content {
        ResourceContent::Canvas(encoded) if reference.kind == ResourceKind::Canvas => {
            if encoded.len() > 8 * 1024 * 1024 {
                return Err("canvas declaration budget exceeded");
            }
            Ok(encoded.len())
        }
        ResourceContent::Text(text) if reference.kind == ResourceKind::Text => Ok(text.len()),
        ResourceContent::Rows(rows) if reference.kind == ResourceKind::Rows => {
            if rows.len() > 100_000 {
                return Err("row count budget exceeded");
            }
            let mut ids = BTreeSet::new();
            if rows.iter().any(|row| {
                row.id.is_empty()
                    || row.id.len() > 8192
                    || row.depth > 128
                    || !ids.insert(row.id.as_str())
            }) {
                return Err("invalid or repeated row identity");
            }
            if rows.encoded_bytes() > 64 * 1024 * 1024 {
                Err("resource budget exceeded")
            } else {
                Ok(rows.encoded_bytes())
            }
        }
        ResourceContent::Panel(panel) if reference.kind == ResourceKind::NativePanel => {
            panel
                .validate_template()
                .map_err(|_| "invalid native layout declaration")?;
            bounded_size(panel)
        }
        ResourceContent::Document(document) if reference.kind == ResourceKind::Document => {
            let panel = crate::panel::Panel {
                id: "document".into(),
                layout: crate::panel::Layout::Pane {
                    id: "document".into(),
                },
                panes: vec![crate::panel::Pane {
                    id: "document".into(),
                    title: String::new(),
                    on_focus: None,
                    bindings: vec![],
                    content: crate::panel::Content::Text {
                        document: document.clone().into(),
                    },
                }],
                ..Default::default()
            };
            if document.retain_content {
                return Err("document resource must contain complete content");
            }
            panel.validate().map_err(|_| "invalid document resource")?;
            bounded_size(document)
        }
        _ => Err("resource kind mismatch or unauthorized managed resource"),
    }
}

fn bounded_size(value: &impl serde::Serialize) -> Result<usize, &'static str> {
    bounded_size_with_limit(value, 16 * 1024 * 1024)
}

fn bounded_size_with_limit(
    value: &impl serde::Serialize,
    limit: usize,
) -> Result<usize, &'static str> {
    struct Counter(usize, usize);
    impl std::io::Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self.0.saturating_add(bytes.len());
            if self.0 > self.1 {
                return Err(std::io::Error::other("resource budget"));
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Counter(0, limit);
    serde_json::to_writer(&mut count, value).map_err(|_| "resource budget exceeded")?;
    Ok(count.0)
}

fn resource_identity(reference: &ResourceRef) -> Result<(), &'static str> {
    if reference.id.is_empty() || reference.id.len() > 256 || reference.version == 0 {
        Err("invalid resource identity")
    } else {
        Ok(())
    }
}

fn provide(
    resources: &mut BTreeMap<ResourceRef, Arc<Resource>>,
    versions: &mut BTreeMap<String, (u64, ResourceKind)>,
    reference: &ResourceRef,
    content: &ResourceContent,
) -> Result<(), &'static str> {
    resource_identity(reference)?;
    if let Some(old) = resources.get(reference) {
        return if old.content == *content {
            Ok(())
        } else {
            Err("immutable resource changed")
        };
    }
    if versions
        .get(&reference.id)
        .is_some_and(|&(version, kind)| reference.version <= version || reference.kind != kind)
    {
        return Err("released or incompatible resource version reused");
    }
    versions.insert(reference.id.clone(), (reference.version, reference.kind));
    resources.insert(
        reference.clone(),
        Arc::new(Resource {
            row_append: None,
            reference: reference.clone(),
            content: content.clone(),
            bytes: match content {
                ResourceContent::Managed { bytes } => *bytes,
                _ => content_bytes(reference, content)?,
            },
        }),
    );
    Ok(())
}

fn bind(
    node: &NodeSpec,
    available: &BTreeMap<ResourceRef, Arc<Resource>>,
    retained: &BTreeMap<ResourceRef, Arc<Resource>>,
    bound: &mut BTreeMap<ResourceRef, Arc<Resource>>,
) -> Result<(), &'static str> {
    for (slot, reference) in &node.resources {
        let compatible = match slot {
            ResourceSlot::Syntax => {
                reference.kind == ResourceKind::Syntax
                    && matches!(node.kind, NodeKind::Editor | NodeKind::Comparison)
            }
            ResourceSlot::Presentation => {
                (matches!(
                    reference.kind,
                    ResourceKind::Comparison | ResourceKind::Frame
                ) && matches!(node.kind, NodeKind::Editor | NodeKind::Comparison))
                    || reference.kind == ResourceKind::Frame
                        && matches!(
                            node.kind,
                            NodeKind::Image | NodeKind::Canvas | NodeKind::Terminal
                        )
            }
            ResourceSlot::Content => match node.kind {
                NodeKind::Layout => matches!(
                    reference.kind,
                    ResourceKind::NativePanel | ResourceKind::Frame
                ),
                NodeKind::List | NodeKind::Tree => reference.kind == ResourceKind::Rows,
                NodeKind::Editor | NodeKind::Comparison => matches!(
                    reference.kind,
                    ResourceKind::Text | ResourceKind::Document | ResourceKind::Comparison
                ),
                NodeKind::Terminal => reference.kind == ResourceKind::Terminal,
                NodeKind::Canvas => reference.kind == ResourceKind::Canvas,
                NodeKind::Image => reference.kind == ResourceKind::Image,
                _ => false,
            },
        };
        if !compatible {
            return Err("resource incompatible with node slot");
        }
        let resource = available
            .get(reference)
            .or_else(|| retained.get(reference))
            .ok_or("resource version unavailable or unauthorized")?;
        if let ResourceContent::Rows(rows) = &resource.content {
            node.row_states.validate_with(|index| rows.get(index))?;
        }
        bound.insert(reference.clone(), Arc::clone(resource));
    }
    for child in &node.children {
        bind(child, available, retained, bound)?;
    }
    Ok(())
}

fn validate(node: &NodeSpec, ids: &mut BTreeSet<String>, depth: usize) -> Result<(), &'static str> {
    if depth > 64
        || ids.len() >= 4096
        || node.id.is_empty()
        || node.id.len() > 256
        || !ids.insert(node.id.clone())
    {
        return Err("invalid node identity or tree budget");
    }
    if !node.kind.accepts_children() && !node.children.is_empty() {
        return Err("leaf cannot own children");
    }
    if !node.row_states.is_empty() && !matches!(node.kind, NodeKind::List | NodeKind::Tree) {
        return Err("row states require a list or tree");
    }
    if node.props.text.len() > 8192
        || node
            .props
            .selection
            .as_ref()
            .is_some_and(|id| id.len() > 256)
        || node
            .props
            .action
            .as_ref()
            .is_some_and(|action| action.is_empty() || action.len() > 256)
    {
        return Err("property budget exceeded");
    }
    if node.props.checked.is_some() && node.kind != NodeKind::Checkbox {
        return Err("checkbox state on incompatible node");
    }
    for child in &node.children {
        validate(child, ids, depth + 1)?;
    }
    Ok(())
}

/// Shared row pages are charged once across resource versions; independent resources still add.
fn retained_charge<'a>(resources: impl Iterator<Item = &'a Arc<Resource>>) -> usize {
    let mut pages = BTreeMap::new();
    let mut bytes = 0usize;
    for resource in resources {
        if let ResourceContent::Rows(rows) = &resource.content {
            pages.extend(rows.charges());
        } else {
            bytes = bytes.saturating_add(resource.bytes);
        }
    }
    bytes.saturating_add(pages.values().sum::<usize>())
}

#[cfg(test)]
mod page_budget_tests {
    use super::*;

    #[test]
    fn many_small_pages_and_pinned_versions_charge_their_private_directories() {
        let mut rows = panel::Rows::default();
        for index in 0..4000 {
            rows.append_page(vec![panel::Row {
                id: index.to_string(),
                ..Default::default()
            }]);
        }
        let mut pinned = Vec::new();
        for version in 1..=600 {
            rows.append_page(vec![panel::Row {
                id: format!("tail-{version}"),
                ..Default::default()
            }]);
            pinned.push(Arc::new(Resource {
                reference: ResourceRef {
                    id: "pages".into(),
                    version,
                    kind: ResourceKind::Rows,
                },
                bytes: rows.encoded_bytes(),
                content: ResourceContent::Rows(rows.clone()),
                row_append: None,
            }));
        }
        assert!(rows.encoded_bytes() < 2 * 1024 * 1024);
        assert!(
            retained_charge(pinned.iter()) > 64 * 1024 * 1024,
            "a small unique payload cannot hide more than 64 MiB of private page directories"
        );
        pinned.drain(..599);
        assert!(
            retained_charge(pinned.iter()) < 4 * 1024 * 1024,
            "retiring old versions returns their directory budget"
        );
    }
}
