//! Native pointer events over independent terminal views backed by a controlled ConPTY.
use super::{EditorWindow, Focus, SplitDocument, Workspace, tests::press};
use crate::grid::workspace::native_test;
use anyhow::{Result, ensure};
use gpui::{Context, EntityInputHandler, ScrollDelta, ScrollEvent, Window, point, px};
use nanobug::{
    commands::{Call, Host, Origin, Source, Status, Target, TargetKind},
    plugins::session::Options,
};
use serde_json::json;
use std::time::{Duration, Instant};

fn with_terminal_preview(
    check: impl FnOnce(&mut Workspace, usize, &mut Window, &mut Context<Workspace>) -> Result<()>
    + 'static,
) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        temp.path().into(),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _keep = temp;
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                ws.open_terminal(Some("set /p NANOBUG_WHEEL=READY".into()), window, cx);
                let number = ws.projects.active().editor.vim().doc.buffer_number();
                ws.open_editor_split_at(true, false, SplitDocument::Empty, None, window, cx);
                let focused = ws.projects.active().active_editor_id();
                super::tests::ex(ws, &format!("pbuffer {number}"), window, cx)?;
                let pane = ws.projects.active().preview_pane().unwrap();
                ensure!(pane != focused);
                ensure!(live(ws, pane));
                check(ws, pane, window, cx)
            })?
        },
    )
}

fn live(ws: &Workspace, pane: usize) -> bool {
    ws.projects
        .active()
        .editor_by_id(pane)
        .unwrap()
        .terminal()
        .unwrap()
        .accepts_text()
}

pub(super) fn wheel(
    ws: &mut Workspace,
    pane: usize,
    rows: f32,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let area = ws
        .editor_rects()
        .into_iter()
        .find(|(id, _)| *id == pane)
        .unwrap()
        .1;
    let body = EditorWindow::terminal_viewport(area).cells;
    ws.scroll(
        &ScrollEvent {
            position: ws.metrics.at((body.x + 2) as f32, (body.y + 2) as f32),
            delta: ScrollDelta::Pixels(point(px(0.), px(ws.metrics.lh * rows))),
            ..Default::default()
        },
        w,
        cx,
    );
}

