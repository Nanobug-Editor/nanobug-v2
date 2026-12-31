//! User-visible file observation through the real native Workspace.

use super::native_test;
use anyhow::{Result, ensure};
use nanobug::plugins::session::Options;
use std::{
    fs,
    time::{Duration, Instant},
};

/// Real raster pixels follow a Markdown dependency rewrite, deletion and recreation without input.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_markdown_dependency_repaints_without_input() -> Result<()> {
    use crate::grid::windows::editor::MarkdownViewMode;
    use gpui::AppContext;
    let temporary = tempfile::tempdir()?;
    let path = temporary.path().join("README.md");
    let picture = temporary.path().join("live.png");
    fs::write(&path, "# Live resource\n\n![resource](live.png)\n")?;
    let colors = [[229, 43, 177, 255], [29, 219, 89, 255], [47, 79, 231, 255]];
    image::RgbaImage::from_pixel(64, 32, image::Rgba(colors[0])).save(&picture)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async_visible(
        path,
        options,
        |workspace| {
            workspace
                .projects
                .active_mut()
                .editor
                .set_markdown_view_mode(MarkdownViewMode::Preview);
        },
        async move |handle, app| {
            for (step, color) in colors.into_iter().enumerate() {
                if step > 0 {
                    image::RgbaImage::from_pixel(64, 32, image::Rgba(color)).save(&picture)?;
                }
                let deadline = Instant::now() + Duration::from_secs(8);
                loop {
                    let frame =
                        app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
                    let count = frame
                        .pixels()
                        .filter(|pixel| {
                            pixel.0[..3]
                                .iter()
                                .zip(color)
                                .all(|(a, b)| a.abs_diff(b) <= 4)
                        })
                        .take(256)
                        .count();
                    if count == 256 {
                        break;
                    }
                    ensure!(
                        Instant::now() < deadline,
                        "resource color {step} did not repaint without input"
                    );
                    app.background_executor()
                        .timer(Duration::from_millis(30))
                        .await;
                }
                if step == 1 {
                    fs::remove_file(&picture)?;
                    let deadline = Instant::now() + Duration::from_secs(8);
                    loop {
                        let frame = app.update_window(handle.into(), |_, window, _| {
                            window.render_to_image()
                        })??;
                        let count = frame
                            .pixels()
                            .filter(|pixel| {
                                pixel.0[..3]
                                    .iter()
                                    .zip(color)
                                    .all(|(a, b)| a.abs_diff(b) <= 4)
                            })
                            .take(256)
                            .count();
                        if count == 0 {
                            break;
                        }
                        ensure!(
                            Instant::now() < deadline,
                            "deleted resource still paints stale pixels"
                        );
                        app.background_executor()
                            .timer(Duration::from_millis(30))
                            .await;
                    }
                }
            }
            Ok(())
        },
    )
}

/// The selected live text preview changes even when its path and directory entries stay identical.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_refreshes_same_path_picker_preview() -> Result<()> {
    use crate::grid::windows::file_picker::Preview;
    let temporary = tempfile::tempdir()?;
    let root = temporary.path().join("preview");
    fs::create_dir(&root)?;
    let path = root.join("only.txt");
    fs::write(&path, "before\n")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async(
        path.clone(),
        options,
        |_| {},
        async move |handle, app| {
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    workspace.choose_file(Some(root), None, &[], |_, _, _, _| {}, window, cx)
                })
            })?;
            for expected in ["before\n", "after!\n"] {
                if expected == "after!\n" {
                    fs::write(&path, expected)?;
                }
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    let ready = app.update(|app| handle.update(app, |workspace, _, _| workspace.file_picker.as_ref()
                    .is_some_and(|picker| matches!(&picker.state.preview, Preview::Text(text) if text.text.as_ref() == expected))))?;
                    if ready {
                        break;
                    }
                    ensure!(
                        Instant::now() < deadline,
                        "selected preview did not reach {expected:?}"
                    );
                    app.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                }
            }
            Ok(())
        },
    )
}

