//! The next physical key starts a new edit after a pointer selection.
use super::*;

fn operator_map(motion_keys: &str) -> Result<Keymap> {
    let mut bindings = leader_bindings()?;
    let mut operator =
        Binding::new(Layer::User, "<Leader>", "vim.operator.delete")?.focus("editor");
    operator.timeout = Some(Duration::from_secs(4));
    let mut motion = Binding::new(Layer::User, motion_keys, "vim.motion.right")?
        .focus("editor")
        .when(r#"vim.position == "operator""#)?;
    motion.timeout = operator.timeout;
    bindings.extend([operator, motion]);
    Ok(Keymap::new(bindings))
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_selected_motion_tracks_a_rebound_operator_and_stops_if_its_slot_disappears() -> Result<()>
{
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "abcdef", w, cx);
            keys(ws, w, cx, "escape 0")?;
            ws.replace_keymap(operator_map("F7 F8")?, cx);
            keys(ws, w, cx, "q b x x space f7")
        })??;
        click_row(handle, app, "F8", false).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "x q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "ef");
            keys(ws, w, cx, "4 u 0")?;
            for reachable in [true, false] {
                let mut bindings = leader_bindings()?;
                if reachable {
                    let mut operator =
                        Binding::new(Layer::User, "<Leader>", "vim.operator.yank")?.focus("editor");
                    operator.timeout = Some(Duration::from_secs(4));
                    bindings.push(operator);
                }
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, "shift-2 b")?;
                let editor = &ws.projects.active().editor;
                let expected = if reachable { "def" } else { "cdef" };
                ensure!(
                    editor.vim().doc.text == expected
                        && !editor.vim().awaiting_key()
                        && editor.register().text == if reachable { "c" } else { "b" },
                    "reachable={reachable}, text {:?}, register {:?}",
                    editor.vim().doc.text,
                    editor.register().text
                );
                if !reachable {
                    ensure!(
                        ws.notifications
                            .latest()
                            .is_some_and(|toast| toast.matches_message(
                                crate::grid::render::MessageLevel::Warning,
                                nanobug::i18n::text("shortcut_feedback.macro_unavailable"),
                            ))
                    );
                }
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == "abcdef");
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_keeps_the_operator_when_the_last_key_is_clicked_after_handoff() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_keymap(operator_map("F7 F8")?, cx);
            keys(ws, w, cx, "q b space f7")
        })??;
        click_row(handle, app, "F8", false).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (stage, input) in [("selection", "l q"), ("replay", "u 0 shift-2 b")] {
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                let vim = editor.vim();
                ensure!(
                    vim.doc.text == "bcd"
                        && vim.doc.cursor == 1
                        && editor.register().text == "a"
                        && !vim.awaiting_key(),
                    "{stage} left {:?} at {}, register {:?}, pending {}",
                    vim.doc.text,
                    vim.doc.cursor,
                    editor.register().text,
                    vim.awaiting_key()
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_finishes_the_typed_operator_before_a_selected_motion_and_the_next_key() -> Result<()>
{
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "c c")?;
            ws.replace_text_in_range(None, "one two three", w, cx);
            keys(ws, w, cx, "escape 0")?;
            ws.replace_keymap(operator_map("b F11")?, cx);
            keys(ws, w, cx, "q b space")
        })??;
        click_row(handle, app, "b", true).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (stage, input) in [
                ("selection", "f11 w q"),
                ("replay", "u 0 shift-2 b"),
                ("unbound", "u 0 shift-2 b"),
            ] {
                if stage == "unbound" {
                    // The group was selected before Vim accepted the operator.
                    ws.replace_keymap(Keymap::new(defaults()), cx);
                }
                keys(ws, w, cx, input)?;
                let editor = &ws.projects.active().editor;
                let vim = editor.vim();
                ensure!(
                    vim.doc.text == "ne two three"
                        && vim.doc.cursor == 3
                        && editor.register().text == "o"
                        && !vim.awaiting_key(),
                    "{stage} left {:?} at {}, register {:?}, pending {}",
                    vim.doc.text,
                    vim.doc.cursor,
                    editor.register().text,
                    vim.awaiting_key()
                );
            }
            keys(ws, w, cx, "u")?;
            ensure!(ws.projects.active().editor.vim().doc.text == "one two three");
            Ok(())
        })?
    })
}
