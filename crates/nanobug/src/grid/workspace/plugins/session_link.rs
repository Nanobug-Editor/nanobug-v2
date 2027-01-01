//! Workspace adapter for session link.

use super::*;
use crate::grid::workspace::layout::Focus;
use nanobug::plugins::session::{ActiveProfile, LanguageServerPhase};

/// Deduplicate text overlays by shared buffer, but retain each image pane's opening identity.
fn snapshot_identity(document: &nanobug::document::Document) -> (bool, u64) {
    if document.is_file_surface() {
        (true, document.opening)
    } else {
        (false, document.buffer_number())
    }
}

impl PluginCoordinator {
    pub(in crate::grid::workspace) fn file_status(
        &self,
        project: u64,
        path: &std::path::Path,
    ) -> Option<nanobug_plugin_sdk::panel::FileStatus> {
        self.view.file_status(project, path)
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn language_file_subscriptions(
        &self,
    ) -> std::collections::BTreeMap<
        nanobug::plugins::session::Key,
        nanobug::plugins::session::LanguageFileSubscriptions,
    > {
        self.plugins.view.language_file_subscriptions.clone()
    }
    /// Snapshot instance-owned disk interests without exposing mutable plugin coordinator state.
    pub(in crate::grid::workspace) fn plugin_file_subscriptions(
        &self,
    ) -> std::collections::BTreeMap<
        nanobug::plugins::session::Key,
        nanobug::plugins::session::FileSubscriptions,
    > {
        self.plugins.view.file_subscriptions.clone()
    }
    /// Resolve the profile selection only while it belongs to the visible editor buffer.
    pub(in crate::grid::workspace) fn active_language_profile(&self) -> Option<&ActiveProfile> {
        let project = self.projects.active_project()?;
        if project.hidden_pane == Some(Focus::Editor) || project.focus != Focus::Editor {
            return None;
        }
        let document = &project.editor.vim().doc;
        let selection = self
            .plugins
            .view
            .active_profiles
            .get(&project.plugin_scope)?;
        selection
            .matches(document.opening, document.path.as_deref())
            .then_some(selection)
    }

    /// Return the server phase for the visible document or its open project.
    pub(in crate::grid::workspace) fn active_language_server_status(
        &self,
    ) -> Option<(&str, LanguageServerPhase)> {
        let project = self.projects.active_project()?;
        if project.hidden_pane == Some(Focus::Editor) {
            return None;
        }
        let document = &project.editor.vim().doc;
        let status = self
            .plugins
            .view
            .language_servers
            .get(&project.plugin_scope)?;
        status
            .document
            .as_ref()
            .is_none_or(|(opening, path)| {
                project.focus == Focus::Editor
                    && document.opening == *opening
                    && document.path.as_ref() == Some(path)
            })
            .then_some((status.name.as_str(), status.phase))
    }

    /// Drop retired atlas entries only after this frame replaces the one that could use them.
    pub(in crate::grid::workspace) fn retire_canvas_images_after_paint(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
    ) {
        if self.plugins.retired_images.is_empty() || self.plugins.image_retirement_queued {
            return;
        }
        let retiring = std::mem::take(&mut self.plugins.retired_images);
        self.plugins.image_retirement_queued = true;
        let weak = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = weak.update(cx, |workspace, cx| {
                workspace.plugins.image_retirement_queued = false;
                for (id, image) in retiring {
                    if !workspace.plugins.images.contains_key(&id) {
                        let _ = window.drop_image(image);
                    }
                }
                if !workspace.plugins.retired_images.is_empty() {
                    cx.notify();
                }
            });
        });
    }

    /// Record the document revision after the workspace has emitted its scene primitives.
    pub(in crate::grid::workspace) fn trace_document_scene(&mut self) {
        let Some(trace) = &self.plugins.trace else {
            return;
        };
        let Some(project) = self.projects.active_project() else {
            return;
        };
        let document = &project.editor.vim().doc;
        let revision = (document.opening, document.revision);
        if self.plugins.traced_scene.replace(revision) != Some(revision) {
            let body = project
                .editor
                .text_area(self.active_editor_area())
                .pixels(self.metrics);
            trace.mark(
                "document_scene",
                serde_json::json!({
                    "revision": revision.1, "opening": revision.0,
                    "text_origin": [f32::from(body.origin.x), f32::from(body.origin.y)],
                    "cell": [self.metrics.cw, self.metrics.lh],
                }),
            );
        }
    }

    /// The supervisor starts on the first frame boundary, even on a start page with no input.
    pub(in crate::grid::workspace) fn plugin_after_frame(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.plugins.options.is_none() {
            return;
        }
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = view.update(cx, |workspace, cx| {
                // File admission still needs the profile until a live Session replaces it.
                let Some(options) = workspace.plugins.options.take() else {
                    return;
                };
                if let Some(trace) = &workspace.plugins.trace {
                    trace.mark("core_ready", serde_json::json!({ "editable": workspace.projects.active_project().is_some() }));
                }
                let (session, changes) = Session::start(options);
                workspace.plugins.session = Some(session);
                workspace.sync_plugin_projects();
                if workspace.settings.is_some() && !workspace.settings_catalog_started {
                    workspace.begin_plugin_catalog(window, cx);
                }
                if workspace.plugins.open {
                    workspace.plugin_refresh(window, cx);
                }
                cx.spawn_in(window, async move |view, cx| {
                    while changes.recv().await.is_ok() {
                        if cx
                            .update(|window, cx| {
                                view.update(cx, |workspace, cx| {
                                    let previous_view = Arc::clone(&workspace.plugins.view);
                                    let previous_native_panel = workspace.plugins.surface.native().is_some();
                                    let previous_profile = workspace.active_language_profile().cloned();
                                    let packages = workspace.plugins.ready_packages();
                                    workspace.plugins.update_view(&workspace.input_mappings);
                                    // A portable profile may have just imported its legacy state.
                                    if previous_view.operation_root.is_none()
                                        && let Some(root) = &workspace.plugins.view.operation_root
                                    {
                                        workspace.migrate_plugin_shortcuts(&root.join("config/global.json"), window, cx);
                                    }
                                    workspace.refresh_plugin_commands(&previous_view, cx);
                                    workspace.sync_plugin_bindings(window, cx);
                                    workspace.finish_package_requests(packages, window, cx);
                                    workspace.process_plugin_commands(&previous_view, window, cx);
                                    if previous_view.project_trust != workspace.plugins.view.project_trust {
                                        workspace.project_trust_changed(cx);
                                    }
                                    workspace.maybe_prompt_project_trust(window, cx);
                                    workspace.prepare_repository_tools(&previous_view, window, cx);
                                    workspace.process_plugin_workspace_requests(&previous_view,window,cx);
                                    workspace.publish_plugin_ui(window, cx);
                                    let restored_surface = workspace.reattach_project_surface();
                                    let profile_changed = previous_profile.as_ref() != workspace.active_language_profile();
                                    let loading_changed = previous_view.language_server_loading != workspace.plugins.view.language_server_loading;
                                    let previews_changed = previous_view.preview_providers.len()!=workspace.plugins.view.preview_providers.len()
                                        || workspace.plugins.view.preview_providers.iter().any(|(key,p)|previous_view.preview_providers.get(key).is_none_or(|q|!Arc::ptr_eq(p,q)))
                                        || previous_view.file_previews.len() != workspace.plugins.view.file_previews.len()
                                        || workspace.plugins.view.file_previews.iter().any(|(id, preview)| {
                                            previous_view.file_previews.get(id).is_none_or(|old| !Arc::ptr_eq(old, preview))
                                        });
                                    if profile_changed {
                                        if let Some(message) = workspace.active_language_profile().and_then(|s| s.directory_warning.clone()) {
                                            workspace.warn_file_change(message.to_string(), window, cx);
                                        }
                                        workspace.dismiss_completion(cx);
                                        if workspace.plugins.language.as_ref().is_some_and(|results| results.is_completion()) {
                                            workspace.plugins.language = None;
                                            workspace.plugins.open = false;
                                            workspace.plugin_refresh(window, cx);
                                        }
                                    }
                                    if let Some(session) = &workspace.plugins.session {
                                        for (&id, request) in &workspace.plugins.view.text_measurements {
                                            let value = request.lines.iter().zip(request.prepared.iter()).map(|(line, prepared)| {
                                                prepared.clone().unwrap_or_else(|| canvas::measure(window, line, style(cx).font))
                                            }).collect();
                                            let _ = session.send(Action::TextMeasured(id, serde_json::Value::Array(value)));
                                        }
                                    }
                                    if let Some(trace) = &workspace.plugins.trace {
                                        let view = &workspace.plugins.view;
                                        let ready = view.modules.values().filter(|state| **state == nanobug::plugins::session::State::Ready).count();
                                        trace.mark("session_update", serde_json::json!({
                                            "installed": view.installed.len(), "ready": ready, "workers": view.workers.len(),
                                            "worker_pids": view.workers.values().copied().collect::<Vec<_>>(),
                                            "modules": view.modules.len(), "surfaces": view.surfaces.len(),
                                            "drawing_revision": workspace.plugins.surface.key.as_ref()
                                                .and_then(|key| view.surfaces.get(key))
                                                .map(|surface| surface.revision),
                                            "review": view.review.is_some(), "installing": view.installing,
                                            "unmatched": view.modules.values().filter(|state| **state == nanobug::plugins::session::State::Unmatched).count()
                                        }));
                                    }
                                    workspace.plugins.collect_retired_images();
                                    let colors_changed = workspace.projects.active_project().is_some_and(|project| {
                                        let scope = project.plugin_scope;
                                        let before = &previous_view.file_statuses;
                                        let after = &workspace.plugins.view.file_statuses;
                                        before.iter().any(|(key, old)| key.instance.project == scope
                                            && after.get(key).is_none_or(|next| !Arc::ptr_eq(old, next)))
                                            || after.keys().any(|key| key.instance.project == scope && !before.contains_key(key))
                                    });
                                    if workspace.refresh_document_presentation() || colors_changed {
                                        workspace.repaint([nanobug::animation::scroll::ScrollInput::Advance; 3], window, cx);
                                    } else {
                                        workspace.sync_plugin_projects();
                                        if profile_changed {
                                            workspace.refresh_footer(cx);
                                            cx.notify();
                                        }
                                    }
                                    if loading_changed || previews_changed {
                                        cx.notify();
                                    }
                                    let native_panel = workspace.plugins.surface.native().is_some();
                                    if previous_native_panel || native_panel {
                                        // Native open/close and hints arrive asynchronously; do not wait for a key to repaint retained chrome.
                                        workspace.refresh_footer(cx);
                                        workspace.sync_text_input(window, cx);
                                    }
                                    if workspace.plugins.open || workspace.plugins.surface.key.is_some()
                                        || !workspace.plugins.retired_images.is_empty()
                                        || previous_native_panel
                                    {
                                        if restored_surface {
                                            workspace.sync_text_input(window, cx);
                                        }
                                        workspace.update_cursor(window, cx);
                                        cx.notify();
                                    }
                                })
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();
            });
        });
    }

    /// Publish project identity and document changes once per version, without filesystem I/O.
    pub(in crate::grid::workspace) fn sync_plugin_projects(&mut self) {
        if self.plugins.session.is_none() {
            return;
        }
        self.sync_project_plugin_windows();
        let active = self
            .projects
            .active_project()
            .map(|project| project.plugin_scope);
        if let Some(trace) = &self.plugins.trace
            && let Some(doc) = self
                .projects
                .active_project()
                .map(|project| &project.editor.vim().doc)
            && self.plugins.traced_doc != Some((doc.opening, doc.revision))
        {
            self.plugins.traced_doc = Some((doc.opening, doc.revision));
            trace.mark(
                "document_revision",
                serde_json::json!({ "revision": doc.revision, "bytes": doc.text.len() }),
            );
        }
        let document_readers = self
            .plugins
            .view
            .installed
            .iter()
            .any(|record| record.enabled && record.grants.contains(&Permission::ReadDocument));
        let mut saves = nanobug::plugins::session::DocumentSaves::new();
        let projects = self
            .projects
            .ordered()
            .map(|project| {
                let id = project.plugin_scope;
                // Browsing diagnostic results keeps language analysis attached to their source.
                let source = project
                    .editor_by_id(project.result_source_pane())
                    .unwrap_or(&project.editor);
                let doc = &source.vim().doc;
                if doc.save_generation() != 0 {
                    saves.insert((id, doc.opening), doc.save_generation());
                }
                let native = nanobug::plugins::session::builtin_syntax_grammar(
                    doc.path.as_deref(),
                    source.vim().filetype_override().as_deref(),
                )
                .is_some();
                let within_limit = doc.text.len() <= nanobug_plugin_sdk::MAX_DOCUMENT_BYTES;
                let document = ((document_readers || native) && within_limit).then(|| {
                    let snapshot = self
                        .plugins
                        .snapshots
                        .entry(id)
                        .or_insert_with(|| Arc::new(snapshot_from(doc)));
                    if snapshot.opening != doc.opening
                        || snapshot.revision != doc.revision
                        || snapshot.path != doc.path
                    {
                        *snapshot = Arc::new(snapshot_from(doc));
                    }
                    Arc::clone(snapshot)
                });
                let mut remaining = 512 * 1024;
                let open_documents = if document_readers {
                    // Give visible split buffers the first slots in the bounded overlay set.
                    // Text language overlays share a buffer; image policies bind every pane opening.
                    let mut seen = std::collections::BTreeSet::from([snapshot_identity(doc)]);
                    project
                        .page_editors()
                        .map(|(_, editor)| editor.buffer())
                        .chain(source.buffers())
                        .filter_map(|buffer| {
                            let other = &buffer.vim.doc;
                            if buffer.list_owner().is_some()
                                || !seen.insert(snapshot_identity(other))
                                || other.text.len() > nanobug_plugin_sdk::MAX_DOCUMENT_BYTES
                                || other.text.len() > remaining
                            {
                                return None;
                            }
                            remaining -= other.text.len();
                            if other.save_generation() != 0 {
                                saves.insert((id, other.opening), other.save_generation());
                            }
                            let snapshot = self
                                .plugins
                                .open_snapshots
                                .entry((id, other.opening))
                                .or_insert_with(|| Arc::new(snapshot_from(other)));
                            if snapshot.revision != other.revision || snapshot.path != other.path {
                                *snapshot = Arc::new(snapshot_from(other));
                            }
                            Some(Arc::clone(snapshot))
                        })
                        .take(32)
                        .collect()
                } else {
                    Vec::new()
                };
                Project {
                    id,
                    root: project.root.clone(),
                    document,
                    open_documents,
                }
            })
            .collect::<Vec<_>>();
        let visible_syntax = self
            .projects
            .active_project()
            .into_iter()
            .flat_map(|project| {
                let scope = project.plugin_scope;
                let focused = project.active_editor_id();
                project
                    .page_editors()
                    .filter(move |(pane, _)| !project.editor_zoomed() || *pane == focused)
                    .map(move |(_, editor)| (scope, editor.vim()))
            })
            .filter_map(|(scope, vim)| {
                let doc = &vim.doc;
                // The active file still needs syntax when no plugin reads documents, or when
                // it exceeds the ordinary plugin snapshot budget. Reuse an existing publication.
                if projects.iter().any(|project| {
                    project.id == scope
                        && project
                            .document
                            .as_ref()
                            .is_some_and(|snapshot| snapshot.opening == doc.opening)
                }) {
                    return None;
                }
                if doc.text.len() > nanobug_plugin_sdk::syntax::MAX_TEXT_BYTES {
                    return None;
                }
                doc.path.as_ref()?;
                let snapshot = self
                    .plugins
                    .open_snapshots
                    .entry((scope, doc.opening))
                    .or_insert_with(|| Arc::new(snapshot_from(doc)));
                if snapshot.revision != doc.revision || snapshot.path != doc.path {
                    *snapshot = Arc::new(snapshot_from(doc));
                }
                Some(Arc::clone(snapshot))
            })
            .collect::<Vec<_>>();
        self.plugins.snapshots.retain(|id, _| {
            projects
                .iter()
                .any(|project| project.id == *id && project.document.is_some())
        });
        self.plugins.open_snapshots.retain(|(id, opening), _| {
            (Some(*id) == active
                && visible_syntax
                    .iter()
                    .any(|snapshot| snapshot.opening == *opening))
                || projects.iter().any(|project| {
                    project.id == *id
                        && project
                            .open_documents
                            .iter()
                            .any(|snapshot| snapshot.opening == *opening)
                })
        });
        let overrides = self
            .projects
            .ordered()
            .filter_map(|project| {
                let profile = project.editor.buffer().language_profile()?;
                Some((project.plugin_scope, profile))
            })
            .collect();
        let filetypes = self
            .projects
            .ordered()
            .flat_map(|project| {
                project
                    .editors()
                    .flat_map(|(_, editor)| editor.buffers())
                    .filter_map(|buffer| {
                        let filetype = buffer.vim.filetype_override()?;
                        Some(((project.plugin_scope, buffer.vim.doc.opening), filetype))
                    })
            })
            .collect();
        if self.plugins.active != active
            || self.plugins.projects != projects
            || self.plugins.profile_overrides != overrides
            || self.plugins.document_filetypes != filetypes
            || self.plugins.document_saves != saves
            || self.plugins.visible_syntax != visible_syntax
        {
            if self
                .plugins
                .surface
                .key
                .as_ref()
                .is_some_and(|key| Some(key.instance.project) != active)
            {
                self.plugins.surface.clear_attachment();
                self.plugins.composition.clear();
            }
            if self.plugins.active != active {
                self.replace_plugin_commands(active);
            }
            self.plugins.active = active;
            self.plugins.projects = projects;
            self.plugins.profile_overrides = overrides;
            self.plugins.document_filetypes = filetypes;
            self.plugins.document_saves = saves;
            self.plugins.visible_syntax = visible_syntax;
            self.plugins
                .session
                .as_ref()
                .expect("plugin session")
                .sync_documents(
                    active,
                    self.plugins.projects.clone(),
                    self.plugins.profile_overrides.clone(),
                    self.plugins.document_filetypes.clone(),
                    self.plugins.visible_syntax.clone(),
                    self.plugins.document_saves.clone(),
                );
        }
        self.reattach_project_surface();
        self.sync_native_plugin_panel();
    }

    /// Observe native composition length without recording text or credential metadata.
    pub(in crate::grid::workspace) fn trace_plugin_preedit(&self, utf16_units: usize) {
        if self.plugins.accepts_text()
            && !self
                .plugins
                .manager
                .prompt
                .as_ref()
                .is_some_and(|input| matches!(input.kind, Prompt::Credential { .. }))
            && let Some(trace) = &self.plugins.trace
        {
            trace.mark(
                "plugin_preedit",
                serde_json::json!({
                    "units": utf16_units,
                    "surface": self.plugins.surface.focused,
                }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::snapshot_identity;
    use nanobug::document::Document;
    use std::collections::BTreeSet;

    /// Image panes keep separate policies while duplicate text overlays remain coalesced.
    #[test]
    fn image_split_snapshots_keep_each_opening_of_one_shared_buffer() {
        let directory = tempfile::tempdir().unwrap();
        let image = Document::open(&directory.path().join("split.png")).unwrap();
        let split = image.shared_view();
        assert_eq!(image.path, split.path);
        assert_eq!(image.buffer_number(), split.buffer_number());
        assert_ne!(image.opening, split.opening);
        let text = Document::new("shared text");
        let text_split = text.shared_view();
        let identities = [&image, &split, &image, &text, &text_split]
            .into_iter()
            .map(snapshot_identity)
            .collect::<BTreeSet<_>>();
        assert_eq!(identities.len(), 3);
        assert!(identities.contains(&(true, image.opening)));
        assert!(identities.contains(&(true, split.opening)));
    }
}
