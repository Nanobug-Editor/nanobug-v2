//! All user actions and notifications share one bounded FIFO. A producer never
//! waits for space or worker I/O. Only unobserved layout snapshots at the tail
//! can replace one another, before any user action or receipt sees their size.
use super::{Action, Delivery, Key};
use nanobug_plugin_sdk::canvas::Viewport;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, Weak,
        atomic::Ordering,
        mpsc::{self, TrySendError},
    },
};

const ACTIONS: usize = 64;
const COMPLETIONS: usize = 32;
const FILE_COMPLETIONS: usize = 16;
/// At most one terminal reply for each bounded, outstanding directory or project request.
pub(super) const WORKSPACE_REQUESTS: usize = 16;

#[derive(Default)]
struct Budget {
    actions: usize,
    ordinary: usize,
    files: usize,
    workspace: usize,
}

impl Budget {
    fn class(&mut self, action: &Action) -> (&mut usize, usize) {
        match action {
            Action::CommandCompleted(notice) if notice.file => (&mut self.files, FILE_COMPLETIONS),
            Action::CommandCompleted(_) => (&mut self.ordinary, COMPLETIONS),
            Action::WorkspaceResult(..) => (&mut self.workspace, WORKSPACE_REQUESTS),
            _ => (&mut self.actions, ACTIONS),
        }
    }
}

pub(super) fn valid_layout(viewport: &Viewport) -> bool {
    [viewport.width, viewport.height, viewport.scale]
        .into_iter()
        .all(|size| size.is_finite() && size > 0.)
}

impl Delivery {
    fn layout(&self) -> Option<(&Key, u64)> {
        match &self.action {
            Action::Resize(key, viewport) if self.selection.is_none() && valid_layout(viewport) => {
                Some((key, viewport.id))
            }
            _ => None,
        }
    }
}

struct Queue {
    pending: VecDeque<Delivery>,
    used: Budget,
    overflow: bool,
}

impl Queue {
    fn superseded_layout(&self, delivery: &Delivery) -> Option<usize> {
        let (owner, id) = delivery.layout()?;
        for (index, previous) in self.pending.iter().enumerate().rev() {
            // Every other delivery, including a malformed layout, is an ordering barrier.
            let (key, prior) = previous.layout()?;
            if key == owner {
                return (previous.layout_generation == delivery.layout_generation && prior < id)
                    .then_some(index);
            }
        }
        None
    }
}

// Only the receiver owns the queue. A dropped receiver releases pending callbacks
// immediately. The sole weak handle is shared by all producers through Arc<Sender>.
pub(super) struct Sender(Weak<Mutex<Queue>>);
pub(super) struct Receiver(Arc<Mutex<Queue>>);

pub(super) fn channel() -> (Arc<Sender>, Receiver) {
    let queue = Arc::new(Mutex::new(Queue {
        pending: VecDeque::with_capacity(
            ACTIONS + COMPLETIONS + FILE_COMPLETIONS + WORKSPACE_REQUESTS,
        ),
        used: Budget::default(),
        overflow: false,
    }));
    (Arc::new(Sender(Arc::downgrade(&queue))), Receiver(queue))
}

impl Sender {
    pub(super) fn try_send(&self, delivery: Delivery) -> Result<(), TrySendError<()>> {
        let shared = self.0.upgrade().ok_or(TrySendError::Disconnected(()))?;
        let mut queue = shared.lock().unwrap();
        if let Some(index) = queue.superseded_layout(&delivery) {
            // A/B/A is observed as B/A, never A/B. A snapshot already in the
            // receiver's hands cannot be changed by a later request.
            queue.pending.remove(index);
        } else {
            let (used, limit) = queue.used.class(&delivery.action);
            if *used == limit {
                if let Action::CommandCompleted(notice) = &delivery.action {
                    for listener in &notice.listeners {
                        listener.lost.fetch_add(1, Ordering::Relaxed);
                    }
                    queue.overflow = true;
                }
                return Err(TrySendError::Full(()));
            }
            *used += 1;
        }
        queue.pending.push_back(delivery);
        Ok(())
    }
}

impl Receiver {
    pub(super) fn try_recv(&self) -> Result<Delivery, mpsc::TryRecvError> {
        let mut queue = self.0.lock().unwrap();
        let Some(delivery) = queue.pending.pop_front() else {
            return Err(if Arc::weak_count(&self.0) == 0 {
                mpsc::TryRecvError::Disconnected
            } else {
                mpsc::TryRecvError::Empty
            });
        };
        *queue.used.class(&delivery.action).0 -= 1;
        Ok(delivery)
    }

