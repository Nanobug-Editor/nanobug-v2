//! Route built-in and plugin native windows through common rendering, input and scrolling.

use super::*;
use crate::grid::windows::native_panel::{Effect, NativePanel};
use crate::grid::workspace::viewport::CursorSpace;
use gpui::{ClipboardItem, InteractiveElement, Pixels, Point, ScrollEvent};
use nanobug::animation::scroll::ScrollInput;
use nanobug::commands::{Call, Execution};
use nanobug::plugins::session::PanelOrigin;

pub(in crate::grid::workspace) mod commands;
pub(super) mod controls;
mod editing;
mod selection;
pub(super) use selection::Selection;

#[derive(Clone, Debug)]
pub(super) enum Opening {
    AwaitingReply,
    Published(nanobug::plugins::session::PanelPublication),
}

/// A raw point stays local for the synchronous command dispatch. Serialized callers cannot provide it.
struct Press {
    position: Point<Pixels>,
    clicks: usize,
    modifiers: gpui::Modifiers,
    context: bool,
}

/// Scroll origin captured before a native pane processes an input or advances an animation frame.
struct NativeCursorScroll {
    /// The retained drawing layer also identifies the independent cursor coordinate space.
    panel: gpui::EntityId,
    /// Vertical scroll position in display rows.
    row: f32,
    /// Horizontal scroll position in visual grid columns.
    column: f32,
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::grid::workspace::native_test;
    use anyhow::{Context as _, Result, ensure};
    use gpui::AppContext;
    use nanobug::plugins::session;
    use nanobug_plugin_sdk::{GridSurface, Instance};
    use std::{collections::BTreeMap, sync::Arc};

