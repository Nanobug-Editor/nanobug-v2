//! A pending response must never be reassigned to another background job.
use super::*;
use nanobug::commands::{Cancellation, Execution};
use std::time::Duration;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_completed_job_cannot_pass_a_delayed_prompt_stop_to_an_older_job() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (older, latest, prompt) = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(ws, json!([
                {"keys":"F8","modal":"command_prompt","command":"execution.cancel","timeout_ms":600},
                {"keys":"F8 F9","modal":"command_prompt","command":"prompt.cancel"}
            ]), w, cx)?;
            let older = background_job(ws);
            let latest = background_job(ws);
            let prompt = ws.execute_command(
                "edit.replace_selection", json!({}), Call::user(Source::Palette), w, cx,
            );
            ws.replace_text_in_range(None, "甲", w, cx);
            key(ws, "f8", false, w, cx)?;
            ensure!(prompt.status() == Status::Running && !latest.is_cancelled());
            // Deliver the latest job's completion without launching a shell process.
            ws.retire_background_prefix(w, cx);
            ws.running_shells.retain(|token| !token.same_request(&latest));
            ws.sync(w, cx);
            Ok((older, latest, prompt))
        })??;
        app.background_executor()
            .timer(Duration::from_millis(750))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                !older.is_cancelled(),
                "the expired stop cancelled the older job"
            );
            ensure!(!latest.is_cancelled() && prompt.status() == Status::Running);
            ensure!(ws.accepts_native_text() && visible_prompt(ws, cx).contains('甲'));
            key(ws, "enter", false, w, cx)?;
            ensure!(prompt.status() == Status::Success && !older.is_cancelled());
            ensure!(ws.projects.active().editor.vim().doc.text == "甲abcd");
            Ok(())
        })?
    })
}

fn pending_review(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<(Cancellation, Execution)> {
    register_review(ws)?;
    session_keys(
        ws,
        json!([
            {"keys":"F8","modal":"command_prompt","command":"prompt.confirm","timeout_ms":600},
            {"keys":"F8 F9","modal":"command_prompt","command":"execution.cancel"}
        ]),
        w,
        cx,
    )?;
    let job = background_job(ws);
    let review = ws.execute_command(
        "example.review",
        json!({"details":"review"}),
        Call::user(Source::Palette),
        w,
        cx,
    );
    key(ws, "f8", false, w, cx)?;
    ensure!(review.status() == Status::Running && !job.is_cancelled());
    Ok((job, review))
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_stop_keeps_an_answer_only_branch_and_its_hint() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, prompt) = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(ws, json!([
                {"keys":"F8 F9","modal":"command_prompt","command":"execution.cancel"},
                {"keys":"F8 F10","modal":"command_prompt","command":"prompt.cancel","timeout_ms":6500},
                {"keys":"F8 F10 F11","modal":"command_prompt","command":"prompt.confirm"},
                {"keys":"F8 F10 F12","modal":"command_prompt","command":"execution.cancel","when":"!text"}
            ]), w, cx)?;
            let job = background_job(ws);
            let prompt = ws.execute_command(
                "edit.replace_selection", json!({}), Call::user(Source::Palette), w, cx,
            );
            ws.replace_text_in_range(None, "乙", w, cx);
            key(ws, "f8", false, w, cx)?;
            key(ws, "f10", false, w, cx)?;
            Ok((job, prompt))
        })??;
        let rows = native_test::response_hint_rows(handle, app).await?.concat();
        ensure!(rows.contains("F11") && !rows.contains("F12"));
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "alt-s", false, w, cx)?;
            ensure!(job.is_cancelled() && prompt.status() == Status::Running);
            ws.retire_background_prefix(w, cx);
            ws.running_shells.retain(|token| !token.same_request(&job));
            ws.sync(w, cx);
            ensure!(ws.sequence_hint_area().is_some() && ws.accepts_native_text());
            key(ws, "f11", false, w, cx)?;
            ensure!(prompt.status() == Status::Success);
            ensure!(ws.projects.active().editor.vim().doc.text == "乙abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_stopping_a_job_cannot_approve_a_pending_review() -> Result<()> {
    run_key_test(async move |handle, app| {
        let review = handle.update(app, |ws, w, cx| -> Result<_> {
            let (job, review) = pending_review(ws, w, cx)?;
            key(ws, "alt-s", false, w, cx)?;
            ensure!(job.is_cancelled() && review.status() == Status::Running);
            Ok(review)
        })??;
        app.background_executor()
            .timer(Duration::from_millis(750))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                review.status() == Status::Running,
                "Alt+S left an automatic approval"
            );
            key(ws, "n", false, w, cx)?;
            ensure!(review.status() == Status::Cancelled);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_stop_button_keeps_the_next_review_answer_after_the_deadline() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, review, position) = handle.update(app, |ws, w, cx| -> Result<_> {
            let (job, review) = pending_review(ws, w, cx)?;
            let footer = ws.footer_bounds();
            let position = gpui::point(
                footer.right() - gpui::px(4. * ws.metrics.cw),
                footer.center().y,
            );
            Ok((job, review, position))
        })??;
        native_test::click(handle, app, position)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(job.is_cancelled() && review.status() == Status::Running);
            // A busy UI thread receives the next key before the overdue timer callback.
            std::thread::sleep(Duration::from_millis(650));
            key(ws, "n", false, w, cx)?;
            ensure!(
                review.status() == Status::Cancelled,
                "the stop button left a delayed approval"
            );
            Ok(())
        })?
    })
}
