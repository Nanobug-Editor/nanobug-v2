use super::*;
use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent};
use nanobug::{
    commands::{Origin, Status},
    vim::{Action, Mode},
};
use serde_json::json;

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_editor_pointer_matches_byte_commands_and_opens_one_fold() -> Result<()> {
    workspace(
        "abcdef\nfn a() {\n inner\n}\n end\n}\n中文",
        |ws, w, cx| {
            let editor = &mut ws.projects.active_mut().editor;
            editor.edit(|vim, _| {
                vim.doc.collapse_rows(2..6);
                vim.doc.collapse_rows(2..4);
                Action::None
            });
            let call = Call::restricted(Origin::User(Source::Keyboard), ["edit.vim"]);
            for (id, args) in [
                ("edit.open_fold", json!({"line":2})),
                ("edit.select_range", json!({"anchor":4,"cursor":1})),
            ] {
                let status = ws.execute_command(id, args, call.clone(), w, cx).status();
                ensure!(status == Status::Denied, "{id}: {status:?}");
            }
            let body = ws
                .projects
                .active()
                .editor
                .text_area(ws.active_editor_area());
            let metrics = ws.metrics;
            let point = |x: f32, y: f32| metrics.at(body.x as f32 + x, body.y as f32 + y);
            let click = |ws: &mut Workspace, x, y, w: &mut Window, cx: &mut Context<Workspace>| {
                ws.mouse_down(
                    &MouseDownEvent {
                        position: point(x, y),
                        click_count: 1,
                        button: MouseButton::Left,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
            };
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.folded_end_row(1) == Some(5) && vim.doc.cursor == 0);
            click(ws, -2., 1.5, w, cx);
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.folded_end_row(1) == Some(3) && vim.doc.cursor == 0);
            let user = Call::user(Source::Palette);
            let status = ws
                .execute_command("edit.open_fold", json!({"line":2}), user.clone(), w, cx)
                .status();
            ensure!(status == Status::Success);
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.doc.folded_end_row(1).is_none() && vim.doc.cursor == 0);
            let revision = vim.doc.revision;
            let invalid = vim.doc.starts[6] + 1;
            let status = ws
                .execute_command(
                    "edit.select_range",
                    json!({"cursor":invalid}),
                    user.clone(),
                    w,
                    cx,
                )
                .status();
            ensure!(status == Status::Failed && ws.projects.active().editor.vim().doc.cursor == 0);
            click(ws, 4.1, 0.5, w, cx);
            let drag = |ws: &mut Workspace, x, w: &mut Window, cx: &mut Context<Workspace>| {
                ws.mouse_move(
                    &MouseMoveEvent {
                        position: point(x, 0.5),
                        pressed_button: Some(MouseButton::Left),
                        ..Default::default()
                    },
                    w,
                    cx,
                );
            };
            drag(ws, 4.2, w, cx);
            ensure!(ws.projects.active().editor.vim().mode == Mode::Normal);
            drag(ws, 1.1, w, cx);
            let vim = ws.projects.active().editor.vim();
            ensure!(
                vim.mode == Mode::Visual && (vim.anchor, vim.doc.cursor) == (4, 1),
                "{:?} {}..{}",
                vim.mode,
                vim.anchor,
                vim.doc.cursor
            );
            click(ws, 5.1, 0.5, w, cx);
            ensure!(ws.projects.active().editor.vim().mode == Mode::Normal);
            keys(ws, w, cx, "g v")?;
            let vim = ws.projects.active().editor.vim();
            ensure!(vim.mode == Mode::Visual && vim.doc.revision == revision);
            ensure!((vim.anchor, vim.doc.cursor) == (4, 1));
            keys(ws, w, cx, "escape")?;
            let status = ws
                .execute_command(
                    "edit.select_range",
                    json!({"anchor":4,"cursor":1}),
                    user,
                    w,
                    cx,
                )
                .status();
            let vim = ws.projects.active().editor.vim();
            ensure!(status == Status::Success && (vim.anchor, vim.doc.cursor) == (4, 1));
            Ok(())
        },
    )
}

#[test]
#[ignore = "opens a native Windows workspace"]
fn native_editor_bracket_middle_click_honors_prefix_and_one_undo() -> Result<()> {
    workspace("alpha\nbeta", |ws, w, cx| {
        let body = ws
            .projects
            .active()
            .editor
            .text_area(ws.active_editor_area());
        let event = MouseDownEvent {
            position: ws.metrics.at(body.x as f32 + 1.0, body.y as f32 + 0.5),
            button: MouseButton::Middle,
            click_count: 1,
            ..Default::default()
        };
        keys(ws, w, cx, "y y j ]")?;
        ws.middle_mouse_down(&event, w, cx);
        let text = &ws.projects.active().editor.vim().doc.text;
        ensure!(text.trim_end() == "alpha\nbeta\nalpha", "{text:?}");
        keys(ws, w, cx, "u")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "alpha\nbeta");
        keys(ws, w, cx, "[")?;
        ws.middle_mouse_down(&event, w, cx);
        let text = &ws.projects.active().editor.vim().doc.text;
        ensure!(text.trim_end() == "alpha\nalpha\nbeta", "{text:?}");
        Ok(())
    })
}