    /// A stationary caret must not be needed to repaint either side after a local fold toggle.
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn comparison_fold_toggle_paints_without_followup_input() -> Result<()> {
        use nanobug_plugin_sdk::{
            comparison::{ComparisonPane, two_way},
            panel::{Panel, TextDocument},
        };
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        std::fs::create_dir(&project)?;
        let options = session::Options::take(
            &mut vec![
                "--plugin-profile".into(),
                temp.path().join("profile").into_os_string(),
                "--no-plugins".into(),
            ],
            temp.path(),
        )?;
        let old = (0..160)
            .map(|line| format!("source line {line:03}"))
            .collect::<Vec<_>>()
            .join("\n");
        let new = old.replace("source line 080", "changed line 080");
        let diff = nanobug_comparison::compare(&old, &new);
        let pane = |id: &str, text: String| {
            ComparisonPane::new(
                id,
                id,
                TextDocument {
                    id: id.into(),
                    text,
                    ..Default::default()
                },
            )
        };
        let view = two_way(pane("new", new), pane("old", old), &diff.rows, "diff")
            .with_unchanged_folding("Alt+z", 3);
        let frame = Panel {
            id: "immediate-fold".into(),
            focus: Some("new".into()),
            layout: view.layout,
            panes: view.panes,
            ..Default::default()
        };
        native_test::run_async_visible(
            project,
            options,
            |workspace| workspace.plugins.options = None,
            async move |handle, app| {
                let _keep_project = temp;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        let project = workspace.projects.active().plugin_scope;
                        let key = session::Key {
                            namespace: "fold-repaint-test".into(),
                            instance: Instance {
                                project,
                                module: "panel".into(),
                            },
                        };
                        let surface = session::Surface {
                            publication: None,
                            generation: 1,
                            revision: 1,
                            frame: Arc::new(GridSurface {
                                panel: Some(frame),
                                ..Default::default()
                            }),
                            drawing: None,
                            draft: String::new(),
                        };
                        workspace.plugins.view = Arc::new(session::View {
                            surfaces: BTreeMap::from([(key.clone(), surface.clone())]),
                            ..Default::default()
                        });
                        workspace.plugins.active = Some(project);
                        workspace.plugins.surface.attach(key, &surface, true);
                        workspace.sync(window, cx);
                        // Begin this toggle regression from an explicitly expanded comparison.
                        let panel = workspace.native_overlay().expect("comparison attached");
                        ensure!(
                            panel.fold_shortcut().is_some(),
                            "the declared fold binding must be available"
                        );
                        ensure!(
                            !panel.editor().unwrap().vim().doc.hidden_rows().is_empty(),
                            "comparison starts folded"
                        );
                        let context = workspace.shortcut_context();
                        let assigned = workspace
                            .keymap
                            .resolver
                            .map()
                            .resolve(&"Alt+z".parse()?, &context)
                            .and_then(|b| b.command.as_deref());
                        ensure!(
                            assigned == Some("panel.fold"),
                            "no fold binding before the first paint"
                        );
                        workspace.key_down(
                            &KeyDownEvent {
                                keystroke: gpui::Keystroke::parse("alt-z").unwrap(),
                                is_held: false,
                                prefer_character_input: false,
                            },
                            window,
                            cx,
                        );
                        ensure!(
                            workspace
                                .native_overlay()
                                .unwrap()
                                .editor()
                                .unwrap()
                                .vim()
                                .doc
                                .hidden_rows()
                                .is_empty(),
                            "first Alt+z must expand the comparison"
                        );
                        Ok(())
                    })
                })??;
                app.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                let before =
                    app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        workspace.key_down(
                            &KeyDownEvent {
                                keystroke: gpui::Keystroke::parse("alt-z").unwrap(),
                                is_held: false,
                                prefer_character_input: false,
                            },
                            window,
                            cx,
                        );
                        ensure!(
                            !workspace
                                .native_overlay()
                                .unwrap()
                                .editor()
                                .unwrap()
                                .vim()
                                .doc
                                .hidden_rows()
                                .is_empty(),
                            "second Alt+z must collapse the comparison"
                        );
                        for id in ["new", "old"] {
                            let row = workspace
                                .native_overlay()
                                .unwrap()
                                .rendered_text_row(id, 3, cx)
                                .context("retained text layer")?;
                            ensure!(
                                row.contains('⋯'),
                                "{id}: fold state changed but published row is still stale: {row:?}"
                            );
                        }
                        Ok(())
                    })
                })??;
                // Observe the production event loop. No sync, movement key, forced draw or redraw request.
                app.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                let after =
                    app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
                let folded = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        !workspace
                            .native_overlay()
                            .unwrap()
                            .editor()
                            .unwrap()
                            .vim()
                            .doc
                            .hidden_rows()
                            .is_empty()
                    })
                })?;
                ensure!(folded, "Alt+z did not change fold state");
                // Ignore the cursor and fixed chrome; both text columns below the header must change.
                let width = before.width();
                let height = before.height();
                for (start, end) in [
                    (width / 10, width * 4 / 10),
                    (width * 6 / 10, width * 9 / 10),
                ] {
                    let changed = (height / 3..height * 2 / 3).any(|y| {
                        (start..end).any(|x| before.get_pixel(x, y) != after.get_pixel(x, y))
                    });
                    ensure!(
                        changed,
                        "comparison column {start}..{end} kept stale pixels until another input"
                    );
                }
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<()> {
                        for token in ["3", "j", "enter"] {
                            workspace.key_down(
                                &KeyDownEvent {
                                    keystroke: gpui::Keystroke::parse(token).unwrap(),
                                    is_held: false,
                                    prefer_character_input: false,
                                },
                                window,
                                cx,
                            );
                        }
                        for id in ["new", "old"] {
                            let row = workspace
                                .native_overlay()
                                .unwrap()
                                .rendered_text_row(id, 3, cx)
                                .context("retained text layer")?;
                            ensure!(
                                row.contains("source line 003"),
                                "{id}: Enter left the collapsed row in the paint cache: {row:?}"
                            );
                        }
                        Ok(())
                    })
                })??;
                for binding in [
                    serde_json::json!({"keys":"Alt+z", "focus":"native", "unbind":true}),
                    serde_json::json!({"keys":"F8", "focus":"native", "command":"panel.fold", "primary":true}),
                ] {
                    handle
                        .update(app, |ws, window, cx| {
                            ws.execute_command(
                                "keymap.edit",
                                serde_json::json!({"binding":binding}),
                                Call::user(nanobug::commands::Source::Menu),
                                window,
                                cx,
                            )
                        })?
                        .wait()
                        .await?;
                }
                handle.update(app, |ws, window, cx| -> Result<()> {
                    ensure!(ws.command_hints().primary("panel.fold").as_deref() == Some("F8"));
                    let hidden = |ws: &Workspace| {
                        ws.native_overlay()
                            .unwrap()
                            .editor()
                            .unwrap()
                            .vim()
                            .doc
                            .hidden_rows()
                            .to_vec()
                    };
                    let before = hidden(ws);
                    for token in ["alt-z", "f8"] {
                        ws.key_down(
                            &KeyDownEvent {
                                keystroke: gpui::Keystroke::parse(token)?,
                                is_held: false,
                                prefer_character_input: false,
                            },
                            window,
                            cx,
                        );
                        ensure!(
                            (hidden(ws) == before) == (token == "alt-z"),
                            "unexpected fold for {token}"
                        );
                    }
                    Ok(())
                })??;
                Ok(())
            },
        )
    }

    /// A transparent native panel replaces editor and Explorer pixels instead of tinting them.
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_panel_uses_window_material_without_underlying_editor_pixels() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        std::fs::create_dir(&project)?;
        let file = project.join("visible-underlay.txt");
        std::fs::write(&file, "UNDERLYING EDITOR MUST STAY HIDDEN\n".repeat(80))?;
        let options = session::Options::take(
            &mut vec![
                "--plugin-profile".into(),
                temp.path().join("profile").into_os_string(),
                "--no-plugins".into(),
            ],
            temp.path(),
        )?;
        native_test::run_async_visible(
            project,
            options,
            |workspace| workspace.plugins.options = None,
            async move |handle, app| {
                let _keep_project = temp;
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(gpui::size(gpui::px(1360.), gpui::px(780.)))
                })?;
                // Win32 applies the client size on a later foreground message.
                app.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let area = app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> Result<_> {
                        workspace.open(file, window, cx);
                        let project = workspace.projects.active().plugin_scope;
                        let key = session::Key {
                            namespace: "native-background-test".into(),
                            instance: Instance { project, module: "panel".into() },
                        };
                        let frame = serde_json::from_value(serde_json::json!({
                            "id":"background", "layout":{"type":"pane", "id":"empty"},
                            "panes":[{"id":"empty", "title":"Native panel", "content":{"type":"label", "text":""}}]
                        }))?;
                        let surface = session::Surface {
                            publication: None, generation: 1,
                            revision: 1,
                            frame: Arc::new(GridSurface { panel: Some(frame), ..Default::default() }),
                            drawing: None,
                            draft: String::new(),
                        };
                        workspace.plugins.view = Arc::new(session::View {
                            surfaces: BTreeMap::from([(key.clone(), surface.clone())]),
                            ..Default::default()
                        });
                        workspace.plugins.active = Some(project);
                        workspace.plugins.surface.attach(key, &surface, true);
                        workspace.sync(window, cx);
                        let area = workspace.plugin_surface_area().context("native area")?;
                        let metrics = workspace.metrics;
                        let scale = window.scale_factor();
                        let device = |value: gpui::Pixels| (f32::from(value) * scale).round() as u32;
                        let content = Rect { x: area.x + 3, y: area.y + 3, w: area.w.saturating_sub(6), h: area.h.saturating_sub(6) }.pixels(metrics);
                        Ok((device(content.left()), device(content.top()), device(content.right()), device(content.bottom())))
                    })
                })??;
                let image = app.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })??;
                let (left, top, right, bottom) = area;
                ensure!(
                    left > 1 && top < bottom && right < image.width() && bottom < image.height(),
                    "native content bounds {left},{top}..{right},{bottom} exceed captured image {}x{}",
                    image.width(),
                    image.height()
                );
                let material = image.get_pixel(1, (top + bottom) / 2);
                for y in top..bottom {
                    for x in left..right {
                        ensure!(
                            image.get_pixel(x, y) == material,
                            "native panel adds a background or leaks underlying content at {x},{y}"
                        );
                    }
                }
                handle.update(app, |ws, window, cx| -> Result<()> {
                    ws.open_shortcut_help(
                        crate::grid::workspace::layout::Focus::Manager,
                        window,
                        cx,
                    );
                    ensure!(ws.help.is_open() && ws.plugin_surface_area().is_none());
                    Ok(())
                })??;
                let dialog = app.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })??;
                if let Some(output) = std::env::var_os("NANOBUG_DIALOG_CAPTURE") {
                    let dir = std::path::PathBuf::from(output);
                    std::fs::create_dir_all(&dir)?;
                    dialog.save(dir.join("help-native-panel.png"))?;
                }
                // Both strips lie beside the dialog. The bottom right used to be covered
                // by an opaque legacy surface, and the left showed the hidden file tree.
                for x in [left, right - 1] {
                    for y in top..bottom {
                        ensure!(
                            dialog.get_pixel(x, y) == material,
                            "unexpected help backdrop at {x},{y}: {:?} instead of {material:?}",
                            dialog.get_pixel(x, y)
                        );
                    }
                }
                let y = (top + bottom) / 2;
                ensure!(
                    (right..image.width() - 2).any(|x| {
                        image.get_pixel(x, y) != material && dialog.get_pixel(x, y) != material
                    }),
                    "the native pane border disappeared behind shortcut help"
                );
                Ok(())
            },
        )
    }
}

