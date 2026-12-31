//! The same motion can resolve as a keyboard sequence, a continuation or a timeout row.
use super::*;

const WORDS: &str = "aa bb cc dd ee ff gg hh ii";

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_clicked_motion_distinguishes_ordinary_counts_from_manual_overrides() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, setup_words)??;
        let delay = nanobug::i18n::format("shortcut_feedback.timeout", &[("ms", &4000)]);
        for (binding, motion, prefix, label, cursor) in [
            ("F7 F8", "vim.motion.word_forward", "q b 2 f7", "F8", 6),
            (
                "d 2 F7 F8",
                "vim.motion.right",
                "q b d 2 f7 f8",
                delay.as_str(),
                1,
            ),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                let mut bindings = defaults();
                let mut short = Binding::new(Layer::User, binding, motion)?.focus("editor");
                short.timeout = Some(Duration::from_secs(4));
                let mut long =
                    Binding::new(Layer::User, "d 2 F7 F8 F9", "execution.cancel")?.focus("editor");
                long.timeout = short.timeout;
                bindings.extend([short, long]);
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, prefix)
            })??;
            click_row(handle, app, label, false).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                for (stage, input) in [("selection", "q"), ("replay", "0 shift-2 b")] {
                    keys(ws, w, cx, input)?;
                    let vim = ws.projects.active().editor.vim();
                    ensure!(
                        vim.doc.text == WORDS && vim.doc.cursor == cursor && !vim.awaiting_key(),
                        "{prefix} {stage} left {:?} at {}",
                        vim.doc.text,
                        vim.doc.cursor
                    );
                    ws.replace_keymap(Keymap::new(defaults()), cx);
                }
                keys(ws, w, cx, "0")
            })??;
        }
        Ok(())
    })
}

fn count_map(branch: &str, motion: &str) -> Result<Keymap> {
    let mut bindings = defaults();
    let motion = Binding::new(Layer::User, "F7 F8", motion)?
        .focus("editor")
        .when(r#"vim.position == "operator""#)?;
    let mut long = Binding::new(Layer::User, branch, "execution.cancel")?.focus("editor");
    long.timeout = Some(Duration::from_secs(4));
    bindings.extend([motion, long]);
    Ok(Keymap::new(bindings))
}

fn setup_words(ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>) -> Result<()> {
    keys(ws, w, cx, "c c")?;
    ws.replace_text_in_range(None, WORDS, w, cx);
    keys(ws, w, cx, "escape 0")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_macro_combines_counts_once_for_clicked_motions_even_after_rebinding() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, setup_words)??;
        let delay = nanobug::i18n::format("shortcut_feedback.timeout", &[("ms", &4000)]);
        for (prefix, branch, label, count) in [
            ("q b 2 d f7", "d F7 F8 F9", "F8", 2),
            ("q b d 2 f7", "d 2 F7 F8 F9", "F8", 2),
            ("q b 2 d 2 f7", "d 2 F7 F8 F9", "F8", 4),
            ("q b 2 d 2 f7 f8", "d 2 F7 F8 F9", delay.as_str(), 4),
        ] {
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.replace_keymap(count_map(branch, "vim.motion.word_forward")?, cx);
                keys(ws, w, cx, prefix)
            })??;
            click_row(handle, app, label, false).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                keys(ws, w, cx, "q")?;
                let check = |ws: &Workspace, stage: &str| -> Result<()> {
                    let editor = &ws.projects.active().editor;
                    ensure!(
                        editor.vim().doc.text == WORDS[count * 3..]
                            && editor.register().text == WORDS[..count * 3],
                        "{prefix} {stage} left {:?} and register {:?}",
                        editor.vim().doc.text,
                        editor.register().text
                    );
                    Ok(())
                };
                check(ws, "selection")?;
                keys(ws, w, cx, "u 0")?;
                ensure!(ws.projects.active().editor.vim().doc.text == WORDS);
                // Neither the chosen motion nor its count is a synthetic key.
                let mut bindings = defaults();
                bindings.push(
                    Binding::new(Layer::User, "2", "vim.motion.right")?
                        .focus("editor")
                        .when(r#"vim.position == "operator""#)?,
                );
                ws.replace_keymap(Keymap::new(bindings), cx);
                keys(ws, w, cx, "shift-2 b")?;
                check(ws, "replay")?;
                keys(ws, w, cx, ".")?;
                ensure!(
                    ws.projects.active().editor.vim().doc.text == WORDS[count * 6..],
                    "{prefix} dot left {:?}",
                    ws.projects.active().editor.vim().doc.text
                );
                keys(ws, w, cx, "u u")?;
                ensure!(ws.projects.active().editor.vim().doc.text == WORDS);
                keys(ws, w, cx, "ctrl-r ctrl-r")?;
                ensure!(ws.projects.active().editor.vim().doc.text == WORDS[count * 6..]);
                keys(ws, w, cx, "u u 0")?;
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_clicked_counted_yank_keeps_its_named_register_on_replay() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            setup_words(ws, w, cx)?;
            ws.replace_keymap(count_map("y 2 F7 F8 F9", "vim.motion.word_forward")?, cx);
            keys(ws, w, cx, "q b shift-' a y 2 f7 f8")
        })??;
        let delay = nanobug::i18n::format("shortcut_feedback.timeout", &[("ms", &4000)]);
        click_row(handle, app, &delay, false).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            keys(ws, w, cx, "q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == WORDS);
            for (stage, input) in [
                ("selection", "shift-' a shift-p"),
                ("replay", "u 0 shift-' a y l 0 shift-2 b shift-' a shift-p"),
            ] {
                keys(ws, w, cx, input)?;
                ensure!(
                    ws.projects.active().editor.vim().doc.text == format!("aa bb {WORDS}"),
                    "{stage} pasted {:?}",
                    ws.projects.active().editor.vim().doc.text
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_typed_counted_motion_still_uses_the_current_bindings_on_replay() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            setup_words(ws, w, cx)?;
            let branch = "d 2 F7 F8 F9";
            ws.replace_keymap(count_map(branch, "vim.motion.word_forward")?, cx);
            keys(ws, w, cx, "q b d 2 f7 f8")?;
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(8), w, cx);
            keys(ws, w, cx, "q")?;
            ensure!(ws.projects.active().editor.vim().doc.text == WORDS[6..]);
            check_recorded_keys(ws, &["d", "2", "F7", "F8", "<timeout>"])?;
            ws.replace_keymap(count_map(branch, "vim.motion.right")?, cx);
            keys(ws, w, cx, "u 0 shift-2 b")?;
            ensure!(ws.projects.active().editor.vim().doc.text == WORDS[2..]);
            Ok(())
        })?
    })
}
