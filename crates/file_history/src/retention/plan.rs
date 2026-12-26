//! Plan on immutable metadata. Counting, expiration, quota preview and pruning use one result.
use super::{
    HashMap, HashSet, HistoryEntry, HistoryStore, PruneReport, Result, State, fs, objects,
};
use crate::RetentionPolicy;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Cleanup {
    pub(super) used_bytes: u64,
    pub(super) report: PruneReport,
    pub(super) removed: HashSet<String>,
}

#[derive(Default)]
struct Record<'a> {
    members: Vec<&'a HistoryEntry>,
    timestamp: u64,
    intermediate: bool,
    labelled: bool,
    expired: bool,
}

impl Record<'_> {
    fn priority(&self) -> u8 {
        if self.expired {
            0
        } else if self.intermediate {
            1
        } else if self.labelled {
            3
        } else {
            2
        }
    }
}

/// Group only durable operation ids. Superseded versions are independently recoverable.
fn records(entries: &[HistoryEntry]) -> Vec<Record<'_>> {
    let mut groups = HashMap::new();
    let mut records = Vec::<Record>::new();
    for entry in entries {
        let index = if entry.is_intermediate() {
            records.len()
        } else {
            *groups.entry(&entry.change_set).or_insert(records.len())
        };
        if index == records.len() {
            records.push(Record::default());
        }
        let record = &mut records[index];
        record.members.push(entry);
        record.intermediate = entry.is_intermediate();
        record.labelled |= entry.label.as_ref().is_some_and(|s| !s.trim().is_empty());
        record.timestamp = record.timestamp.max(entry.timestamp_ms);
    }
    records.sort_by_key(|record| record.timestamp);
    records
}

/// A record that one member still needs keeps its other participants too. A busy file may
/// therefore exceed the soft count, but can never displace another file's recent history.
fn expire(records: &mut [Record<'_>], policy: &RetentionPolicy, now: u64) {
    let mut counts = HashMap::new();
    for record in records.iter_mut().rev() {
        let ttl = if record.intermediate {
            policy.max_snapshot_hours.saturating_mul(3_600_000)
        } else {
            policy.max_age_days.saturating_mul(86_400_000)
        };
        record.expired = ttl != 0 && now.saturating_sub(record.timestamp) >= ttl;
        if record.expired || record.intermediate || policy.max_entries_per_file == 0 {
            continue;
        }
        let files: HashSet<_> = record.members.iter().map(|e| &e.file_id).collect();
        if files
            .iter()
            .all(|id| counts.get(id).copied().unwrap_or(0) >= policy.max_entries_per_file)
        {
            record.expired = true;
        } else {
            for id in files {
                *counts.entry(id).or_insert(0usize) += 1;
            }
        }
    }
}

fn references<'a>(
    store: &HistoryStore,
    state: &'a State,
) -> Result<HashMap<&'a str, (u64, usize)>> {
    let mut references = HashMap::<&str, (u64, usize)>::new();
    for digest in state.entries.iter().flat_map(HistoryEntry::objects) {
        let slot = match references.entry(digest) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert((fs::metadata(objects::path(&store.root, digest)?)?.len(), 0))
            }
        };
        slot.1 += 1;
    }
    Ok(references)
}

impl Cleanup {
    pub(super) fn compute(
        store: &HistoryStore,
        state: &State,
        policy: &RetentionPolicy,
        now: u64,
        keep_all: bool,
    ) -> Result<Self> {
        let mut references = references(store, state)?;
        let used_bytes = references.values().map(|(size, _)| size).sum::<u64>();
        let mut report = PruneReport {
            retained_bytes: used_bytes,
            ..Default::default()
        };
        let mut removed = HashSet::new();
        if !keep_all {
            let mut records = records(&state.entries);
            expire(&mut records, policy, now);
            // Stable sort preserves oldest-first ordering within every class.
            records.sort_by_key(Record::priority);
            for record in records {
                if !record.expired && report.retained_bytes <= policy.max_bytes {
                    break;
                }
                report.removed_records += 1;
                for entry in record.members {
                    removed.insert(entry.id.clone());
                    for object in entry.objects() {
                        let (size, count) = references
                            .get_mut(object.as_str())
                            .expect("counted reference");
                        *count -= 1;
                        if *count == 0 {
                            report.retained_bytes -= *size;
                            report.removed_objects += 1;
                        }
                    }
                }
            }
        }
        report.removed_entries = removed.len();
        Ok(Self {
            used_bytes,
            report,
            removed,
        })
    }
}
