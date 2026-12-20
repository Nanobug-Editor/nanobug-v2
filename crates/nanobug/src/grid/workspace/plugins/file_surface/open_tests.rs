//! Exercise file admission through the real Windows workspace before layout mutations.

use super::*;
use crate::grid::workspace::{native_test, projects::SplitDocument};
use anyhow::{Result, ensure};
use gpui::{AppContext, size};
use nanobug::{
    plugins::{package::Installed, session::Options},
    vim::Action,
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

/// Create an isolated ordinary profile with only an installed declaration, without a worker.
/// Native admission tests deliberately keep the supervisor unstarted; runtime policy has separate tests.
pub(super) fn declared_preview_options(root: &Path) -> Result<Options> {
    let options = empty_profile_options(root)?;
    let store = options.clone().store()?;
    let record: Installed = serde_json::from_value(json!({
        "release": {
            "manifest": {
                "name": "Image admission fixture", "id": "image-admission", "version": "0.1.0",
                "engines": {"nanobug": "^0.1.1"}, "permissions": ["read_document"],
                "modules": [{"id": "preview", "wasm": "image.wasm", "provides": ["preview"],
                    "document_extensions": ["png"]}]
            },
            "digest": "00".repeat(32), "files": {"image.wasm": "11".repeat(32)}, "source": "fixture.zip"
        },
        "grants": ["read_document"], "previous": null, "enabled": true
    }))?;
    fs::write(
        store.root().join("installed.json"),
        serde_json::to_vec(&BTreeMap::from([(
            record.release.manifest.identity().namespace(),
            record,
        )]))?,
    )?;
    Ok(options)
}

/// Select an independent empty profile under `root`, retaining normal plugin enablement.
fn empty_profile_options(root: &Path) -> Result<Options> {
    Options::take(
        &mut vec![
            "--plugin-profile".into(),
            root.join("profile").into_os_string(),
        ],
        root,
    )
}

/// Layout, selection and buffer identity that a rejected open must leave untouched.
#[derive(Debug, PartialEq, Eq)]
struct OpenState {
    /// Top-level workspace tabs and selection.
    tabs: (usize, usize),
    /// Project Tabpages and selection.
    pages: (usize, usize),
    /// Editor split count and active pane.
    panes: (usize, usize),
    /// Keyboard focus before and after rejection.
    focus: Focus,
    /// Current file identity.
    path: Option<PathBuf>,
    /// Visible buffer labels in each retained editor.
    buffers: Vec<(usize, Vec<u64>)>,
    /// Listed buffer numbers, including unloaded registrations.
    listed: Vec<u64>,
}

impl OpenState {
    /// Capture `workspace` without triggering layout or file operations.
    fn capture(workspace: &Workspace) -> Self {
        let project = workspace.projects.active();
        Self {
            tabs: (workspace.projects.len(), workspace.projects.selected),
            pages: (project.page_count(), project.active_page()),
            panes: (project.split_count(), project.active_editor_id()),
            focus: project.focus,
            path: project.editor.vim().doc.path.clone(),
            buffers: project
                .editors()
                .map(|(pane, editor)| {
                    (
                        pane,
                        editor
                            .buffers()
                            .iter()
                            .map(|buffer| buffer.vim.doc.buffer_number())
                            .collect(),
                    )
                })
                .collect(),
            listed: project.session_buffer_numbers(),
        }
    }

    /// Check that rejected `operation` did not alter `workspace`'s editing topology or focus.
    fn preserved(&self, workspace: &Workspace, operation: &str) -> Result<()> {
        let after = Self::capture(workspace);
        ensure!(
            *self == after,
            "{operation} changed layout or selection: before={self:?}; after={after:?}"
        );
        Ok(())
    }
}

/// Submit `line` through the same Vim-to-workspace route as an Ex command.
fn command(
    workspace: &mut Workspace,
    line: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    workspace.run_vim(
        |vim, register| vim.execute_ex_line(line, register),
        window,
        cx,
    );
    workspace.sync(window, cx);
}

/// Native entry points reject unsupported image files before changing panes, tabs or buffers.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX; run native image tests serially"]
fn native_image_open_without_plugin_preserves_layout_and_focus() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().canonicalize()?;
    let text = root.join("notes.txt");
    let image = root.join("blocked.png");
    fs::write(&text, "keep this text buffer\n")?;
    image::RgbaImage::from_pixel(32, 16, image::Rgba([30, 80, 160, 255])).save(&image)?;
    let options = empty_profile_options(&root)?;
    let before_start = options.clone();
    native_test::run_async(
        root,
        options,
        |workspace| workspace.plugins.options = None,
        async move |handle, app| {
            let _keep_directory = directory;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(960.), px(640.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.plugins.options = Some(before_start.clone());
                    ensure!(workspace.plugins.session.is_none());
                    workspace.open(text.clone(), window, cx);
                    workspace.sync(window, cx);
                    workspace.projects.active_mut().focus_pane(Focus::Manager);
                    let manager = OpenState::capture(workspace);
                    workspace.open(image.clone(), window, cx);
                    manager.preserved(workspace, "workspace.open")?;
                    workspace.flush_notifications(window, cx);
                    ensure!(
                        workspace.notification_layer(cx).is_some(),
                        "a rejected open presents a passive warning"
                    );

                    workspace.projects.active_mut().focus_pane(Focus::Editor);
                    let before = OpenState::capture(workspace);
                    workspace.open_editor_split_at(
                        false,
                        false,
                        SplitDocument::File(image.clone(), None),
                        None,
                        window,
                        cx,
                    );
                    before.preserved(workspace, "open_editor_split_at(File)")?;
                    workspace.open_vim_preview(image.to_string_lossy().into_owned(), window, cx);
                    before.preserved(workspace, "open_vim_preview")?;
                    workspace.action(
                        Action::OpenFile(image.to_string_lossy().into_owned(), Some((0, 0))),
                        window,
                        cx,
                    );
                    before.preserved(workspace, "Action::OpenFile")?;
                    for line in [
                        "edit blocked.png",
                        "tabnew blocked.png",
                        "vsplit blocked.png",
                        "pedit blocked.png",
                    ] {
                        command(workspace, line, window, cx);
                        before.preserved(workspace, line)?;
                    }
                    command(workspace, "badd blocked.png", window, cx);
                    let number = workspace
                        .projects
                        .active()
                        .number_for_path(&image)
                        .expect("badd records an unloaded file");
                    ensure!(!workspace.projects.active().session_buffer_loaded(number));
                    let listed = OpenState::capture(workspace);
                    command(workspace, &format!("buffer {number}"), window, cx);
                    listed.preserved(workspace, "badd then buffer")?;
                    ensure!(
                        !workspace.projects.active().session_buffer_loaded(number),
                        "rejection must not materialize the image"
                    );
                    ensure!(fs::read_to_string(&text)? == "keep this text buffer\n");
                    workspace.plugins.options = None;
                    Ok(())
                })?
            })
        },
    )
}

