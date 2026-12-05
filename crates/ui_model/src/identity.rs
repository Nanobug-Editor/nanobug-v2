//! Stable identities are allocated for domain entities, not derived from an array position.

use std::collections::BTreeMap;

/// The caller supplies a domain lookup key and forgets it only after confirmed removal.
/// Hiding/filtering an entity does not erase its identity; a type change does.
pub struct EntityIdentities<K, Kind> {
    next: u64,
    keys: BTreeMap<K, (Kind, u64)>,
}

impl<K, Kind> Default for EntityIdentities<K, Kind> {
    fn default() -> Self {
        Self {
            next: 0,
            keys: BTreeMap::new(),
        }
    }
}

impl<K: Ord, Kind: Eq> EntityIdentities<K, Kind> {
    pub fn identify(&mut self, key: K, kind: Kind) -> u64 {
        if let Some((old, id)) = self.keys.get(&key)
            && *old == kind
        {
            return *id;
        }
        self.next = self
            .next
            .checked_add(1)
            .expect("UI entity identity exhausted");
        self.keys.insert(key, (kind, self.next));
        self.next
    }

    pub fn get(&self, key: &K, kind: &Kind) -> Option<u64> {
        self.keys
            .get(key)
            .filter(|(old, _)| old == kind)
            .map(|(_, id)| *id)
    }

    pub fn forget(&mut self, key: &K) {
        self.keys.remove(key);
    }

    /// Prune confirmed deleted entities without renumbering any retained identity.
    pub fn retain(&mut self, mut live: impl FnMut(&K, &Kind) -> bool) {
        self.keys.retain(|key, (kind, _)| live(key, kind));
    }
}