impl Workspace {
    /// Join the focused editable pane to its retained host buffer without activating a tab.
    /// Query the live in-memory grants again on completion, even if UI publication is delayed.
    pub(in crate::grid::workspace) fn native_file_target(
        &self,
    ) -> Option<nanobug::commands::Target> {
        if self.builtin_native_open() || !self.plugins.surface.focused || self.plugins.open {
            return None;
        }
        let panel = self.plugins.surface.native()?;
        let handle = panel.writable_binding()?;
        let doc = &panel.editor()?.vim().doc;
        self.native_bound_target(handle, doc)
    }

    fn native_bound_target(
        &self,
        handle: u64,
        doc: &nanobug::document::Document,
    ) -> Option<nanobug::commands::Target> {
        use nanobug::commands::{FocusTarget, Target};
        let key = self.plugins.surface.key.as_ref()?;
        let view = self.plugins.session.as_ref()?.view();
        let generation = view.surfaces.get(key)?.generation;
        if self.plugins.surface.accepted_surface()?.generation != generation {
            return None;
        }
        let grant = view.document_bindings.get(&handle)?;
        let project = self.projects.active_project()?;
        let buffer = project.session_buffer(doc.buffer_number())?;
        let owner = &buffer.vim.doc;
        if key.instance.project != project.plugin_scope
            || &grant.owner != key
            || grant.generation != generation
            || doc.path.as_ref() != Some(&grant.path)
            || owner.path != doc.path
            || !doc.is_current_snapshot()
            || owner.revision != doc.revision
        {
            return None;
        }
        Some(Target {
            project: Some(project.plugin_scope),
            focus: Some(FocusTarget::NativeDocument { handle, generation }),
            opening: Some(owner.opening),
            buffer_number: Some(doc.buffer_number()),
            ..Default::default()
        })
    }

