//! Acknowledged publication bases shared by in-memory host clients and encoded SDK clients.
use crate::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Baseline {
    sequence: u64,
    needs_snapshot: bool,
}

/// One outstanding transaction per surface. Busy retains the exact bytes for a later retry;
/// rejected work never advances a baseline. This object does not execute business commands.
pub struct UiPublisher {
    bases: BTreeMap<SurfaceHandle, Baseline>,
    pending: BTreeMap<u64, UiTransaction>,
    next: u64,
}

impl UiPublisher {
    pub fn new(handles: impl IntoIterator<Item = SurfaceHandle>) -> Self {
        Self {
            bases: handles
                .into_iter()
                .map(|handle| {
                    (
                        handle,
                        Baseline {
                            sequence: 0,
                            needs_snapshot: true,
                        },
                    )
                })
                .collect(),
            pending: BTreeMap::new(),
            next: 0,
        }
    }
    pub fn sequence(&self, handle: SurfaceHandle) -> Option<u64> {
        self.bases.get(&handle).map(|base| base.sequence)
    }
    pub fn retry(&self, id: u64) -> Option<&UiTransaction> {
        self.pending.get(&id)
    }

    /// The closure is transactional: a failed declaration consumes neither identities nor slots.
    pub fn batch(
        &mut self,
        declare: impl FnOnce(&mut UiBatch<'_>) -> Result<(), String>,
    ) -> Result<UiTransaction, String> {
        if self.pending.len() >= 64 {
            return Err("publisher queue is full".into());
        }
        let mut batch = UiBatch {
            publisher: self,
            surfaces: Vec::new(),
            resources: Vec::new(),
        };
        declare(&mut batch)?;
        if batch.surfaces.is_empty() {
            return Err("empty UI batch".into());
        }
        let surfaces = batch.surfaces;
        let resources = batch.resources;
        let id = self
            .next
            .checked_add(1)
            .ok_or("transaction identity exhausted")?;
        let transaction = UiTransaction {
            id,
            surfaces,
            resources,
        };
        self.next = id;
        self.pending.insert(id, transaction.clone());
        Ok(transaction)
    }

    /// Only the complete, matching host receipt confirms a batch; malformed replies are ignored.
    pub fn acknowledge(&mut self, receipt: &UiReceipt) -> Result<(), String> {
        self.acknowledge_retained(receipt).map(|_| ())
    }

    /// Native adapters may reclaim large row edits incrementally after the receipt is accepted.
    pub(crate) fn acknowledge_retained(
        &mut self,
        receipt: &UiReceipt,
    ) -> Result<Option<UiTransaction>, String> {
        let id = receipt.id();
        let Some(pending) = self.pending.get(&id) else {
            return Ok(None);
        };
        match receipt {
            UiReceipt::Busy { .. } => return Ok(None),
            UiReceipt::Accepted { surfaces, .. } | UiReceipt::Duplicate { surfaces, .. } => {
                let expected: BTreeSet<_> = pending
                    .surfaces
                    .iter()
                    .map(|change| (change.surface, change.sequence))
                    .collect();
                if surfaces.len() != expected.len()
                    || surfaces.iter().copied().collect::<BTreeSet<_>>() != expected
                {
                    return Err("receipt does not describe the outstanding atomic batch".into());
                }
                for change in &pending.surfaces {
                    if matches!(change.change, SurfaceChange::Dispose) {
                        self.bases.remove(&change.surface);
                    } else {
                        self.bases.insert(
                            change.surface,
                            Baseline {
                                sequence: change.sequence,
                                needs_snapshot: false,
                            },
                        );
                    }
                }
            }
            UiReceipt::NeedSnapshot {
                surface, accepted, ..
            } => {
                if !pending
                    .surfaces
                    .iter()
                    .any(|change| change.surface == *surface)
                {
                    return Err("unknown resynchronization surface".into());
                }
                if let Some(base) = self.bases.get_mut(surface) {
                    base.sequence = *accepted;
                    base.needs_snapshot = true;
                }
            }
            UiReceipt::Stale { .. } | UiReceipt::Rejected { .. } => {}
        }
        Ok(self.pending.remove(&id))
    }
}

/// A bounded atomic declaration assembled using host-granted handles.
pub struct UiBatch<'a> {
    publisher: &'a UiPublisher,
    surfaces: Vec<SurfaceUpdate>,
    resources: Vec<ResourceChange>,
}
impl UiBatch<'_> {
    pub fn snapshot(&mut self, handle: SurfaceHandle, root: NodeSpec) -> Result<(), String> {
        self.change(handle, SurfaceChange::Snapshot { root })
    }
    pub fn patch(&mut self, handle: SurfaceHandle, operations: Vec<UiOp>) -> Result<(), String> {
        let base = self
            .publisher
            .bases
            .get(&handle)
            .ok_or("surface was not granted")?;
        if base.needs_snapshot {
            return Err("surface needs a complete snapshot".into());
        }
        self.change(
            handle,
            SurfaceChange::Patch {
                base_sequence: base.sequence,
                operations,
            },
        )
    }
    pub fn hide(&mut self, handle: SurfaceHandle) -> Result<(), String> {
        self.change(handle, SurfaceChange::Hide)
    }
    pub fn dispose(&mut self, handle: SurfaceHandle) -> Result<(), String> {
        self.change(handle, SurfaceChange::Dispose)
    }
    /// Attach an exact trusted request, document, configuration or layout condition.
    pub fn guard(&mut self, handle: SurfaceHandle, guard: ViewGuard) -> Result<(), String> {
        let change = self
            .surfaces
            .iter_mut()
            .find(|change| change.surface == handle)
            .ok_or("declare the surface before its guard")?;
        if change.guards.len() >= 32 {
            return Err("guard budget exceeded".into());
        }
        change.guards.push(guard);
        Ok(())
    }
    pub fn resource(&mut self, resource: ResourceChange) -> Result<(), String> {
        if self.resources.len() >= 4096 {
            return Err("resource budget exceeded".into());
        }
        self.resources.push(resource);
        Ok(())
    }
    fn change(&mut self, handle: SurfaceHandle, change: SurfaceChange) -> Result<(), String> {
        let base = self
            .publisher
            .bases
            .get(&handle)
            .ok_or("surface was not granted")?;
        if self.surfaces.len() >= 64
            || self.surfaces.iter().any(|change| change.surface == handle)
            || self.publisher.pending.values().any(|transaction| {
                transaction
                    .surfaces
                    .iter()
                    .any(|change| change.surface == handle)
            })
        {
            return Err("surface already has an outstanding declaration".into());
        }
        self.surfaces.push(SurfaceUpdate {
            surface: handle,
            sequence: base.sequence.checked_add(1).ok_or("sequence exhausted")?,
            guards: Vec::new(),
            change,
        });
        Ok(())
    }
}
