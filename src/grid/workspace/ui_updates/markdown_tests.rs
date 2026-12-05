//! Markdown publication keeps displayed geometry and its document identity together.
use super::super::native_test;
use anyhow::{Result, ensure};
use gpui::{AppContext, point, px};
use nanobug::plugins::session::Options;
use std::{fs, time::Duration};

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_large_markdown_prepares_latest_revision_without_followup_input() -> Result<()> {
    use gpui::size;
    use std::time::Instant;
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("workspace");
    fs::create_dir(&project)?;
    let path = project.join("README.md");
    let source =
        "# 中文 heading\n\nA **styled** paragraph with [anchor](#中文-heading) and Unicode 🙂.\n\n"
            .repeat(1600);
    fs::write(&path, &source)?;
    let plain = project.join("plain.txt");
    fs::write(&plain, "plain")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            app.update(|app| {
                handle.update(app, |ws, window, cx| {
                    ws.open(path, window, cx);
                    ws.sync(window, cx);
                })
            })?;
            let mut samples = Vec::new();
            for step in 0..4 {
                let (expected, elapsed) = app.update(|app| {
                    handle.update(app, |ws, window, cx| {
                        let start = Instant::now();
                        ws.projects.active_mut().editor.edit(|vim, _| {
                            vim.doc.replace(2..2, &format!("rev{step} "), true);
                            nanobug::vim::Action::None
                        });
                        ws.sync(window, cx);
                        let doc = &ws.projects.active().editor.vim().doc;
                        (
                            (doc.opening, doc.revision),
                            start.elapsed().as_secs_f64() * 1000.,
                        )
                    })
                })?;
                samples.push(elapsed);
                // No keystroke or forced draw follows. Completion must wake native painting itself.
                if step == 3 {
                    let deadline = Instant::now() + Duration::from_secs(15);
                    loop {
                        app.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                        let ready = app.update(|app| {
                            handle.update(app, |ws, _, cx| {
                                ws.markdown_cache.displayed_version() == Some(expected)
                                    && ws
                                        .editor_panels
                                        .text
                                        .read(cx)
                                        .presented_document()
                                        .is_some_and(|stamp| {
                                            stamp.syntax > 0
                                                && (stamp.opening, stamp.revision) == expected
                                        })
                            })
                        })?;
                        if ready {
                            break;
                        }
                        ensure!(
                            Instant::now() < deadline,
                            "large source and preview did not repaint the newest revision while idle"
                        );
                    }
                    let before =
                        app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
                    app.update_window(handle.into(), |_, window, _| {
                        window.resize(size(px(1020.), px(700.)))
                    })?;
                    app.background_executor()
                        .timer(Duration::from_millis(800))
                        .await;
                    let after =
                        app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
                    ensure!(before.dimensions() != after.dimensions());
                    app.update(|app| {
                        handle.update(app, |ws, _, _| -> Result<()> {
                            ensure!(
                                ws.markdown_cache.displayed_version() == Some(expected),
                                "resize accepted stale Markdown"
                            );
                            Ok(())
                        })
                    })??;
                }
            }
            eprintln!(
                "LARGE_MARKDOWN_LOCAL_SYNC_MS={samples:?}; background parse/layout excluded, not pixel latency"
            );
            app.update(|app| {
                handle.update(app, |ws, window, cx| {
                    ws.open(plain, window, cx);
                    ws.sync(window, cx);
                })
            })?;
            app.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            app.update(|app| {
                handle.update(app, |ws, _, _| -> Result<()> {
                    ensure!(ws.markdown_cache.displayed_version().is_none());
                    Ok(())
                })
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_markdown_rejects_unpainted_document_links() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("workspace");
    fs::create_dir(&project)?;
    let path = project.join("README.md");
    fs::write(&path, "[Displayed link](#old)\n\n# old\n")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            app.update(|app| {
                handle.update(app, |ws, window, cx| {
                    ws.open(path, window, cx);
                    ws.sync(window, cx);
                })
            })?;
            app.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            app.update(|app| {
                handle.update(app, |ws, _, _| -> Result<()> {
                    let bounds = ws
                        .projects
                        .active()
                        .editor
                        .markdown_preview_area(ws.active_editor_area())
                        .unwrap()
                        .pixels(ws.metrics);
                    let mut found = None;
                    for y in (f32::from(bounds.top()) as i32..f32::from(bounds.bottom()) as i32)
                        .step_by(3)
                    {
                        for x in (f32::from(bounds.left()) as i32..f32::from(bounds.right()) as i32)
                            .step_by(3)
                        {
                            let p = point(px(x as f32), px(y as f32));
                            if ws.markdown_link_at(p).is_some() {
                                found = Some(p);
                                break;
                            }
                        }
                        if found.is_some() {
                            break;
                        }
                    }
                    let p = found.ok_or_else(|| anyhow::anyhow!("no painted link"))?;
                    ws.projects.active_mut().editor.edit(|vim, _| {
                        vim.doc.replace(0..1, "x", true);
                        nanobug::vim::Action::None
                    });
                    ensure!(
                        ws.markdown_link_at(p).is_none(),
                        "link from an older document revision stayed actionable"
                    );
                    Ok(())
                })
            })??;
            Ok(())
        },
    )
}
