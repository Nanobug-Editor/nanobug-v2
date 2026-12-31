//! In-memory host windows publish through the same queue and validator as plugin adapters.

use super::UiRuntime;
use nanobug_ui_model::*;
use std::sync::{Arc, Mutex};

/// A frame's actual source data, pinned until the next paint installs a replacement.
struct Displayed<T> {
    epoch: u64,
    data: Option<Arc<T>>,
    #[cfg(test)]
    painted_at: Option<std::time::Instant>,
    #[cfg(test)]
    accepted_at: Option<std::time::Instant>,
}

pub(crate) struct HostView<T> {
    runtime: Arc<Mutex<UiRuntime>>,
    owner: OwnerContext,
    handle: SurfaceHandle,
    publisher: UiPublisher,
    accepted: Option<(NodeSpec, Arc<T>)>,
    displayed: Arc<Mutex<Displayed<T>>>,
    #[cfg(test)]
    accepted_at: Option<std::time::Instant>,
}

impl<T> Default for HostView<T> {
    fn default() -> Self {
        Self::with_owner(OwnerContext::new(1, 1))
    }
}

impl<T> HostView<T> {
    /// The caller supplies the trusted lifetime; guest payloads cannot choose this owner.
    pub fn with_owner(owner: OwnerContext) -> Self {
        let mut runtime = UiRuntime::default();
        let handle = runtime.open(owner, 1).expect("new host publication owner");
        Self {
            runtime: Arc::new(Mutex::new(runtime)),
            owner,
            handle,
            publisher: UiPublisher::new([handle]),
            accepted: None,
            #[cfg(test)]
            accepted_at: None,
            displayed: Arc::new(Mutex::new(Displayed {
                epoch: 0,
                data: None,
                #[cfg(test)]
                painted_at: None,
                #[cfg(test)]
                accepted_at: None,
            })),
        }
    }
}

impl<T> HostView<T> {
    /// Accept the declaration before exposing its payload; on error both prior views remain usable.
    pub fn publish(
        &mut self,
        root: NodeSpec,
        data: Arc<T>,
        prepared: Vec<PreparedResource>,
    ) -> Result<Arc<T>, String> {
        if let Some((old, data)) = &self.accepted
            && *old == root
        {
            return Ok(data.clone());
        }
        let tx = self.publisher.batch(|batch| {
            if let Some((old, _)) = &self.accepted {
                if old.id == root.id
                    && old.kind == root.kind
                    && old.children == root.children
                    && old.resources == root.resources
                {
                    batch.patch(
                        self.handle,
                        vec![UiOp::SetProps {
                            node: root.id.clone(),
                            patch: NodePropsPatch {
                                text: (old.props.text != root.props.text)
                                    .then(|| Property::Set(root.props.text.clone())),
                                enabled: (old.props.enabled != root.props.enabled)
                                    .then_some(Property::Set(root.props.enabled)),
                                selected: (old.props.selected != root.props.selected)
                                    .then_some(Property::Set(root.props.selected)),
                                checked: (old.props.checked != root.props.checked)
                                    .then_some(Property::Set(root.props.checked)),
                                action: (old.props.action != root.props.action)
                                    .then(|| Property::Set(root.props.action.clone())),
                                selection: (old.props.selection != root.props.selection)
                                    .then(|| Property::Set(root.props.selection.clone())),
                            },
                        }],
                    )?;
                } else {
                    batch.snapshot(self.handle, root.clone())?;
                }
                for resource in old
                    .resources
                    .values()
                    .filter(|reference| !root.resources.values().any(|next| next == *reference))
                {
                    batch.resource(ResourceChange::Release {
                        resource: resource.clone(),
                    })?;
                }
            } else {
                batch.snapshot(self.handle, root.clone())?;
            }
            Ok(())
        })?;
        let id = tx.id;
        let mut runtime = self.runtime.lock().expect("UI publication lock");
        let ticket = match runtime.submit_prepared(self.owner, tx, prepared) {
            Ok(ticket) => ticket,
            Err(error) => {
                self.publisher.acknowledge(&UiReceipt::Rejected {
                    id,
                    reason: format!("{error:?}"),
                })?;
                return Err(format!("{error:?}"));
            }
        };
        runtime.accept_pending();
        if let Some(receipt) = runtime.receipt(ticket) {
            self.publisher.acknowledge(receipt)?;
        }
        match runtime.receipt(ticket) {
            Some(UiReceipt::Accepted { .. } | UiReceipt::Duplicate { .. }) => {
                self.accepted = Some((root, data.clone()));
                #[cfg(test)]
                {
                    self.accepted_at = Some(std::time::Instant::now());
                }
                Ok(data)
            }
            receipt => Err(format!("Host UI publication rejected: {receipt:?}")),
        }
    }

    pub fn accepted(&self) -> Option<Arc<T>> {
        self.accepted.as_ref().map(|(_, data)| data.clone())
    }
    pub fn accepted_ref(&self) -> Option<&T> {
        self.accepted.as_ref().map(|(_, data)| data.as_ref())
    }
    pub fn displayed(&self) -> Option<Arc<T>> {
        self.displayed
            .lock()
            .expect("displayed UI lock")
            .data
            .clone()
    }

    #[cfg(all(test, windows))]
    pub fn painted_at(&self) -> Option<std::time::Instant> {
        self.displayed.lock().expect("displayed UI lock").painted_at
    }
    #[cfg(all(test, windows))]
    pub fn presented_times(&self) -> Option<(std::time::Instant, std::time::Instant)> {
        let shown = self.displayed.lock().expect("displayed UI lock");
        Some((shown.accepted_at?, shown.painted_at?))
    }

    /// Call after deriving all child frames and complete only from the real GPUI paint callback.
    pub fn begin_frame(&self) -> Option<HostPaint<T>> {
        Some(HostPaint {
            #[cfg(test)]
            accepted_at: self.accepted_at,
            frame: PublishedFrame::capture(&self.runtime)?,
            runtime: self.runtime.clone(),
            data: self.accepted()?,
            displayed: self.displayed.clone(),
        })
    }
}

pub(crate) struct HostPaint<T> {
    #[cfg(test)]
    accepted_at: Option<std::time::Instant>,
    frame: Arc<PublishedFrame>,
    runtime: Arc<Mutex<UiRuntime>>,
    data: Arc<T>,
    displayed: Arc<Mutex<Displayed<T>>>,
}

impl<T> HostPaint<T> {
    /// Paint and subsequent hit testing now share this exact immutable source snapshot.
    pub fn finish(&self) -> bool {
        let mut displayed = self.displayed.lock().expect("displayed UI lock");
        if self.frame.snapshot().epoch > displayed.epoch {
            displayed.epoch = self.frame.snapshot().epoch;
            displayed.data = Some(self.data.clone());
            #[cfg(test)]
            {
                displayed.painted_at = Some(std::time::Instant::now());
                displayed.accepted_at = self.accepted_at;
            }
        }
        self.frame.finish();
        let runtime = self.runtime.lock().expect("UI publication lock");
        runtime.needs_frame()
    }
}
