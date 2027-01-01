//! Version-bound language colors for native plugin text, outside ordinary editor/LSP documents.

use super::{Context, Workspace};
use crate::grid::windows::plugin_surface::native::NativeSyntaxStamp;
use gpui::{Task, Window};
use nanobug::plugins::{
    package::Installed,
    session::{ConfigScope, ConfigView, DocumentSyntax, Key},
};
use nanobug_plugin_sdk::syntax::{SyntaxRequest, SyntaxResponse, SyntaxStatus};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

/// The actual window owner is part of cancellation identity, independent of its pane names.
#[derive(Clone, PartialEq, Eq)]
enum Owner {
    Plugin(Key),
    History(u64),
}
impl Owner {
    fn project(&self) -> u64 {
        match self {
            Self::Plugin(key) => key.instance.project,
            Self::History(id) => *id,
        }
    }
}
/// Published package/configuration identities invalidate colors without per-frame serialization.
#[derive(Clone)]
struct Source {
    /// Native panel owner, including the project whose settings apply.
    owner: Owner,
    /// Immutable installation snapshot, replaced after enable, uninstall, update or rollback.
    installed: Arc<Vec<Installed>>,
    /// Applied settings and explicit module choices used by the language provider.
    configurations: Arc<BTreeMap<ConfigScope, ConfigView>>,
    /// Explicit project profile preference, independent of whichever normal file is active.
    language_profile: Option<String>,
}

impl Source {
    /// Check that this request still belongs to the attached panel and current provider settings.
    fn current(&self, workspace: &Workspace) -> bool {
        let plugins = &workspace.plugins;
        workspace.native_syntax_owner().as_ref() == Some(&self.owner)
            && plugins.session.is_some()
            && Arc::ptr_eq(&self.installed, &plugins.view.installed)
            && Arc::ptr_eq(&self.configurations, &plugins.view.configurations)
            && self.language_profile.as_ref()
                == plugins.profile_overrides.get(&self.owner.project())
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
    warned: std::collections::BTreeSet<String>,
    /// Provider context shared by this batch of panes.
    source: Option<Source>,
    /// Current requests indexed by pane identity.
    pending: BTreeMap<String, Pending>,
}

impl Workspace {
    /// One scheduler serves plugin panels and built-in history comparisons.
    fn native_syntax_owner(&self) -> Option<Owner> {
        if self.builtin_native_open() {
            self.projects
                .active_project()
                .map(|project| Owner::History(project.plugin_scope))
        } else {
            self.plugins
                .surface
                .key
                .clone()
                .filter(|key| self.plugins.active == Some(key.instance.project))
                .map(Owner::Plugin)
        }
    }
    /// Cancel preview work and clear current colors when their native owner is dismissed.
    pub(super) fn clear_native_preview_syntax(&mut self) {
        let state = &mut self.plugins.native_syntax;
        state.epoch = state.epoch.wrapping_add(1);
        state.source = None;
        state.pending.clear();
        state.warned.clear();
        if let Some(panel) = self.native_overlay_mut() {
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
        let Some(owner) = self
            .native_syntax_owner()
            .filter(|_| self.plugins.session.is_some())
        else {
            self.clear_native_preview_syntax();
            return;
        };
        let Some(panel) = self.native_overlay() else {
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
                language_profile: self
                    .plugins
                    .profile_overrides
                    .get(&owner.project())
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
            // Retain already colored rows while the next viewport is being parsed in the background.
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
                    let Ok(response) = result else {
                        return;
                    };
                    let status = response.status.clone();
                    let done = matches!(
                        status,
                        SyntaxStatus::Ready | SyntaxStatus::Unavailable | SyntaxStatus::TooLarge
                    );
                    let notice = match status {
                        // Plain text and uninstalled languages are normal preview states;
                        // background highlighting must not warn whenever they are reopened.
                        SyntaxStatus::Unavailable => None,
                        SyntaxStatus::TooLarge => {
                            Some("文件超过语法高亮预算，仍可浏览差异".to_owned())
                        }
                        SyntaxStatus::Failed if failures == 2 => {
                            Some("语法高亮暂时失败，将在后台重试".to_owned())
                        }
                        SyntaxStatus::Ready if response.truncated => {
                            Some("语法高亮达到处理预算，部分内容使用普通文字".to_owned())
                        }
                        _ => None,
                    };
                    let _ = cx.update(|window, cx| {
                        let _ = view.update(cx, |workspace, cx| {
                            if workspace.plugins.native_syntax.epoch != epoch
                                || !source.current(workspace)
                                || !workspace
                                    .native_overlay()
                                    .is_some_and(|panel| panel.syntax_stamps().contains(&requested))
                            {
                                return;
                            }
                            if status == SyntaxStatus::Ready {
                                let data = Arc::new(DocumentSyntax {
                                    grammar: None,
                                    path: requested.path.clone(),
                                    version: requested.version,
                                    highlights: response.highlights,
                                });
                                if let Some(panel) = workspace.native_overlay_mut() {
                                    panel.apply_syntax(&requested.pane, Some(data));
                                }
                                cx.notify();
                            }
                            if let Some(message) = notice {
                                let key = format!(
                                    "{:?}:{:?}:{}",
                                    requested.path.extension(),
                                    requested.filetype,
                                    message
                                );
                                if workspace.plugins.native_syntax.warned.insert(key) {
                                    match &source.owner {
                                        Owner::Plugin(key) => {
                                            workspace.warn_native_panel(key.clone(), message)
                                        }
                                        Owner::History(_) => {
                                            workspace.warn_file_history(message, window, cx)
                                        }
                                    }
                                    cx.notify();
                                }
                            }
                        });
                    });
                    if done {
                        return;
                    }
                    if status != SyntaxStatus::Busy {
                        failures += 1;
                    }
                    if failures >= 3 {
                        delay = Duration::from_secs(10);
                    }
                    cx.background_executor().timer(delay).await;
                    delay =
                        (delay * 2).min(Duration::from_secs(if failures >= 3 { 10 } else { 2 }));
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
    ) -> Option<async_channel::Receiver<SyntaxResponse>> {
        if self.plugins.native_syntax.epoch != epoch || !source.current(self) {
            return None;
        }
        let panel = self.native_overlay()?;
        if !panel.syntax_stamps().contains(stamp) {
            return None;
        }
        let (reply, receiver) = async_channel::bounded(1);
        if stamp.bytes > nanobug_plugin_sdk::syntax::MAX_TEXT_BYTES {
            let document = nanobug_plugin_sdk::DocumentSnapshot {
                path: None,
                opening: stamp.version.0,
                revision: stamp.version.1,
                text: String::new(),
            };
            let request = panel.syntax_snapshot(stamp)?;
            if let Err(error) = self
                .plugins
                .session
                .as_ref()?
                .highlight_snapshot(request, reply.clone())
            {
                let mut response = SyntaxResponse::empty(&document, SyntaxStatus::Failed);
                response.message = Some(error.to_string());
                let _ = reply.try_send(response);
            }
            return Some(receiver);
        }
        let document = panel.syntax_document(&stamp.pane)?;
        if let Err(error) = self.plugins.session.as_ref()?.highlight_syntax_in(
            stamp.context,
            Some(source.owner.project()),
            SyntaxRequest {
                document: document.as_ref().clone(),
                filetype: stamp.filetype.clone(),
            },
            reply.clone(),
        ) {
            let mut response = SyntaxResponse::empty(&document, SyntaxStatus::Failed);
            response.message = Some(error.to_string());
            let _ = reply.try_send(response);
        }
        Some(receiver)
    }
}
