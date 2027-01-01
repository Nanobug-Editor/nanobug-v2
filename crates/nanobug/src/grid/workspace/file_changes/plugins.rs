//! Translate metadata invalidations into the existing nonblocking Session channel.

use super::*;
use nanobug::plugins::session::{Action as PluginAction, FileSubscriptions, Key};
use nanobug_plugin_sdk::files;
use std::collections::BTreeMap;

pub(super) type Subscriptions = BTreeMap<Key, FileSubscriptions>;
pub(super) type LanguageSubscriptions =
    BTreeMap<Key, nanobug::plugins::session::LanguageFileSubscriptions>;

/// Capture ownership before I/O so restarted instances cannot receive a previous owner's result.
pub(super) fn interests(
    watches: &Subscriptions,
) -> Vec<nanobug::filesystem::changes::ScopeInterest> {
    watches
        .values()
        .flat_map(|owner| {
            owner
                .watches
                .iter()
                .map(|watch| nanobug::filesystem::changes::ScopeInterest {
                    path: normalized_path(&owner.root.join(&watch.path)),
                    recursive: watch.recursive,
                })
        })
        .collect()
}

impl Workspace {
    pub(super) fn file_language_targets(&mut self) -> LanguageSubscriptions {
        let current = self.language_file_subscriptions();
        if self.file_changes.language_watches != current {
            self.file_changes.language_watches = current.clone();
            self.file_changes.force = true;
        }
        current
    }

    pub(super) fn dispatch_language_files(
        &mut self,
        owners: &LanguageSubscriptions,
        batch: &ChangeBatch,
    ) {
        let Some(session) = &self.plugins.session else {
            return;
        };
        for (key, owner) in owners {
            let changes: Vec<_> = batch
                .patterns
                .iter()
                .filter(|pattern| owner.patterns.contains(&pattern.interest))
                .flat_map(|pattern| pattern.changes.clone())
                .collect();
            if !changes.is_empty()
                && session
                    .send(PluginAction::LanguageFilesChanged {
                        key: key.clone(),
                        server: owner.server,
                        revision: owner.revision,
                        changes,
                    })
                    .is_err()
            {
                self.file_changes.force = true;
            }
        }
    }
    pub(super) fn file_plugin_targets(&mut self) -> Subscriptions {
        let current = self.plugin_file_subscriptions();
        if self.file_changes.plugin_watches != current {
            self.file_changes.plugin_watches = current.clone();
            self.file_changes.force = true;
        }
        current
    }

    pub(super) fn dispatch_file_plugins(&mut self, owners: &Subscriptions, batch: &ChangeBatch) {
        let Some(session) = &self.plugins.session else {
            return;
        };
        for (key, owner) in owners {
            // An implicit decoration provider already has its initial query.
            // Don't launch a native tool for an idle tick. Explicit guest
            // watches, lost events, fallback polling and forced scans still run.
            if owner.status_only && batch.idle_scope_refresh {
                continue;
            }
            let root = normalized_path(&owner.root);
            let mut delivery = files::Batch {
                sequence: batch.sequence,
                ..Default::default()
            };
            for observation in &batch.scopes {
                if !owner.watches.iter().any(|watch| {
                    normalized_path(&owner.root.join(&watch.path)) == observation.interest.path
                        && watch.recursive == observation.interest.recursive
                }) {
                    continue;
                }
                delivery.rescan |= observation.rescan;
                for change in &observation.changes {
                    let Ok(path) = change.path.strip_prefix(&root) else {
                        continue;
                    };
                    use nanobug::filesystem::changes::ScopeChangeKind as Kind;
                    let change = files::Change {
                        path: path.into(),
                        kind: match change.kind {
                            Kind::Created => files::Kind::Created,
                            Kind::Changed => files::Kind::Changed,
                            Kind::Removed => files::Kind::Removed,
                        },
                    };
                    if owner.watches.iter().any(|watch| watch.matches(&change))
                        && !delivery.changes.contains(&change)
                    {
                        delivery.changes.push(change);
                    }
                }
            }
            if delivery.changes.len() > files::MAX_CHANGES {
                delivery.changes.clear();
                delivery.rescan = true;
            }
            if (delivery.rescan || !delivery.changes.is_empty())
                && session
                    .send(PluginAction::FilesChanged {
                        key: key.clone(),
                        generation: owner.generation,
                        revision: owner.revision,
                        root: owner.root.clone(),
                        batch: delivery,
                    })
                    .is_err()
            {
                self.file_changes.force = true;
            }
        }
    }
}