    /// Resolve grants against their exact module generation and join the owning Session buffer.
    fn bind_native_documents(&mut self) {
        let Some(key) = self.plugins.surface.key.clone() else {
            return;
        };
        let Some(view) = self.plugins.session.as_ref().map(|session| session.view()) else {
            return;
        };
        let Some(generation) = view.surfaces.get(&key).map(|surface| surface.generation) else {
            return;
        };
        if !self
            .plugins
            .surface
            .accepted_surface()
            .is_some_and(|frame| frame.generation == generation)
        {
            return;
        }
        let snapshots = self
            .plugins
            .surface
            .native()
            .map(|panel| panel.snapshot_bindings())
            .unwrap_or_default();
        for (pane, snapshot) in snapshots {
            if self
                .plugins
                .surface
                .native()
                .is_some_and(|panel| panel.has_snapshot(&pane, snapshot))
            {
                continue;
            }
            let grant = view
                .comparison_bindings
                .get(&snapshot.handle)
                .filter(|grant| grant.owner == key && grant.generation == generation)
                .cloned();
            if let Some(grant) = grant {
                if let Some(panel) = self.plugins.surface.native_mut() {
                    panel.bind_snapshot(&pane, snapshot, &grant.data);
                }
            } else if let Some(panel) = self.plugins.surface.native_mut() {
                panel.queue_notice("比较文档引用已失效，请重新选择文件".into());
            }
        }
        let requests = self
            .plugins
            .surface
            .native()
            .map(|panel| panel.document_bindings())
            .unwrap_or_default();
        for (pane, handle) in requests {
            let grant = view
                .document_bindings
                .get(&handle)
                .filter(|grant| grant.owner == key && grant.generation == generation)
                .cloned();
            if grant.is_some()
                && self
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.bound_document(&pane, handle))
            {
                if let Some(panel) = self.plugins.surface.native_mut() {
                    panel.refresh_bound_document(&pane);
                }
                continue;
            }
            let tab = self
                .projects
                .indexed()
                .find(|(_, project)| project.plugin_scope == key.instance.project)
                .map(|(tab, _)| tab);
            let doc = grant.zip(tab).and_then(|(grant, tab)| {
                let scope = self.projects.project_mut(tab).root.clone();
                let mut doc = self
                    .projects
                    .project_mut(tab)
                    .comparison_document(&grant.path)
                    .ok()?;
                match self.recovery.restore_shared(&scope, &mut doc) {
                    Ok(Some(message)) => {
                        if let Some(panel) = self.plugins.surface.native_mut() {
                            panel.queue_notice(message);
                        }
                    }
                    Err(error) => {
                        if let Some(panel) = self.plugins.surface.native_mut() {
                            panel.queue_notice(format!("{error:#}"));
                        }
                    }
                    _ => {}
                }
                Some(doc)
            });
            if let Some(panel) = self.plugins.surface.native_mut() {
                panel.bind_document(&pane, handle, doc);
            }
        }
    }
    /// Borrow the active native panel with its independent `spacing`, metrics, mappings and clock.
    /// `apply` receives shared host services without cloning their retained caches.
    fn with_native_overlay<R>(
        &mut self,
        apply: impl FnOnce(
            &mut NativePanel,
            &crate::ui::text::TextSpacing,
            Metrics,
            &nanobug::vim::InputMappings,
            f64,
        ) -> R,
    ) -> Option<R> {
        let panel = if let Some(conflict) = &mut self.file_changes.conflict {
            &mut conflict.window.panel
        } else if let Some(history) = &mut self.file_history.window {
            &mut history.panel
        } else if !self.plugins.open {
            self.plugins.surface.native_mut()?
        } else {
            return None;
        };
        Some(apply(
            panel,
            &self.spacing,
            self.metrics,
            &self.input_mappings,
            self.scroll_epoch.elapsed().as_secs_f64(),
        ))
    }

    /// A pending shortcut cannot follow a list caret onto another row. Check animation
    /// steps too, as the spring can move the caret after the wheel event has returned.
    fn with_native_navigation<R>(
        &mut self,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut NativePanel, &crate::ui::text::TextSpacing, Metrics, f64) -> R,
    ) -> Option<R> {
        let pending = self.keymap.resolver.prefix().is_some()
            && self.native_overlay_focused()
            && self.shortcut_modal().is_none();
        let (result, changed) = self.with_native_overlay(|panel, spacing, metrics, _, now| {
            let before = if pending && !panel.menu_open() {
                panel.focused_list_row().map(str::to_owned)
            } else {
                None
            };
            let result = apply(panel, spacing, metrics, now);
            let changed = before.is_some() && before.as_deref() != panel.focused_list_row();
            (result, changed)
        })?;
        if changed {
            self.cancel_registered_prefix(cx);
        }
        Some(result)
    }

    /// Capture the focused native viewport without exposing its retained state to other windows.
    fn native_cursor_scroll(&self) -> Option<NativeCursorScroll> {
        if !self.native_overlay_focused() || self.plugins.open {
            return None;
        }
        let viewport = self.native_overlay()?.cursor_viewport(self.metrics)?;
        Some(NativeCursorScroll {
            panel: viewport.panel.entity_id(),
            row: viewport.scroll?.position(),
            column: viewport.columns.map_or(0., |columns| columns.position()),
        })
    }

    /// Rebase the shared animation by the same viewport displacement that moved native text.
    fn follow_native_cursor_scroll(
        &self,
        previous: Option<NativeCursorScroll>,
        cx: &mut Context<Self>,
    ) {
        let Some(previous) = previous else {
            return;
        };
        if self.last_cursor_space != Some(CursorSpace::NativePlugin(previous.panel)) {
            return;
        }
        let Some(viewport) = self
            .native_overlay()
            .and_then(|panel| panel.cursor_viewport(self.metrics))
        else {
            return;
        };
        let Some(rows) = viewport
            .scroll
            .filter(|_| viewport.panel.entity_id() == previous.panel)
        else {
            return;
        };
        self.follow_cursor_scroll(
            rows,
            rows.position() - previous.row,
            viewport
                .columns
                .map(|columns| (columns, columns.position() - previous.column)),
            cx,
        );
    }

    /// Layout built-in history first; only explicitly invoked plugin panels may otherwise attach.
    pub(in crate::grid::workspace) fn sync_native_plugin_panel(&mut self) {
        if self.builtin_native_open() {
            if let Some(area) = self.plugin_surface_area()
                && let Some(panel) = self.native_overlay_mut()
            {
                panel.layout(area);
            }
            return;
        }
        self.plugins
            .surface
            .retain_native(|key| self.plugins.view.surfaces.contains_key(key));
        if let Some((key, Opening::Published(receipt))) = self.plugins.pending_native_open.clone() {
            let view = &self.plugins.view;
            if Some(key.instance.project) != self.plugins.active
                || view.modules.get(&key) != Some(&nanobug::plugins::session::State::Ready)
                || view
                    .runtime_status
                    .get(&key.namespace)
                    .is_none_or(|runtime| runtime.generation != receipt.generation)
            {
                self.plugins.pending_native_open = None;
            } else if let Some(surface) = view.surfaces.get(&key)
                && surface.revision >= receipt.revision
            {
                // The supervisor can coalesce frames between the receipt and paint.
                if surface.generation == receipt.generation
                    && surface
                        .frame
                        .panel
                        .as_ref()
                        .is_some_and(|panel| !panel.closed && panel.id == receipt.id)
                {
                    self.plugins.surface.attach(key, surface, true);
                    self.plugins.open = false;
                }
                self.plugins.pending_native_open = None;
            }
        }
        if let Some(key) = self.plugins.surface.key.clone()
            && let Some(surface) = self.plugins.view.surfaces.get(&key)
        {
            self.plugins.surface.sync_native(surface);
            if self
                .plugins
                .surface
                .native()
                .is_some_and(|panel| panel.frame().closed)
                && !self
                    .native_overlay()
                    .is_some_and(|panel| panel.has_open_error())
                && !self
                    .plugins
                    .view
                    .open_files
                    .iter()
                    .any(|intent| intent.key == key && intent.generation == surface.generation)
            {
                self.close_plugin_surface();
            }
        }
        self.bind_native_documents();
        let enabled = self.keymap.vim_enabled;
        if let Some(panel) = self.native_overlay_mut() {
            panel.set_vim_enabled(enabled);
        }
        if let Some(area) = self.plugin_surface_area()
            && let Some(panel) = self.native_overlay_mut()
        {
            panel.layout(area);
        }
        let effects = self
            .native_overlay_mut()
            .map(|panel| panel.take_effects())
            .unwrap_or_default();
        self.dispatch_native_effects(effects, PanelOrigin::Publication, false);
        self.sync_panel_controls();
        self.sync_surface_controls();
        if let Some(key) = self.plugins.surface.key.clone()
            && let Some(message) = self.plugins.surface.take_publication_error().or_else(|| {
                self.native_overlay_mut()
                    .and_then(|panel| panel.take_notice())
            })
        {
            self.warn_native_panel(key, message);
        }
        self.collect_native_runtime_warning(&Arc::clone(&self.plugins.view));
        self.collect_detached_plugin_notices(&Arc::clone(&self.plugins.view));
    }

    /// Queue built-in history operations or send plugin actions through their published revisions.
    fn native_plugin_effects(&mut self, effects: Vec<Effect>) {
        self.dispatch_native_effects(effects, PanelOrigin::UserInput, false);
    }

    fn dispatch_native_effects(
        &mut self,
        effects: Vec<Effect>,
        origin: PanelOrigin,
        keyboard: bool,
    ) {
        // Built-in comparisons share the same local-focus lifetime as plugin panels.
        for effect in &effects {
            if let Effect::Action { pane, action, .. } = effect
                && let Some(panel) = self.native_overlay_mut()
            {
                panel.prepare_action(pane, action);
            }
        }
        if let Some(conflict) = &mut self.file_changes.conflict {
            conflict.window.pending.extend(effects);
            return;
        }
        if let Some(history) = &mut self.file_history.window {
            history.pending.extend(effects);
            return;
        }
        let defer_selection = keyboard && effects.len() == 1;
        for effect in effects {
            match effect {
                Effect::Action {
                    pane,
                    action,
                    argument,
                } => {
                    let Some(key) = self.plugins.surface.key.clone() else {
                        continue;
                    };
                    let Some(surface) = self.plugins.surface.accepted_surface() else {
                        continue;
                    };
                    let Some(panel) = &surface.frame.panel else {
                        continue;
                    };
                    // A failed guest cannot acknowledge its declared close command. Detach
                    // locally so retained pane state and drafts remain available on reopening.
                    if action == "close"
                        && panel
                            .metadata_actions
                            .iter()
                            .any(|action| action == "close")
                        && matches!(
                            self.plugins.view.modules.get(&key),
                            Some(nanobug::plugins::session::State::Failed(_))
                        )
                    {
                        self.close_plugin_surface();
                        continue;
                    }
                    let request = Action::PanelAction {
                        origin,
                        key,
                        generation: surface.generation,
                        surface_revision: surface.revision,
                        panel_id: panel.id.clone(),
                        panel_revision: panel.revision,
                        menu: (pane == "@menu").then(|| panel.menu.clone()).flatten(),
                        checkbox: self
                            .plugins
                            .surface
                            .native()
                            .filter(|native| {
                                native.frame().revision == panel.revision
                                    && native.selected_checkbox(&pane, &action, &argument)
                            })
                            .and_then(|_| surface.displayed_checkbox()),
                        pane,
                        action,
                        argument,
                    };
                    if defer_selection && self.plugins.can_defer_selection(&request) {
                        self.plugins.pending_selection = Some(Selection::new(surface, request));
                    } else {
                        self.plugins.send(request);
                    }
                }
                Effect::Draft(text) => {
                    self.plugins.surface.draft = text;
                    self.plugins.request_draft();
                }
                Effect::Clipboard(_) | Effect::OpenUrl(_) | Effect::Save => {}
                Effect::Close => self.close_plugin_surface(),
            }
        }
        // Native comparison edits share the buffer store, but the covered editor view may not
        // receive a normal workspace sync while the panel is open. Refresh its text/dirty state
        // after every native input (including undo and save), before any follow-up operation.
        if let Some(project) = self.projects.active_project_mut() {
            project.refresh_shared_documents();
        }
    }

    /// Versions and grants can change after the last UI publication but before an IME commit.
    fn native_input_current(&self) -> bool {
        if self.builtin_native_open() {
            return true;
        }
        let Some(panel) = self.plugins.surface.native() else {
            return false;
        };
        if panel
            .editor()
            .is_some_and(|editor| editor.vim().is_read_only())
        {
            return true;
        }
        if panel.writable_binding().is_some() {
            return self.native_file_target().is_some();
        }
        let Some(key) = self.plugins.surface.key.as_ref() else {
            return false;
        };
        let Some(shown) = self.plugins.surface.accepted_surface() else {
            return false;
        };
        let Some(session) = self.plugins.session.as_ref() else {
            return false;
        };
        let view = session.view();
        self.plugins.surface.focused
            && self
                .projects
                .active_project()
                .is_some_and(|p| p.plugin_scope == key.instance.project)
            && matches!(
                view.modules.get(key),
                Some(nanobug::plugins::session::State::Ready)
            )
            && view.surfaces.get(key).is_some_and(|live| {
                live.generation == shown.generation
                    && live
                        .frame
                        .panel
                        .as_ref()
                        .is_some_and(|frame| frame.id == panel.frame().id && !frame.closed)
            })
    }

    /// A printable key goes to the IME. Only raw image data and Vim grammar survive key resolution.
    pub(in crate::grid::workspace) fn native_plugin_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.plugins.open || self.native_overlay().is_none() {
            return false;
        }
        if event.keystroke.key == "f4" && event.keystroke.modifiers.alt {
            return false;
        }
        self.sync_native_plugin_panel();
        let scroll = self.native_cursor_scroll();
        let key = &event.keystroke;
        // Windows delivers ordinary characters after an unconsumed key-down. IME commits
        // already use native_plugin_text, so consuming these keys silently loses ASCII input.
        // A layout can omit its character prediction; the raw printable key must still reach it.
        let printable = key
            .key_char
            .as_ref()
            .is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
            || key.key == "space"
            || key.key.chars().count() == 1 && !key.key.chars().any(char::is_control);
        if printable
            && self.native_overlay().is_some_and(|panel| {
                panel.accepts_text()
                    && (event.prefer_character_input
                        || !key.modifiers.control
                            && !key.modifiers.platform
                            && !key.modifiers.alt
                            && !key.modifiers.function
                            && panel
                                .editor()
                                .is_some_and(|editor| !editor.wants_language_chord(key)))
            })
        {
            return false;
        }
        if !self.native_input_current() {
            return true;
        }
        if self
            .native_overlay_mut()
            .is_some_and(|panel| panel.forward_image_key(key))
        {
            self.plugin_refresh(window, cx);
            return true;
        }
        let history = self.file_history.window.is_some() && self.file_changes.conflict.is_none();
        let grammar = self
            .native_overlay()
            .and_then(|panel| panel.unlocked_editor())
            .is_some_and(|editor| {
                let vim = editor.vim();
                editor.wants_language_chord(key)
                    || vim.is_plain()
                    || vim.awaits_literal_argument()
                    || matches!(vim.command_position(), "argument" | "confirmation")
                    || !key.modifiers.modified()
                        && matches!(key.key.as_bytes(), [b'1'..=b'9'])
                        && matches!(vim.command_position(), "command" | "operator")
                    || crate::ui::keys::stroke(key)
                        .is_ok_and(|stroke| vim.consumes_count_key(stroke.as_str()))
            });
        if history || grammar {
            let root = self.projects.active().root.clone();
            let effects = self
                .with_native_overlay(|panel, spacing, _, _, now| {
                    panel.editor_input(key, spacing, &root, now)
                })
                .unwrap_or_default();
            self.finish_native_input(effects, scroll, self.vim_call(), window, cx);
        }
        true
    }

    fn finish_native_input(
        &mut self,
        effects: Vec<Effect>,
        scroll: Option<NativeCursorScroll>,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        for effect in &effects {
            if let Effect::Clipboard(text) = effect
                && call.permits("clipboard.write")
            {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            }
            if let Effect::OpenUrl(url) = effect
                && call.permits("url.open")
            {
                cx.open_url(url);
            }
        }
        let save = effects.iter().any(|effect| matches!(effect, Effect::Save));
        let first = self.plugins.pending_selection.is_none();
        self.dispatch_native_effects(
            effects,
            PanelOrigin::UserInput,
            matches!(
                call.origin(),
                nanobug::commands::Origin::User(nanobug::commands::Source::Keyboard)
            ),
        );
        if first && self.plugins.pending_selection.is_some() {
            let owner = cx.weak_entity();
            window.defer(cx, move |_, cx| {
                let _ = owner.update(cx, |workspace, _| {
                    if let Some(selection) = workspace.plugins.take_selection()
                        && !workspace.builtin_native_open()
                    {
                        workspace.plugins.send(*selection);
                    }
                });
            });
        }
        let result = if save {
            use crate::grid::workspace::file_commands::{SAVE, SaveArgs};
            self.invoke_command(SAVE, SaveArgs::default(), call, window, cx)
        } else {
            Execution::success(())
        };
        self.follow_native_cursor_scroll(scroll, cx);
        self.cursor
            .update(cx, |cursor, cx| cursor.activity(window, cx));
        self.plugin_refresh(window, cx);
        result
    }

    pub(in crate::grid::workspace) fn run_native_editor_command(
        &mut self,
        apply: impl FnOnce(
            &mut crate::grid::windows::editor::EditorWindow,
            crate::grid::render::Rect,
            &crate::ui::text::TextSpacing,
        ) -> crate::grid::windows::editor::EditResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.native_input_current() {
            return;
        }
        let Some((edit, effects)) = self.with_native_overlay(|panel, spacing, _, _, _| {
            let area = panel.editor_area(panel.focus()).unwrap_or_default();
            let editor = panel.editor_mut().expect("validated native editor");
            let before = editor.vim().doc.revision;
            let edit = apply(editor, area, spacing);
            (edit, panel.finish_editor_command(before))
        }) else {
            return;
        };
        self.apply_edit(edit, window, cx);
        self.native_plugin_effects(effects);
        self.advance_native_plugin(ScrollInput::Reveal, ScrollInput::Reveal, cx);
        self.plugin_refresh(window, cx);
    }

    /// Commit confirmed system-IME text into the focused Vim editor and durable draft store.
    pub(in crate::grid::workspace) fn native_plugin_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.plugins.open || self.native_overlay().is_none() {
            return false;
        }
        if !self.native_input_current() {
            return true;
        }
        let effects = self.native_overlay_mut().unwrap().text(text);
        self.native_plugin_effects(effects);
        self.advance_native_plugin(ScrollInput::Reveal, ScrollInput::Reveal, cx);
        self.plugin_refresh(window, cx);
        true
    }

    /// Forward native click counts so lists can distinguish selection from double-click activation.
    pub(in crate::grid::workspace) fn native_plugin_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.dispatch_panel_press(event, false, window, cx)
    }

    /// A right click freezes the pointed row without invoking its selection or activation callback.
    pub(in crate::grid::workspace) fn native_plugin_context_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.dispatch_panel_press(event, true, window, cx)
    }

    fn dispatch_panel_press(
        &mut self,
        event: &MouseDownEvent,
        context: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use nanobug::commands::Source;
        if self.plugins.open || self.native_overlay().is_none() {
            return false;
        }
        let Some(area) = self.plugin_surface_area() else {
            return false;
        };
        let (x, y) = self.metrics.cell(event.position);
        if !area.contains(x, y) && !self.native_overlay().is_some_and(|p| p.context_open()) {
            return false;
        }
        if !self.builtin_native_open() {
            if !self
                .plugins
                .surface
                .native_hits_current(area, self.metrics, cx)
            {
                return true;
            }
            self.plugins.surface.focused = true;
        }
        window.focus(&self.focus_handle, cx);
        let call = Call::user(Source::Pointer);
        if !context
            && !self.builtin_native_open()
            && let Some(hit) = self
                .native_overlay()
                .and_then(|panel| panel.hunk_at(event.position, self.metrics))
        {
            if let Ok(hit) = hit {
                self.plugins.panel_controls.clicked = Some(hit);
                self.run_user_command("panel.apply_hunk", serde_json::json!({}), call, window, cx);
                self.plugins.panel_controls.clicked = None;
            }
            return true;
        }
        let press = Press {
            position: event.position,
            clicks: event.click_count,
            modifiers: event.modifiers,
            context,
        };
        if self.file_history.window.is_some() && self.file_changes.conflict.is_none() {
            self.apply_panel_press(press, call, window, cx);
        } else {
            self.plugins.panel_controls.press = Some(press);
            self.run_user_command("panel.activate", serde_json::json!({}), call, window, cx);
            self.plugins.panel_controls.press = None;
        }
        true
    }

    fn has_panel_press(&self, req: &nanobug::commands::Invocation) -> bool {
        self.plugins.panel_controls.press.is_some()
            && matches!(
                req.call.origin(),
                nanobug::commands::Origin::User(nanobug::commands::Source::Pointer)
            )
    }

    fn apply_panel_press(
        &mut self,
        press: Press,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let Some(area) = self.plugin_surface_area() else {
            return Execution::failure(nanobug::commands::Failure::unavailable("inactive_focus"));
        };
        let scroll = self.native_cursor_scroll();
        let effects = self
            .with_native_navigation(cx, |panel, spacing, metrics, now| {
                panel.layout(area);
                if press.context {
                    panel.context_request(press.position, metrics)
                } else {
                    panel.press_select(
                        press.position,
                        press.clicks,
                        press.modifiers,
                        metrics,
                        spacing,
                        now,
                    )
                }
            })
            .unwrap_or_default();
        self.finish_native_input(effects, scroll, call, window, cx)
    }

    /// One cancellable timer belongs to each open native menu; movement never starts Git reads.
    pub(in crate::grid::workspace) fn hover_native_context_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .native_overlay()
            .is_some_and(|panel| panel.context_open())
        {
            return false;
        }
        let ticket = self
            .with_native_overlay(|panel, spacing, metrics, _, _| {
                panel.context_hover(position, metrics, spacing)
            })
            .flatten();
        self.plugin_refresh(window, cx);
        if let Some(ticket) = ticket {
            let task = cx.spawn(async move |workspace, cx| {
                ticket.wait(cx.background_executor()).await;
                let _ = workspace.update(cx, |workspace, cx| {
                    if workspace
                        .native_overlay_mut()
                        .is_some_and(|panel| panel.finish_context_hover(ticket))
                    {
                        workspace.prepare_native_view(cx);
                        cx.notify();
                    }
                });
            });
            if let Some(panel) = self.native_overlay_mut() {
                panel.retain_context_hover(task);
            }
        }
        true
    }

    /// The menu and its immutable action target must belong to the present input owner.
    pub(in crate::grid::workspace) fn accepts_native_menu_wheel(
        &self,
        req: &nanobug::commands::Invocation,
        direction: &str,
        rows: isize,
    ) -> bool {
        use nanobug::commands::{Origin, Source};
        req.call.chain().eq([&Origin::User(Source::Pointer)])
            && direction == if rows > 0 { "down" } else { "up" }
            && self.native_overlay_focused()
            && self.shortcut_modal().is_none()
            && self.native_overlay().is_some_and(|panel| {
                panel.context_open() && panel.pending_menu_wheel() == Some(rows)
            })
    }

    pub(in crate::grid::workspace) fn scroll_native_menu(
        &mut self,
        rows: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.advance_native_plugin(ScrollInput::Wheel(rows), ScrollInput::Advance, cx);
        self.cursor
            .update(cx, |cursor, cx| cursor.activity(window, cx));
        self.plugin_refresh(window, cx);
    }

    /// Smooth scroll input belongs exclusively to the native panel while it covers the workspace.
    pub(in crate::grid::workspace) fn native_plugin_scroll(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.plugins.open || self.native_overlay().is_none() {
            return false;
        }
        let delta = event.delta.pixel_delta(gpui::px(self.metrics.lh));
        if self.native_overlay().is_some_and(NativePanel::context_open) {
            if !self.native_overlay_focused()
                || self.shortcut_modal().is_some()
                || event.modifiers.shift
                || delta.x != gpui::px(0.)
                || delta.y == gpui::px(0.)
            {
                return true;
            }
            if let Some(rows) = self
                .with_native_overlay(|panel, spacing, metrics, _, _| {
                    panel.menu_wheel_rows(
                        event.position,
                        metrics,
                        spacing,
                        -f32::from(delta.y) / metrics.lh,
                    )
                })
                .flatten()
            {
                let history =
                    self.file_history.window.is_some() && self.file_changes.conflict.is_none();
                self.run_user_command(
                    if history { "history.move" } else { "panel.menu" },
                    serde_json::json!({"to":if rows > 0 { "down" } else { "up" }, "wheel_rows":rows}),
                    Call::user(nanobug::commands::Source::Pointer),
                    window,
                    cx,
                );
                if let Some(panel) = self.native_overlay_mut() {
                    panel.finish_menu_wheel();
                }
            }
            return true;
        }
        let Some(area) = self.plugin_surface_area() else {
            return false;
        };
        let (x, y) = self.metrics.cell(event.position);
        if !area.contains(x, y) {
            return false;
        }
        let metrics = self.metrics;
        if self.native_overlay_mut().is_some_and(|panel| {
            panel.wheel_surface(event.position, metrics, [delta.x.into(), delta.y.into()])
        }) {
            self.schedule_scroll(window, cx);
            cx.notify();
            return true;
        }
        let pixels = event.delta.pixel_delta(gpui::px(self.metrics.cw));
        let horizontal = event.modifiers.shift || pixels.x != gpui::px(0.);
        let (rows, columns) = if horizontal {
            let delta = f32::from(if pixels.x != gpui::px(0.) {
                pixels.x
            } else {
                pixels.y
            });
            let delta = self
                .with_native_overlay(|panel, _, metrics, _, _| {
                    panel.wheel_columns_at(event.position, metrics, delta)
                })
                .unwrap_or(0);
            (
                ScrollInput::Advance,
                ScrollInput::Wheel(delta.saturating_neg()),
            )
        } else {
            (
                ScrollInput::Wheel(self.take_wheel_rows(event).saturating_neg()),
                ScrollInput::Advance,
            )
        };
        let scroll = self.native_cursor_scroll();
        let effects = self
            .with_native_navigation(cx, |panel, spacing, metrics, now| {
                panel.scroll_at(event.position, metrics, spacing, rows, columns, now)
            })
            .unwrap_or_default();
        self.native_plugin_effects(effects);
        self.follow_history_scroll(window, cx);
        self.follow_native_cursor_scroll(scroll, cx);
        self.cursor
            .update(cx, |cursor, cx| cursor.activity(window, cx));
        self.plugin_refresh(window, cx);
        true
    }

    /// Advance only panel-owned animations; the covered ordinary editor remains stationary.
    pub(in crate::grid::workspace) fn advance_native_plugin(
        &mut self,
        rows: ScrollInput,
        columns: ScrollInput,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(area) = self.plugin_surface_area() else {
            return false;
        };
        let menu = self
            .native_overlay()
            .and_then(NativePanel::menu_navigation_target);
        let scroll = self.native_cursor_scroll();
        let Some(()) = self.with_native_navigation(cx, |panel, spacing, _, now| {
            panel.layout(area);
            panel.advance(spacing, rows, columns, now);
        }) else {
            return false;
        };
        if menu.is_some()
            && menu
                != self
                    .native_overlay()
                    .and_then(NativePanel::menu_navigation_target)
        {
            if self.keymap.resolver.prefix().is_some()
                && self.native_overlay_focused()
                && self.shortcut_modal().is_none()
            {
                self.cancel_registered_prefix(cx);
            }
            self.sync_panel_controls();
        }
        self.follow_native_cursor_scroll(scroll, cx);
        true
    }

    /// Preserve native Vim drag selection inside the plugin's independently clipped editor.
    pub(in crate::grid::workspace) fn drag_native_plugin(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !event.dragging() || self.plugins.open {
            return false;
        }
        let changed = self
            .with_native_overlay(|panel, spacing, metrics, _, _| {
                panel.drag(event.position, metrics, spacing)
            })
            .unwrap_or(false);
        if changed {
            self.advance_native_plugin(ScrollInput::Reveal, ScrollInput::Reveal, cx);
            self.plugin_refresh(window, cx);
        }
        changed
    }

    /// Publish all dependent child layers before GPUI can reuse an ancestor's cached scene.
    /// This is shared by local navigation, fold/resize and asynchronous guest replacement.
    pub(in crate::grid::workspace) fn prepare_native_view(&mut self, cx: &mut Context<Self>) {
        self.refresh_history_keys();
        self.with_native_overlay(|panel, spacing, metrics, mappings, _| {
            panel.layers(metrics, spacing, mappings, None, cx);
        });
    }

    /// Share the native window layout and footer clip with dialog backdrop capture.
    /// Only foreground painting publishes hit targets and acknowledges guest frames.
    pub(in crate::grid::workspace) fn native_panel_layers(
        &mut self,
        area: Rect,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<crate::grid::render::GridLayer>> {
        self.refresh_history_keys();
        let mut clip = area.pixels(self.metrics);
        if self.show_workspace_footer() {
            clip.size.height = (self.footer_bounds().top() - clip.top()).max(gpui::px(0.));
        }
        let pose = self.motion.native_menu.pose();
        let mut layers = self.with_native_overlay(|panel, spacing, metrics, mappings, now| {
            panel.layout(area);
            panel.advance(spacing, ScrollInput::Advance, ScrollInput::Advance, now);
            panel.animated_layers(metrics, spacing, mappings, Some((window, pose)), cx)
        })?;
        for layer in &mut layers {
            layer.clip = Some(layer.clip.unwrap_or(layer.bounds).intersect(&clip));
        }
        Some(layers)
    }

    /// Draw native components using their existing editor/list layers and theme material.
    pub(in crate::grid::workspace) fn native_plugin_element(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.native_plugin_element_clipped(|_, _| None, window, cx)
    }

    /// Publish the original panes once. Only the paint clips are split around passive overlays.
    pub(in crate::grid::workspace) fn native_plugin_element_clipped(
        &mut self,
        visible: impl FnOnce(
            &[crate::grid::render::GridLayer],
            &gpui::App,
        ) -> Option<Vec<crate::ui::components::grid_dialog::PopupMask>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.sync_native_plugin_panel();
        self.sync_native_preview_syntax(window, cx);
        let area = self.plugin_surface_area()?;
        let scroll = self.native_cursor_scroll();
        let publication = self.plugins.surface.begin_publication_frame();
        let layers = self.native_panel_layers(area, window, cx)?;
        let hits = self
            .plugins
            .surface
            .begin_native_hit_frame(area, self.metrics, &layers, cx);
        self.follow_native_cursor_scroll(scroll, cx);
        // New native layers must exist before the cursor selects its drawing/effect owner.
        self.update_cursor(window, cx);
        self.schedule_scroll(window, cx);
        if let Some(panel) = self.native_overlay().filter(|panel| panel.menu_open()) {
            let masks = panel.menu_masks(self.metrics, window, cx);
            for mask in masks {
                self.motion.native_menu.mask(mask);
            }
            for layer in &layers {
                if self
                    .native_overlay()
                    .is_some_and(|panel| panel.is_menu_layer(layer))
                {
                    self.motion.native_menu.layer(layer, cx);
                }
            }
        }
        let visible = visible(&layers, cx);
        let layers = if let Some(masks) = visible.as_deref() {
            layers
                .into_iter()
                .flat_map(|layer| layer.outside(masks, window.scale_factor(), cx))
                .collect()
        } else {
            layers
        };
        Some(
            div()
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .children(layers.into_iter().enumerate().filter_map(|(index, layer)| {
                    let revision = layer.panel.read(cx).backdrop_revision();
                    let is_menu = self
                        .native_overlay()
                        .is_some_and(|p| p.is_menu_layer(&layer));
                    // Filename previews split neighboring retained layers into independently cached strips.
                    super::super::view::layer_element(layer, window, cx).map(|element| {
                        let pose = if is_menu {
                            self.motion.native_menu.pose()
                        } else {
                            nanobug::animation::transition::Effect::Menu.pose(1.)
                        };
                        super::super::motion::group(pose)
                            .id(("native-panel-layer", index))
                            // Content can change while this parent is rendering. Give only the changed
                            // child scene a new cache scope; a late notify alone can reuse old pixels.
                            .child(
                                div()
                                    .id(("native-panel-content", revision))
                                    .absolute()
                                    .left_0()
                                    .top_0()
                                    .size_full()
                                    .child(element),
                            )
                    })
                }))
                .child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |_, _, window, cx| {
                            if let Some(hits) = &hits {
                                hits.finish(cx);
                            }
                            if let Some(publication) = &publication
                                && publication.finish()
                            {
                                window.refresh();
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .into_any_element(),
        )
    }
}
