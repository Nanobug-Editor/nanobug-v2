//! Keep history storage and its locks off the watcher loop and foreground publication path.

use super::DocumentTarget;
use nanobug::{
    file_history::{HistoryObserver, HistoryStore},
    filesystem::changes::{ChangeBatch, VerifiedMove},
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// A history demand belongs to one project opening, even when its path is later reopened.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Owner {
    pub project: u64,
    pub path: PathBuf,
}

/// Original owners and buffers travel with a durable root handoff; paths alone are not ownership.
#[derive(Clone)]
pub(super) struct ApprovedMove {
    pub owners: Vec<Owner>,
    pub targets: Vec<DocumentTarget>,
    pub change: VerifiedMove,
}

/// Latest live owners and discovered demand; no filesystem work occurs under this lock.
#[derive(Default)]
struct Subscription {
    owners: Vec<Owner>,
    paths: Vec<PathBuf>,
    error: Option<String>,
    retry: bool,
    /// Moves carry identity evidence that a later content rescan cannot reconstruct.
    moves: Vec<ApprovedMove>,
    approved_roots: Vec<ApprovedMove>,
}

impl Subscription {
    /// A path reopening is a new owner; never deliver the old opening's approval to it.
    fn take_approved(&mut self) -> Vec<ApprovedMove> {
        let mut moves = std::mem::take(&mut self.approved_roots);
        for change in &mut moves {
            change.owners.retain(|owner| {
                self.owners
                    .iter()
                    .any(|active| active.project == owner.project)
            });
        }
        moves.retain(|change| !change.owners.is_empty());
        moves
    }
}

/// Bounded archival queue owned by this workspace; dropping it releases the background worker.
pub(super) struct HistoryFeed {
    store: Arc<HistoryStore>,
    shared: Arc<Mutex<Subscription>>,
    sender: async_channel::Sender<(Vec<Owner>, ChangeBatch)>,
    _task: gpui::Task<()>,
}

impl HistoryFeed {
    pub(super) fn new(store: Arc<HistoryStore>, executor: &gpui::BackgroundExecutor) -> Self {
        let shared = Arc::new(Mutex::new(Subscription::default()));
        let current = shared.clone();
        let (sender, receiver) = async_channel::bounded::<(Vec<Owner>, ChangeBatch)>(1);
        let timer = executor.clone();
        let persisted = store.clone();
        let task = executor.spawn(async move {
            let mut previous = Vec::new();
            let mut refresh = Instant::now();
            let mut move_retry = Instant::now();
            let mut move_delay = Duration::from_secs(2);
            loop {
                let (active, moves) = {
                    let mut state = current.lock().unwrap();
                    let moves = if Instant::now() >= move_retry {
                        std::mem::take(&mut state.moves)
                    } else {
                        Vec::new()
                    };
                    (state.owners.clone(), moves)
                };
                let attempted = !moves.is_empty();
                let mut failed = false;
                for mut pending in moves {
                    pending
                        .owners
                        .retain(|owner| active.iter().any(|live| live.project == owner.project));
                    if pending.owners.is_empty() {
                        continue;
                    }
                    for owner in &mut pending.owners {
                        if store.same_live_scope(&owner.path, &pending.change.from) {
                            owner.path = pending.change.from.clone();
                        }
                    }
                    let scopes: Vec<_> = pending
                        .owners
                        .iter()
                        .map(|owner| owner.path.clone())
                        .collect();
                    let batch = ChangeBatch {
                        moves: vec![pending.change.clone()],
                        ..Default::default()
                    };
                    match HistoryObserver.apply_observations(&store, &scopes, &batch) {
                        Ok(applied) => {
                            let mut state = current.lock().unwrap();
                            for change in applied {
                                if pending
                                    .owners
                                    .iter()
                                    .any(|owner| change.destination(&owner.path).is_some())
                                {
                                    state.approved_roots.push(ApprovedMove {
                                        owners: pending.owners.clone(),
                                        targets: pending.targets.clone(),
                                        change,
                                    });
                                }
                            }
                        }
                        Err(error) => {
                            failed = true;
                            let mut state = current.lock().unwrap();
                            state.error = Some(format!("{error:#}"));
                            state.retry = true;
                            state.moves.push(pending);
                        }
                    }
                }
                if failed {
                    move_retry = Instant::now() + move_delay;
                    move_delay = (move_delay * 2).min(Duration::from_secs(30));
                } else if attempted {
                    move_delay = Duration::from_secs(2);
                }
                let owners = current.lock().unwrap().owners.clone();
                if owners != previous || Instant::now() >= refresh {
                    let scopes: Vec<_> = owners.iter().map(|owner| owner.path.clone()).collect();
                    let result = HistoryObserver.subscribed_paths(&store, &scopes);
                    let mut state = current.lock().unwrap();
                    if state.owners == owners {
                        match result {
                            Ok(paths) => state.paths = paths,
                            Err(error) => {
                                state.error = Some(format!("{error:#}"));
                                state.retry = true;
                            }
                        }
                    }
                    previous = owners;
                    refresh = Instant::now() + Duration::from_secs(2);
                }
                while let Ok((owners, batch)) = receiver.try_recv() {
                    let active = current.lock().unwrap().owners.clone();
                    let scopes: Vec<_> = owners
                        .into_iter()
                        .filter(|owner| active.iter().any(|live| live.project == owner.project))
                        .map(|owner| owner.path)
                        .collect();
                    if let Err(error) = HistoryObserver.apply_observations(&store, &scopes, &batch)
                    {
                        let mut state = current.lock().unwrap();
                        state.error = Some(format!("{error:#}"));
                        state.retry = true;
                    }
                }
                if receiver.is_closed() {
                    break;
                }
                timer.timer(Duration::from_millis(100)).await;
            }
        });
        Self {
            store: persisted,
            shared,
            sender,
            _task: task,
        }
    }

