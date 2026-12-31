//! Exercise wheel input and subsequent animation frames inside the offscreen test window.
use super::super::{
    Call, Source, Workspace, fields::session_keys, key, macros::keys, plain::set_vim,
    run_config_test, run_key_test,
};
use anyhow::{Result, ensure};
use gpui::{
    Context, EntityInputHandler, Pixels, Point, ScrollDelta, ScrollEvent, Window, point, px,
};
use nanobug::animation::scroll::ScrollInput;
use serde_json::json;
use std::time::Duration;

fn wheel(position: Point<Pixels>, delta: ScrollDelta) -> ScrollEvent {
    ScrollEvent {
        position,
        delta,
        ..Default::default()
    }
}

fn open_plain(
    ws: &mut Workspace,
    file: &str,
    original: &str,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    let file = ws.projects.active().root.join(file);
    std::fs::write(&file, original)?;
    ws.open(file, w, cx);
    set_vim(ws, false, w, cx)?;
    session_keys(
        ws,
        json!([{"keys":"j j","mode":"plain","command":"buffer.pin","timeout_ms":30000}]),
        w,
        cx,
    )
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_survives_wheels_that_leave_its_caret_in_place() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let original = format!("{}\n{}", "wide".repeat(100), "next\n".repeat(200));
            open_plain(ws, "split.txt", &original, w, cx)?;
            let other = ws.projects.active().active_editor_id();
            ws.execute_command(
                "workspace.split_vertical",
                json!({}),
                Call::user(Source::Keyboard),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            ws.scroll_epoch -= Duration::from_secs(1);
            ws.scroll_frame([ScrollInput::Advance; 3], w, cx);
            let active = ws.projects.active().active_editor_id();
            ensure!(other != active);
            let here = ws.active_editor_area().pixels(ws.metrics).center();
            let there = ws
                .editor_rects()
                .into_iter()
                .find(|(id, _)| *id == other)
                .unwrap()
                .1
                .pixels(ws.metrics)
                .center();
            key(ws, "j", false, w, cx)?;
            for event in [
                wheel(here, ScrollDelta::Pixels(point(px(0.), px(-0.5)))),
                wheel(here, ScrollDelta::Lines(point(0., 2.))),
                wheel(here, ScrollDelta::Lines(point(-10., 0.))),
                wheel(there, ScrollDelta::Lines(point(0., -80.))),
            ] {
                ws.scroll(&event, w, cx);
            }
            ws.scroll_epoch -= Duration::from_secs(1);
            ws.scroll_frame([ScrollInput::Advance; 3], w, cx);
            let project = ws.projects.active();
            ensure!(project.active_editor_id() == active);
            ensure!(project.editor.buffer().scroll.x().position() == 10.);
            ensure!(project.editor.vim().doc.cursor == 0);
            ensure!(project.editor_by_id(other).unwrap().vim().doc.cursor > 400);
            key(ws, "j", false, w, cx)?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().pinned() && editor.vim().doc.text == original);
            ws.replace_text_in_range(None, "好", w, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == format!("好{original}"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_carried_by_wheel_leaves_undo_with_the_editor() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let original = "abcd\n".repeat(200);
            open_plain(ws, "wheel.txt", &original, w, cx)?;
            key(ws, "j", false, w, cx)?;
            let position = ws.active_editor_area().pixels(ws.metrics).center();
            ws.scroll(&wheel(position, ScrollDelta::Lines(point(0., -80.))), w, cx);
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.text == format!("j{original}") && doc.cursor > 5);
            key(ws, "ctrl-z", false, w, cx)?;
            ensure!(
                ws.projects.active().editor.vim().doc.text == original,
                "the first Ctrl+Z after the caret moved did not undo the committed prefix"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_during_scroll_replaces_the_original_wrapped_selection() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let original = "abcd".repeat(1_000);
            open_plain(ws, "wrapped.md", &original, w, cx)?;
            for _ in 0..2 {
                key(ws, "shift-right", false, w, cx)?;
            }
            let position = ws.active_editor_area().pixels(ws.metrics).center();
            ws.scroll(&wheel(position, ScrollDelta::Lines(point(0., -8.))), w, cx);
            key(ws, "j", false, w, cx)?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.buffer().scroll.y().target() == 8);
            ensure!(editor.vim().selection_text().as_deref() == Some("ab"));
            ensure!(ws.registered_hint().is_some() && editor.vim().doc.text == original);

            // Advance the frame clock past the first row, then through the final snap.
            for elapsed in [40, 1_000] {
                ws.scroll_epoch -= Duration::from_millis(elapsed);
                ws.scroll_frame([ScrollInput::Advance; 3], w, cx);
            }
            let editor = &ws.projects.active().editor;
            let vim = editor.vim();
            let mut expected = format!("j{}", &original[2..]);
            ensure!(vim.doc.text == expected && vim.selection_text().is_none());
            ensure!(
                editor.buffer().scroll.y().position() == 8. && vim.doc.cursor > 2,
                "lost wheel motion at {} -> {}, caret {}",
                editor.buffer().scroll.y().position(),
                editor.buffer().scroll.y().target(),
                vim.doc.cursor
            );
            // Punctuation leaves Ctrl+Z with the editor, outside completion navigation.
            expected.insert(vim.doc.cursor, '。');
            ws.replace_text_in_range(None, "。", w, cx);
            ensure!(ws.projects.active().editor.vim().doc.text == expected);
            key(ws, "ctrl-z", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == format!("j{}", &original[2..]));
            key(ws, "ctrl-z", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == original);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_text_prefix_in_scrolling_history_stays_on_the_original_draft_line() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([{"keys":"j j","modal":"command_history","mode":"insert",
                        "command":"command_history.return","timeout_ms":30000}]),
                w,
                cx,
            )?;
            for id in 0..24 {
                key(ws, "shift-;", false, w, cx)?;
                ws.replace_text_in_range(None, &format!("echo {id}"), w, cx);
                key(ws, "enter", false, w, cx)?;
            }
            for name in ["q", "shift-;", "i", "j"] {
                key(ws, name, false, w, cx)?;
            }
            let draft = &ws.command_window.as_ref().unwrap().editor.vim().doc;
            let original = draft.text.clone();
            ensure!(draft.cursor == original.len() && original.ends_with("echo 23\n"));
            ensure!(ws.registered_hint().is_some(), "missing history prefix");
            let position = ws
                .command_window_area()
                .unwrap()
                .pixels(ws.metrics)
                .center();
            ws.scroll(&wheel(position, ScrollDelta::Lines(point(0., 80.))), w, cx);
            ws.scroll_epoch -= Duration::from_secs(1);
            ws.scroll_frame([ScrollInput::Advance; 3], w, cx);
            ws.expire_registered_prefix(std::time::Instant::now() + Duration::from_secs(31), w, cx);
            let draft = &ws.command_window.as_ref().unwrap().editor.vim().doc;
            ensure!(
                draft.cursor < original.len(),
                "the history caret stayed at the end"
            );
            ensure!(
                draft.text == format!("{original}j"),
                "scratch prefix landed at {:?} instead of {}",
                draft.text.find('j'),
                original.len()
            );
            for name in ["escape", "u"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(ws.command_window.as_ref().unwrap().editor.vim().doc.text == original);
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == "abcd");
            ensure!(editor.vim().command_window_text(':', editor.register()).0 == original);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_the_wheel_text_boundary_without_running_a_shorter_binding() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let file = ws.projects.active().root.join("macro.txt");
            let original = "abcd\n".repeat(200);
            std::fs::write(&file, &original)?;
            ws.open(file, w, cx);
            session_keys(
                ws,
                json!([
                    {"keys":"j","mode":"insert","command":"buffer.pin","timeout_ms":30000},
                    {"keys":"j j","mode":"insert","command":"vim.leave_mode","timeout_ms":30000}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "q a i j")?;
            ensure!(ws.registered_hint().is_some());
            let position = ws.active_editor_area().pixels(ws.metrics).center();
            ws.scroll(&wheel(position, ScrollDelta::Lines(point(0., -80.))), w, cx);
            keys(ws, w, cx, "j j q")?;
            let editor = &ws.projects.active().editor;
            let expected = format!("j{original}");
            ensure!(editor.vim().doc.text == expected && !editor.buffer().pinned());
            ensure!(!editor.register().is_recording_macro());
            keys(ws, w, cx, "u g g 0 shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(
                editor.vim().doc.text == expected && !editor.buffer().pinned(),
                "macro joined the two sequences or timed out the short binding: j at {:?}, pinned {}",
                editor.vim().doc.text.find('j'),
                editor.buffer().pinned()
            );
            keys(ws, w, cx, "u 2 shift-2 a")?;
            ensure!(ws.projects.active().editor.vim().doc.text == format!("jj{original}"));
            key(ws, "u", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == original);

            let denied = ws.execute_command(
                "vim.macro.play",
                json!({"register":"a"}),
                Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]),
                w,
                cx,
            );
            ensure!(denied.status() == Status::Denied, "{:?}", denied.status());
            ensure!(ws.registered_hint().is_none());
            ensure!(ws.projects.active().editor.vim().doc.text == original);
            key(ws, "escape", false, w, cx)?;

            // Both sequences use the current keymap. A real timeout still runs the short binding.
            session_keys(
                ws,
                json!([
                    {"keys":"j","mode":"insert","command":"vim.leave_mode","timeout_ms":30000},
                    {"keys":"j j","mode":"insert","command":"buffer.pin","timeout_ms":30000}
                ]),
                w,
                cx,
            )?;
            keys(ws, w, cx, "shift-2 a")?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == expected && editor.buffer().pinned());
            ensure!(editor.vim().mode.is_insert());
            key(ws, "j", false, w, cx)?;
            ws.expire_registered_prefix(std::time::Instant::now() + Duration::from_secs(31), w, cx);
            let editor = &ws.projects.active().editor;
            ensure!(!editor.vim().mode.is_insert() && editor.vim().doc.text == expected);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_counts_only_wheels_that_release_a_prefix_and_can_stop_after_one() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let data = temp.path().join("profile/data");
    std::fs::create_dir_all(&data)?;
    std::fs::write(
        data.join("settings.toml"),
        "[keymap]\nmacro_max_events = 3\n",
    )?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let file = ws.projects.active().root.join("budget.txt");
            let original = "abcd\n".repeat(200);
            std::fs::write(&file, &original)?;
            ws.open(file, w, cx);
            session_keys(
                ws,
                json!([{"keys":"j j","mode":"insert","command":"vim.leave_mode","timeout_ms":30000}]),
                w,
                cx,
            )?;
            let position = ws.active_editor_area().pixels(ws.metrics).center();
            let down = wheel(position, ScrollDelta::Lines(point(0., -80.)));
            let play = |ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>| {
                ws.execute_command(
                    "vim.macro.play",
                    json!({"register":"a"}),
                    Call::user(Source::Keyboard),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()
            };
            // The wheel moves the caret without consuming any of the three key events.
            keys(ws, w, cx, "q a i")?;
            ws.scroll(&down, w, cx);
            ensure!(ws.projects.active().editor.vim().doc.cursor > 5);
            keys(ws, w, cx, "j j q g g 0")?;
            play(ws, w, cx)?;
            let editor = &ws.projects.active().editor;
            ensure!(editor.vim().doc.text == original && editor.vim().doc.cursor == 0);

            // This time i, j and the release use up the budget, leaving jj unplayed.
            keys(ws, w, cx, "q a i j")?;
            ws.scroll(&down, w, cx);
            keys(ws, w, cx, "j j q u g g 0")?;
            ensure!(play(ws, w, cx).is_err_and(|err| err.code == "macro_events"));
            ensure!(ws.registered_hint().is_none());
            ensure!(ws.projects.active().editor.vim().doc.text == format!("j{original}"));
            keys(ws, w, cx, "escape u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == original);
            Ok(())
        })?
    })
}