/// A directory already displayed by the picker accepts external entries without reopening.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_updates_an_open_picker() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path().join("picker-project");
    fs::create_dir(&root)?;
    fs::write(root.join("stable.txt"), "stable")?;
    let added = root.join("new-picker-file.txt");
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async(
        root.join("stable.txt"),
        options,
        |_| {},
        async move |handle, app| {
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    workspace.choose_file(Some(root), None, &[], |_, _, _, _| {}, window, cx);
                })
            })?;
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let ready = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        workspace.file_picker.as_ref().is_some_and(|picker| {
                            !picker.state.busy
                                && picker.state.listing.as_ref().is_some_and(|listing| {
                                    listing.entries.iter().any(|entry| {
                                        entry
                                            .path
                                            .file_name()
                                            .is_some_and(|name| name == "stable.txt")
                                    })
                                })
                        })
                    })
                })?;
                if ready {
                    break;
                }
                ensure!(Instant::now() < deadline, "picker did not open");
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
            }
            fs::write(&added, "created outside")?;
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let updated = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        workspace
                            .file_picker
                            .as_ref()
                            .and_then(|picker| picker.state.listing.as_ref())
                            .is_some_and(|listing| {
                                listing
                                    .entries
                                    .iter()
                                    .any(|entry| entry.path.file_name() == added.file_name())
                            })
                    })
                })?;
                if updated {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "open picker did not receive the new external entry"
                );
                app.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
            }
            Ok(())
        },
    )
}

/// A real external write becomes visible without sending another input event.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_reloads_external_contents_without_input() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let path = temporary.path().join("watched.txt");
    fs::write(&path, "before\n")?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async(
        path.clone(),
        options,
        |_| {},
        async move |handle, app| {
            let number = app.update(|app| {
                handle.update(app, |workspace, _, _| {
                    workspace.projects.active().editor.vim().doc.buffer_number()
                })
            })?;
            fs::write(&path, "after external write\n")?;
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let updated = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        let doc = &workspace.projects.active().editor.vim().doc;
                        doc.text == "after external write\n"
                            && doc.buffer_number() == number
                            && !doc.modified()
                    })
                })?;
                if updated {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "external write did not update the native document without input"
                );
                app.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
            }
            Ok(())
        },
    )
}

/// An expanded directory updates while the existing navigation selection stays anchored.
#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_sync_updates_directory_without_resetting_selection() -> Result<()> {
    let temporary = tempfile::tempdir()?;
    let root = temporary.path().join("project");
    fs::create_dir(&root)?;
    fs::write(root.join("kept.txt"), "kept")?;
    let added = root.join("added.txt");
    let options = Options::take(&mut vec!["--no-plugins".into()], temporary.path())?;
    native_test::run_async(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let selected = app.update(|app| {
                handle.update(app, |workspace, _, _| {
                    let manager = workspace
                        .projects
                        .active_mut()
                        .manager
                        .as_mut()
                        .expect("directory project");
                    manager.move_row(false, 1);
                    let tree = manager.tree();
                    tree.entries[tree.selected].path.clone()
                })
            })?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                use nanobug::commands::{Call, Source, Status};
                let command = "files.observe_directory";
                let denied = ws.execute_command(
                    command,
                    serde_json::json!({}),
                    Call::user(Source::Direct),
                    w,
                    cx,
                );
                ensure!(
                    denied.status() == Status::Denied,
                    "only the monitor may publish a directory"
                );
                let stale = ws.execute_command(
                    command,
                    serde_json::json!({}),
                    Call::background([command]),
                    w,
                    cx,
                );
                ensure!(
                    stale.status() == Status::Unavailable,
                    "no directory snapshot is pending"
                );
                Ok(())
            })??;
            fs::write(&added, "new entry")?;
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let updated = app.update(|app| {
                    handle.update(app, |workspace, _, _| {
                        let tree = workspace.projects.active().manager.as_ref().unwrap().tree();
                        tree.entries
                            .iter()
                            .any(|entry| entry.path.file_name() == added.file_name())
                            && tree.entries[tree.selected].path == selected
                    })
                })?;
                if updated {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "directory did not update while retaining its selection"
                );
                app.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
            }
            Ok(())
        },
    )
}
