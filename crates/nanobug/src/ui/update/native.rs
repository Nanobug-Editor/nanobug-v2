//! In-memory bridge for already validated legacy native declarations.
//! The adapter does not fetch files, serialize host data or own input/draft state.

use super::UiRuntime;
use nanobug_plugin_sdk::panel::{Content, Panel};
use nanobug_ui_model::*;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::{Arc, Mutex, Weak},
};

struct Baseline {
    runtime: Arc<Mutex<UiRuntime>>,
    painted: RefCell<Option<Weak<PublishedFrame>>>,
    handle: SurfaceHandle,
    sequence: u64,
    source: (u64, u64),
    resource: Option<ResourceRef>,
}

/// Owns only accepted declarations. Each caller retains its actual native navigation and documents.
#[derive(Default)]
pub(crate) struct NativePublication {
    baselines: BTreeMap<OwnerContext, Baseline>,
    next_transaction: u64,
}

/// Completing a real paint, rather than accepting a declaration, satisfies a presentation observer.
pub(crate) struct PaintCompletion {
    frame: Arc<PublishedFrame>,
}

impl PaintCompletion {
    /// The new protocol already accepted and prepared the exact frame on its authenticated channel.
    pub fn shared(frame: Arc<PublishedFrame>) -> Self {
        Self { frame }
    }
    pub fn finish(&self) -> bool {
        self.frame.finish();
        false
    }
}