    pub(super) fn take_overflow(&self) -> bool {
        std::mem::take(&mut self.0.lock().unwrap().overflow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_workspace_replies_survive_a_busy_user_queue_in_order() {
        let (sender, receiver) = channel();
        for _ in 0..ACTIONS {
            sender.try_send(Action::OpenMarketplace.into()).unwrap();
        }
        assert!(sender.try_send(Action::OpenMarketplace.into()).is_err());
        for id in 1..=WORKSPACE_REQUESTS as u64 {
            sender
                .try_send(Action::WorkspaceResult(id, Ok(serde_json::Value::Null)).into())
                .unwrap();
        }
        for _ in 0..ACTIONS {
            assert!(matches!(
                receiver.try_recv().unwrap().action,
                Action::OpenMarketplace
            ));
        }
        for expected in 1..=WORKSPACE_REQUESTS as u64 {
            assert!(
                matches!(receiver.try_recv().unwrap().action,Action::WorkspaceResult(id,Ok(_)) if id==expected)
            );
        }
        assert!(receiver.try_recv().is_err());
    }

    fn resize(project: u64, id: u64) -> Delivery {
        Action::Resize(
            super::super::Key {
                namespace: "a".into(),
                instance: nanobug_plugin_sdk::Instance {
                    project,
                    module: "m".into(),
                },
            },
            nanobug_plugin_sdk::canvas::Viewport {
                id,
                width: 320. + id as f32,
                height: 200.,
                scale: 1.,
                apple_surface: false,
                shaped_line: true,
                appearance: None,
            },
        )
        .into()
    }

    fn take_resize(receiver: &Receiver) -> (u64, u64) {
        let Action::Resize(key, viewport) = receiver.try_recv().unwrap().action else {
            panic!("expected a layout")
        };
        (key.instance.project, viewport.id)
    }

    #[test]
    fn interleaved_layouts_keep_each_projects_last_position_and_the_user_barrier() {
        let (sender, receiver) = channel();
        sender.try_send(resize(1, 1)).unwrap();
        sender.try_send(Action::OpenMarketplace.into()).unwrap();
        for id in 2..=100 {
            for project in 1..=2 {
                sender.try_send(resize(project, id)).unwrap();
            }
        }
        sender.try_send(resize(1, 101)).unwrap();
        sender
            .try_send(Action::WorkspaceResult(42, Ok(serde_json::Value::Null)).into())
            .unwrap();
        sender.try_send(resize(1, 102)).unwrap();
        assert_eq!(take_resize(&receiver), (1, 1));
        assert!(matches!(
            receiver.try_recv().unwrap().action,
            Action::OpenMarketplace
        ));
        assert_eq!(take_resize(&receiver), (2, 100));
        assert_eq!(take_resize(&receiver), (1, 101));
        assert!(matches!(
            receiver.try_recv().unwrap().action,
            Action::WorkspaceResult(42, _)
        ));
        assert_eq!(take_resize(&receiver), (1, 102));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn a_full_user_queue_can_replace_only_an_undelivered_layout_in_its_tail() {
        let (sender, receiver) = channel();
        for _ in 0..ACTIONS - 2 {
            sender.try_send(Action::OpenMarketplace.into()).unwrap();
        }
        sender.try_send(resize(1, 1)).unwrap();
        sender.try_send(resize(2, 2)).unwrap();
        sender.try_send(resize(1, 3)).unwrap();
        assert!(matches!(
            sender.try_send(resize(3, 4)),
            Err(TrySendError::Full(()))
        ));
        assert!(matches!(
            sender.try_send(Action::OpenMarketplace.into()),
            Err(TrySendError::Full(()))
        ));
        for _ in 0..ACTIONS - 2 {
            assert!(matches!(
                receiver.try_recv().unwrap().action,
                Action::OpenMarketplace
            ));
        }
        assert_eq!(take_resize(&receiver), (2, 2));
        assert_eq!(take_resize(&receiver), (1, 3));
        sender.try_send(resize(1, 4)).unwrap();
        assert_eq!(take_resize(&receiver), (1, 4));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn malformed_layouts_generations_and_notices_are_not_coalesced() {
        let (sender, receiver) = channel();
        let send = |id, generation| {
            let mut message = resize(1, id);
            message.layout_generation = Some(generation);
            sender.try_send(message).unwrap();
        };
        send(1, 10);
        send(2, 11);
        let mut invalid = resize(1, 3);
        if let Action::Resize(_, viewport) = &mut invalid.action {
            viewport.height = f32::NAN;
        }
        sender.try_send(invalid).unwrap();
        send(4, 11);
        let notice = super::super::CommandNotice {
            file: true,
            listeners: Vec::new(),
            command: "file.open".into(),
            opening: Some(1),
            status: nanobug_plugin_sdk::commands::Status::Success,
        };
        sender
            .try_send(Action::CommandCompleted(Box::new(notice)).into())
            .unwrap();
        send(5, 11);
        send(6, 11);
        drop(sender);
        for id in 1..=4 {
            assert_eq!(take_resize(&receiver), (1, id));
        }
        assert!(matches!(
            receiver.try_recv().unwrap().action,
            Action::CommandCompleted(_)
        ));
        assert_eq!(take_resize(&receiver), (1, 6));
        assert!(matches!(
            receiver.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn receiver_shutdown_releases_queued_replies_without_holding_a_producer() {
        let (sender, receiver) = channel();
        let (reply, result) = async_channel::bounded(1);
        sender.try_send(Action::FlushForExit(reply).into()).unwrap();
        drop(receiver);
        assert!(result.is_closed());
        assert!(matches!(
            sender.try_send(resize(1, 1)),
            Err(TrySendError::Disconnected(()))
        ));
    }
}
