//! Small, byte-bounded LRU for versioned comparison results. No I/O or diff work under the lock.
use super::Cancellation;
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

/// Maximum number of neighbors a provider may schedule at a time.
pub const MAX_PRELOAD: usize = 4;

type Load<K, V> = Box<dyn FnMut(&K, &Cancellation) -> Option<(Arc<V>, usize)> + Send>;

struct Plan<K, V> {
    keys: VecDeque<K>,
    load: Option<Load<K, V>>,
}

struct State<K, V> {
    entries: VecDeque<(K, Arc<V>, usize)>,
    used: usize,
    count: usize,
    bytes: usize,
    active: Option<(K, Cancellation)>,
    pending: Option<Plan<K, V>>,
    running: bool,
}

impl<K: Eq, V> State<K, V> {
    fn get(&mut self, key: &K) -> Option<Arc<V>> {
        let index = self.entries.iter().position(|(k, ..)| k == key)?;
        let entry = self.entries.remove(index)?;
        let value = Arc::clone(&entry.1);
        self.entries.push_back(entry);
        Some(value)
    }

    fn insert(&mut self, key: K, value: Arc<V>, weight: usize) {
        if self.count == 0 || weight > self.bytes {
            return;
        }
        if let Some(index) = self.entries.iter().position(|(k, ..)| *k == key) {
            self.used -= self.entries.remove(index).unwrap().2;
        }
        while self.entries.len() >= self.count || self.used > self.bytes - weight {
            self.used -= self.entries.pop_front().unwrap().2;
        }
        self.entries.push_back((key, value, weight));
        self.used += weight;
    }
}

struct Shared<K, V> {
    state: Mutex<State<K, V>>,
    changed: Condvar,
}

/// A cache belongs to its host session or window. Keys must identify immutable inputs and scope.
/// The caller supplies the retained byte cost, including shared documents, indices and metadata.
pub struct PreviewCache<K, V>(Arc<Shared<K, V>>);

impl<K, V> Clone for PreviewCache<K, V> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<K: Eq + Clone + Send + 'static, V: Send + Sync + 'static> PreviewCache<K, V> {
    /// Oversized results can still be displayed, but never displace smaller cached previews.
    pub fn new(count: usize, bytes: usize) -> Self {
        Self(Arc::new(Shared {
            state: Mutex::new(State {
                count,
                bytes,
                used: 0,
                entries: VecDeque::new(),
                active: None,
                pending: None,
                running: false,
            }),
            changed: Condvar::new(),
        }))
    }

    /// Reuse and promote a previously successful read without waiting for background work.
    pub fn get(&self, key: &K) -> Option<Arc<V>> {
        self.0.state.lock().unwrap().get(key)
    }

    /// Store only complete, validated comparisons.
    pub fn insert(&self, key: K, value: Arc<V>, weight: usize) {
        self.0.state.lock().unwrap().insert(key, value, weight);
    }

    /// Discard previous predictions. Keep a matching in-flight read for foreground adoption.
    pub fn focus(&self, selected: Option<&K>) {
        let mut state = self.0.state.lock().unwrap();
        state.pending = None;
        if let Some((key, cancel)) = &state.active
            && Some(key) != selected
        {
            cancel.cancel();
        }
        self.0.changed.notify_all();
    }

    /// Join only an already running matching prediction on a worker, never on the UI thread.
    pub fn wait_for(&self, key: &K, cancel: &Cancellation) -> Option<Arc<V>> {
        let mut state = self.0.state.lock().unwrap();
        while !cancel.cancelled() {
            if let Some(value) = state.get(key) {
                return Some(value);
            }
            if !state
                .active
                .as_ref()
                .is_some_and(|(k, token)| k == key && !token.cancelled())
            {
                break;
            }
            state = self
                .0
                .changed
                .wait_timeout(state, Duration::from_millis(10))
                .unwrap()
                .0;
        }
        None
    }

    /// Remove obsolete versions and prevent late background jobs from putting them back.
    pub fn retain(&self, valid: impl Fn(&K) -> bool) {
        let mut state = self.0.state.lock().unwrap();
        state.entries.retain(|(k, ..)| valid(k));
        state.used = state.entries.iter().map(|entry| entry.2).sum();
        if let Some(plan) = &mut state.pending {
            plan.keys.retain(&valid);
        }
        if let Some((k, cancel)) = &state.active
            && !valid(k)
        {
            cancel.cancel();
            self.0.changed.notify_all();
        }
    }

    /// Schedule up to four distinct neighbors on one separate lane. New plans replace queued work.
    /// A failed speculative read is silent and can be retried normally on selection.
    pub fn preload(
        &self,
        keys: Vec<K>,
        load: impl FnMut(&K, &Cancellation) -> Option<(Arc<V>, usize)> + Send + 'static,
    ) {
        let mut state = self.0.state.lock().unwrap();
        let mut pending = VecDeque::new();
        for key in keys {
            if !pending.contains(&key)
                && !state.entries.iter().any(|(k, ..)| k == &key)
                && !state
                    .active
                    .as_ref()
                    .is_some_and(|(k, token)| *k == key && !token.cancelled())
            {
                pending.push_back(key);
                if pending.len() == MAX_PRELOAD {
                    break;
                }
            }
        }
        state.pending = (!pending.is_empty()).then(|| Plan {
            keys: pending,
            load: Some(Box::new(load)),
        });
        if state.pending.is_none() || state.running {
            return;
        }
        let cache = self.clone();
        state.running = std::thread::Builder::new()
            .name("comparison-preload".into())
            .spawn(move || cache.drain())
            .is_ok();
        if !state.running {
            state.pending = None;
        }
    }

    fn drain(&self) {
        let mut state = self.0.state.lock().unwrap();
        loop {
            let Some(key) = state
                .pending
                .as_mut()
                .and_then(|plan| plan.keys.pop_front())
            else {
                state.pending = None;
                state.running = false;
                return;
            };
            if state.entries.iter().any(|(k, ..)| *k == key) {
                continue;
            }
            let mut load = state.pending.as_mut().unwrap().load.take().unwrap();
            let token = Cancellation::default();
            state.active = Some((key.clone(), token.clone()));
            drop(state);
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| load(&key, &token)));
            state = self.0.state.lock().unwrap();
            state.active = None;
            let panicked = result.is_err();
            if !token.cancelled() {
                if let Ok(Some((value, weight))) = result {
                    state.insert(key, value, weight);
                }
            }
            if let Some(remaining) = &mut state.pending
                && remaining.load.is_none()
            {
                if panicked {
                    remaining.keys.clear();
                }
                remaining.load = Some(load);
            }
            self.0.changed.notify_all();
        }
    }
}
