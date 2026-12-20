//! Compare the same installed plugin workflow before and after a host or provider change.
use super::*;
use std::time::{Duration, Instant};

/// Measure the later of the two actual body paints, including input, tool and projection time.
#[test]
#[ignore = "requires Windows GPUI, packaged plugin, runtime and the large-file fixture"]
fn native_git_large_diff_switch_to_paint() -> Result<()> {
    let mut fixture = Fixture::new()?;
    fixture.project = std::env::var_os("NANOBUG_GIT_STRESS_ROOT")
        .map(PathBuf::from)
        .context("NANOBUG_GIT_STRESS_ROOT")?;
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    let before = git(&fixture.project, &["status", "--porcelain=v1"])?;
    let mut files = Vec::new();
    for (name, needle) in [
        ("lines_200k.rs", "ITEM_"),
        ("lines_60k.md", "Entry "),
        ("long_lines.txt", "row-"),
    ] {
        let size = |rev: &str| -> Result<usize> {
            Ok(git(
                &fixture.project,
                &["cat-file", "-s", &format!("{rev}:stress/large/{name}")],
            )?
            .parse()?)
        };
        files.push((name, needle, size("HEAD")?, size("HEAD^")?));
    }
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            // The fixture used Leader and Enter. Check the active command rather than a
            // positional button, whose index depends on other installed activities.
            until(app, window, "history activity before timing", |ws| {
                Ok(ws
                    .plugins
                    .surface
                    .native()
                    .is_some_and(|panel| panel.focus() == "history")
                    && ws
                        .plugins
                        .surface
                        .key
                        .as_ref()
                        .is_some_and(|key| ws.plugin_activity_selected(key, "open")))
            })
            .await?;
            observe_native_hit_frame(app, window).await?;
            for (index, (key, target)) in [
                ("enter", 0),
                ("j", 1),
                ("j", 2),
                ("k", 1),
                ("k", 0),
                ("j", 1),
                ("j", 2),
                ("k", 1),
                ("k", 0),
                ("j", 1),
                ("j", 2),
                ("k", 1),
                ("k", 0),
            ]
            .into_iter()
            .enumerate()
            {
                let (name, needle, new_size, old_size) = files[target];
                let start = Instant::now();
                step(app, window, |ws, native, cx| {
                    native_key(ws, key, native, cx)
                })?;
                let painted = loop {
                    let at = step(app, window, |ws, _, cx| {
                        let Some(panel) = ws.plugins.surface.native() else {
                            ensure!(
                                start.elapsed() < Duration::from_secs(25),
                                "Git panel disappeared while selecting {name}, logs={:?}",
                                ws.plugins.view.logs
                            );
                            return Ok(None);
                        };
                        let sizes = ["new", "old"].map(|id| panel.pane_text(id).map(str::len));
                        ensure!(
                            start.elapsed() < Duration::from_secs(25),
                            "expected {name} {new_size}/{old_size}, got {sizes:?} focus={} rows={:?} logs={:?}",
                            panel.focus(),
                            ["new", "old"].map(|id| panel.rendered_text_row(id, 0, cx)),
                            ws.plugins.view.logs
                        );
                        if sizes != [Some(new_size), Some(old_size)] {
                            return Ok(None);
                        }
                        Ok(panel
                            .presented_text_at("new", needle, cx)
                            .zip(panel.presented_text_at("old", needle, cx))
                            .filter(|(a, b)| *a >= start && *b >= start)
                            .map(|(a, b)| a.max(b)))
                    })?;
                    if let Some(at) = at {
                        break at;
                    }
                    app.background_executor()
                        .timer(Duration::from_millis(2))
                        .await;
                };
                eprintln!(
                    "DIFF_PAINT {index} {name} {:.2}",
                    (painted - start).as_secs_f64() * 1000.
                );
                app.background_executor()
                    .timer(Duration::from_millis(if index < 2 { 1200 } else { 100 }))
                    .await;
            }
            // A cold or cancelled callback must not steal focus or overwrite the final selection.
            for key in ["j", "j", "k", "k", "j", "j", "k"] {
                step(app, window, |ws, native, cx| {
                    native_key(ws, key, native, cx)
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(18))
                    .await;
            }
            until(app, window, "rapid return to the second file", |ws| {
                Ok(ws.plugins.surface.native().is_some_and(|panel| {
                    panel.focus() == "files"
                        && panel.pane_text("new").map(str::len) == Some(files[1].2)
                        && panel.pane_text("old").map(str::len) == Some(files[1].3)
                }) && ws
                    .plugins
                    .view
                    .runtime_status
                    .values()
                    .all(|r| r.pending == 0))
            })
            .await?;
            app.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            step(app, window, |ws, _, cx| {
                let panel = ws
                    .plugins
                    .surface
                    .native()
                    .context("lost Git after burst")?;
                for id in ["new", "old"] {
                    ensure!(
                        panel.presented_text_at(id, files[1].1, cx).is_some(),
                        "stale pane {id}"
                    );
                }
                ensure!(
                    !ws.plugins
                        .view
                        .logs
                        .values()
                        .flatten()
                        .any(|s| s.contains("Plugin worker stopped"))
                );
                Ok(())
            })?;
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            ensure!(git(&fixture.project, &["status", "--porcelain=v1"])? == before);
            Ok(())
        },
    )
}

/// Same path, different staging side and same-length external edit. Never touch the user's index.
#[test]
#[ignore = "requires Windows GPUI, packaged plugin and matching runtime"]
fn native_git_live_preview_revalidates_after_same_size_edit() -> Result<()> {
    let mut fixture = Fixture::new()?;
    let alpha = fixture.project.join("a.txt");
    let beta = fixture.project.join("b.txt");
    fs::write(&alpha, "alpha-base\n")?;
    fs::write(&beta, "beta-base\n")?;
    git(&fixture.project, &["add", "a.txt", "b.txt"])?;
    git(&fixture.project, &["commit", "-m", "test live comparisons"])?;
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    fs::write(&alpha, "alpha-index\n")?;
    git(&fixture.project, &["add", "a.txt"])?;
    fs::write(&alpha, "alpha-first\n")?;
    fs::write(&beta, "beta-work\n")?;
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            fixture.open(app, window).await?;
            step(app, window, |ws, native, cx| {
                native_key(ws, "4", native, cx)
            })?;
            for (index, (key, current, baseline)) in [
                ("", "alpha-first", "alpha-index"),
                ("j", "beta-work", "beta-base"),
                ("k", "alpha-first", "alpha-index"),
                ("j", "beta-work", "beta-base"),
                ("k", "alpha-after", "alpha-index"),
            ]
            .into_iter()
            .enumerate()
            {
                if index == 4 {
                    fs::write(&alpha, "alpha-after\n")?;
                }
                let start = Instant::now();
                if !key.is_empty() {
                    step(app, window, |ws, native, cx| {
                        native_key(ws, key, native, cx)
                    })?;
                }
                until(app, window, current, |ws| {
                    Ok(ws.plugins.surface.native().is_some_and(|p| {
                        p.focus() == "work-files"
                            && p.pane_text("new").is_some_and(|s| s.trim() == current)
                            && p.pane_text("old").is_some_and(|s| s.trim() == baseline)
                    }))
                })
                .await?;
                eprintln!("LIVE_PREVIEW {index} {current} {:?}", start.elapsed());
                app.background_executor()
                    .timer(Duration::from_millis(350))
                    .await;
            }
            ensure!(fs::read_to_string(&alpha)? == "alpha-after\n");
            ensure!(git(&fixture.project, &["show", ":a.txt"])? == "alpha-index");
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            Ok(())
        },
    )
}