#[test]
#[ignore = "requires an isolated native Windows workspace and ConPTY"]
fn native_terminal_wheel_accumulates_fractional_rows_without_leaving_input() -> Result<()> {
    with_terminal_preview(|ws, pane, window, cx| {
        let focused = ws.projects.active().active_editor_id();
        press(ws, "i", window, cx)?;
        ws.replace_and_mark_text_in_range(None, "zhong", Some(5..5), window, cx);
        for (rows, expected) in [(0., true), (0.5, true), (0.5, false)] {
            wheel(ws, pane, rows, window, cx);
            ensure!(ws.projects.active().active_editor_id() == focused);
            ensure!(
                ws.accepts_text_input(window, cx) && ws.marked_text_range(window, cx) == Some(0..5)
            );
            ensure!(
                live(ws, pane) == expected,
                "unexpected input mode after {rows} rows"
            );
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace and ConPTY"]
fn native_terminal_wheel_keeps_fractional_motion_and_selection_in_each_pane() -> Result<()> {
    with_terminal_preview(|ws, pane, w, cx| {
        let focused = ws.projects.active().active_editor_id();
        press(ws, "i", w, cx)?;
        ws.replace_text_in_range(None, "abcd", w, cx);
        for key in ["escape", "0", "v", "l"] {
            press(ws, key, w, cx)?;
        }
        let selection = ws.projects.active().editor.vim().selection();
        ensure!(selection.is_some());
        wheel(ws, focused, 0.5, w, cx);
        wheel(ws, pane, 0.5, w, cx);
        ensure!(
            live(ws, pane),
            "terminal used the editor's half-row remainder"
        );
        wheel(ws, pane, 0.5, w, cx);
        ensure!(!live(ws, pane));
        let project = ws.projects.active();
        ensure!(project.active_editor_id() == focused && project.focus == Focus::Editor);
        ensure!(project.editor.vim().selection() == selection);
        ensure!(
            project.editor.vim().doc.text == "abcd"
                && project.editor.buffer().scroll.y().target() == 0
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace and ConPTY"]
fn native_terminal_wheel_respects_preedit_and_clears_partial_review_commands() -> Result<()> {
    with_terminal_preview(|ws, pane, w, cx| {
        ensure!(ws.focus_editor_pane(pane, w, cx));
        ws.sync(w, cx);
        ensure!(ws.accepts_text_input(w, cx));
        ws.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx);
        wheel(ws, pane, 1., w, cx);
        ensure!(ws.accepts_text_input(w, cx) && ws.marked_text_range(w, cx) == Some(0..5));
        ws.replace_text_in_range(None, "中", w, cx);
        wheel(ws, pane, 1., w, cx);
        ensure!(!ws.accepts_text_input(w, cx));
        for stroke in ["2", "y", "3"] {
            press(ws, stroke, w, cx)?;
        }
        let terminal = ws.projects.active().editor.terminal().unwrap();
        ensure!(terminal.pending_copy() && terminal.counting());
        wheel(ws, pane, -1., w, cx);
        let terminal = ws.projects.active().editor.terminal().unwrap();
        ensure!(
            !terminal.pending_copy() && !terminal.counting(),
            "wheel left a partial yank or count"
        );
        press(ws, "i", w, cx)?;
        ensure!(ws.accepts_text_input(w, cx));
        Ok(())
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace and ConPTY"]
fn native_terminal_wheel_only_allows_the_captured_visible_pointer_target() -> Result<()> {
    with_terminal_preview(|ws, pane, w, cx| {
        let focused = ws.projects.active().active_editor_id();
        let target = ws.resolve(
            TargetKind::Document,
            &Target {
                pane: Some(pane),
                ..Default::default()
            },
        )?;
        let scroll =
            |ws: &mut Workspace, call: Call, w: &mut Window, cx: &mut Context<Workspace>| {
                ws.execute_command(
                    "terminal.scroll",
                    json!({"action":"line_up","count":1}),
                    call.with_target(target.clone()),
                    w,
                    cx,
                )
                .status()
            };
        let pointer = Call::user(Source::Pointer);
        let grants = ["terminal.scroll", "terminal.review"];
        for caller in [
            Call::background(grants),
            Call::user(Source::Keyboard),
            pointer.child(Origin::Plugin("test".into()), grants),
            Call::restricted(Origin::User(Source::Pointer), ["terminal.scroll"]),
        ] {
            ensure!(matches!(
                scroll(ws, caller, w, cx),
                Status::Denied | Status::Unavailable
            ));
            ensure!(live(ws, pane));
        }
        ensure!(
            scroll(ws, pointer.clone(), w, cx) == Status::Success,
            "wheel rejected its visible preview"
        );
        ensure!(!live(ws, pane) && ws.projects.active().active_editor_id() == focused);
        let number = ws.projects.active().editor.vim().doc.buffer_number();
        super::tests::ex(ws, &format!("pbuffer {number}"), w, cx)?;
        ensure!(ws.projects.active().preview_pane() == Some(pane));
        ensure!(
            ws.projects
                .active()
                .editor_by_id(pane)
                .unwrap()
                .terminal()
                .is_none()
        );
        ensure!(scroll(ws, pointer.clone(), w, cx) == Status::Unavailable);
        ws.open_terminal(Some("set /p NANOBUG_REPLACEMENT=READY".into()), w, cx);
        let replacement = ws.projects.active().editor.vim().doc.buffer_number();
        press(ws, "escape", w, cx)?;
        super::tests::ex(ws, &format!("pbuffer {replacement}"), w, cx)?;
        ensure!(ws.projects.active().preview_pane() == Some(pane) && live(ws, pane));
        ensure!(scroll(ws, pointer, w, cx) == Status::Unavailable);
        ensure!(live(ws, pane), "the old gesture reached a new terminal");
        ensure!(ws.projects.active().active_editor_id() == focused);
        Ok(())
    })
}

#[test]
#[ignore = "requires an isolated native Windows workspace and ConPTY"]
fn native_terminal_wheel_reverses_from_the_visible_row_and_extends_selection() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        temp.path().into(),
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _keep = temp;
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| {
                let command = concat!(
                    "(for /L %i in (1,1,80) do @echo TRACK%i) & ",
                    "set /p NANOBUG_WHEEL_INPUT=WHEEL_READY & set NANOBUG_WHEEL_INPUT & set /p NANOBUG_WHEEL_WAIT="
                );
                ws.open_terminal(Some(command.into()), w, cx);
            })?;
            for marker in ["WHEEL_READY", "NANOBUG_WHEEL_INPUT=ok"] {
                let deadline = Instant::now() + Duration::from_secs(8);
                while !handle.update(app, |ws, _, _| {
                    ws.projects
                        .active()
                        .editor
                        .terminal()
                        .is_some_and(|term| term.contains_text(marker))
                })? {
                    ensure!(
                        Instant::now() < deadline,
                        "missing controlled PTY output {marker}"
                    );
                    app.background_executor()
                        .timer(Duration::from_millis(10))
                        .await;
                }
                if marker == "WHEEL_READY" {
                    handle.update(app, check_review_and_resume_input)??;
                }
            }
            Ok(())
        },
    )
}

fn check_review_and_resume_input(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.sync(w, cx);
    let pane = ws.projects.active().active_editor_id();
    let top = |ws: &Workspace| {
        ws.projects
            .active()
            .editor
            .terminal()
            .unwrap()
            .scroll()
            .target()
    };
    let bottom = top(ws);
    ensure!(bottom > 10 && live(ws, pane));
    let position = ws.active_editor_area().pixels(ws.metrics).center();
    ws.scroll(
        &ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(2., 0.)),
            ..Default::default()
        },
        w,
        cx,
    );
    ensure!(top(ws) == bottom && live(ws, pane));
    wheel(ws, pane, 4., w, cx);
    wheel(ws, pane, 3., w, cx);
    ensure!(top(ws) == bottom - 7 && !live(ws, pane));
    let visible = ws
        .projects
        .active()
        .editor
        .terminal()
        .unwrap()
        .scroll()
        .position()
        .round() as usize;
    wheel(ws, pane, -2., w, cx);
    ensure!(
        top(ws) == (visible + 2).min(bottom),
        "reversal kept a stale destination: visible {visible}, target {}, bottom {bottom}",
        top(ws)
    );
    wheel(ws, pane, 999., w, cx);
    ensure!(top(ws) == 0);
    wheel(ws, pane, 1., w, cx);
    ensure!(top(ws) == 0);
    for stroke in ["g", "g", "shift-v"] {
        press(ws, stroke, w, cx)?;
    }
    wheel(ws, pane, -999., w, cx);
    ensure!(top(ws) == bottom);
    wheel(ws, pane, -1., w, cx);
    ensure!(top(ws) == bottom);
    press(ws, "y", w, cx)?;
    let copied = &ws.projects.active().editor.register().text;
    ensure!(
        copied.contains("TRACK1") && copied.contains("TRACK25"),
        "selection did not follow the wheel"
    );
    press(ws, "i", w, cx)?;
    ensure!(ws.accepts_text_input(w, cx));
    ws.replace_text_in_range(None, "ok\r", w, cx);
    Ok(())
}