    pub(super) fn set_runtime_roots(&self, paths: &[PathBuf]) {
        self.store.set_runtime_roots(paths);
    }

    /// Read demand without waiting on storage, discarding results for closed project openings.
    pub(super) fn paths(
        &self,
        owners: &[Owner],
    ) -> (Vec<PathBuf>, Option<String>, bool, Vec<ApprovedMove>) {
        let mut state = self.shared.lock().unwrap();
        if state.owners != owners {
            state.paths.clear();
            state.owners = owners.to_vec();
        }
        let approved = state.take_approved();
        (
            state.paths.clone(),
            state.error.take(),
            std::mem::take(&mut state.retry),
            approved,
        )
    }

    /// Preserve original ownership before asynchronous archival; saturation requests scoped repair.
    pub(super) fn publish(
        &self,
        owners: Vec<Owner>,
        targets: &[DocumentTarget],
        mut batch: ChangeBatch,
    ) -> bool {
        let scopes: Vec<_> = owners.iter().map(|owner| owner.path.clone()).collect();
        HistoryObserver.stage_moves(&self.store, &scopes, &batch);
        if !batch.moves.is_empty() {
            let mut state = self.shared.lock().unwrap();
            for change in std::mem::take(&mut batch.moves) {
                let mut chained = false;
                for pending in &mut state.moves {
                    if let Some(destination) = change.destination(&pending.change.to) {
                        pending.change.to = destination;
                        chained = true;
                    }
                }
                if !chained
                    && !state.moves.iter().any(|pending| {
                        pending.change.from == change.from && pending.change.to == change.to
                    })
                {
                    if state.moves.len() < 4096 {
                        state.moves.push(ApprovedMove {
                            owners: owners.clone(),
                            targets: targets.to_vec(),
                            change,
                        });
                    } else {
                        state.error = Some("History relocation backlog exceeds 4096 paths; earlier versions remain retained".into());
                        state.retry = true;
                    }
                }
            }
        }
        self.sender.try_send((owners, batch)).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_sync_history_approval_cannot_migrate_a_reopened_project() {
        let old = Owner {
            project: 1,
            path: PathBuf::from("project"),
        };
        let mut state = Subscription {
            owners: vec![Owner {
                project: 2,
                path: old.path.clone(),
            }],
            ..Default::default()
        };
        state.approved_roots.push(ApprovedMove {
            owners: vec![old],
            targets: vec![],
            change: VerifiedMove {
                from: PathBuf::from("project"),
                to: PathBuf::from("moved"),
            },
        });
        assert!(state.take_approved().is_empty());
    }
}
