//! Bounded publication feedback, independent from ordered business requests.
use nanobug_plugin_sdk::ui::{Notice, Presentation, UiReceipt};
use std::collections::{BTreeMap, VecDeque};

const RECEIPTS: usize = 64;
const OBSERVATIONS: usize = 64;
// The host grants sixteen surfaces; a conforming publisher has one pending batch per surface.
const BUSY: usize = 16;

#[derive(Default)]
pub(super) struct ControlQueue {
    receipts: VecDeque<Notice>,
    observations: VecDeque<Notice>,
    busy: BTreeMap<u64, bool>,
    maintenance: bool,
    maintenance_turns: usize,
}

impl ControlQueue {
    pub fn can_accept(&self) -> bool {
        self.receipts.len() < RECEIPTS
    }
    pub fn receipt(&mut self, receipt: UiReceipt) {
        debug_assert!(self.can_accept());
        self.receipts.push_back(Notice::Receipt { receipt });
    }
    pub fn busy(&mut self, id: u64) {
        if self.busy.len() < BUSY {
            self.busy.entry(id).or_insert(false);
        }
    }
    pub fn observe(&mut self, id: u64, observation: Presentation) -> bool {
        if self.observations.len() == OBSERVATIONS {
            return false;
        }
        self.observations
            .push_back(Notice::Presentation { id, observation });
        true
    }
    pub fn request_maintenance(&mut self, requested: bool, control: bool) {
        if !control {
            self.maintenance_turns = 0;
        }
        // Finite on-demand cleanup cannot become a permanent guest polling clock.
        self.maintenance |= requested && self.maintenance_turns < 2048;
    }
    pub fn priority_pending(&self) -> bool {
        !self.receipts.is_empty() || !self.busy.is_empty()
    }

    /// Peek until the runtime successfully posts it. Failed delivery must never lose a baseline.
    #[cfg(test)]
    pub fn next(&self, capacity: bool) -> Option<Notice> {
        self.next_ready(|_| capacity)
    }
    /// Capacity may depend on an atomic multi-surface publication, not only queue length.
    pub fn next_ready(&self, mut capacity: impl FnMut(u64) -> bool) -> Option<Notice> {
        if let Some(receipt) = self.receipts.front() {
            return Some(receipt.clone());
        }
        if let Some((&id, _)) = self.busy.iter().find(|(_, sent)| !**sent) {
            return Some(Notice::Receipt {
                receipt: UiReceipt::Busy { id },
            });
        }
        if let Some((&id, _)) = self.busy.iter().find(|(id, _)| capacity(**id)) {
            return Some(Notice::Ready { id });
        }
        self.observations
            .front()
            .cloned()
            .or_else(|| self.maintenance.then_some(Notice::Maintenance))
    }
    pub fn sent(&mut self, notice: &Notice) {
        match notice {
            Notice::Receipt {
                receipt: UiReceipt::Busy { id },
            } => {
                if let Some(sent) = self.busy.get_mut(id) {
                    *sent = true;
                }
            }
            Notice::Ready { id } => {
                self.busy.remove(id);
            }
            Notice::Receipt { .. } => {
                self.receipts.pop_front();
            }
            Notice::Presentation { .. } => {
                self.observations.pop_front();
            }
            Notice::Maintenance => {
                self.maintenance = false;
                self.maintenance_turns += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saturated_feedback_keeps_receipts_and_sends_one_busy_then_one_ready() {
        let mut queue = ControlQueue::default();
        for id in 1..=64 {
            queue.receipt(UiReceipt::Stale { id });
        }
        assert!(!queue.can_accept());
        for _ in 0..100 {
            queue.busy(65);
        }
        for id in 1..=64 {
            let notice = queue.next(false).unwrap();
            assert!(
                matches!(notice,Notice::Receipt { receipt:UiReceipt::Stale { id: actual } } if actual==id)
            );
            // Retry a failed host post without consuming the pending control message.
            assert_eq!(
                serde_json::to_value(&notice).unwrap(),
                serde_json::to_value(queue.next(false)).unwrap()
            );
            queue.sent(&notice);
        }
        let busy = queue.next(false).unwrap();
        assert!(matches!(
            busy,
            Notice::Receipt {
                receipt: UiReceipt::Busy { id: 65 }
            }
        ));
        queue.sent(&busy);
        assert!(queue.next(false).is_none());
        let ready = queue.next(true).unwrap();
        assert!(matches!(ready, Notice::Ready { id: 65 }));
        queue.sent(&ready);
        assert!(queue.next(true).is_none());
    }
    #[test]
    fn cleanup_is_finite_and_lower_priority_than_receipts() {
        let mut queue = ControlQueue::default();
        queue.request_maintenance(true, false);
        queue.receipt(UiReceipt::Stale { id: 1 });
        let first = queue.next(true).unwrap();
        assert!(matches!(first, Notice::Receipt { .. }));
        queue.sent(&first);
        for _ in 0..2048 {
            let next = queue.next(true).unwrap();
            assert!(matches!(next, Notice::Maintenance));
            queue.sent(&next);
            queue.request_maintenance(true, true);
        }
        assert!(queue.next(true).is_none());
    }
}
