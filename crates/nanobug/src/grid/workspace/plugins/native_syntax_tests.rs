//! Native diff panes use installed language syntax without publishing editor documents.

use super::{
    Workspace,
    native_editing_tests::{options, until, use_session},
};
use crate::{
    grid::{render::Rect, windows::WindowFrame, workspace::native_test},
    ui::theme::{TEXT, syntax_color},
};
use anyhow::{Context, Result, ensure};
use gpui::{AsyncApp, Context as GpuiContext, Keystroke, Window, WindowHandle};
use nanobug::plugins::{
    package::InstallStore,
    session::{Key, Session, State, Surface},
};
use nanobug_plugin_sdk::{GridSurface, Instance, language::SyntaxKind, panel::Content};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// A declarative guest surface keeps real Session installation and activation state intact.
struct Fixture {
    key: Key,
    surface: Surface,
}

impl Fixture {
    /// The three independent revisions deliberately share one nonexistent source filename.
    fn rust(project: u64) -> Result<Self> {
        let frame = serde_json::from_value(serde_json::json!({
            "id":"syntax-preview", "focus":"old",
            "layout":{"type":"split", "axis":"horizontal", "children":[
                {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"old"}},
                {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"result"}},
                {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"new"}}
            ]},
            "panes":[
                {"id":"old", "title":"Old", "content":{"type":"text", "document":{
                    "id":"before", "path":"deleted.rs", "text":"fn old() { let value = \"old\"; }\n", "read_only":true,
                    "presentation":{"marks":[{"start":0,"end":1,"kind":"deleted"}]}
                }}},
                {"id":"result", "title":"Result", "content":{"type":"text", "document":{
                    "id":"result", "path":"deleted.rs", "text":"fn result() { let value = \"result\"; }\n",
                    "presentation":{"marks":[{"start":0,"end":1,"kind":"modified"}]}
                }}},
                {"id":"new", "title":"New", "content":{"type":"text", "document":{
                    "id":"after", "path":"deleted.rs", "text":"fn incoming() { let value = \"incoming\"; }\n", "read_only":true,
                    "presentation":{"marks":[{"start":0,"end":1,"kind":"added"}]}
                }}}
            ]
        }))?;
        Ok(Self {
            key: Key {
                namespace: "native-syntax-test".into(),
                instance: Instance {
                    project,
                    module: "panel".into(),
                },
            },
            surface: Surface {
                publication: None,
                generation: 1,
                revision: 1,
                frame: Arc::new(GridSurface {
                    panel: Some(frame),
                    ..Default::default()
                }),
                drawing: None,
                draft: String::new(),
            },
        })
    }

    /// Restore only the fixture surface after polling the real worker's current read-only view.
    fn publish(
        &self,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut GpuiContext<Workspace>,
    ) {
        workspace.plugins.update_view(&workspace.input_mappings);
        let mut view = workspace.plugins.view.as_ref().clone();
        view.surfaces.insert(self.key.clone(), self.surface.clone());
        workspace.plugins.view = Arc::new(view);
        workspace.plugins.active = Some(self.key.instance.project);
        if workspace.plugins.surface.key.as_ref() != Some(&self.key) {
            workspace
                .plugins
                .surface
                .attach(self.key.clone(), &self.surface, true);
        }
        workspace.sync_plugin_projects();
        workspace.sync_native_plugin_panel();
        workspace.sync_native_preview_syntax(window, cx);
    }
}

/// Fixture publication must precede project synchronization, which prunes disappeared guest owners.
fn step<T>(
    app: &AsyncApp,
    handle: WindowHandle<Workspace>,
    f: impl FnOnce(&mut Workspace, &mut Window, &mut GpuiContext<Workspace>) -> Result<T>,
) -> Result<T> {
    app.update(|app| handle.update(app, f))?
}

/// Install the shipped package, including its actual Wasm and Tree-sitter services.
fn rust_session(project: &Path, profile: &Path) -> Result<Session> {
    let archive = std::env::var_os("NANOBUG_RUST_PLUGIN_ZIP")
        .map(PathBuf::from)
        .context("Set NANOBUG_RUST_PLUGIN_ZIP to the built Rust plugin ZIP")?;
    let store = InstallStore::new(profile.to_owned());
    let prepared = store.prepare(&archive)?;
    let permissions = prepared.release.manifest.permissions.clone();
    store.install(prepared, &permissions)?;
    Ok(Session::start(options(project, profile)?).0)
}

