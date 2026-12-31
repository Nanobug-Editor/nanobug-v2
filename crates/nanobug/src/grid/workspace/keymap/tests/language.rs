//! Language operations use the same keymap and authority as other editor actions.
use super::*;
use anyhow::Context as _;
use nanobug::commands::{Origin, Status};

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_completion_outside_wheel_cancels_after_committing_the_pending_prefix() -> Result<()> {
    use gpui::{ScrollDelta, ScrollEvent, point, px};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.execute_command(
                "keymap.edit",
                json!({"scope":"session","bindings":[
                    {"keys":"j j","focus":"editor","mode":"insert","command":"buffer.pin"},
                    {"keys":"Ctrl+e","when":"host.completion_active","unbind":true},
                    {"keys":"F10","when":"host.completion_active","command":"completion.cancel"}
                ]}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            key(ws, "shift-a", false, w, cx)?;
            ws.commit_text(" alpha alpine al", w, cx);
            key(ws, "ctrl-x", false, w, cx)?;
            key(ws, "ctrl-n", false, w, cx)?;
            key(ws, "j", false, w, cx)?;
            let (menu, ..) = ws.completion_menu(w).context("live completion menu")?;
            let position = ws.metrics.at(1., 1.);
            ensure!(!menu.bounds().contains(&position));
            let wheel = ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(-1.))),
                ..Default::default()
            };
            ws.scroll(
                &ScrollEvent {
                    position,
                    ..Default::default()
                },
                w,
                cx,
            );
            ensure!(ws.completion_items().is_some());
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd alpha alpine al");
            ws.scroll(&wheel, w, cx);
            ensure!(ws.completion_items().is_none());
            ensure!(
                ws.projects.active().editor.vim().doc.text == "abcd alpha alpine alj",
                "outside cancellation left an insert prefix pending"
            );
            ensure!(ws.projects.active().editor.buffer().scroll.y().target() == 0);
            key(ws, "j", false, w, cx)?;
            ws.scroll(&wheel, w, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd alpha alpine alj");
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd alpha alpine aljj\n");
            ensure!(!ws.projects.active().editor.buffer().pinned());
            ws.commit_text("al", w, cx);
            key(ws, "ctrl-x", false, w, cx)?;
            key(ws, "ctrl-n", false, w, cx)?;
            ensure!(ws.completion_items().is_some());
            ws.scroll(&wheel, w, cx);
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd alpha alpine aljj\nal\n");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses the native Windows workspace"]
fn native_completion_accepts_only_the_current_rebound_candidate_once() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "shift-a", false, w, cx)?;
            ws.commit_text(" alpha alpine al", w, cx);
            key(ws, "ctrl-x", false, w, cx)?;
            key(ws, "ctrl-n", false, w, cx)?;
            let (labels, selected) = ws
                .completion_items()
                .context("Ctrl+X Ctrl+N must publish words")?;
            ensure!(
                labels.len() == 2 && selected == 0,
                "native words {labels:?} at {selected}"
            );
            let candidate = labels[1].to_string();
            let before = ws.projects.active().editor.vim().doc.text.clone();
            ws.execute_command(
                "keymap.edit",
                json!({"scope":"session","bindings":[
                    {"keys":"Ctrl+n","when":"host.completion_active","unbind":true},
                    {"keys":"Enter","when":"host.completion_active","unbind":true},
                    {"keys":"Ctrl+e","when":"host.completion_active","unbind":true},
                    {"keys":"F8","when":"host.completion_active","command":"completion.next"},
                    {"keys":"F9","when":"host.completion_active","command":"completion.accept"},
                    {"keys":"F10","when":"host.completion_active","command":"completion.cancel"}
                ]}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            for name in ["ctrl-n", "ctrl-e", "enter"] {
                key(ws, name, false, w, cx)?;
                ensure!(
                    ws.completion_items()
                        .context("An unbound shortcut dismissed completion")?
                        .1
                        == 0,
                    "{name}"
                );
            }
            key(ws, "f8", false, w, cx)?;
            ensure!(ws.completion_items().context("Rebound selection")?.1 == 1);
            let denied = ws.execute_command(
                "completion.accept",
                json!({}),
                Call::restricted(Origin::User(Source::Direct), ["edit.navigate"]),
                w,
                cx,
            );
            ensure!(denied.status() == Status::Denied);
            ensure!(ws.projects.active().editor.vim().doc.text == before);
            key(ws, "f9", false, w, cx)?;
            key(ws, "f9", true, w, cx)?;
            ensure!(ws.completion_items().is_none());
            let expected = format!("abcd alpha alpine {candidate}");
            ensure!(ws.projects.active().editor.vim().doc.text == expected);
            key(ws, "tab", false, w, cx)?;
            let expanded = ws
                .projects
                .active()
                .editor
                .vim()
                .doc
                .text
                .strip_prefix(&expected)
                .context("Tab must leave the accepted text in place")?;
            ensure!(!expanded.is_empty() && expanded.chars().all(|c| c == ' '));
            key(ws, "escape", false, w, cx)?;
            key(ws, "u", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            ws.run_vim(
                |vim, register| vim.execute_ex_line("setlocal noexpandtab", register),
                w,
                cx,
            );
            key(ws, "shift-a", false, w, cx)?;
            ws.commit_text(" ab", w, cx);
            key(ws, "ctrl-x", false, w, cx)?;
            key(ws, "ctrl-n", false, w, cx)?;
            ensure!(ws.completion_items().is_some());
            key(ws, "f10", false, w, cx)?;
            ensure!(
                ws.completion_items().is_none()
                    && ws.projects.active().editor.vim().doc.text == "abcd ab"
            );
            key(ws, "tab", false, w, cx)?;
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd ab\t\n");
            Ok(())
        })??;
        Ok(())
    })
}
