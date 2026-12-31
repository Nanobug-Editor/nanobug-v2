//! A temporary Normal command may leave the editor and return to the same Insert session.
use super::*;
use nanobug::commands::{Origin, Status};
use nanobug::vim::Mode;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_dot_finishes_an_insert_around_single_page_navigation() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.projects.manager_available() && ws.projects.active().page_count() == 1);
            keys(ws, w, cx, "i")?;
            ws.deliver_typed_text("A", w, cx);
            keys(ws, w, cx, "ctrl-o g t")?;
            ensure!(ws.projects.active().editor.vim().mode == Mode::Insert);
            ws.deliver_typed_text("B", w, cx);
            keys(ws, w, cx, "escape")?;
            check_edit(ws, w, cx, "gt", "ABabcd", false)?;
            keys(ws, w, cx, ".")?;
            check_edit(ws, w, cx, "repeat gt", "ABabcd", false)
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_dot_waits_for_temporary_sleep_before_finishing_the_insert() -> Result<()> {
    use std::time::{Duration, Instant};

    run_key_test(async move |handle, app| {
        for command in ["vim.sleep", "vim.repeat"] {
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                if command == "vim.sleep" {
                    keys(ws, w, cx, "i")?;
                    ws.deliver_typed_text("A", w, cx);
                    keys(ws, w, cx, "ctrl-o")?;
                }
                let job = ws.execute_command(command, json!({}), Call::user(Source::Menu), w, cx);
                ensure!(ws.projects.active().editor.vim().doc.text == "Aabcd");
                ensure!(
                    job.status() == Status::Running,
                    "{command} got {:?}",
                    job.status()
                );
                Ok(job)
            })??;
            let limit = Duration::from_secs(10);
            job.wait_guarded_before(
                Instant::now() + limit,
                app.background_executor().timer(limit),
            )
            .await
            .ok_or_else(|| anyhow::anyhow!("timeout waiting for {command}"))??;
            handle.update(app, |ws, w, cx| -> Result<()> {
                if command == "vim.sleep" {
                    ensure!(ws.projects.active().editor.vim().mode == Mode::Insert);
                    ws.deliver_typed_text("B", w, cx);
                    keys(ws, w, cx, "escape")?;
                }
                check_edit(ws, w, cx, command, "ABabcd", false)
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_repeating_a_replace_does_not_retry_a_denied_tab_command() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let edit_only = || Call::restricted(Origin::User(Source::Menu), ["edit.vim"]);
            keys(ws, w, cx, "shift-r")?;
            ws.deliver_typed_text("A", w, cx);
            keys(ws, w, cx, "ctrl-o")?;
            let denied = ws.execute_command("vim.tab.next", json!({}), edit_only(), w, cx);
            ensure!(denied.status() == Status::Denied);
            ensure!(ws.projects.active().editor.vim().mode == Mode::Replace);
            ws.deliver_typed_text("B", w, cx);
            keys(ws, w, cx, "escape")?;
            check_edit(ws, w, cx, "denied gt", "ABcd", false)?;
            let repeated = ws.execute_command("vim.repeat", json!({}), edit_only(), w, cx);
            ensure!(repeated.status() == Status::Success);
            check_edit(ws, w, cx, "repeat after denial", "ABcd", false)
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_named_navigation_runs_once_and_dot_stays_on_the_original_page() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let invoke = |ws: &mut Workspace,
                          id: &str,
                          args,
                          w: &mut Window,
                          cx: &mut Context<Workspace>| {
                ws.execute_command(id, args, Call::user(Source::Menu), w, cx)
                    .into_ready()
                    .unwrap()
                    .map_err(|error| {
                        let vim = ws.projects.active().editor.vim();
                        anyhow::anyhow!("{id}: {error}, {:?}, {:?}", vim.doc.text, vim.mode)
                    })
            };
            let first = ws.projects.active().editor.vim().doc.opening;
            fs::write(ws.projects.active().root.join("second.txt"), "other")?;
            invoke(ws, "tabpage.new", json!({"path":"second.txt"}), w, cx)?;
            let second = ws.projects.active().editor.vim().doc.opening;
            ensure!(first != second && ws.projects.active().page_count() == 2);
            invoke(ws, "vim.tab.previous", json!({}), w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.opening == first);
            invoke(ws, "vim.enter_insert", json!({}), w, cx)?;
            invoke(ws, "text.commit", json!({"text":"A"}), w, cx)?;
            invoke(ws, "vim.insert.once", json!({}), w, cx)?;
            invoke(ws, "vim.tab.next", json!({}), w, cx)?;
            let vim = ws.projects.active().editor.vim();
            ensure!(
                vim.doc.opening == second && vim.doc.text == "other" && vim.mode == Mode::Normal
            );
            invoke(ws, "vim.tab.previous", json!({}), w, cx)?;
            check_edit(ws, w, cx, "before switching pages", "Aabcd", false)?;
            invoke(ws, "vim.repeat", json!({}), w, cx)?;
            ensure!(
                ws.projects.active().editor.vim().doc.opening == first,
                "dot switched pages"
            );
            check_edit(ws, w, cx, "repeat after switching pages", "Aabcd", false)?;
            invoke(ws, "vim.tab.next", json!({}), w, cx)?;
            let vim = ws.projects.active().editor.vim();
            ensure!(
                vim.doc.opening == second && vim.doc.text == "other" && vim.mode == Mode::Normal
            );
            Ok(())
        })?
    })
}
