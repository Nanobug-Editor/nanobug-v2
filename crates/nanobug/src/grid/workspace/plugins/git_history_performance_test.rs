//! Fixed-package, read-only native measurements; timings exclude fixture creation and package copy.
use super::*;
use std::time::{Duration, Instant};

/// Run the same host, window and repository with original and final ZIPs in fresh isolated profiles.
#[test]
#[ignore = "requires Windows GPUI, matching runtime, ZIP and NANOBUG_GIT_PERF_REPOSITORY"]
fn native_git_investigation_performance() -> Result<()> {
    let mut fixture = Fixture::new()?;
    fixture.project = std::env::var_os("NANOBUG_GIT_PERF_REPOSITORY")
        .map(PathBuf::from)
        .context("NANOBUG_GIT_PERF_REPOSITORY")?;
    fixture.ordinary = git(&fixture.project, &["rev-parse", "HEAD"])?;
    let before = git(&fixture.project, &["status", "--porcelain=v1"])?;
    let refs = git(
        &fixture.project,
        &["for-each-ref", "--format=%(refname) %(objectname)"],
    )?;
    let baseline = std::env::var_os("NANOBUG_GIT_PERF_BASELINE").is_some();
    run_native(
        fixture.project.clone(),
        options(&fixture.project, &fixture.profile)?,
        |_| {},
        async move |window, app| {
            let started = Instant::now();
            fixture.open(app, window).await?;
            let cold_ms = started.elapsed().as_secs_f64() * 1000.;
            let mut navigation = Vec::new();
            let mut peak_model = 0usize;
            for index in 0..120 {
                navigation.push(step(app, window, |workspace, native, cx| {
                    let started = Instant::now();
                    native_key(
                        workspace,
                        if index % 20 < 10 { "j" } else { "k" },
                        native,
                        cx,
                    )?;
                    ensure!(workspace.native_plugin_element(native, cx).is_some());
                    peak_model = peak_model.max(
                        workspace
                            .plugins
                            .view
                            .host_resources
                            .values()
                            .map(|value| {
                                value.model_bytes
                                    + value.drawing_bytes
                                    + value.layout_queue_bytes
                                    + value.shared_document_bytes
                            })
                            .sum(),
                    );
                    Ok(started.elapsed().as_secs_f64() * 1000.)
                })?);
                app.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
            }
            let mut paging = Vec::new();
            for _ in 0..3 {
                let count = step(app, window, |workspace, _, _| {
                    Ok(rows(workspace).unwrap().len())
                })?;
                let started = Instant::now();
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "L", native, cx)
                })?;
                until(app, window, "measured next history page", |workspace| {
                    Ok(rows(workspace).is_some_and(|rows| rows.len() > count))
                })
                .await?;
                paging.push(started.elapsed().as_secs_f64() * 1000.);
                step(app, window, |workspace, native, cx| {
                    ensure!(workspace.native_plugin_element(native, cx).is_some());
                    peak_model = peak_model.max(
                        workspace
                            .plugins
                            .view
                            .host_resources
                            .values()
                            .map(|value| {
                                value.model_bytes
                                    + value.drawing_bytes
                                    + value.layout_queue_bytes
                                    + value.shared_document_bytes
                            })
                            .sum(),
                    );
                    Ok(())
                })?;
            }
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "q", native, cx)
            })?;
            until(app, window, "measured close", |workspace| {
                Ok(workspace.plugins.surface.native().is_none())
            })
            .await?;
            let started = Instant::now();
            step(app, window, |workspace, native, cx| {
                for key in ["space", "g", "g"] {
                    native_key(workspace, key, native, cx)?;
                }
                Ok(())
            })?;
            until(app, window, "measured cached history", |workspace| {
                Ok(rows(workspace).is_some_and(|rows| rows.len() >= 300))
            })
            .await?;
            let cache_ms = started.elapsed().as_secs_f64() * 1000.;
            let filter_ms = if baseline {
                None
            } else {
                let started = Instant::now();
                message_filter(app, window, "Merge").await?;
                until(app, window, "measured filtered first page", |workspace| {
                    Ok(rows(workspace).is_some_and(|rows| rows.len() == 100))
                })
                .await?;
                Some(started.elapsed().as_secs_f64() * 1000.)
            };
            step(app, window, |workspace, native, cx| {
                native_key(workspace, "home", native, cx)?;
                native_key(workspace, "enter", native, cx)
            })?;
            let started = Instant::now();
            until(app,window,"measured immutable diff",|workspace|Ok(workspace.plugins.surface.native().is_some_and(|panel|panel.frame().panes.iter().any(|pane|
            pane.id=="new"&&matches!(&pane.content,Content::Text{document} if !panel.pane_text(&pane.id).unwrap_or("").is_empty()))))).await?;
            let diff_ms = started.elapsed().as_secs_f64() * 1000.;
            let mut wheel = Vec::new();
            for tick in 0..120 {
                wheel.push(step(app, window, |workspace, native, cx| {
                    let area = workspace
                        .plugins
                        .surface
                        .native()
                        .context("diff")?
                        .pane_area("new")
                        .context("diff area")?;
                    let started = Instant::now();
                    ensure!(
                        workspace.native_plugin_scroll(
                            &gpui::ScrollEvent {
                                position: workspace
                                    .metrics
                                    .at((area.x + 5) as f32, (area.y + 5) as f32),
                                delta: gpui::ScrollDelta::Lines(gpui::point(
                                    0.,
                                    if tick % 24 < 12 { -3. } else { 3. }
                                )),
                                ..Default::default()
                            },
                            native,
                            cx
                        )
                    );
                    ensure!(workspace.native_plugin_element(native, cx).is_some());
                    peak_model = peak_model.max(
                        workspace
                            .plugins
                            .view
                            .host_resources
                            .values()
                            .map(|value| {
                                value.model_bytes
                                    + value.drawing_bytes
                                    + value.layout_queue_bytes
                                    + value.shared_document_bytes
                            })
                            .sum(),
                    );
                    Ok(started.elapsed().as_secs_f64() * 1000.)
                })?);
                app.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
            }
            let blame_ms = if baseline {
                None
            } else {
                step(app, window, |workspace, native, cx| {
                    native_key(workspace, "q", native, cx)
                })?;
                until(app, window, "measured return to editor", |workspace| {
                    Ok(workspace.plugins.surface.native().is_none())
                })
                .await?;
                let width = step(app, window, |workspace, native, cx| {
                    workspace.open(fixture.project.join("src/util/net.c"), native, cx);
                    Ok(workspace
                        .projects
                        .active()
                        .editor
                        .text_area(workspace.active_editor_area())
                        .w)
                })?;
                let started = Instant::now();
                step(app, window, |workspace, native, cx| {
                    for key in ["space", "g", "b"] {
                        native_key(workspace, key, native, cx)?;
                    }
                    Ok(())
                })?;
                until(app, window, "measured Blame attribution", |workspace| {
                    Ok(workspace
                        .projects
                        .active()
                        .editor
                        .text_area(workspace.active_editor_area())
                        .w
                        + 12
                        < width)
                })
                .await?;
                Some(started.elapsed().as_secs_f64() * 1000.)
            };
            navigation.sort_by(f64::total_cmp);
            wheel.sort_by(f64::total_cmp);
            eprintln!(
                "HISTORY_PERF {}",
                json!({"baseline":baseline,"head":fixture.ordinary,"cold_ready_ms":cold_ms,"paging_ms":paging,
            "cache_ms":cache_ms,"filter_ms":filter_ms,"blame_ms":blame_ms,"diff_ready_ms":diff_ms,"host_model_peak_bytes":peak_model,
            "navigation_dispatch_p50_ms":navigation[59],"navigation_dispatch_p95_ms":navigation[113],"navigation_dispatch_max_ms":navigation[119],
            "diff_wheel_dispatch_p50_ms":wheel[59],"diff_wheel_dispatch_p95_ms":wheel[113],"diff_wheel_dispatch_max_ms":wheel[119]})
            );
            ensure!(
                navigation[113] < 50. && wheel[113] < 50.,
                "native input dispatch regression"
            );
            ensure!(git(&fixture.project, &["rev-parse", "HEAD"])? == fixture.ordinary);
            ensure!(git(&fixture.project, &["status", "--porcelain=v1"])? == before);
            ensure!(
                git(
                    &fixture.project,
                    &["for-each-ref", "--format=%(refname) %(objectname)"]
                )? == refs
            );
            Ok(())
        },
    )
}
