//! Version-bound language colors for native plugin text, outside ordinary editor/LSP documents.

use super::{Context, Workspace};
use crate::grid::windows::plugin_surface::native::NativeSyntaxStamp;
use gpui::{Task, Window};
use nanobug::plugins::{
    package::Installed,
    session::{ConfigScope, ConfigView, DocumentSyntax, Key, PreviewSyntaxError},
};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

/// Published package/configuration identities invalidate colors without per-frame serialization.
#[derive(Clone)]
struct Source {
    /// Native panel owner, including the project whose settings apply.
    owner: Key,
    /// Immutable installation snapshot, replaced after enable, uninstall, update or rollback.
    installed: Arc<Vec<Installed>>,
    /// Applied settings and explicit module choices used by the language provider.
    configurations: Arc<BTreeMap<ConfigScope, ConfigView>>,
    /// Explicit project SQL preference, independent of whichever normal file is active.
    sql_dialect: Option<String>,
}

impl Source {
    /// Check that this request still belongs to the attached panel and current provider settings.
    fn current(&self, workspace: &Workspace) -> bool {
        let plugins = &workspace.plugins;
        plugins.surface.key.as_ref() == Some(&self.owner)
            && plugins.active == Some(self.owner.instance.project)
            && plugins.session.is_some()
            && Arc::ptr_eq(&self.installed, &plugins.view.installed)
            && Arc::ptr_eq(&self.configurations, &plugins.view.configurations)
            && self.sql_dialect.as_ref() == plugins.sql_dialects.get(&self.owner.instance.project)
    }
}

/// Keep one cancellable request per visible text identity; completed tasks also suppress duplicates.
struct Pending {
    /// Guest filename and local editor opening/revision, never the guest's stale editable text.
    stamp: NativeSyntaxStamp,
    /// Dropping a superseded task drops its receiver and cancels queued work when possible.
    _task: Task<()>,
}

/// Workspace-owned scheduling only; text and applied colors remain owned by the native window.
#[derive(Default)]
pub(super) struct State {
    /// Prevent a callback from a closed/reopened panel matching a reused pane name.
    epoch: u64,
    /// Provider context shared by this batch of panes.
    source: Option<Source>,
    /// Current requests indexed by pane identity.
    pending: BTreeMap<String, Pending>,
}

impl Workspace {
    /// Cancel preview work and clear current colors when their native owner is dismissed.
    pub(super) fn clear_native_preview_syntax(&mut self) {
        let state = &mut self.plugins.native_syntax;
        state.epoch = state.epoch.wrapping_add(1);
        state.source = None;
        state.pending.clear();
        if let Some(panel) = self.plugins.surface.native_mut() {
            for stamp in panel.syntax_stamps() {
                panel.apply_syntax(&stamp.pane, None);
            }
        }
    }

    /// Schedule changed native snapshots during `window` refresh; ordinary project documents stay untouched.
    pub(super) fn sync_native_preview_syntax(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.plugins.surface.key.clone().filter(|key| {
            self.plugins.active == Some(key.instance.project) && self.plugins.session.is_some()
        }) else {
            self.clear_native_preview_syntax();
            return;
        };
        let Some(panel) = self.plugins.surface.native() else {
            self.clear_native_preview_syntax();
            return;
        };
        let stamps = panel.syntax_stamps();
        if !self
            .plugins
            .native_syntax
            .source
            .as_ref()
            .is_some_and(|source| source.current(self))
        {
            self.clear_native_preview_syntax();
            self.plugins.native_syntax.source = Some(Source {
                sql_dialect: self
                    .plugins
                    .sql_dialects
                    .get(&owner.instance.project)
                    .cloned(),
                owner,
                installed: Arc::clone(&self.plugins.view.installed),
                configurations: Arc::clone(&self.plugins.view.configurations),
            });
        }
        self.plugins
            .native_syntax
            .pending
            .retain(|_, pending| stamps.contains(&pending.stamp));
        let source = self
            .plugins
            .native_syntax
            .source
            .as_ref()
            .expect("native source")
            .clone();
        let epoch = self.plugins.native_syntax.epoch;
        for stamp in stamps {
            if self.plugins.native_syntax.pending.contains_key(&stamp.pane) {
                continue;
            }
            if let Some(panel) = self.plugins.surface.native_mut() {
                panel.apply_syntax(&stamp.pane, None);
            }
            let requested = stamp.clone();
            let source = source.clone();
            let task = cx.spawn_in(window, async move |view, cx| {
                // Queue contention does not consume the provider-failure budget. A busy pane
                // retries until accepted or cancelled, without retaining stale text snapshots.
                let mut failures = 0;
                let mut delay = Duration::from_millis(250);
                loop {
                    let receiver = cx
                        .update(|_, cx| {
                            view.update(cx, |workspace, _| {
                                workspace.native_preview_receiver(epoch, &source, &requested)
                            })
                        })
                        .ok()
                        .and_then(Result::ok)
                        .flatten();
                    let Some(receiver) = receiver else {
                        return;
                    };
                    let result = receiver.recv().await;
                    if let Ok(Ok(data)) = result {
                        let _ = cx.update(|_, cx| {
                            let _ = view.update(cx, |workspace, cx| {
                                if workspace.plugins.native_syntax.epoch == epoch
                                    && source.current(workspace)
                                    && let Some(panel) = workspace.plugins.surface.native_mut()
                                    && panel.syntax_stamps().contains(&requested)
                                    && panel.apply_syntax(&requested.pane, data.map(Arc::new))
                                {
                                    cx.notify();
                                }
                            });
                        });
                        return;
                    }
                    if !matches!(result, Ok(Err(PreviewSyntaxError::Busy))) {
                        failures += 1;
                        if failures >= 3 {
                            return;
                        }
                    }
                    cx.background_executor().timer(delay).await;
                    delay = (delay * 2).min(Duration::from_secs(2));
                }
            });
            self.plugins
                .native_syntax
                .pending
                .insert(stamp.pane.clone(), Pending { stamp, _task: task });
        }
    }

    /// Copy only the requested current pane into the restricted Session syntax channel.
    fn native_preview_receiver(
        &self,
        epoch: u64,
        source: &Source,
        stamp: &NativeSyntaxStamp,
    ) -> Option<async_channel::Receiver<Result<Option<DocumentSyntax>, PreviewSyntaxError>>> {
        if self.plugins.native_syntax.epoch != epoch || !source.current(self) {
            return None;
        }
        let panel = self.plugins.surface.native()?;
        if !panel.syntax_stamps().contains(stamp) {
            return None;
        }
        let document = panel.syntax_document(&stamp.pane)?;
        let (reply, receiver) = async_channel::bounded(1);
        if let Err(error) = self.plugins.session.as_ref()?.highlight_preview(
            source.owner.instance.project,
            document.as_ref().clone(),
            reply.clone(),
        ) {
            let _ = reply.try_send(Err(PreviewSyntaxError::Failed(error.to_string())));
        }
        Some(receiver)
    }
}
