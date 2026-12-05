//! One queue feeds the existing frame loop. A frame holds its immutable scene until paint ends.

use crate::{
    OwnerContext, PreparedResource, SceneStore, SurfaceHandle, SurfaceScene, UiReceipt,
    UiTransaction,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, OnceLock},
};

/// Opaque correlation token; acceptance does not mean that any pixels were presented.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PublicationTicket {
    owner: OwnerContext,
    id: u64,
    attempt: u64,
}

impl PublicationTicket {
    pub fn transaction_id(self) -> u64 {
        self.id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubmitError {
    Busy,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Presentation {
    Presented { epoch: u64 },
    Superseded,
}

type SurfaceKey = (OwnerContext, SurfaceHandle);

/// The exact same scene is consumed by layout, painting and semantic hit routing.
#[derive(Clone, Debug)]
pub struct FrameSnapshot {
    pub epoch: u64,
    scenes: BTreeMap<SurfaceKey, Arc<SurfaceScene>>,
    tickets: Vec<PublicationTicket>,
    /// Independent atomic batches, including their owner, retained until this frame completes.
    batches: Vec<BTreeSet<SurfaceKey>>,
}

/// Only changed references are queued. The complete scene map is copied once at frame start.
struct PendingPublication {
    ticket: PublicationTicket,
    touched: BTreeMap<SurfaceKey, Option<Arc<SurfaceScene>>>,
}

/// Small cross-thread observations do not pin scene resources or require a UI-thread mutex.
struct ExternalFrame {
    tickets: Vec<PublicationTicket>,
    observation: Arc<OnceLock<Presentation>>,
    batches: Vec<BTreeSet<SurfaceKey>>,
}

impl FrameSnapshot {
    pub fn surface(
        &self,
        owner: OwnerContext,
        handle: SurfaceHandle,
    ) -> Option<&Arc<SurfaceScene>> {
        self.scenes.get(&(owner, handle))
    }
}

/// Frame bookkeeping is independent of GPUI and never runs a second rendering clock.
#[derive(Default)]
pub struct UiRuntime {
    store: SceneStore,
    owners: BTreeSet<OwnerContext>,
    queue: VecDeque<(PublicationTicket, UiTransaction, Vec<PreparedResource>)>,
    receipts: BTreeMap<PublicationTicket, UiReceipt>,
    observations: BTreeMap<PublicationTicket, Presentation>,
    history: VecDeque<PublicationTicket>,
    accepted: BTreeMap<SurfaceKey, Arc<SurfaceScene>>,
    pending: VecDeque<PendingPublication>,
    /// Host input dirties a retained surface without inventing a new guest sequence.
    local_dirty: BTreeSet<SurfaceKey>,
    painting: Option<FrameSnapshot>,
    external: BTreeMap<u64, ExternalFrame>,
    next_epoch: u64,
    next_attempt: u64,
    /// Only bounded retry identities are held; rejected publications keep their payload at the caller.
    blocked: BTreeMap<(OwnerContext, u64), BTreeSet<SurfaceKey>>,
}

impl UiRuntime {
    pub fn open(&mut self, owner: OwnerContext, id: u64) -> Result<SurfaceHandle, String> {
        let handle = self.store.open(owner, id)?;
        self.owners.insert(owner);
        Ok(handle)
    }

    /// Only an already granted owner may enqueue. Payload preparation happens before this seam.
    pub fn submit(
        &mut self,
        owner: OwnerContext,
        transaction: UiTransaction,
    ) -> Result<PublicationTicket, SubmitError> {
        self.collect_presentations();
        self.submit_prepared(owner, transaction, Vec::new())
    }

    /// Preparation grants are committed together with the candidate, never before validation.
    pub fn submit_prepared(
        &mut self,
        owner: OwnerContext,
        transaction: UiTransaction,
        prepared: Vec<PreparedResource>,
    ) -> Result<PublicationTicket, SubmitError> {
        if !self.owners.contains(&owner) {
            return Err(SubmitError::Closed);
        }
        // Preflight rejects more than 64 surfaces. Retry bookkeeping must stay bounded too.
        let scope: BTreeSet<_> = transaction
            .surfaces
            .iter()
            .take(65)
            .map(|s| (owner, s.surface))
            .collect();
        if !self.has_capacity() || self.partially_overlaps(&scope) {
            if self.blocked.len() < 64 {
                self.blocked.insert((owner, transaction.id), scope);
            }
            return Err(SubmitError::Busy);
        }
        self.blocked.remove(&(owner, transaction.id));
        let ticket = PublicationTicket {
            owner,
            id: transaction.id,
            attempt: self
                .next_attempt
                .checked_add(1)
                .ok_or(SubmitError::Closed)?,
        };
        self.next_attempt = ticket.attempt;
        self.queue.push_back((ticket, transaction, prepared));
        Ok(ticket)
    }

    /// Harvest completed paint leases before announcing capacity to a blocked publisher.
    pub fn has_capacity(&mut self) -> bool {
        self.collect_presentations();
        self.queue.len() + self.pending.len() + self.external.len() < 64
    }

    /// A ready notification must also wait for any partially overlapping atomic paint to finish.
    pub fn can_retry(&mut self, owner: OwnerContext, id: u64) -> bool {
        self.has_capacity()
            && self
                .blocked
                .get(&(owner, id))
                .is_none_or(|scope| !self.partially_overlaps(scope))
    }

    fn partially_overlaps(&self, next: &BTreeSet<SurfaceKey>) -> bool {
        let conflicts = |previous: &BTreeSet<SurfaceKey>| {
            !previous.is_disjoint(next) && !previous.is_subset(next)
        };
        self.queue.iter().any(|(ticket, tx, _)| {
            conflicts(
                &tx.surfaces
                    .iter()
                    .take(65)
                    .map(|s| (ticket.owner, s.surface))
                    .collect(),
            )
        }) || self
            .pending
            .iter()
            .any(|p| conflicts(&p.touched.keys().copied().collect()))
            || self
                .painting
                .as_ref()
                .is_some_and(|f| f.batches.iter().any(&conflicts))
            || self
                .external
                .values()
                .any(|f| f.batches.iter().any(&conflicts))
    }

    pub fn receipt(&self, ticket: PublicationTicket) -> Option<&UiReceipt> {
        self.receipts.get(&ticket)
    }
    pub fn presentation(&self, ticket: PublicationTicket) -> Option<&Presentation> {
        self.observations.get(&ticket).or_else(|| {
            self.external
                .values()
                .find(|frame| frame.tickets.contains(&ticket))
                .and_then(|frame| frame.observation.get())
        })
    }
    pub fn store_mut(&mut self) -> &mut SceneStore {
        &mut self.store
    }

    /// Coalesce immediate host navigation in the same frame scheduler as accepted transactions.
    /// Text, focus and scroll stay with their window; callers cannot reopen a retired owner.
    pub fn invalidate_local(
        &mut self,
        owner: OwnerContext,
        handle: SurfaceHandle,
    ) -> Result<(), SubmitError> {
        let key = (owner, handle);
        if !self.owners.contains(&owner) || !self.accepted.contains_key(&key) {
            return Err(SubmitError::Closed);
        }
        self.local_dirty.insert(key);
        Ok(())
    }

    /// Validate queued candidates at the UI publication boundary, retaining the old scene on error.
    pub fn accept_pending(&mut self) {
        self.accept_pending_checked(|_| Ok(()));
    }

    /// Transport adapters may prepare supported native components atomically with reconciliation.
    pub fn accept_pending_checked(
        &mut self,
        mut prepare: impl FnMut(&BTreeMap<SurfaceHandle, Arc<SurfaceScene>>) -> Result<(), String>,
    ) {
        while let Some((ticket, transaction, prepared)) = self.queue.pop_front() {
            let receipt =
                self.store
                    .apply_checked(ticket.owner, &transaction, &prepared, &mut prepare);
            if let UiReceipt::Accepted { surfaces, .. } = &receipt {
                let touched: BTreeMap<_, _> = surfaces
                    .iter()
                    .map(|(handle, _)| {
                        (
                            (ticket.owner, *handle),
                            self.store.surface(ticket.owner, *handle).cloned(),
                        )
                    })
                    .collect();
                for (key, scene) in &touched {
                    if let Some(scene) = scene {
                        self.accepted.insert(*key, scene.clone());
                    } else {
                        self.accepted.remove(key);
                    }
                }
                // Replace only an entire pending transaction with the same surface set.
                // Partially overlapping multi-surface batches retain their order and atomic boundary.
                if self
                    .pending
                    .back()
                    .is_some_and(|previous| previous.touched.keys().eq(touched.keys()))
                {
                    let previous = self.pending.pop_back().unwrap();
                    self.observations
                        .insert(previous.ticket, Presentation::Superseded);
                }
                self.pending
                    .push_back(PendingPublication { ticket, touched });
            }
            self.receipts.insert(ticket, receipt);
            if !self.history.contains(&ticket) {
                self.history.push_back(ticket);
            }
            self.prune_history();
        }
    }

    /// Snapshot selection happens before retained ancestors decide whether their children are reusable.
    pub fn begin_frame(&mut self) -> Option<FrameSnapshot> {
        if let Some(frame) = &self.painting {
            return Some(frame.clone());
        }
        if self.pending.is_empty() && self.local_dirty.is_empty() {
            return None;
        }
        self.local_dirty.clear();
        let mut tickets = Vec::new();
        let mut batches = Vec::new();
        for publication in self.pending.drain(..) {
            let represented = publication.touched.iter().all(|(key, scene)| {
                match (scene, self.accepted.get(key)) {
                    (Some(expected), Some(actual)) => Arc::ptr_eq(expected, actual),
                    (None, None) => true,
                    _ => false,
                }
            });
            if represented {
                tickets.push(publication.ticket);
                batches.push(publication.touched.keys().copied().collect());
            } else {
                self.observations
                    .insert(publication.ticket, Presentation::Superseded);
            }
        }
        self.next_epoch = self
            .next_epoch
            .checked_add(1)
            .expect("UI scene epoch exhausted");
        self.painting = Some(FrameSnapshot {
            epoch: self.next_epoch,
            scenes: self.accepted.clone(),
            tickets,
            batches,
        });
        self.painting.clone()
    }

    /// Complete only this epoch. Publications enqueued while it painted still request another frame.
    pub fn finish_frame(&mut self, epoch: u64) {
        if self
            .painting
            .as_ref()
            .is_some_and(|frame| frame.epoch == epoch)
        {
            let frame = self.painting.take().unwrap();
            self.finish_snapshot(&frame);
        }
    }

    /// Transfer a frozen frame to another thread's renderer without holding the runtime lock.
    pub fn take_frame(&mut self) -> Option<FrameSnapshot> {
        self.begin_frame()?;
        self.painting.take()
    }

    /// Register an immutable frame's tiny completion cell before transferring it to native paint.
    pub(crate) fn observe_external(
        &mut self,
        frame: &FrameSnapshot,
    ) -> Arc<OnceLock<Presentation>> {
        let observation = Arc::new(OnceLock::new());
        self.external.insert(
            frame.epoch,
            ExternalFrame {
                tickets: frame.tickets.clone(),
                observation: observation.clone(),
                batches: frame.batches.clone(),
            },
        );
        observation
    }

    /// The supervisor harvests completed cells; the renderer never takes the publication lock.
    fn collect_presentations(&mut self) {
        self.external.retain(|_, frame| {
            let Some(observation) = frame.observation.get() else {
                return true;
            };
            for ticket in &frame.tickets {
                if self.owners.contains(&ticket.owner) {
                    self.observations
                        .entry(*ticket)
                        .or_insert_with(|| observation.clone());
                }
            }
            false
        });
        self.prune_history();
    }

    /// Called only after the corresponding immutable native frame actually painted.
    pub fn finish_snapshot(&mut self, frame: &FrameSnapshot) {
        for ticket in &frame.tickets {
            if self.owners.contains(&ticket.owner) && !self.observations.contains_key(ticket) {
                self.observations
                    .insert(*ticket, Presentation::Presented { epoch: frame.epoch });
            }
        }
        self.prune_history();
    }

    /// An accepted scene dropped without painting is explicitly superseded, not presented.
    pub fn abandon_snapshot(&mut self, frame: &FrameSnapshot) {
        for ticket in &frame.tickets {
            if self.owners.contains(&ticket.owner) {
                self.observations
                    .entry(*ticket)
                    .or_insert(Presentation::Superseded);
            }
        }
        self.prune_history();
    }

    pub fn frame_presented(&self, frame: &FrameSnapshot) -> bool {
        !frame.tickets.is_empty() && frame.tickets.iter().all(|ticket| matches!(self.presentation(*ticket), Some(Presentation::Presented { epoch }) if *epoch == frame.epoch))
    }

    pub fn needs_frame(&self) -> bool {
        !self.queue.is_empty()
            || !self.pending.is_empty()
            || !self.local_dirty.is_empty()
            || self.painting.is_some()
    }

    pub fn close_owner(&mut self, owner: OwnerContext) {
        self.owners.remove(&owner);
        self.store.close_owner(owner);
        self.queue.retain(|(ticket, _, _)| ticket.owner != owner);
        self.pending.retain(|frame| frame.ticket.owner != owner);
        self.accepted.retain(|key, _| key.0 != owner);
        self.blocked
            .retain(|(blocked_owner, _), _| *blocked_owner != owner);
        self.local_dirty.retain(|key| key.0 != owner);
        if let Some(frame) = &mut self.painting {
            frame.tickets.retain(|ticket| ticket.owner != owner);
        }
        if self
            .painting
            .as_ref()
            .is_some_and(|frame| frame.scenes.keys().all(|key| !self.owners.contains(&key.0)))
        {
            self.painting = None;
        }
        self.receipts.retain(|ticket, _| ticket.owner != owner);
        self.observations.retain(|ticket, _| ticket.owner != owner);
        self.external.retain(|_, frame| {
            frame.tickets.retain(|ticket| ticket.owner != owner);
            !frame.tickets.is_empty()
        });
        self.history.retain(|ticket| ticket.owner != owner);
    }

    fn prune_history(&mut self) {
        // Never evict an outstanding receipt before its frame has a terminal observation.
        while self.history.len() > 256 {
            let Some(index) = self.history.iter().position(|ticket| {
                self.observations.contains_key(ticket)
                    || !matches!(self.receipts.get(ticket), Some(UiReceipt::Accepted { .. }))
            }) else {
                break;
            };
            let ticket = self.history.remove(index).unwrap();
            self.receipts.remove(&ticket);
            self.observations.remove(&ticket);
        }
    }
}
