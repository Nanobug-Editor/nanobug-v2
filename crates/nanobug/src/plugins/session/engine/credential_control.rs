//! Deliver credential changes and report authentication outcomes without retaining secret data.

use super::{CallKind, Engine, ResultEvent};
use crate::plugins::{
    credentials::{Credentials, DeleteOutcome},
    session::Key,
};
use crate::{
    commands::{Cancellation, Failure},
    plugins::session::{CleanupTarget, CredentialTarget, PackageReply as Reply},
};
use nanobug_plugin_sdk::{CredentialChange, PluginEvent, ServiceResult};
use std::{collections::BTreeMap, time::Duration};
use zeroize::Zeroizing;

type Review = (CredentialTarget, Cancellation, Reply);

impl Engine {
    pub(super) fn clean_retained(
        &mut self,
        target: CleanupTarget,
        review: Option<(Cancellation, Reply)>,
    ) {
        let CleanupTarget {
            namespace,
            digest,
            local,
            credentials,
        } = target;
        let (cancellation, pending) = review.unzip();
        let cancellation = cancellation.unwrap_or_default();
        let result = if cancellation.is_cancelled() {
            Err(Failure::cancelled())
        } else if self.installation.occupied()
            || self.records.contains_key(&namespace)
            || self
                .view
                .retained
                .get(&namespace)
                .is_none_or(|r| r.digest != digest)
            || !local && !credentials
        {
            self.message(crate::i18n::text("plugin_feedback.cleanup_uninstalled"));
            Err(Failure::unavailable("package_changed"))
        } else if local {
            self.store
                .clone()
                .with_retained(&namespace, &digest, || self.clean_local(&namespace))
                .map(|_| self.message(crate::i18n::text("plugin_feedback.cleanup_done")))
                .map_err(|error| {
                    self.message(crate::i18n::format(
                        "plugin_feedback.clean_data",
                        &[("error", &format!("{error:#}"))],
                    ));
                    Failure::failed("plugin_cleanup_failed")
                })
        } else {
            Ok(())
        };
        if result.is_ok() && credentials {
            self.remove_retained_credentials(namespace, digest, cancellation, pending);
        } else if let Some(reply) = pending {
            self.installation.queue_receipt(reply, result);
            self.changed = true;
        }
    }

    fn remove_retained_credentials(
        &mut self,
        namespace: String,
        digest: String,
        cancellation: Cancellation,
        pending: Option<Reply>,
    ) {
        let store = self.store.clone();
        self.queue_credential_delete(namespace, None, pending, move |credential, namespace, _| {
            anyhow::ensure!(!cancellation.is_cancelled(), "Cleanup cancelled");
            store.with_retained(namespace, &digest, || credential.delete(namespace, None))
        });
    }

    pub(super) fn delete_credential(
        &mut self,
        namespace: String,
        slot: Option<String>,
        review: Option<Review>,
    ) {
        if let Some((target, cancellation, reply)) = &review
            && (cancellation.is_cancelled()
                || self.installation.occupied()
                || !self
                    .records
                    .get(&namespace)
                    .is_some_and(|record| target.allows(record)))
        {
            self.installation.queue_receipt(
                reply.clone(),
                Err(Failure::denied("credential_access_denied")),
            );
            self.changed = true;
            return;
        }
        if slot
            .as_ref()
            .is_some_and(|name| !self.can_use_credential(&namespace, name))
        {
            return;
        }
        let store = self.store.clone();
        let pending = review.as_ref().map(|(_, _, reply)| reply.clone());
        self.queue_credential_delete(
            namespace,
            slot,
            pending,
            move |credential, namespace, slot| {
                let authorized = review.as_ref().is_none_or(|(target, cancellation, _)| {
                    !cancellation.is_cancelled()
                        && store
                            .reviewed(namespace, &target.digest)
                            .is_some_and(|record| target.allows(&record))
                });
                if authorized {
                    credential.delete(namespace, slot)
                } else {
                    Err(anyhow::anyhow!(crate::i18n::text(
                        "command_prompt.credential_denied"
                    )))
                }
            },
        );
    }

