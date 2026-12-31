//! A recorded Vim :write and a composite both wait for the exact child save result.
use super::*;
use nanobug::commands::composites::Catalog;
use nanobug::shortcuts::bindings::{Binding, Keymap, Layer};

#[test]
#[ignore = "requires Windows GPUI, matching runtime and NANOBUG_COMMAND_BRIDGE_WASM"]
fn native_macro_and_composite_wait_for_save_checks_before_running_the_tail() -> Result<()> {
    with_save_guest(async |handle, app, owner, path| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = crate::grid::workspace::keymap::defaults();
            bindings.push(Binding::new(Layer::User, "F8", "buffer.pin")?);
            ws.replace_keymap(Keymap::new(bindings), cx);
            for name in ["q", "a", "shift-;", "enter", "f8", "q"] {
                ws.key_down(
                    &gpui::KeyDownEvent {
                        keystroke: gpui::Keystroke::parse(name)?,
                        is_held: false,
                        prefer_character_input: false,
                    },
                    w,
                    cx,
                );
                if name == "shift-;" {
                    ws.commit_text("write", w, cx);
                }
            }
            ensure!(ws.projects.active().editor.buffer().pinned());
            let catalog: Catalog = toml::from_str(
                r#"
[[commands]]
id = "user.write"
name = "Save then pin"
steps = [{ command = "file.save" }, { command = "buffer.pin" }]
"#,
            )?;
            ws.replace_composites(&catalog)?;
            Ok(())
        })??;
        let watch = json!({"kind":"subscribe","id":"written","filter":{"event":"completed","command":"file.save"}});
        ensure!(listen(handle, app, &owner, watch).await?["status"] == "success");
        for hook in ["veto", "allow"] {
            ensure!(
                listen(handle, app, &owner, check(hook, 0, 1000)).await?["status"] == "success"
            );
            for (command, args) in [
                ("vim.macro.play", json!({"register":"a"})),
                ("user.write", json!({})),
            ] {
                run(handle, app, "buffer.unpin", json!({})).await??;
                let text = format!("{hook} {command}");
                let (task, generation) = handle.update(app, |ws, w, cx| -> Result<_> {
                    ws.projects.active_mut().editor.edit(|vim, _| {
                        vim.doc.replace(0..vim.doc.text.len(), &text, true);
                        nanobug::vim::Action::None
                    });
                    ws.sync(w, cx);
                    let generation = ws.projects.active().editor.vim().doc.save_generation();
                    let task =
                        ws.execute_command(command, args, Call::user(Source::Palette), w, cx);
                    ensure!(
                        task.status() == Status::Running,
                        "{command}: {:?}",
                        task.status()
                    );
                    ensure!(!ws.projects.active().editor.buffer().pinned());
                    Ok((task, generation))
                })??;
                let result = task.wait().await;
                let allowed = hook == "allow";
                ensure!(result.is_ok() == allowed, "{command}: {result:?}");
                handle.update(app, |ws, _, _| -> Result<()> {
                    let buffer = ws.projects.active().editor.buffer();
                    ensure!(buffer.pinned() == allowed, "{hook} {command}: pin state");
                    ensure!(buffer.vim.doc.save_generation() == generation + u64::from(allowed));
                    Ok(())
                })??;
                ensure!(fs::read_to_string(&path)? == if allowed { &text } else { "draft" });
                let observed = notices(handle, app, &owner).await?;
                let status = if allowed { "success" } else { "denied" };
                ensure!(
                    observed.as_array().is_some_and(|items| items.len() == 2)
                        && observed[0]["check"] == hook
                        && observed[1]["notice"]["status"] == status,
                    "{command}: {observed}"
                );
            }
            ensure!(
                listen(handle, app, &owner, json!({"kind":"unsubscribe","id":hook})).await?["status"]
                    == "success"
            );
        }
        Ok(())
    })
}
