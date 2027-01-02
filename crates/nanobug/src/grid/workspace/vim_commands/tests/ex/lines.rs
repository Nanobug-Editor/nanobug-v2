use super::*;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_vim_without_a_binding_only_consumes_grammar() -> Result<()> {
    use nanobug::shortcuts::bindings::{Binding, Keymap, Layer};
    workspace("abc", |ws, w, cx| {
        ws.replace_keymap(
            Keymap::new([Binding::new(Layer::User, "F8", "vim.motion.right")?]),
            cx,
        );
        keys(ws, w, cx, "i x l")?;
        let vim = ws.projects.active().editor.vim();
        ensure!(vim.doc.text == "abc" && vim.doc.cursor == 0 && !vim.accepts_text());
        keys(ws, w, cx, "2 f8")?;
        ensure!(ws.projects.active().editor.vim().doc.cursor == 2);
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_line_operations_match_ex_and_undo_as_one_edit() -> Result<()> {
    let initial = "bee\nant\ncat\n";
    workspace(initial, move |ws, w, cx| {
        for (line, id, args, expected) in [
            ("%sort", "vim.sort", json!({}), "ant\nbee\ncat\n"),
            (
                "1,3sort!",
                "vim.sort_reverse",
                json!({"first":1,"last":3}),
                "cat\nbee\nant\n",
            ),
            (
                "1,2m3",
                "vim.move_lines",
                json!({"first":1,"last":2,"after":3}),
                "cat\nbee\nant\n",
            ),
            (
                "2t0",
                "vim.copy_lines",
                json!({"first":2,"after":0}),
                "ant\nbee\nant\ncat\n",
            ),
            (
                "1,2s/e/字/g",
                "vim.replace_range",
                json!({"first":1,"last":2,"pattern":"e","replacement":"字","global":true}),
                "b字字\nant\ncat\n",
            ),
        ] {
            for ex in [true, false] {
                let status = if ex {
                    submit(ws, w, cx, line, &[])?
                } else {
                    ws.execute_command(id, args.clone(), Call::user(Source::Palette), w, cx)
                        .status()
                };
                let vim = ws.projects.active().editor.vim();
                ensure!(
                    status == Status::Success && vim.doc.text == expected,
                    "{line} ex={ex}: {status:?} {:?} {:?}",
                    vim.doc.text,
                    vim.message
                );
                keys(ws, w, cx, "u")?;
                ensure!(
                    ws.projects.active().editor.vim().doc.text == initial,
                    "{id}: undo must restore all rows"
                );
            }
        }
        let stale = ws.resolve(TargetKind::Focused, &Default::default())?;
        let denied = Call::restricted(Origin::User(Source::Keyboard), ["read_document"]);
        ensure!(
            ws.execute_command("vim.sort", json!({}), denied, w, cx)
                .status()
                == Status::Denied
        );
        for (id, args) in [
            ("vim.sort", json!({"first":0})),
            ("vim.copy_lines", json!({"after":100})),
            ("vim.move_lines", json!({"first":1,"last":3,"after":1})),
            ("vim.retab", json!({"width":1000000})),
        ] {
            ensure!(
                ws.execute_command(id, args, Call::user(Source::Palette), w, cx)
                    .status()
                    != Status::Success,
                "accepted invalid {id}"
            );
            ensure!(ws.projects.active().editor.vim().doc.text == initial);
        }
        bind(ws, cx, &[("F7", "vim.sort"), ("F6", ""), ("x", "")])?;
        keys(ws, w, cx, "f6 x f7")?;
        ensure!(ws.projects.active().editor.vim().doc.text == "ant\nbee\ncat\n");
        ensure!(
            ws.execute_command(
                "vim.sort_reverse",
                json!({}),
                Call::user(Source::Palette).with_target(stale),
                w,
                cx
            )
            .status()
                != Status::Success
        );
        keys(ws, w, cx, "u")?;
        ensure!(ws.projects.active().editor.vim().doc.text == initial);
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_line_retab_replacement_and_dot_keep_distinct_grammar() -> Result<()> {
    workspace("    one\n    two\n", |ws, w, cx| {
        ensure!(submit(ws, w, cx, "set noexpandtab tabstop=4", &[])? == Status::Success);
        ensure!(submit(ws, w, cx, "retab 4", &[])? == Status::Success);
        ensure!(ws.projects.active().editor.vim().doc.text == "    one\n    two\n");
        for raw in [true, false] {
            let status = if raw {
                submit(ws, w, cx, "%retab! 4", &[])?
            } else {
                ws.execute_command(
                    "vim.retab_force",
                    json!({"width":4}),
                    Call::user(Source::Palette),
                    w,
                    cx,
                )
                .status()
            };
            ensure!(
                status == Status::Success
                    && ws.projects.active().editor.vim().doc.text == "\tone\n\ttwo\n"
            );
            keys(ws, w, cx, "u")?;
        }
        keys(ws, w, cx, "g g 0 x")?;
        ensure!(submit(ws, w, cx, "%s/o/O/g", &[])? == Status::Success);
        keys(ws, w, cx, "g g 0 .")?;
        ensure!(
            ws.projects.active().editor.vim().doc.text == "  One\n    twO\n",
            "dot must keep the last Normal edit"
        );
        let before = ws.projects.active().editor.vim().doc.text.to_string();
        ws.replace_keymap(Keymap::new([]), cx);
        keys(ws, w, cx, "x i shift-; d d")?;
        ensure!(
            ws.projects.active().editor.vim().doc.text == before
                && ws.projects.active().editor.vim().mode == nanobug::vim::Mode::Normal
        );
        Ok(())
    })
}