    fn queue_credential_delete(
        &mut self,
        namespace: String,
        slot: Option<String>,
        pending: Option<Reply>,
        delete: impl FnOnce(&Credentials, &str, Option<&str>) -> anyhow::Result<DeleteOutcome>
        + Send
        + 'static,
    ) {
        let credential = self.credentials.clone();
        let finish = self.finish.clone();
        let busy = pending.clone();
        if !self.credential_io.submit(move || {
            let result = delete(&credential, &namespace, slot.as_deref());
            let _ = finish.send(ResultEvent::Credential(namespace, slot, result, pending));
        }) {
            if let Some(reply) = busy {
                self.installation
                    .queue_receipt(reply, Err(Failure::unavailable("credential_busy")));
            }
            self.message(crate::i18n::text("plugin_feedback.credentials_busy"));
        }
    }
}

/// Only revision numbers are retained here. Saved values live in the system credential store.
#[derive(Default)]
pub(super) struct CredentialEvents {
    slots: BTreeMap<String, BTreeMap<String, u64>>,
}

pub(super) struct AccessResult {
    pub owner: Key,
    pub generation: u64,
    pub slot: String,
    pub revision: u64,
    pub read: bool,
    pub changed: bool,
    pub result: ServiceResult,
}

pub(super) enum Access {
    Read,
    Save(Zeroizing<String>),
    Delete,
}

/// Detachment can be visible before OS credential cleanup completes.
pub(super) struct AccessCompletion {
    pub value: Result<serde_json::Value, String>,
    pub changed: bool,
}

impl Access {
    pub(super) fn run(self, store: &Credentials, namespace: &str, slot: &str) -> AccessCompletion {
        use serde_json::Value;
        let unchanged = |value: anyhow::Result<Value>| AccessCompletion {
            changed: false,
            value: value.map_err(|error| error.to_string()),
        };
        match self {
            Self::Read => unchanged(store.get(namespace, slot).map(|secret| {
                secret.map_or(Value::Null, |secret| Value::String(secret.to_string()))
            })),
            Self::Save(secret) => match store.set(namespace, slot, &secret) {
                Ok(outcome) => AccessCompletion {
                    changed: true,
                    value: outcome
                        .confirmed()
                        .map(|()| Value::Null)
                        .map_err(|error| error.to_string()),
                },
                Err(error) => unchanged(Err(error)),
            },
            Self::Delete => match store.delete(namespace, Some(slot)) {
                Ok(outcome) => AccessCompletion {
                    changed: true,
                    value: match outcome {
                        DeleteOutcome::Removed => Ok(Value::Null),
                        DeleteOutcome::CleanupPending(message) => Err(message),
                    },
                },
                Err(error) => unchanged(Err(error)),
            },
        }
    }
}

impl Engine {
    /// A deleted reference invalidates live users even if its vault entry remains for cleanup.
    pub(super) fn credential_removal_finished(
        &mut self,
        namespace: &str,
        slot: Option<String>,
        result: anyhow::Result<DeleteOutcome>,
    ) {
        self.refresh_credentials();
        match result {
            Ok(outcome) => {
                self.changed_credential(namespace, slot);
                match outcome {
                    DeleteOutcome::Removed => {
                        self.message(crate::i18n::text("plugin_feedback.credential_removed"))
                    }
                    DeleteOutcome::CleanupPending(message) => self.message(message),
                }
            }
            Err(error) => self.message(error.to_string()),
        }
    }

    pub(super) fn changed_credential(&mut self, namespace: &str, slot: Option<String>) {
        let revision = self.next();
        if let Some(slot) = slot {
            let slots = self
                .credential_events
                .slots
                .entry(namespace.into())
                .or_default();
            slots.insert(slot.clone(), revision);
            for (key, errors) in &mut self.view.credential_errors {
                if key.namespace == namespace {
                    errors.remove(&slot);
                }
            }
        } else {
            self.credential_events.slots.remove(namespace);
            self.view
                .credential_errors
                .retain(|key, _| key.namespace != namespace);
        }
        self.view
            .credential_errors
            .retain(|_, errors| !errors.is_empty());
        self.changed = true;
    }

    pub(super) fn advance_credential_events(&mut self) {
        if self.credential_events.slots.is_empty() {
            return;
        }
        let mut ready = Vec::new();
        for (namespace, slots) in &self.credential_events.slots {
            let Some(runtime) = self.lifecycle.runtimes.get(namespace) else {
                continue;
            };
            for (instance, live) in &runtime.instances {
                if !live.opened
                    || live.failure.is_some()
                    || !live.module.credential_events
                    || runtime
                        .calls
                        .values()
                        .any(|call| call.instance == *instance)
                {
                    continue;
                }
                let Some((slot, revision)) = slots.iter().find(|(slot, revision)| {
                    live.credential_seen.get(*slot) != Some(*revision)
                        && self.can_use_credential(namespace, slot)
                }) else {
                    continue;
                };
                let key = Key {
                    namespace: namespace.clone(),
                    instance: instance.clone(),
                };
                if self.lifecycle.wanted.contains_key(&key) && !self.is_draining(instance.project) {
                    ready.push((
                        key,
                        CredentialChange {
                            slot: slot.clone(),
                            revision: *revision,
                        },
                    ));
                    if ready.len() >= 8 {
                        break;
                    }
                }
            }
            if ready.len() >= 8 {
                break;
            }
        }
        for (key, change) in ready {
            self.invoke_with_kind(
                key,
                PluginEvent::CredentialChanged {
                    change: change.clone(),
                },
                None,
                Duration::from_secs(2),
                CallKind::CredentialChange,
                Some(change),
            );
        }
    }