/// An installed capability may open a file before the first project-scoped worker is Ready.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX; run native image tests serially"]
fn native_image_open_declared_plugin_does_not_require_ready_worker() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path().canonicalize()?;
    let text = root.join("notes.txt");
    let image = root.join("allowed.png");
    fs::write(&text, "existing text\n")?;
    image::RgbaImage::from_pixel(32, 16, image::Rgba([30, 80, 160, 255])).save(&image)?;
    let options = declared_preview_options(&root)?;
    let before_start = options.clone();
    native_test::run_async(
        root,
        options,
        |workspace| workspace.plugins.options = None,
        async move |handle, app| {
            let _keep_directory = directory;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(960.), px(640.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(40))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.plugins.options = Some(before_start.clone());
                    ensure!(
                        workspace.plugins.session.is_none()
                            && workspace.plugins.view.modules.is_empty()
                    );
                    workspace.open(text, window, cx);
                    workspace.sync(window, cx);
                    let panes = workspace.projects.active().split_count();
                    workspace.open(image.clone(), window, cx);
                    ensure!(workspace.projects.active().editor.is_file_surface());
                    ensure!(
                        workspace.projects.active().editor.vim().doc.path.as_deref()
                            == Some(image.as_path())
                    );
                    workspace.open_editor_split_at(
                        false,
                        false,
                        SplitDocument::File(image, None),
                        None,
                        window,
                        cx,
                    );
                    ensure!(workspace.projects.active().split_count() == panes + 1);
                    ensure!(
                        workspace.plugins.session.is_none(),
                        "admission did not need to start a worker"
                    );
                    workspace.plugins.options = None;
                    Ok(())
                })?
            })
        },
    )
}
