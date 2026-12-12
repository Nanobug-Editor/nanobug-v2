//! A real PTY and native swap chain test frame coalescing without readback-induced redraws.
use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Result, ensure};
use gpui::{AppContext, EntityInputHandler};
use nanobug::plugins::session::Options;
use std::{
    fs,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires visible Windows renderer and ConPTY"]
fn native_terminal_updates_share_frames_and_stop_when_idle() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let script = project.join("output.cmd");
    let source_path = project.join("pressure.md");
    fs::write(
        &source_path,
        "# 标题\n\nA **styled** Unicode 🙂 paragraph with `code`.\n\n".repeat(1800),
    )?;
    fs::write(
        &script,
        "@echo off\r\nfor /L %%i in (1,1,5000) do echo FLOOD_%%i\r\n:again\r\nset T=\r\nset /p T=READY_FRAME\r\nfor /L %%i in (1,1,1000) do echo BURST_%%i\r\necho ACK_%T%\r\ngoto again\r\n",
    )?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async_visible(
        project,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _keep = temp;
            let trace = gpui_windows::presentation_trace::start();
            let source_pane = app.update(|app| {
                handle.update(app, |ws, window, cx| {
                    ws.open(source_path, window, cx);
                    let source_pane = ws.projects.active().active_editor_id();
                    ws.open_editor_split_at(
                        true,
                        false,
                        super::SplitDocument::Empty,
                        None,
                        window,
                        cx,
                    );
                    ws.open_terminal(Some(format!("\"{}\"", script.display())), window, cx);
                    source_pane
                })
            })?;
            let deadline = Instant::now();
            loop {
                if app.update(|app| {
                    handle.update(app, |ws, _, cx| {
                        ws.editor_panels
                            .text
                            .read(cx)
                            .presented_contains("READY_FRAME")
                    })
                })? {
                    break;
                }
                ensure!(
                    deadline.elapsed() < Duration::from_secs(15),
                    "PTY did not paint ready prompt"
                );
                app.background_executor()
                    .timer(Duration::from_millis(5))
                    .await;
            }
            let mut input_us = Vec::new();
            let mut presents_ms = Vec::new();
            let mut whole_ms = Vec::new();
            for index in 0..30 {
                let started = Instant::now();
                app.update(|app| {
                    handle.update(app, |ws, window, cx| {
                        // Visible source syntax prepares on the existing pool while the PTY emits.
                        ws.projects
                            .active_mut()
                            .editor_by_id_mut(source_pane)
                            .unwrap()
                            .edit(|vim, _| {
                                vim.doc.replace(2..2, &format!("{index} "), true);
                                nanobug::vim::Action::None
                            });
                        ws.sync(window, cx);
                        let before = Instant::now();
                        ws.replace_text_in_range(None, &format!("sample{index}\r"), window, cx);
                        input_us.push(before.elapsed().as_micros());
                    })
                })?;
                let (accepted, painted) = loop {
                    if let Some(times) = app.update(|app| {
                        handle.update(app, |ws, _, cx| {
                            let panel = ws.editor_panels.text.read(cx);
                            (panel.presented_terminal().is_some()
                                && panel.presented_contains(&format!("ACK_sample{index}")))
                            .then(|| panel.presented_times())
                            .flatten()
                        })
                    })? {
                        break times;
                    }
                    ensure!(
                        started.elapsed() < Duration::from_secs(5),
                        "echo did not update without a followup input"
                    );
                    app.background_executor()
                        .timer(Duration::from_millis(2))
                        .await;
                };
                let native = trace
                    .samples()
                    .into_iter()
                    .find(|sample| sample.at >= painted)
                    .ok_or_else(|| {
                        anyhow::anyhow!("no actual swap-chain presentation after paint")
                    })?;
                presents_ms.push(native.at.duration_since(accepted).as_secs_f64() * 1000.);
                whole_ms.push(native.at.duration_since(started).as_secs_f64() * 1000.);
            }
            input_us.sort();
            presents_ms.sort_by(f64::total_cmp);
            whole_ms.sort_by(f64::total_cmp);
            eprintln!(
                "TERMINAL input_p95_us={} publish_to_present_p95_ms={} p99_ms={} input_echo_present_p95_ms={} p99_ms={}",
                input_us[28], presents_ms[28], presents_ms[29], whole_ms[28], whole_ms[29]
            );
            // The delivery budget applies to the shipped optimizer, not debug Markdown layout.
            if !cfg!(debug_assertions) {
                ensure!(presents_ms[28] < 33.334,
                    "prepared native transaction exceeded two 60Hz periods");
                ensure!(input_us[28] <= 8_000, "local input exceeded the 60Hz budget");
            }
            // Reverse terminal review scrolling; background damage must not reveal the caret.
            for delta in [-12, 6, -5] {
                app.update(|app| {
                    handle.update(app, |ws, window, cx| {
                        use nanobug::animation::scroll::ScrollInput;
                        ws.scroll_frame(
                            [
                                ScrollInput::Advance,
                                ScrollInput::Wheel(delta),
                                ScrollInput::Advance,
                            ],
                            window,
                            cx,
                        );
                    })
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
            }
            let settling = Instant::now();
            let before = loop {
                let state = app.update(|app| {
                    handle.update(app, |ws, _, cx| {
                        (!ws.terminal_frame_pending && !ws.scroll_scheduled.pending())
                            .then(|| ws.editor_panels.text.read(cx).presented_at())
                    })
                })?;
                if let Some(stamp) = state { break stamp; }
                ensure!(settling.elapsed() < Duration::from_secs(5), "scroll animation never settled");
                app.background_executor().timer(Duration::from_millis(20)).await;
            };
            app.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            app.update(|app| {
                handle.update(app, |ws, _, cx| {
                    ensure!(
                        !ws.terminal_frame_pending && !ws.scroll_scheduled.pending(),
                        "idle output must not schedule more frames"
                    );
                    ensure!(
                        ws.editor_panels.text.read(cx).presented_at() == before,
                        "idle terminal content must not republish"
                    );
                    ensure!(
                        ws.plugins
                            .session
                            .as_ref()
                            .is_none_or(|session| session.view().workers.is_empty()),
                        "terminal frame loop must not create plugin IPC"
                    );
                    Ok::<_, anyhow::Error>(())
                })
            })??;
            // Readback checks pixels only after timing. It cannot contribute native Present samples.
            let count = trace.samples().len();
            let image =
                app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
            ensure!(trace.samples().len() == count);
            fs::create_dir_all("test-output/unified-ui")?;
            image.save("test-output/unified-ui/19-terminal.png")?;
            Ok(())
        },
    )
}