    pub(super) fn credential_access_finished(&mut self, access: AccessResult) {
        let AccessResult {
            owner,
            generation,
            slot,
            revision,
            read,
            changed,
            mut result,
        } = access;
        if changed {
            self.refresh_credentials();
            self.changed_credential(&owner.namespace, Some(slot.clone()));
        }
        let private = read
            && result
                .value
                .as_ref()
                .is_ok_and(serde_json::Value::is_string);
        if private && self.credential_revision(&owner.namespace, &slot) != revision {
            result.value = Err("Credential changed while it was being read. Try again.".into());
            self.event(ResultEvent::Service(owner, generation, result));
        } else if private {
            self.finish_service(&owner.namespace);
            // Private credentials keep their dedicated, non-authorizing callback, but still
            // consume the token so a subsequent explicit read may safely reuse it.
            self.requests
                .continuations
                .remove(&(owner.clone(), generation, result.token));
            let current = self
                .lifecycle
                .runtimes
                .get(&owner.namespace)
                .is_some_and(|runtime| {
                    runtime.generation == generation && runtime.worker.is_some()
                })
                && self.lifecycle.wanted.contains_key(&owner)
                && self.can_use_credential(&owner.namespace, &slot);
            if current {
                self.invoke_with_kind(
                    owner,
                    PluginEvent::ServiceResult { result },
                    None,
                    Duration::from_secs(2),
                    CallKind::CredentialReply,
                    Some(CredentialChange { slot, revision }),
                );
            }
        } else {
            self.event(ResultEvent::Service(owner, generation, result));
        }
    }

    pub(super) fn credential_revision(&self, owner: &str, slot: &str) -> u64 {
        self.credential_events
            .slots
            .get(owner)
            .and_then(|slots| slots.get(slot))
            .copied()
            .unwrap_or(0)
    }

    pub(super) fn credential_check_finished(
        &mut self,
        key: &Key,
        change: &CredentialChange,
        rejected: bool,
    ) {
        if self.credential_revision(&key.namespace, &change.slot) != change.revision
            || !self.lifecycle.wanted.contains_key(key)
        {
            return;
        }
        if rejected {
            self.view
                .credential_errors
                .entry(key.clone())
                .or_default()
                .insert(change.slot.clone());
        } else if let Some(errors) = self.view.credential_errors.get_mut(key) {
            errors.remove(&change.slot);
            if errors.is_empty() {
                self.view.credential_errors.remove(key);
            }
        }
        self.changed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::package::InstallStore;
    use nanobug_plugin_sdk::Instance;
    use std::collections::BTreeSet;

    #[test]
    fn pending_vault_cleanup_invalidates_saved_slot_and_stale_authentication() -> anyhow::Result<()>
    {
        let directory = tempfile::tempdir()?;
        let mut engine = Engine::new(InstallStore::new(directory.path().to_path_buf()), false);
        let owner = Key {
            namespace: "fixture".into(),
            instance: Instance {
                project: 1,
                module: "fixture".into(),
            },
        };
        let slot = "login";
        engine.changed_credential(&owner.namespace, Some(slot.into()));
        let prior = engine.credential_revision(&owner.namespace, slot);
        engine
            .view
            .credential_errors
            .insert(owner.clone(), BTreeSet::from([slot.into()]));

        engine.credential_removal_finished(
            &owner.namespace,
            Some(slot.into()),
            Ok(DeleteOutcome::CleanupPending(
                "Credential detached. Cleanup pending.".into(),
            )),
        );
        assert!(engine.credential_revision(&owner.namespace, slot) > prior);
        assert!(engine.view.credential_errors.is_empty());
        assert_eq!(engine.view.message, "Credential detached. Cleanup pending.");
        Ok(())
    }
}