impl NativePublication {
    #[cfg(test)]
    pub fn settled(&self) -> bool {
        self.baselines.values().all(|baseline| {
            !baseline
                .runtime
                .lock()
                .expect("native UI runtime")
                .needs_frame()
                && baseline
                    .painted
                    .borrow()
                    .as_ref()
                    .and_then(Weak::upgrade)
                    .is_none_or(|frame| frame.is_presented())
        })
    }
    /// Register a complete prepared panel before exposing any of its new pane states.
    pub fn publish(
        &mut self,
        owner: OwnerContext,
        revision: u64,
        panel: &Panel,
    ) -> Result<bool, String> {
        if let Some(baseline) = self.baselines.get(&owner) {
            if baseline.source == (revision, panel.revision) {
                return Ok(false);
            }
            if baseline.sequence != 0 && revision <= baseline.source.0 {
                return Err("忽略已过期的插件视图，保留当前内容".into());
            }
        }
        // Session validates untrusted payloads. Only bounded pane/layout metadata is revisited here.
        panel.validate_prepared()?;
        let baseline = match self.baselines.entry(owner) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let mut runtime = UiRuntime::default();
                let handle = runtime.open(owner, 1)?;
                entry.insert(Baseline {
                    handle,
                    runtime: Arc::new(Mutex::new(runtime)),
                    painted: RefCell::default(),
                    sequence: 0,
                    source: (u64::MAX, u64::MAX),
                    resource: None,
                })
            }
        };
        let mut runtime = baseline.runtime.lock().expect("native UI runtime");
        if baseline.source == (revision, panel.revision) {
            return Ok(false);
        }
        let sequence = baseline
            .sequence
            .checked_add(1)
            .ok_or("UI sequence exhausted")?;
        let resource = ResourceRef {
            id: "prepared-native-panel".into(),
            version: sequence,
            kind: ResourceKind::NativePanel,
        };
        // The Session already checked payload/permission budgets and owns the immutable Arc payload.
        // This grant represents a reference, not a second copy or a guest-controlled pointer.
        let mut root = NodeSpec::new("native", NodeKind::Layout)
            .with_resource(ResourceSlot::Content, resource.clone());
        for pane in &panel.panes {
            let kind = match pane.content {
                Content::List { .. } => NodeKind::Tree,
                Content::Text { .. } => NodeKind::Editor,
                Content::Label { .. } => NodeKind::Label,
                Content::Buttons { .. } => NodeKind::Layout,
            };
            let mut node = NodeSpec::new(format!("pane:{}", pane.id), kind).with_props(NodeProps {
                text: pane.title.clone(),
                ..Default::default()
            });
            if let Content::Buttons { items } = &pane.content {
                for (index, item) in items.iter().enumerate() {
                    // The legacy button protocol has no ID; this scoped compatibility identity
                    // never participates in editor drafts or list-row navigation.
                    node.children.push(
                        NodeSpec::new(format!("button:{}/{index}", pane.id), NodeKind::Button)
                            .with_props(NodeProps {
                                text: item.label.clone(),
                                enabled: !item.disabled,
                                action: Some(item.action.clone()),
                                ..Default::default()
                            }),
                    );
                }
            }
            root.children.push(node);
        }
        self.next_transaction = self
            .next_transaction
            .checked_add(1)
            .ok_or("UI transaction exhausted")?;
        let mut tx =
            UiTransaction::snapshot(self.next_transaction, baseline.handle, sequence, root);
        if let Some(previous) = &baseline.resource {
            tx.resources.push(ResourceChange::Release {
                resource: previous.clone(),
            });
        }
        let ticket = runtime
            .submit_prepared(
                owner,
                tx,
                vec![nanobug_ui_model::PreparedResource {
                    reference: resource.clone(),
                    bytes: 0,
                }],
            )
            .map_err(|error| format!("UI publication unavailable: {error:?}"))?;
        runtime.accept_pending();
        match runtime.receipt(ticket) {
            Some(UiReceipt::Accepted { .. } | UiReceipt::Duplicate { .. }) => {
                baseline.sequence = sequence;
                baseline.source = (revision, panel.revision);
                baseline.resource = Some(resource);
                Ok(true)
            }
            receipt => Err(format!("Native UI publication rejected: {receipt:?}")),
        }
    }

    /// Begin before retained-layer preparation and finish in the existing GPUI paint callback.
    pub fn begin_frame(&self, owner: OwnerContext) -> Option<PaintCompletion> {
        // Inactive windows keep their pending declaration; another window cannot acknowledge it.
        let baseline = self.baselines.get(&owner)?;
        let frame = PublishedFrame::capture(&baseline.runtime)?;
        *baseline.painted.borrow_mut() = Some(Arc::downgrade(&frame));
        Some(PaintCompletion::shared(frame))
    }

    /// Local selection, folds, widths and input reuse the accepted declaration and its owner.
    pub fn invalidate_local(&self, owner: OwnerContext) {
        if let Some(baseline) = self.baselines.get(&owner) {
            let _ = baseline
                .runtime
                .lock()
                .expect("native UI runtime")
                .invalidate_local(owner, baseline.handle);
        }
    }

    pub fn close_owner(&mut self, owner: OwnerContext) {
        if let Some(baseline) = self.baselines.remove(&owner) {
            baseline
                .runtime
                .lock()
                .expect("native UI runtime")
                .close_owner(owner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_windows_complete_only_their_own_paint_lease() {
        let panel: Panel = serde_json::from_value(serde_json::json!({
            "id":"fixture", "layout":{"type":"pane","id":"label"},
            "panes":[{"id":"label","title":"Value","content":{"type":"label","text":"ready"}}]
        }))
        .unwrap();
        let mut publication = NativePublication::default();
        let a = OwnerContext::new(1, 1);
        let b = OwnerContext::new(2, 1);
        publication.publish(a, 1, &panel).unwrap();
        publication.publish(b, 1, &panel).unwrap();
        let first = publication.begin_frame(a).unwrap();
        assert!(!publication.settled());
        first.finish();
        assert!(!publication.settled(), "hidden window remains pending");
        let hidden = publication.begin_frame(b).unwrap();
        assert!(
            !publication.settled(),
            "preparation is not a paint acknowledgement"
        );
        hidden.finish();
        assert!(publication.settled());
        publication.publish(a, 2, &panel).unwrap();
        let discarded = publication.begin_frame(a).unwrap();
        publication.publish(a, 3, &panel).unwrap();
        let latest = publication.begin_frame(a).unwrap();
        drop(discarded);
        assert!(!publication.settled());
        latest.finish();
        assert!(publication.settled());
    }
}