/// Inspect the same native editor frame used by pane layers, including semantic ink and diff tint.
fn colors(workspace: &mut Workspace, pane: &str) -> Result<(u32, u32, u32)> {
    let panel = workspace
        .plugins
        .surface
        .native_mut()
        .context("native panel")?;
    for _ in 0..3 {
        if panel.focus() == pane {
            break;
        }
        panel.key(
            &Keystroke::parse("tab")?,
            &workspace.spacing,
            Path::new("."),
            0.,
        );
    }
    ensure!(panel.focus() == pane, "could not focus {pane}");
    let editor = panel.editor().context("native text editor")?;
    ensure!(
        editor.vim().doc.path.is_none(),
        "preview acquired a normal file attachment"
    );
    let quote = editor.vim().doc.text.find('"').context("fixture string")?;
    let (_, text) = editor.content_frames(
        WindowFrame {
            area: Rect {
                w: 100,
                h: 8,
                ..Default::default()
            },
            selected: false,
            modal_open: false,
            controls_hovered: false,
            spacing: &workspace.spacing,
        },
        |_| None,
    );
    Ok((
        text.cell_paint_at(0, 0).foreground,
        text.cell_paint_at(0, quote).foreground,
        text.cell_paint_at(0, 0).background,
    ))
}

/// Transient syntax must leave project module rules and language-server lifecycle untouched.
fn isolated(workspace: &Workspace) -> Result<()> {
    ensure!(
        !workspace.plugins.view.modules.is_empty(),
        "Rust modules were not evaluated"
    );
    ensure!(
        workspace
            .plugins
            .view
            .modules
            .values()
            .all(|state| *state == State::Unmatched),
        "preview activated ordinary modules: {:?}",
        workspace.plugins.view.modules
    );
    ensure!(
        workspace.plugins.view.language_servers.is_empty(),
        "preview started a language server"
    );
    ensure!(
        workspace.plugins.view.background_tools.is_empty(),
        "preview started a background tool"
    );
    ensure!(
        workspace.plugins.view.document_presentations.is_empty(),
        "preview published ordinary document features"
    );
    ensure!(
        workspace
            .plugins
            .projects
            .iter()
            .all(|project| project
                .document
                .as_ref()
                .is_none_or(|doc| doc.path.as_ref().is_none_or(|path| path
                    .extension()
                    .is_none_or(|extension| extension != "rs")))),
        "preview was published as the project's editor document"
    );
    Ok(())
}

/// Poll the real workspace adapter until every pane displays its own worker-provided syntax.
async fn highlighted(
    app: &AsyncApp,
    handle: WindowHandle<Workspace>,
    fixture: &Fixture,
) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let (ready, observations) = step(app, handle, |workspace, window, cx| {
            fixture.publish(workspace, window, cx);
            isolated(workspace)?;
            let mut ready = true;
            let mut observations = Vec::new();
            for (pane, tint) in [
                ("old", 0xff7b8848),
                ("result", 0xffdf8048),
                ("new", 0x58d68d48),
            ] {
                let (keyword, string, background) = colors(workspace, pane)?;
                observations.push((pane, format!("{keyword:08x}/{string:08x}/{background:08x}")));
                ensure!(background == tint, "{pane} lost its difference background");
                ready &= keyword == syntax_color(SyntaxKind::Keyword)
                    && string == syntax_color(SyntaxKind::String);
            }
            Ok((ready, observations))
        })?;
        if ready {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "native panes never received Rust keyword/string colors: {observations:?}"
        );
        app.background_executor()
            .timer(Duration::from_millis(10))
            .await;
    }
}

