//! Drive native wheel events through the real modal owner and the list command.
use super::*;
use gpui::{ScrollDelta, ScrollEvent};
use nanobug::commands::{Call, Execution, Failure, Origin, Source};
use serde_json::{Value, json};
use std::sync::Mutex;

fn bind_activation(ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) -> Result<()> {
    ws.execute_command(
        "keymap.edit",
        json!({"scope":"session","bindings":[
            {"keys":"F8","modal":"plugins","command":"plugins.activate"},
            {"keys":"F8 F9","modal":"plugins","command":"plugins.activate"}
        ]}),
        Call::user(Source::Menu),
        w,
        cx,
    )
    .into_ready()
    .unwrap()?;
    Ok(())
}

#[test]
#[ignore = "uses an isolated offscreen Windows workspace"]
fn native_manager_pending_activation_cannot_jump_to_another_outline_symbol() -> Result<()> {
    use crate::grid::workspace::layout::Focus;
    use nanobug_plugin_sdk::language::{DocumentFeatures, Symbol};

    run_workspace(async |handle, app| {
        native_test::prepare_project_layout(handle, app).await?;
        let position = handle.update(app, |ws, w, cx| -> Result<_> {
            bind_activation(ws, w, cx)?;
            let project = ws.projects.active_mut();
            project.focus_pane(Focus::Editor);
            let buffer = project.editor.buffer_mut();
            let doc = &buffer.vim.doc;
            let symbols = ["Cursor", "field", "fixture"]
                .into_iter()
                .map(|name| Symbol {
                    name: name.into(),
                    kind: "function".into(),
                    offset: doc.text.find(name).unwrap(),
                })
                .collect();
            buffer.set_presentation(Some((
                session::Key {
                    namespace: "fixture".into(),
                    instance: Instance {
                        project: project.plugin_scope,
                        module: "language".into(),
                    },
                },
                Arc::new(session::DocumentPresentation {
                    version: (doc.opening, doc.revision),
                    generation: 1,
                    features: DocumentFeatures {
                        symbols,
                        ..Default::default()
                    },
                }),
            )));
            ws.execute_command(
                "language.outline",
                json!({}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ensure!(ws.plugin_manager_mode() == "results" && ws.plugins.manager.selection == 0);
            press(ws, "f8", w, cx)?;
            ensure!(ws.registered_hint().is_some());
            let area = ws.plugin_manager_area();
            let entries = ws.plugin_manager_view().entries_area(area);
            Ok(ws.metrics.at(
                (area.x + entries.x) as f32 + 0.5,
                (area.y + entries.y) as f32 + 1.5,
            ))
        })??;
        native_test::click(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.plugins.open && ws.plugins.manager.selection == 1);
            press(ws, "f9", w, cx)?;
            ensure!(
                ws.plugins.open && ws.projects.active().editor.vim().doc.cursor == 0,
                "the old shortcut activated the clicked symbol at {}",
                ws.projects.active().editor.vim().doc.cursor
            );

            press(ws, "f8", w, cx)?;
            let due = ws.registered_hint().unwrap().deadline.unwrap();
            scroll(ws, 1., w, cx);
            ensure!(ws.plugins.manager.selection == 2);
            ws.expire_registered_prefix(due, w, cx);
            ensure!(ws.plugins.open && ws.projects.active().editor.vim().doc.cursor == 0);

            press(ws, "f8", w, cx)?;
            scroll(ws, 1., w, cx);
            press(ws, "f9", w, cx)?;
            ensure!(!ws.plugins.open && ws.projects.active().editor.vim().doc.cursor == 13);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses an isolated offscreen Windows workspace"]
fn native_manager_pending_activation_follows_the_visible_package_only() -> Result<()> {
    run_workspace(async |handle, app| {
        native_test::prepare_project_layout(handle, app).await?;
        let (position, next) = handle.update(app, |ws, w, cx| -> Result<_> {
            let view = manager_list_view()?;
            let first = view.installed[0].release.manifest.identity().namespace();
            let next = view.installed[1].release.manifest.identity().namespace();
            bind_activation(ws, w, cx)?;
            ws.plugins.view = Arc::new(view);
            ws.plugins.open = true;
            ws.sync(w, cx);
            ensure!(ws.plugin_manager_mode() == "list");
            ensure!(ws.plugin_manager_view().browser_namespace() == Some(first));
            press(ws, "f8", w, cx)?;
            ensure!(ws.registered_hint().is_some());
            let area = ws.plugin_manager_area();
            let entries = ws.plugin_manager_view().plugin_list_layout(area).entries;
            Ok((
                ws.metrics.at(
                    (area.x + entries.x) as f32 + 0.5,
                    (area.y + entries.y) as f32 + 1.5,
                ),
                next,
            ))
        })??;
        native_test::click(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.plugin_manager_view().browser_namespace().as_ref() == Some(&next));
            press(ws, "f9", w, cx)?;
            ensure!(
                ws.plugins.manager.detail.is_none(),
                "old shortcut opened the clicked package"
            );
            press(ws, "f8", w, cx)?;
            Ok(())
        })??;

        // Clicking the same package, rejecting an invalid row and scrolling only the
        // left viewport all leave the original target intact.
        native_test::click(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let invalid = ws.execute_command(
                "plugins.select",
                json!({"pane":"source","index":100}),
                Call::user(Source::Pointer),
                w,
                cx,
            );
            ensure!(invalid.into_ready().unwrap().is_err());
            scroll(ws, 3., w, cx);
            ensure!(ws.plugins.manager.offset > 0);
            ensure!(ws.plugin_manager_view().browser_namespace().as_ref() == Some(&next));
            press(ws, "f9", w, cx)?;
            ensure!(ws.plugins.manager.detail.as_ref() == Some(&next));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses an isolated offscreen Windows workspace"]
fn native_manager_filter_double_click_resolves_the_visible_package_before_blur() -> Result<()> {
    run_workspace(async |handle, app| {
        native_test::prepare_project_layout(handle, app).await?;
        let (position, next) = handle.update(app, |ws, w, cx| -> Result<_> {
            let view = manager_list_view()?;
            let next = view.installed[1].release.manifest.identity().namespace();
            ws.execute_command(
                "keymap.edit",
                json!({"scope":"session","bindings":[{
                    "keys":"r r","modal":"plugins","mode":"input","text":true,
                    "command":"plugins.cancel_input"
                }]}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ws.plugins.view = Arc::new(view);
            ws.plugins.open = true;
            ws.sync(w, cx);
            press(ws, "/", w, cx)?;
            press(ws, "r", w, cx)?;
            ensure!(ws.registered_hint().is_some() && ws.accepts_native_text());
            let area = ws.plugin_manager_area();
            let entries = ws.plugin_manager_view().plugin_list_layout(area).entries;
            Ok((
                ws.metrics.at(
                    (area.x + entries.x) as f32 + 0.5,
                    (area.y + entries.y) as f32 + 1.5,
                ),
                next,
            ))
        })??;
        native_test::click(handle, app, position)?;
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(!ws.accepts_native_text() && ws.registered_hint().is_none());
            ensure!(ws.plugins.manager.search.is_empty() && ws.plugins.manager.detail.is_none());
            ensure!(ws.plugin_manager_view().browser_namespace().as_ref() == Some(&next));
            Ok(())
        })??;
        native_test::click_count(handle, app, position, 2)?;
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(ws.plugins.manager.detail.as_ref() == Some(&next));
            Ok(())
        })?
    })
}

fn scroll(ws: &mut Workspace, rows: f32, w: &mut Window, cx: &mut Context<Workspace>) {
    let area = ws.plugin_manager_area();
    let entries = ws.plugin_manager_view().entries_area(area);
    let position = ws.metrics.at(
        (area.x + entries.x) as f32 + 0.5,
        (area.y + entries.y) as f32 + 0.5,
    );
    ws.scroll(
        &ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0., -rows)),
            ..Default::default()
        },
        w,
        cx,
    );
}

pub(in crate::grid::workspace::plugins) fn check_list_wheel(
    ws: &mut Workspace,
    mode: &str,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    let count = ws
        .plugin_manager_view()
        .plugin_row_count(ws.plugin_manager_area());
    ensure!(count > 1 && ws.plugins.manager.selection == 0);
    let last = count - 1;
    let focus = ws.projects.active().focus;
    let editor_scroll = ws.projects.active().editor.buffer().scroll.y().target();
    for (rows, expected) in [
        (0.5, 0),
        (0.5, 1),
        (64., last),
        (1., last),
        (-1., last - 1),
        (-64., 0),
        (-1., 0),
    ] {
        scroll(ws, rows, w, cx);
        ensure!(
            ws.plugins.manager.selection == expected,
            "{mode} after {rows} rows expected {expected}, got {}",
            ws.plugins.manager.selection
        );
        ensure!(ws.shortcut_modal() == Some("plugins") && ws.plugin_manager_mode() == mode);
        ensure!(ws.projects.active().focus == focus);
        ensure!(ws.projects.active().editor.buffer().scroll.y().target() == editor_scroll);
    }
    Ok(())
}

#[test]
#[ignore = "requires an isolated offscreen Windows workspace"]
fn native_manager_wheel_uses_one_pointer_selection_and_respects_focus() -> Result<()> {
    run_workspace(async |handle, app| {
        native_test::prepare_project_layout(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            use crate::grid::workspace::layout::Focus;
            use nanobug::vim::Action;
            ws.projects.active_mut().focus_pane(Focus::Editor);
            for key in ["q", "a", "0"] {
                press(ws, key, w, cx)?;
            }
            ensure!(ws.recording_editor());
            let project = ws.projects.active().plugin_scope;
            let mut view = manager_list_view()?;
            view.configurations = Arc::new(BTreeMap::from([(
                session::ConfigScope::Project(project),
                session::ConfigView {
                    external: Some(session::Config::default()),
                    ..Default::default()
                },
            )]));
            ws.plugins.view = Arc::new(view);
            ws.plugins.active = Some(project);
            ws.plugins.open = true;
            ws.plugin_refresh(w, cx);
            let package = ws.plugin_manager_view().browser_namespace();
            scroll(ws, 3., w, cx);
            ensure!(ws.plugins.manager.offset > 0);
            ensure!(ws.plugin_manager_view().browser_namespace() == package);
            ws.execute_command(
                "plugins.settings",
                json!({}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            check_list_wheel(ws, "browse", w, cx)?;

            // A newer foreground modal owns input even while the previous list is still visible.
            ws.language_selection = Some(i18n::locale());
            ensure!(ws.shortcut_modal() == Some("language"));
            scroll(ws, 1., w, cx);
            ws.language_selection = None;
            ensure!(ws.plugins.manager.selection == 0, "inactive list moved");

            // Reject at the same registry seam as a click. Never fall back to a local write.
            let seen = Arc::new(Mutex::new(Vec::new()));
            let trace = seen.clone();
            let registry = Arc::make_mut(&mut ws.command_registry);
            let definition = registry.unregister("plugins.select").unwrap();
            registry.register_named::<Value, ()>(
                "plugins.select",
                definition,
                |_, _, _| Ok(()),
                move |_, _, req, args| {
                    let pointer = matches!(req.call.origin(), Origin::User(Source::Pointer));
                    trace.lock().unwrap().push((pointer, args));
                    Execution::failure(Failure::unavailable("unavailable_row"))
                },
            )?;
            let last = ws
                .plugin_manager_view()
                .plugin_row_count(ws.plugin_manager_area())
                - 1;
            scroll(ws, 64., w, cx);
            ensure!(*seen.lock().unwrap() == [(true, json!({"pane":"list","index":last}))]);
            ensure!(ws.plugins.manager.selection == 0 && ws.plugins.open);
            for _ in 0..3 {
                press(ws, "q", w, cx)?;
            }
            ensure!(!ws.plugins.open && ws.recording_editor());
            press(ws, "q", w, cx)?;
            let listing = ws
                .projects
                .active_mut()
                .editor
                .edit(|vim, register| vim.execute_ex_line("registers a", register));
            let Action::ShowListing(listing) = listing.action else {
                anyhow::bail!("missing isolated macro register")
            };
            ensure!(listing.lines().skip(1).eq(["   c  \"a   0"]));
            Ok(())
        })?
    })
}
