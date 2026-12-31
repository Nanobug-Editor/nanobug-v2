//! Validate a single draft, then commit it after the writes affected by its changes finish.
//! The manager command receives its receipt with the publication containing that commit.
use super::{
    Engine, Key, ResultEvent, check_scripts,
    config::{ApplyIssue, ConfigScope},
};
use crate::{
    commands::{Cancellation, CommandResult, Failure},
    i18n,
    plugins::session::{ConfigTarget, PackageReply},
};

type Review = (ConfigTarget, Cancellation, PackageReply);

pub(super) struct Pending {
    revision: u64,
    checked: bool,
    review: Option<Review>,
}

impl Engine {
    fn apply_current(&mut self, review: &Option<Review>) -> CommandResult<()> {
        if let Some((target, cancellation, _)) = review {
            if cancellation.is_cancelled() {
                return Err(Failure::cancelled());
            }
            if !self.config_current(target) || self.installation.occupied() {
                return Err(Failure::unavailable("configuration_changed"));
            }
        }
        Ok(())
    }

    fn finish_apply(&mut self, review: Option<Review>, result: CommandResult<()>) {
        if let Some((_, _, reply)) = review {
            self.installation.queue_receipt(reply, result);
            self.changed = true;
        }
    }

    pub(super) fn start_config_apply(&mut self, scope: ConfigScope, review: Option<Review>) {
        if let Err(error) = self.apply_current(&review) {
            self.finish_apply(review, Err(error));
            return;
        }
        let (revision, scripts) = match self.config.prepare(scope, &self.records) {
            Ok(prepared) => prepared,
            Err(error) => {
                self.config
                    .note_apply_issue(scope, None, ApplyIssue::Validation);
                self.message(format!("{error:#}"));
                self.finish_apply(review, Err(Failure::failed("configuration_invalid")));
                return;
            }
        };
        if self
            .config_applies
            .get(&scope)
            .is_some_and(|old| old.revision == revision)
        {
            self.finish_apply(review, Err(Failure::unavailable("configuration_pending")));
            return;
        }
        let finish = self.finish.clone();
        if !self.install.submit(move || {
            let result = check_scripts(scripts);
            let _ = finish.send(ResultEvent::Config(scope, revision, result));
        }) {
            self.message(i18n::text("plugin_feedback.manager_busy"));
            self.finish_apply(review, Err(Failure::unavailable("plugin_manager_busy")));
            return;
        }
        let pending = Pending {
            revision,
            checked: false,
            review,
        };
        if let Some(old) = self.config_applies.insert(scope, pending) {
            self.finish_apply(
                old.review,
                Err(Failure::unavailable("configuration_changed")),
            );
        }
        self.message(i18n::text("plugin_feedback.checking_config"));
    }

    pub(super) fn config_checked(
        &mut self,
        scope: ConfigScope,
        revision: u64,
        result: anyhow::Result<()>,
    ) {
        let Some(pending) = self
            .config_applies
            .get_mut(&scope)
            .filter(|p| p.revision == revision)
        else {
            return;
        };
        if let Err(error) = result {
            let pending = self.config_applies.remove(&scope).expect("matched apply");
            if self
                .config
                .note_apply_issue(scope, Some(revision), ApplyIssue::Validation)
            {
                self.message(i18n::format(
                    "plugin_feedback.apply_failed",
                    &[("error", &format!("{error:#}"))],
                ));
            }
            self.finish_apply(
                pending.review,
                Err(Failure::failed("configuration_invalid")),
            );
        } else {
            pending.checked = true;
            if self.config_writes_pending(scope, revision) {
                self.message(i18n::text("plugin_feedback.apply_waiting"));
            }
        }
    }

    pub(in crate::plugins::session) fn config_apply_waits_for(&self, owner: &Key) -> bool {
        self.config_applies.iter().any(|(&scope, pending)| {
            pending.checked && self.config_affects_write(scope, pending.revision, owner)
        })
    }

    pub(super) fn advance_config_applies(&mut self) {
        for (scope, pending) in std::mem::take(&mut self.config_applies) {
            let revision = pending.revision;
            if !pending.checked || self.config_writes_pending(scope, revision) {
                self.config_applies.insert(scope, pending);
            } else {
                self.with_package_feedback(|engine| {
                    if let Err(error) = engine.apply_current(&pending.review) {
                        engine.finish_apply(pending.review, Err(error));
                        return;
                    }
                    let result = match engine.config.commit(scope, revision) {
                        Ok(()) => {
                            engine.message(i18n::text("plugin_feedback.config_applied"));
                            Ok(())
                        }
                        Err(error) => {
                            engine
                                .config
                                .note_apply_issue(scope, Some(revision), ApplyIssue::Save);
                            engine.message(i18n::format(
                                "plugin_feedback.apply_failed",
                                &[("error", &format!("{error:#}"))],
                            ));
                            Err(Failure::failed("configuration_save_failed"))
                        }
                    };
                    engine.finish_apply(pending.review, result);
                });
            }
        }
    }
}