#[test]
#[ignore = "requires Windows GPUI, the matching runtime and NANOBUG_RUST_PLUGIN_ZIP"]
fn native_diff_uses_installed_rust_syntax_without_editor_or_language_server_activation()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("workspace");
    let profile = temp.path().join("profile");
    fs::create_dir(&project)?;
    fs::write(
        project.join("README.md"),
        "A project with no Rust files or Cargo manifest.\n",
    )?;
    let session = rust_session(&project, &profile)?;
    native_test::run_async(
        project.clone(),
        options(&project, &profile)?,
        move |workspace| use_session(workspace, session),
        async move |handle, app| {
            let _keep_project = temp;
            until(
                app,
                handle,
                "unmatched Rust activation rules",
                |workspace| {
                    Ok(!workspace.plugins.view.modules.is_empty()
                        && workspace
                            .plugins
                            .view
                            .modules
                            .values()
                            .all(|state| *state == State::Unmatched))
                },
            )
            .await?;
            let mut fixture = step(app, handle, |workspace, _, _| {
                Fixture::rust(workspace.projects.active().plugin_scope)
            })?;
            highlighted(app, handle, &fixture).await?;
            let before = step(app, handle, |workspace, window, cx| {
                fixture.publish(workspace, window, cx);
                colors(workspace, "result")?;
                let panel = workspace
                    .plugins
                    .surface
                    .native_mut()
                    .context("native panel")?;
                let before = panel.syntax_document("result").context("result snapshot")?;
                panel
                    .editor_mut()
                    .context("editable result")?
                    .edit(|vim, _| {
                        vim.doc.replace(
                            0..vim.doc.text.len(),
                            "fn edited() -> &'static str { \"edited\" }\n",
                            true,
                        );
                        nanobug::vim::Action::None
                    });
                ensure!(
                    colors(workspace, "result")?.0 == TEXT,
                    "stale revision remained highlighted"
                );
                workspace.sync_native_preview_syntax(window, cx);
                Ok(before)
            })?;
            highlighted(app, handle, &fixture).await?;
            step(app, handle, |workspace, window, cx| {
                fixture.publish(workspace, window, cx);
                let edited = workspace
                    .plugins
                    .surface
                    .native()
                    .context("native panel")?
                    .syntax_document("result")
                    .context("edited snapshot")?;
                ensure!(edited.opening == before.opening && edited.revision != before.revision);
                ensure!(
                    edited.text == "fn edited() -> &'static str { \"edited\" }\n",
                    "guest refresh replaced local result edits"
                );
                let frame = Arc::make_mut(&mut fixture.surface.frame)
                    .panel
                    .as_mut()
                    .unwrap();
                let Content::Text { document } = &mut frame.panes[1].content else {
                    unreachable!()
                };
                document.path = Some("deleted.unknown-extension".into());
                frame.revision += 1;
                fixture.surface.revision += 1;
                fixture.publish(workspace, window, cx);
                ensure!(
                    colors(workspace, "result")?.0 == TEXT,
                    "path change kept Rust colors"
                );
                Ok(())
            })?;
            // Give both the replacement and any superseded worker replies time to reach the adapter.
            for _ in 0..30 {
                app.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
                step(app, handle, |workspace, window, cx| {
                    fixture.publish(workspace, window, cx);
                    isolated(workspace)?;
                    let (keyword, string, background) = colors(workspace, "result")?;
                    ensure!(
                        keyword == TEXT && string == TEXT && background == 0xffdf8048,
                        "unsupported replacement path received stale syntax or lost its diff tint"
                    );
                    ensure!(colors(workspace, "old")?.0 == syntax_color(SyntaxKind::Keyword));
                    Ok(())
                })?;
            }
            step(app, handle, |workspace, window, cx| {
                let frame = Arc::make_mut(&mut fixture.surface.frame)
                    .panel
                    .as_mut()
                    .unwrap();
                let Content::Text { document } = &mut frame.panes[1].content else {
                    unreachable!()
                };
                document.path = Some("deleted.rs".into());
                frame.revision += 1;
                fixture.surface.revision += 1;
                fixture.publish(workspace, window, cx);
                workspace.close_plugin_surface();
                ensure!(workspace.plugins.surface.native().is_none());
                isolated(workspace)
            })?;
            app.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            step(app, handle, |workspace, _, _| {
                workspace.plugins.update_view(&workspace.input_mappings);
                ensure!(
                    workspace.plugins.surface.native().is_none(),
                    "late syntax reply reopened the panel"
                );
                isolated(workspace)
            })?;
            Ok(())
        },
    )
}
