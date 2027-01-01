//! Plugin supervisor persistence.

use super::*;

impl Engine {
    /// Persisted state is available only to interactive modules that explicitly declare the contract.
    pub(super) fn ui_state_enabled(&self, key: &Key) -> bool {
        self.records.get(&key.namespace).is_some_and(|record| {
            record
                .release
                .manifest
                .experiments
                .get("ui_state")
                .is_some_and(|value| value == nanobug_plugin_sdk::ui_state::CONTRACT)
                && record
                    .release
                    .manifest
                    .modules
                    .iter()
                    .any(|module| module.id == key.instance.module && module.interactive)
        })
    }

    fn ui_state_slot(&self, key: &Key) -> Option<ui_state::Slot> {
        let project = self.projects.get(&key.instance.project)?;
        Some(ui_state::Slot {
            namespace: key.namespace.clone(),
            project: query::project_key(&project.root),
            module: key.instance.module.clone(),
        })
    }

    /// Deliver a fresh host-owned snapshot only at guest startup, never on ordinary UI events.
    pub(super) fn restore_ui_state(
        &self,
        key: &Key,
    ) -> Option<nanobug_plugin_sdk::ui_state::Snapshot> {
        if !self.ui_state_enabled(key) {
            return None;
        }
        Some(
            self.ui_state
                .lock()
                .unwrap()
                .snapshot(self.ui_state_slot(key)?),
        )
    }

    pub(super) fn record_ui_state(
        &mut self,
        key: &Key,
        patch: BTreeMap<String, serde_json::Value>,
    ) {
        if patch.is_empty() || !self.ui_state_enabled(key) {
            return;
        }
        let Some(slot) = self.ui_state_slot(key) else {
            return;
        };
        let result = self.ui_state.lock().unwrap().record(slot, patch);
        if let Err(error) = result {
            self.message(crate::i18n::format(
                "plugin_feedback.checkpoint",
                &[("error", &format!("{error:#}"))],
            ));
        }
    }

    /// Debounced cache failures are notifications only; they never join the draft shutdown gate.
    fn flush_ui_state(&mut self, force: bool) {
        let flush = force || self.ui_state_write.elapsed() >= DRAFT_INTERVAL;
        let warnings = {
            let mut state = self.ui_state.lock().unwrap();
            if flush {
                state.flush();
            }
            state.take_warnings()
        };
        if flush {
            self.ui_state_write = Instant::now();
        }
        for warning in warnings {
            self.message(warning);
        }
    }

    pub(super) fn draft_for(&self, key: &Key) -> Option<&String> {
        let project = self.projects.get(&key.instance.project)?;
        self.draft.get(
            &key.namespace,
            &query::project_key(&project.root),
            &key.instance.module,
        )
    }

    pub(super) fn set_draft(&mut self, key: Key, text: String) {
        if text.len() > MAX_DRAFT {
            self.message(crate::i18n::text("plugin_feedback.input_long"));
            return;
        }
        let Some(project) = self.projects.get(&key.instance.project) else {
            return;
        };
        if !self.records.get(&key.namespace).is_some_and(|record| {
            record
                .release
                .manifest
                .modules
                .iter()
                .any(|module| module.id == key.instance.module && module.interactive)
        }) {
            return;
        }
        self.draft.record(
            &key.namespace,
            query::project_key(&project.root),
            &key.instance.module,
            text.clone(),
        );
        if let Some(surface) = self.view.surfaces.get_mut(&key) {
            surface.draft = text;
        }
        self.publish_draft_state();
    }

    pub(super) fn draft_scope(&self, scope: Option<u64>) -> anyhow::Result<Option<String>> {
        scope
            .map(|id| {
                self.projects
                    .get(&id)
                    .map(|project| query::project_key(&project.root))
                    .context("Project was closed")
            })
            .transpose()
    }

    pub(super) fn publish_draft_state(&mut self) {
        self.view.draft_pending = self.draft.pending();
        self.changed = true;
    }

    pub(super) fn flush_drafts(&mut self, force: bool, scope: Option<&str>) -> anyhow::Result<()> {
        self.flush_ui_state(force);
        if !self.draft.pending() || (!force && self.draft_write.elapsed() < DRAFT_INTERVAL) {
            return Ok(());
        }
        self.draft_write = Instant::now();
        let result = self.draft.flush(scope);
        if let Err(error) = &result {
            self.message(crate::i18n::format(
                "plugin_feedback.save_input",
                &[("error", &format!("{error:#}"))],
            ));
        }
        self.publish_draft_state();
        result
    }

    pub(super) fn clean_local(&mut self, namespace: &str) -> anyhow::Result<()> {
        self.config.clean_settings(namespace)?;
        self.draft.clean(namespace)?;
        self.ui_state.lock().unwrap().clean(namespace)?;
        self.publish_draft_state();
        Ok(())
    }
}
