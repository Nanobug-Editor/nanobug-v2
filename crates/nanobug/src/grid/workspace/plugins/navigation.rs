//! Host-authorized navigation survives presentation coalescing, but never changes owners.
use super::*;
use nanobug::{
    commands::{Call, Origin, Status, Target},
    plugins::session::{OpenFileIntent, State, Surface, View},
};
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Delivery {
    Opening,
    Acknowledge,
    Sent,
}

fn permission(request: &OpenFileIntent) -> String {
    format!("file.open.navigation.{}", request.token)
}

fn current(view: &View, request: &OpenFileIntent) -> bool {
    view.runtime_status
        .get(&request.key.namespace)
        .is_some_and(|runtime| runtime.generation == request.generation)
        && view.modules.get(&request.key) == Some(&State::Ready)
        && view.installed.iter().any(|record| {
            record.enabled
                && record.release.manifest.identity().namespace() == request.key.namespace
                && record.grants.contains(&Permission::ReadProject)
        })
        && view.open_files.iter().any(|pending| {
            pending.key == request.key
                && pending.generation == request.generation
                && pending.token == request.token
                && pending.path == request.path
        })
}

impl Workspace {
    /// Review and dispatch both check the supervisor's live, in-memory intent.
    pub(in crate::grid::workspace) fn authorized_plugin_open(
        &self,
        call: &Call,
        path: &str,
    ) -> bool {
        if !matches!(call.origin(), Origin::Background) || call.chain().count() != 1 {
            return false;
        }
        let Some(session) = &self.plugins.session else {
            return false;
        };
        let Some(project) = self.projects.active_project() else {
            return false;
        };
        let view = session.view();
        view.open_files.iter().any(|request| {
            request.key.instance.project == project.plugin_scope
                && call.target().project == Some(project.plugin_scope)
                && request.path.to_str() == Some(path)
                && call.permits(&permission(request))
                && current(&view, request)
        })
    }

    /// Only execution may resolve the authorized path again. A removed file,
    /// directory or redirected path must never replace the requested file.
    pub(in crate::grid::workspace) fn valid_plugin_open_path(&self, path: &str) -> bool {
        self.projects.active_project().is_some_and(|project| {
            nanobug::plugins::project_path(&project.root, path)
                .is_ok_and(|resolved| resolved == std::path::Path::new(path) && resolved.is_file())
        })
    }

    fn acknowledge_open_file(&mut self, request: &OpenFileIntent) {
        let sent = self.plugins.send(Action::OpenFileHandled {
            key: request.key.clone(),
            generation: request.generation,
            token: request.token,
        });
        self.plugins.handled_open_files.insert(
            (request.key.clone(), request.generation, request.token),
            if sent {
                Delivery::Sent
            } else {
                Delivery::Acknowledge
            },
        );
    }

    fn finish_plugin_open(
        &mut self,
        request: &OpenFileIntent,
        success: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A later publication may reuse both the module and the panel id. The navigation
        // survives coalescing, but its callback cannot dismiss or annotate that newer scene.
        let matches = |s: &Surface| {
            s.generation == request.generation && Some(s.revision) == request.surface_revision
        };
        let attached = self.plugins.surface.key.as_ref() == Some(&request.key)
            && self.plugins.surface.accepted_surface().is_some_and(matches)
            && self.plugins.session.as_ref().is_some_and(|session| {
                session
                    .view()
                    .surfaces
                    .get(&request.key)
                    .is_some_and(matches)
            });
        if let Some((owner, super::native_panel::Opening::Published(publication))) =
            &self.plugins.pending_native_open
            && *owner == request.key
            && publication.generation == request.generation
            && Some(publication.revision) == request.surface_revision
        {
            self.plugins.pending_native_open = None;
        }
        if success {
            if attached {
                self.close_plugin_surface();
            }
        } else {
            let message = nanobug::i18n::text("plugin_manager.open_file_failed").to_owned();
            if attached && let Some(panel) = self.plugins.surface.native_mut() {
                panel.set_error(message);
            } else {
                self.warn_file_change(message, window, cx);
            }
        }
        self.acknowledge_open_file(request);
    }

    pub(in crate::grid::workspace) fn flush_plugin_open_files(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = self.plugins.view.open_files.clone();
        self.plugins.handled_open_files.retain(|key, _| {
            pending.iter().any(|request| {
                (&request.key, request.generation, request.token) == (&key.0, key.1, key.2)
            })
        });
        for request in pending {
            let identity = (request.key.clone(), request.generation, request.token);
            match self.plugins.handled_open_files.get(&identity) {
                Some(Delivery::Acknowledge) => {
                    self.acknowledge_open_file(&request);
                    continue;
                }
                Some(_) => continue,
                None => {}
            }
            if !self
                .plugins
                .session
                .as_ref()
                .is_some_and(|s| current(&s.view(), &request))
            {
                self.acknowledge_open_file(&request);
                continue;
            }
            let project = request.key.instance.project;
            if self
                .projects
                .active_project()
                .is_none_or(|p| p.plugin_scope != project)
                || self.modal_open()
                || self.builtin_native_open()
            {
                continue;
            }
            if self
                .plugins
                .surface
                .key
                .as_ref()
                .is_some_and(|owner| *owner != request.key)
                || self
                    .plugins
                    .pending_native_open
                    .as_ref()
                    .is_some_and(|(owner, _)| *owner != request.key)
            {
                self.acknowledge_open_file(&request);
                continue;
            }
            self.plugins
                .handled_open_files
                .insert(identity, Delivery::Opening);
            let Some(path) = request.path.to_str() else {
                self.finish_plugin_open(&request, false, window, cx);
                continue;
            };
            let call = Call::background(["file.open".to_string(), permission(&request)])
                .with_target(Target {
                    project: Some(project),
                    ..Default::default()
                });
            let result = self.execute_command(
                "file.open",
                json!({"path":path, "mode":"workspace"}),
                call,
                window,
                cx,
            );
            if result.status() == Status::Running {
                cx.spawn_in(window, async move |ws, cx| {
                    let success = result.wait().await.is_ok();
                    let _ = cx.update(|window, cx| {
                        ws.update(cx, |ws, cx| {
                            ws.finish_plugin_open(&request, success, window, cx);
                            ws.plugin_refresh(window, cx);
                        })
                    });
                })
                .detach();
            } else {
                self.finish_plugin_open(
                    &request,
                    result.into_ready().is_some_and(|r| r.is_ok()),
                    window,
                    cx,
                );
            }
        }
    }
}
