use super::*;
use gpui::{AppContext, EntityInputHandler};

mod interrupt;
mod pointer;

pub(super) use crate::grid::workspace::native_test::click;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_localizes_the_live_host_catalog_aliases_and_binding_presets() -> Result<()> {
    use nanobug::{commands::Owner, i18n};
    use std::collections::BTreeSet;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut required = BTreeSet::new();
            let mut labels = BTreeSet::new();
            let mut missing = BTreeSet::new();
            let mut inspect = |id: &str, args: &serde_json::Value| -> Result<()> {
                let def = ws.command_registry().definition(id).unwrap();
                if def.owner != Owner::Host || !ws.discoverable(def) {
                    return Ok(());
                }
                let label = def.name_for(id, args);
                let Some(title) = i18n::lookup(label) else {
                    missing.insert((id.to_owned(), label.to_owned()));
                    return Ok(());
                };
                ensure!(!title.trim().is_empty() && ws.command_title_for(id, args) == Some(title));
                labels.insert((id.to_owned(), label.to_owned(), title.to_owned()));
                Ok(())
            };
            for def in ws.command_registry().definitions() {
                for id in std::iter::once(&def.id).chain(def.aliases.iter().map(|a| &a.id)) {
                    ensure!(
                        ws.command_registry().definition(id).is_some(),
                        "orphan alias {id}"
                    );
                    if def.owner == Owner::Host && ws.discoverable(def) {
                        required.insert(id.clone());
                    }
                    inspect(id, &json!({}))?;
                }
            }
            for binding in ws.keymap.resolver.map().bindings() {
                if let Some(id) = &binding.command
                    && ws.command_registry().definition(id).is_some()
                {
                    inspect(id, &binding.args)?;
                }
            }
            for (id, label, title) in &labels {
                println!("command\t{id}\t{label}\t{title}");
            }
            ensure!(
                missing.is_empty(),
                "host command titles without translations: {missing:?}"
            );
            key(ws, "ctrl-shift-p", false, w, cx)?;
            let mut previous = None;
            let mut rows = 0;
            let mut disabled = 0;
            loop {
                let row = ws.palette.as_ref().unwrap().selected().unwrap();
                let key = (row.id.clone(), row.args.clone());
                if previous.as_ref() == Some(&key) {
                    break;
                }
                previous = Some(key);
                ensure!(
                    ws.command_title_for(&row.id, &row.args) == Some(row.title.as_str()),
                    "displayed title changed for {}",
                    row.id
                );
                if let Some(reason) = &row.disabled {
                    disabled += 1;
                    ensure!(
                        !reason.trim().is_empty(),
                        "unexplained disabled row {}",
                        row.id
                    );
                }
                rows += 1;
                required.remove(&row.id);
                ws.palette.as_mut().unwrap().move_by(1);
            }
            println!(
                "{} command titles, {rows} rows, {disabled} disabled",
                labels.len()
            );
            ensure!(
                required.is_empty(),
                "discoverable IDs missing from the palette: {required:?}"
            );
            ensure!(disabled > 0 && rows > disabled);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_pastes_the_same_clipboard_across_multiple_commands() -> Result<()> {
    run_key_test(async move |handle, app| {
        let pending = handle.update(app, |_, _, cx| -> Result<_> {
            ensure!(cx.read_from_clipboard().is_none());
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("buffer.".into()));
            Ok(cx.read_from_clipboard_async())
        })??;
        ensure!(pending.await?.and_then(|item| item.text()).as_deref() == Some("buffer."));
        handle.update(app, |ws, window, cx| -> Result<()> {
            for (suffix, expected) in [("pin", true), ("unpin", false)] {
                key(ws, "ctrl-shift-p", false, window, cx)?;
                key(ws, "ctrl-v", false, window, cx)?;
                ws.replace_text_in_range(None, suffix, window, cx);
                let id = format!("buffer.{suffix}");
                ensure!(visible_palette(ws, cx).contains(&id));
                key(ws, "enter", false, window, cx)?;
                ensure!(ws.projects.active().editor.buffer().pinned() == expected);
            }
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_clears_the_previous_count_without_carrying_it_back_to_the_editor() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            key(ws, "3", false, window, cx)?;
            ensure!(ws.shortcut_context().vim_has_count);
            key(ws, "ctrl-shift-p", false, window, cx)?;
            ensure!(ws.palette_area().is_some());
            key(ws, "escape", false, window, cx)?;
            key(ws, "l", false, window, cx)?;
            ensure!(
                ws.projects.active().editor.vim().doc.cursor == 1,
                "a pending Vim count survived a round trip through the command palette"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_execute_preserves_restricted_and_noninteractive_callers() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "buffer.pin", w, cx);
            let limited = Call::restricted(Origin::User(Source::Keyboard), ["palette.execute"]);
            let job = ws.execute_command("palette.execute", json!({}), limited, w, cx);
            ensure!(
                job.status() == Status::Denied && !ws.projects.active().editor.buffer().pinned(),
                "selection acquired the missing grant: {:?}",
                job.status()
            );
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "edit.replace_selection", w, cx);
            let direct = ws.execute_command(
                "palette.execute",
                json!({}),
                Call::user(Source::Direct),
                w,
                cx,
            );
            ensure!(direct.status() == Status::Failed && ws.command_prompt.is_none());
            ensure!(direct.into_ready().unwrap().unwrap_err().code == "missing_parameter");
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_execute_waits_for_the_selected_command_and_forwards_cancellation() -> Result<()> {
    use nanobug::commands::{Failure, Status};
    run_key_test(async move |handle, app| {
        for cancel in [true, false] {
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                key(ws, "ctrl-shift-p", false, w, cx)?;
                ws.replace_text_in_range(None, "edit.replace_selection", w, cx);
                let job = ws.execute_command(
                    "palette.execute",
                    json!({}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                ensure!(
                    job.status() == Status::Running && ws.command_prompt.is_some(),
                    "completed before argument input: {:?}",
                    job.status()
                );
                ws.replace_text_in_range(None, "X", w, cx);
                if cancel {
                    ensure!(job.cancel());
                }
                key(ws, "enter", false, w, cx)?;
                Ok(job)
            })??;
            let result = job.wait().await;
            if cancel {
                ensure!(result == Err(Failure::cancelled()));
            } else {
                ensure!(result?.is_null());
            }
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(ws.command_prompt.is_none() && ws.palette.is_none());
                ensure!(
                    ws.projects.active().editor.vim().doc.text
                        == if cancel { "abcd" } else { "Xabcd" }
                );
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_execute_refuses_disabled_and_empty_selections_without_closing() -> Result<()> {
    use nanobug::commands::Status;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "ctrl-shift-p", false, w, cx)?;
            for query in ["palette.execute", "no_match_for_this_command"] {
                ws.replace_text_in_range(None, query, w, cx);
                let job = ws.execute_command(
                    "palette.execute",
                    json!({}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                );
                ensure!(
                    job.status() == Status::Unavailable && ws.palette.is_some(),
                    "disabled or absent selection returned {:?}",
                    job.status()
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_runs_unbound_command_without_changing_focus_or_document() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let owner = ws.shortcut_context();
            key(ws, "ctrl-shift-p", false, window, cx)?;
            ensure!(
                ws.accepts_native_text(),
                "palette search did not receive text focus"
            );
            ws.replace_text_in_range(None, "buffer.pin", window, cx);
            key(ws, "enter", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ensure!(ws.shortcut_context() == owner);
            key(ws, "ctrl-shift-p", false, window, cx)?;
            ws.replace_text_in_range(None, "buffer.unpin", window, cx);
            key(ws, "escape", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ensure!(ws.shortcut_context() == owner);
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_finds_current_keys_and_executes_the_matching_preset_by_pointer() -> Result<()> {
    use gpui::{MouseButton, MouseDownEvent};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut bindings = super::super::defaults();
            let mut primary = Binding::new(Layer::User, "F10", "buffer.pin")?;
            primary.primary = true;
            bindings.extend([
                primary,
                Binding::new(Layer::User, "F11", "buffer.pin")?.args(json!({"pinned":false})),
                Binding::new(Layer::User, "F12", "palette.execute")?.modal("palette"),
                Binding::unbind(Layer::User, "Enter")?.modal("palette"),
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "ctrl-shift-p", false, window, cx)?;
            ws.replace_text_in_range(None, "F10", window, cx);
            key(ws, "enter", false, window, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            let area = ws.palette_area().unwrap();
            let chrome = (0..area.h)
                .map(|y| ws.popup_panel.read(cx).row_labels(y).concat())
                .collect::<String>();
            ensure!(
                chrome.contains("F12") && !chrome.contains("Enter"),
                "stale palette button {chrome}"
            );
            key(ws, "f12", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            key(ws, "ctrl-shift-p", false, window, cx)?;
            ws.replace_text_in_range(None, "F11", window, cx);
            ws.mouse_down(
                &MouseDownEvent {
                    position: ws.metrics.at((area.x + 4) as f32, area.y as f32 + 2.5),
                    button: MouseButton::Left,
                    click_count: 2,
                    ..Default::default()
                },
                window,
                cx,
            );
            ensure!(!ws.projects.active().editor.buffer().pinned());
            ensure!(ws.palette_area().is_none());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_keyboard_navigation_keeps_preedit_and_scroll_on_the_popup() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.execute_command(
                "buffer.pin",
                json!({}),
                Call::user(Source::Menu),
                window,
                cx,
            )
            .into_ready()
            .unwrap()?;
            key(ws, "ctrl-shift-p", false, window, cx)?;
            ws.replace_and_mark_text_in_range(None, "输", Some(1..1), window, cx);
            key(ws, "enter", false, window, cx)?;
            ensure!(ws.has_active_composition());
            // Restrict the choices to the two pin presets. The buffer namespace also
            // contains navigation, hiding, unloading and removal commands.
            ws.replace_text_in_range(None, "buffer. pin", window, cx);
            let options = visible_palette(ws, cx);
            ensure!(options.contains("buffer.pin") && options.contains("buffer.unpin"));
            key(ws, "down", false, window, cx)?;
            key(ws, "enter", false, window, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "Down did not select unpin"
            );
            key(ws, "ctrl-shift-p", false, window, cx)?;
            let top = ws.projects.active().editor.buffer().scroll.y().position();
            for _ in 0..10 {
                key(ws, "pagedown", false, window, cx)?;
            }
            let area = ws.palette_area().unwrap();
            let selected = ws.popup_panel.read(cx).row_labels(area.h - 4).concat();
            key(ws, "pageup", false, window, cx)?;
            let earlier = ws.popup_panel.read(cx).row_labels(area.h - 4).concat();
            ensure!(
                earlier != selected,
                "PageUp must reverse navigation at the last row"
            );
            key(ws, "escape", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().scroll.y().position() == top);
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

pub(super) fn visible_palette(ws: &Workspace, cx: &gpui::App) -> String {
    let area = ws.palette_area().expect("visible palette");
    let mut text = (0..area.h)
        .map(|row| ws.popup_panel.read(cx).row_labels(row).concat())
        .collect::<String>();
    for y in 0..ws.palette.as_ref().unwrap().body(area).h {
        text.push_str(&ws.palette_body.read(cx).row_labels(y).concat());
    }
    text
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_file_save_paths_and_write_quit_keep_the_original_target() -> Result<()> {
    fn run(
        ws: &mut Workspace,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<String> {
        key(ws, "ctrl-shift-p", false, window, cx)?;
        ws.replace_text_in_range(None, query, window, cx);
        let labels = visible_palette(ws, cx);
        key(ws, "enter", false, window, cx)?;
        Ok(labels)
    }
    fn ex(ws: &mut Workspace, line: &str, window: &mut Window, cx: &mut Context<Workspace>) {
        ws.activate_input_mappings();
        ws.run_vim(
            |vim, register| vim.execute_ex_line(line, register),
            window,
            cx,
        );
        ws.sync(window, cx);
    }
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let root = ws.projects.active().root.clone();
            let file = root.join("README.md");
            let saved = root.join("saved name.txt");
            key(ws, "x", false, window, cx)?;
            run(ws, "file.save", window, cx)?;
            ensure!(ws.palette_area().is_none() && ws.command_prompt.is_none());
            ensure!(fs::read_to_string(&file)? == "bcd");
            ex(ws, "view", window, cx);
            let view = run(ws, "file.save", window, cx)?;
            ensure!(
                ws.palette_area().is_some(),
                "enabled save for a read-only buffer"
            );
            ensure!(
                view.contains(nanobug::i18n::text("palette.read_only_file")),
                "{view}"
            );
            key(ws, "escape", false, window, cx)?;
            ex(ws, "enew", window, cx);
            let unnamed = run(ws, "file.save", window, cx)?;
            ensure!(ws.palette_area().is_some());
            ensure!(
                unnamed.contains(nanobug::i18n::text("palette.missing_filename")),
                "{unnamed}"
            );
            key(ws, "escape", false, window, cx)?;
            key(ws, "i", false, window, cx)?;
            ws.replace_text_in_range(None, "untitled draft", window, cx);
            key(ws, "escape", false, window, cx)?;
            for accept in [false, true] {
                run(ws, "file.save_as", window, cx)?;
                ensure!(ws.command_prompt.is_some() && ws.palette_area().is_none());
                ws.replace_text_in_range(None, "saved name.txt", window, cx);
                key(
                    ws,
                    if accept { "enter" } else { "escape" },
                    false,
                    window,
                    cx,
                )?;
                ensure!(!ws.modal_open() && saved.exists() == accept);
            }
            ensure!(fs::read_to_string(&saved)? == "untitled draft");
            ensure!(ws.projects.active().editor.vim().doc.path == Some(saved.canonicalize()?));
            ex(ws, "split", window, cx);
            key(ws, "0", false, window, cx)?;
            key(ws, "x", false, window, cx)?;
            run(ws, "file.write_copy", window, cx)?;
            ensure!(ws.command_prompt.is_some() && ws.palette_area().is_none());
            ws.replace_text_in_range(None, "copy.txt", window, cx);
            key(ws, "enter", false, window, cx)?;
            ensure!(fs::read_to_string(root.join("copy.txt"))? == "ntitled draft");
            ensure!(ws.projects.active().editor.vim().doc.modified());
            ensure!(fs::read_to_string(&saved)? == "untitled draft");
            run(ws, "file.save_and_close", window, cx)?;
            ensure!(!ws.modal_open() && ws.projects.active().split_count() == 1);
            ensure!(fs::read_to_string(&saved)? == "ntitled draft");
            ex(ws, "split", window, cx);
            key(ws, "0", false, window, cx)?;
            key(ws, "x", false, window, cx)?;
            ex(ws, "wq", window, cx);
            ensure!(!ws.modal_open() && ws.projects.active().split_count() == 1);
            ensure!(
                fs::read_to_string(&saved)? == "titled draft"
                    && fs::read_to_string(&file)? == "bcd"
            );
            run(ws, "file.save_as", window, cx)?;
            ws.replace_text_in_range(None, "late.txt", window, cx);
            ws.projects.active_mut().editor.edit(|vim, _| {
                vim.doc.replace(0..0, "new ", true);
                nanobug::vim::Action::None
            });
            key(ws, "enter", false, window, cx)?;
            ensure!(!ws.modal_open() && !root.join("late.txt").exists());
            ensure!(ws.projects.active().editor.vim().doc.text == "new titled draft");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_diagnoses_one_group_without_saving_or_deleting() -> Result<()> {
    use nanobug::commands::{Definition, Execution, NoArgs, Risk, TargetKind};
    use std::sync::Arc;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let path = ws.projects.active().editor.vim().doc.path.clone().unwrap();
            let victim = path.with_file_name("sample.tmp");
            fs::write(&victim, "temporary")?;
            let deleted = victim.clone();
            Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, ()>(
                "sample.delete",
                Definition::new("Delete sample", TargetKind::Global).risk(Risk::High),
                |_, _, _| Ok(()),
                move |_, _, _, _| {
                    fs::remove_file(&deleted).unwrap();
                    Execution::success(())
                },
            )?;
            let mut keys = super::super::defaults();
            let mut delete = Binding::new(Layer::User, "Delete", "sample.delete")?;
            delete.origin = Some("keymaps/user.toml#1".into());
            keys.extend([
                delete,
                Binding::new(Layer::User, "Delete", "buffer.unpin")?,
                Binding::new(Layer::Profile, "Delete", "buffer.pin")?,
                Binding::new(Layer::Project, "Delete", "workspace.toggle_fullscreen")?
                    .mode("insert"),
                Binding::new(Layer::User, "F8 F9", "buffer.pin")?,
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            key(ws, "i", false, window, cx)?;
            ws.replace_text_in_range(None, "!", window, cx);
            key(ws, "escape", false, window, cx)?;
            for input in ["ctrl-s", "delete", "f8"] {
                key(ws, "ctrl-shift-p", false, window, cx)?;
                ws.replace_text_in_range(None, "keymap.diagnose", window, cx);
                key(ws, "enter", false, window, cx)?;
                ensure!(
                    !ws.accepts_native_text() && ws.modal_open(),
                    "diagnosis was not armed"
                );
                key(ws, input, false, window, cx)?;
                if input == "f8" {
                    key(ws, "f9", false, window, cx)?;
                }
                let result = visible_palette(ws, cx);
                ensure!(
                    result.contains("editor") && result.contains("normal"),
                    "missing invoking context {result}"
                );
                match input {
                    "ctrl-s" => ensure!(result.to_lowercase().contains("ctrl+s")),
                    "delete" => {
                        ensure!(
                            result.contains("keymaps/user.toml#1")
                                && result.contains("sample.delete")
                        );
                        ensure!(
                            result.contains("buffer.unpin") && result.contains("buffer.pin"),
                            "missing applicable assignments: {result}"
                        );
                    }
                    _ => ensure!(result.contains("F8 F9") && result.contains("buffer.pin")),
                }
                key(ws, "delete", false, window, cx)?;
                ensure!(
                    visible_palette(ws, cx) == result,
                    "a second command replaced the one-shot report"
                );
                ensure!(
                    ws.command_prompt.is_none() && !ws.projects.active().editor.buffer().pinned()
                );
                ensure!(
                    fs::read_to_string(&path)? == "abcd"
                        && fs::read_to_string(&victim)? == "temporary"
                );
                key(ws, "escape", false, window, cx)?;
                ensure!(!ws.modal_open());
            }
            key(ws, "ctrl-s", false, window, cx)?;
            ensure!(fs::read_to_string(path)? == "!abcd");
            key(ws, "delete", false, window, cx)?;
            ensure!(ws.command_prompt.is_some());
            key(ws, "escape", false, window, cx)?;
            ensure!(victim.exists());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_keeps_diagnosis_passive_across_live_keymap_updates() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            let mut bindings = super::super::defaults();
            bindings.push(Binding::new(Layer::User, "F8 F9", "buffer.pin")?);
            ws.replace_keymap(Keymap::new(bindings.clone()), cx);
            key(ws, "ctrl-shift-p", false, window, cx)?;
            key(ws, "ctrl-d", false, window, cx)?;
            key(ws, "f8", false, window, cx)?;
            bindings.push(Binding::new(Layer::User, "F9", "buffer.pin")?);
            ws.replace_keymap(Keymap::new(bindings.clone()), cx);
            key(ws, "f9", false, window, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "a keymap reload allowed an inspected key to run"
            );
            let report = visible_palette(ws, cx);
            ensure!(report.contains("F9") && !report.contains("F8 F9"));
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "f9", false, window, cx)?;
            ensure!(!ws.projects.active().editor.buffer().pinned());
            ensure!(visible_palette(ws, cx) == report);
            key(ws, "escape", false, window, cx)?;
            key(ws, "f9", false, window, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_project_menu_survives_unbinding_and_locates_the_diagnosed_candidate() -> Result<()>
{
    use gpui::{point, px};
    run_key_test(async move |handle, app| {
        let hamburger = handle.update(app, |ws, _, cx| -> Result<_> {
            let mut bindings = super::super::defaults();
            bindings.push(Binding::unbind(Layer::User, "Ctrl+Shift+P")?);
            let mut pin = Binding::new(Layer::User, "F8", "buffer.pin")?;
            pin.origin = Some("keymaps/user.toml#1".into());
            bindings.push(pin);
            ws.replace_keymap(Keymap::new(bindings), cx);
            Ok(point(
                ws.layout.tree.pixels(ws.metrics).left() + px(ws.metrics.cw / 2.),
                px(12.),
            ))
        })??;
        click(handle, app, hamburger)?;
        let entry = handle.update(app, |ws, w, cx| -> Result<_> {
            let body = native_test::check_menu_cursor(ws, cx, 0)?;
            for index in 0..8 {
                let item = ws.vim_menu.as_ref().unwrap().menu.selected().unwrap();
                if item
                    .mnemonic
                    .is_some_and(|ch| ch.eq_ignore_ascii_case(&'p'))
                {
                    ensure!(
                        item.shortcut.is_none(),
                        "unbound keyboard shortcut remained on the menu"
                    );
                    let mut updated = super::super::defaults();
                    updated.extend([
                        Binding::unbind(Layer::User, "Ctrl+Shift+P")?,
                        Binding::new(Layer::User, "F10", "palette.open")?.focus("editor"),
                    ]);
                    let mut pin = Binding::new(Layer::User, "F8", "buffer.pin")?;
                    pin.origin = Some("keymaps/user.toml#1".into());
                    updated.push(pin);
                    ws.replace_keymap(Keymap::new(updated), cx);
                    let row = ws.vim_menu.as_ref().unwrap().menu.selected().unwrap();
                    ensure!(
                        row.shortcut.as_deref() == Some("F10"),
                        "active menu did not update after remapping the palette"
                    );
                    return Ok(point(
                        body.left() + px(8.),
                        body.top() + px((index as f32 + 0.5) * ws.metrics.lh),
                    ));
                }
                key(ws, "down", false, w, cx)?;
            }
            anyhow::bail!("no command palette in the project menu")
        })??;
        click(handle, app, entry)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.accepts_native_text() && ws.palette_area().is_some());
            key(ws, "ctrl-d", false, w, cx)?;
            key(ws, "f8", false, w, cx)?;
            ensure!(visible_palette(ws, cx).contains("keymaps/user.toml#1"));
            key(ws, "enter", false, w, cx)?;
            let visible = visible_palette(ws, cx);
            ensure!(
                visible.contains(nanobug::i18n::text("palette.settings"))
                    && visible.contains("buffer.pin")
            );
            ensure!(!ws.projects.active().editor.buffer().pinned());
            key(ws, "escape", false, w, cx)?;
            Ok(())
        })?
    })
}

pub(super) async fn capture(
    handle: gpui::WindowHandle<Workspace>,
    app: &mut gpui::AsyncApp,
    name: &str,
) -> Result<()> {
    let Some(dir) = std::env::var_os("NANOBUG_PALETTE_SCREENSHOTS") else {
        return Ok(());
    };
    app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    app.background_executor()
        .timer(std::time::Duration::from_millis(215))
        .await;
    let image = app.update_window(handle.into(), |_, w, cx| {
        w.draw(cx).clear(cx);
        w.render_to_image()
    })??;
    let locale = match nanobug::i18n::locale() {
        nanobug::i18n::Locale::English => "en",
        nanobug::i18n::Locale::SimplifiedChinese => "zh",
    };
    image.save(std::path::PathBuf::from(dir).join(format!("{name}-{locale}.png")))?;
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_expands_primary_aliases_and_shows_diagnostic_reasons() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = super::super::defaults();
            let mut primary = Binding::new(Layer::User, "F8", "buffer.pin")?;
            primary.primary = true;
            primary.origin = Some("keymaps/user.toml#1".into());
            bindings.extend([
                primary,
                Binding::new(Layer::User, "Ctrl+Shift+F12", "buffer.pin")?,
                Binding::new(Layer::User, "F8", "buffer.unpin")?,
                Binding::new(Layer::Profile, "F8", "workspace.toggle_fullscreen")?,
                Binding::new(Layer::User, "F8", "edit.undo")?.focus("explorer"),
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "ctrl-shift-p", false, w, cx)
        })??;
        capture(handle, app, "palette").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ws.replace_text_in_range(None, "buffer.pin", w, cx);
            let text = visible_palette(ws, cx);
            ensure!(
                text.contains("F8") && !text.contains("Ctrl+Shift+F12"),
                "primary key not used"
            );
            key(ws, "tab", false, w, cx)?;
            ensure!(
                visible_palette(ws, cx).contains("Ctrl+Shift+F12"),
                "secondary binding missing"
            );
            Ok(())
        })??;
        capture(handle, app, "expanded").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "tab", false, w, cx)?;
            ensure!(!visible_palette(ws, cx).contains("Ctrl+Shift+F12"));
            key(ws, "ctrl-d", false, w, cx)?;
            key(ws, "f8", false, w, cx)?;
            let result = visible_palette(ws, cx);
            for label in [
                "diagnosis.selected",
                "diagnosis.conflict",
                "diagnosis.lower",
                "diagnosis.focus",
            ] {
                ensure!(
                    result.contains(nanobug::i18n::text(label)),
                    "missing {label} in {result}"
                );
            }
            Ok(())
        })??;
        capture(handle, app, "diagnosis").await?;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_expanded_keys_follow_live_updates_without_losing_search_or_focus() -> Result<()> {
    use nanobug::i18n;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "buffer.pin", w, cx);
            key(ws, "tab", false, w, cx)?;
            for alternate in [Some("F9"), Some("F10"), None, Some("F9")] {
                let mut entries = super::super::defaults();
                if let Some(other) = alternate {
                    entries.push(Binding::new(Layer::User, "F8", "buffer.pin")?);
                    entries.push(Binding::new(Layer::User, other, "buffer.pin")?);
                }
                ws.replace_keymap(Keymap::new(entries), cx);
                let text = visible_palette(ws, cx);
                ensure!(
                    !ws.accepts_native_text(),
                    "the details view lost focus on reload"
                );
                ensure!(text.contains("F9") == (alternate == Some("F9")));
                ensure!(text.contains("F10") == (alternate == Some("F10")));
                ensure!(text.contains(i18n::text("palette.unbound")) == alternate.is_none());
            }
            key(ws, "tab", false, w, cx)?;
            ensure!(
                ws.accepts_native_text()
                    && ws.popup_panel.read(cx).row_labels(1).concat() == "buffer.pin"
            );
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_disambiguates_presets_and_blocks_controls_when_closed() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for query in [
                "palette.move",
                "workspace.toggle_fullscreen",
                "buffer.",
                "palette.open",
            ] {
                key(ws, "ctrl-shift-p", false, w, cx)?;
                ws.replace_text_in_range(None, query, w, cx);
                if query == "palette.move" {
                    key(ws, "enter", false, w, cx)?;
                    ensure!(
                        ws.command_prompt.is_none()
                            && ws.accepts_native_text()
                            && ws.palette_area().is_some(),
                        "move opened an argument prompt after closing its own palette"
                    );
                    ensure!(
                        visible_palette(ws, cx)
                            .contains(nanobug::i18n::text("palette.wrong_window"))
                    );
                } else if query == "palette.open" {
                    ensure!(visible_palette(ws, cx).contains("Ctrl+Shift+P"));
                } else {
                    let first = ws.palette_body.read(cx).row_labels(0);
                    let next = ws.palette_body.read(cx).row_labels(1);
                    ensure!(
                        first.first() != next.first() && first.len() >= 3 && next.len() >= 3,
                        "presets need distinct titles and separate identifiers {first:?} {next:?}"
                    );
                }
                key(ws, "escape", false, w, cx)?;
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_protects_sensitive_arguments_and_hides_internal_and_disabled_vim() -> Result<()> {
    use nanobug::commands::{
        Definition, Execution, Origin, Parameter, Risk, TargetKind, Type, Visibility,
    };
    use serde_json::Value;
    use std::sync::Arc;
    const MARKER: &str = "opaque sample";
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let registry = Arc::make_mut(&mut ws.command_registry);
            registry.register_named::<Value, ()>(
                "example.unlock",
                Definition::new("Unlock the sample", TargetKind::Document)
                    .parameter(Parameter::new("password", Type::String).sensitive("account.read"))
                    .risk(Risk::Low),
                |_, _, _| Ok(()),
                |ws, _, invocation, args| {
                    let guarded = invocation
                        .guarded_inputs()
                        .unwrap()
                        .expose(&invocation.call, ws)
                        .unwrap();
                    assert!(args["password"].is_null() && guarded["password"] == MARKER);
                    assert_eq!(invocation.call.origin(), &Origin::User(Source::Palette));
                    ws.projects
                        .active_mut()
                        .editor
                        .set_tab_pinned(invocation.target.buffer.unwrap(), true);
                    Execution::success(())
                },
            )?;
            registry.register_named::<Value, ()>(
                "example.internal",
                Definition::new("Internal sample", TargetKind::Global)
                    .visibility(Visibility::Internal)
                    .risk(Risk::Low),
                |_, _, _| Ok(()),
                |_, _, _, _| Execution::success(()),
            )?;
            let owner = ws.shortcut_context();
            for accept in [false, true] {
                key(ws, "ctrl-shift-p", false, w, cx)?;
                ws.replace_text_in_range(None, "example.", w, cx);
                let labels = visible_palette(ws, cx);
                ensure!(labels.contains("example.unlock") && !labels.contains("example.internal"));
                key(ws, "enter", false, w, cx)?;
                ensure!(ws.command_prompt.is_some() && ws.palette_area().is_none());
                let labels = |ws: &Workspace, cx: &Context<Workspace>| {
                    (0..ws.command_prompt_area().unwrap().h)
                        .flat_map(|y| ws.popup_panel.read(cx).row_labels(y))
                        .collect::<String>()
                };
                ws.replace_and_mark_text_in_range(None, "样本", Some(2..2), w, cx);
                ensure!(!labels(ws, cx).contains("样本"));
                ws.replace_text_in_range(None, MARKER, w, cx);
                ensure!(!labels(ws, cx).contains(MARKER) && labels(ws, cx).contains("••"));
                key(ws, "ctrl-shift-p", false, w, cx)?;
                key(ws, "ctrl-d", false, w, cx)?;
                ensure!(
                    ws.execute_command(
                        "keymap.diagnose",
                        json!({}),
                        Call::user(Source::Menu),
                        w,
                        cx
                    )
                    .into_ready()
                    .unwrap()
                    .is_err()
                );
                ensure!(ws.palette_area().is_none() && ws.command_prompt.is_some());
                key(ws, if accept { "enter" } else { "escape" }, false, w, cx)?;
                ensure!(
                    ws.projects.active().editor.buffer().pinned() == accept
                        && !ws.modal_open()
                        && ws.shortcut_context() == owner
                );
            }
            ws.execute_command(
                "keymap.set_vim",
                json!({"enabled":false}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "vim.literal_input", w, cx);
            ensure!(visible_palette(ws, cx).contains(nanobug::i18n::text("help.no_matches")));
            key(ws, "escape", false, w, cx)?;
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_tab_menu_uses_the_current_pin_and_unpin_keys() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            for (remap, pin, expected) in [
                (true, true, "F8"),
                (true, false, "Ctrl+Shift+K"),
                (false, true, ""),
            ] {
                let mut bindings = super::super::defaults();
                if remap {
                    bindings.extend([
                        Binding::new(Layer::User, "F8", "buffer.pin")?,
                        Binding::new(Layer::User, "Ctrl+Shift+K", "buffer.unpin")?,
                    ]);
                }
                ws.replace_keymap(Keymap::new(bindings), cx);
                ensure!(ws.open_active_tab_menu(w, cx));
                let item = if pin {
                    "tab_menu.pin"
                } else {
                    "tab_menu.unpin"
                };
                for _ in 0..24 {
                    if let Some(row) = ws
                        .vim_menu
                        .as_ref()
                        .and_then(|menu| menu.menu.selected())
                        .filter(|row| row.id == item)
                    {
                        ensure!(
                            row.shortcut.as_deref().unwrap_or_default() == expected,
                            "incorrect shortcut for {item}, expected {expected}"
                        );
                        key(ws, "enter", false, w, cx)?;
                        break;
                    }
                    key(ws, "down", false, w, cx)?;
                }
                ensure!(
                    ws.vim_menu.is_none() && ws.projects.active().editor.buffer().pinned() == pin
                );
            }
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_help_projects_the_opening_context_and_follows_live_changes() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let base = super::super::defaults();
            let mut custom = base.clone();
            custom.extend([
                Binding::unbind(Layer::User, "Alt+F")?,
                Binding::new(Layer::User, "F8", "workspace.toggle_fullscreen")?
                    .focus("editor")
                    .mode("normal"),
                Binding::new(Layer::User, "F9", "workspace.toggle_fullscreen")?.focus("explorer"),
            ]);
            ws.replace_keymap(Keymap::new(custom), cx);
            ws.open_shortcut_help(Focus::Editor, w, cx);
            key(ws, "ctrl-right", false, w, cx)?;
            key(ws, "ctrl-right", false, w, cx)?;
            key(ws, "/", false, w, cx)?;
            ws.replace_text_in_range(None, nanobug::i18n::text("commands.maximize"), w, cx);
            let body = |ws: &Workspace, cx: &Context<Workspace>| {
                (0..ws.help.body(ws.help_layout()).h)
                    .flat_map(|y| ws.help.body.read(cx).row_labels(y))
                    .collect::<String>()
            };
            let labels = body(ws, cx);
            ensure!(
                labels.contains("F8") && !labels.contains("F9") && !labels.contains("Alt+F"),
                "wrong scope or stale key {labels}"
            );
            let mut masked = base.clone();
            masked.push(Binding::unbind(Layer::User, "Alt+F")?);
            ws.replace_keymap(Keymap::new(masked), cx);
            let labels = body(ws, cx);
            ensure!(
                labels.contains(nanobug::i18n::text("palette.unbound"))
                    && !labels.contains("Alt+F")
                    && !labels.contains("F8")
            );
            ws.replace_keymap(Keymap::new(base), cx);
            let labels = body(ws, cx);
            ensure!(
                labels.contains("Alt+F") && !labels.contains("F8"),
                "failed to restore key in open help {labels}"
            );
            key(ws, "escape", false, w, cx)?;
            key(ws, "q", false, w, cx)?;
            ensure!(!ws.help.is_open());
            Ok(())
        })?
    })
}

mod vim;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_leader_filters_masked_rows_and_clicks_the_current_preset() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = super::super::defaults();
            bindings.extend([
                Binding::new(Layer::User, "<Leader> F8", "buffer.pin")?,
                Binding::unbind(Layer::User, "<Leader> e")?,
                Binding::new(Layer::User, "F7 Ctrl+Shift+K", "buffer.pin")?,
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            key(ws, "space", false, w, cx)?;
            let hint = ws.registered_hint().unwrap();
            ensure!(
                !hint.rows.iter().any(|row| row.label == "e"),
                "masked Leader e remained"
            );
            key(ws, "escape", false, w, cx)?;
            key(ws, "f7", false, w, cx)?;
            Ok(())
        })??;
        app.background_executor()
            .timer(std::time::Duration::from_millis(220))
            .await;
        let position = handle.update(app, |ws, _, cx| -> Result<_> {
            let area = ws.sequence_hint_area().unwrap();
            let labels = ws.popup_panel.read(cx).row_labels(1).concat();
            ensure!(
                labels.contains("Ctrl+Shift+K")
                    && labels.contains(nanobug::i18n::text("commands.pin_tab")),
                "stale or mislabeled binding {labels}"
            );
            Ok(ws.metrics.at(area.x as f32 + 3.5, area.y as f32 + 1.5))
        })??;
        click(handle, app, position)?;
        handle.update(app, |ws, _, _| -> Result<()> {
            ensure!(
                ws.projects.active().editor.buffer().pinned() && ws.sequence_hint_area().is_none(),
                "click did not invoke the shown command"
            );
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_revalidates_replaced_dynamic_commands_before_execution() -> Result<()> {
    use nanobug::commands::{Definition, Execution, NoArgs, Risk, TargetKind};
    use std::sync::Arc;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let register = |ws: &mut Workspace, title: &'static str, pinned: bool| {
                Arc::make_mut(&mut ws.command_registry).register_named::<NoArgs, ()>(
                    "example.dynamic",
                    Definition::new(title, TargetKind::Document).risk(Risk::Low),
                    |_, _, _| Ok(()),
                    move |ws, _, invocation, _| {
                        ws.projects
                            .active_mut()
                            .editor
                            .set_tab_pinned(invocation.target.buffer.unwrap(), pinned);
                        Execution::success(())
                    },
                )
            };
            register(ws, "Original action", false)?;
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "example.dynamic", w, cx);
            ensure!(visible_palette(ws, cx).contains("Original action"));
            Arc::make_mut(&mut ws.command_registry).unregister("example.dynamic");
            register(ws, "Replacement action", true)?;
            key(ws, "enter", false, w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned(),
                "stale selection ran a replacement command"
            );
            ensure!(visible_palette(ws, cx).contains("Replacement action"));
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_narrow_window_preserves_long_keys_and_eligible_pages() -> Result<()> {
    use gpui::{px, size};
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        app.update_window(handle.into(), |_, w, _| w.resize(size(px(570.), px(365.))))?;
        app.background_executor()
            .timer(Duration::from_millis(110))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = super::super::defaults();
            let mut primary = Binding::new(Layer::User, "Ctrl+Shift+K Ctrl+Alt+F12", "buffer.pin")?;
            primary.primary = true;
            bindings.push(primary);
            for n in 0..36 {
                let mut candidate = Binding::new(
                    Layer::User,
                    &format!("F7 {} {}", n / 10, n % 10),
                    "buffer.pin",
                )?;
                candidate.timeout = Some(Duration::from_secs(5));
                bindings.push(candidate);
            }
            ws.replace_keymap(Keymap::new(bindings), cx);
            ws.sync(w, cx);
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "buffer.pin", w, cx);
            key(ws, "tab", false, w, cx)?;
            let text = visible_palette(ws, cx);
            ensure!(
                text.contains("Ctrl+Shift+K Ctrl+Alt+F12"),
                "long primary sequence not accessible in a narrow window {text}"
            );
            Ok(())
        })??;
        capture(handle, app, "narrow").await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "escape", false, w, cx)?;
            key(ws, "escape", false, w, cx)?;
            key(ws, "f7", false, w, cx)
        })??;
        app.background_executor()
            .timer(Duration::from_millis(220))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let text = |ws: &Workspace, cx: &Context<Workspace>| {
                let area = ws.sequence_hint_area().expect("leader");
                (0..area.h)
                    .map(|row| ws.popup_panel.read(cx).row_labels(row).concat())
                    .collect::<String>()
            };
            let first = text(ws, cx);
            let area = ws.sequence_hint_area().unwrap();
            let retained = ws.popup_panel.read(cx);
            let context = nanobug::shortcuts::bindings::Context {
                modal: Some("sequence"),
                focus: "sequence",
                mode: "browse",
                text: false,
                ..ws.shortcut_context()
            };
            let assigned = |id| ws.command_hints_for(&context).primary(id).unwrap();
            let previous = assigned("sequence.page_up");
            let next = assigned("sequence.page_down");
            ensure!(
                previous == "PageUp"
                    && next == "PageDown"
                    && assigned("sequence.cancel") == "Escape"
            );
            let page = retained.row_labels(area.h - 3).concat();
            ensure!(
                page.contains(&format!("{previous}/{next} 1/")),
                "missing page keys {page}"
            );
            ensure!(
                retained
                    .row_labels(area.h - 2)
                    .concat()
                    .contains(nanobug::i18n::text("vim_hint.cancel")),
                "cancel caption not visible on the row below the page keys"
            );
            ensure!(
                first.contains("5000")
                    && ws.keymap.resolver.delay() == Some(Duration::from_secs(5)),
                "the visible prefix and its actual deadline must use the assigned timeout {first}"
            );
            key(ws, "pagedown", false, w, cx)?;
            let later = text(ws, cx);
            ensure!(later != first && later.contains("2/"));
            key(ws, "pageup", false, w, cx)?;
            ensure!(text(ws, cx) == first && !ws.projects.active().editor.buffer().pinned());
            Ok(())
        })??;
        capture(handle, app, "leader-pages").await?;
        let cancel = handle.update(app, |ws, _, _| {
            let area = ws.sequence_hint_area().unwrap();
            ws.metrics.at(
                (area.x + area.w / 2) as f32 + 0.5,
                (area.y + area.h - 2) as f32 + 0.5,
            )
        })?;
        click(handle, app, cancel)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                ws.sequence_hint_area().is_none() && ws.keymap.resolver.prefix().is_none(),
                "the displayed cancel control must be clickable"
            );
            let mut keys = ws
                .keymap
                .resolver
                .map()
                .bindings()
                .cloned()
                .collect::<Vec<_>>();
            for (old, new, id) in [
                ("PageUp", "F9", "sequence.page_up"),
                ("PageDown", "F10", "sequence.page_down"),
                ("Escape", "F11 F11", "sequence.cancel"),
            ] {
                keys.push(Binding::unbind(Layer::User, old)?.modal("sequence"));
                keys.push(Binding::new(Layer::User, new, id)?.modal("sequence"));
            }
            ws.replace_keymap(Keymap::new(keys), cx);
            key(ws, "f7", false, w, cx)
        })??;
        app.background_executor()
            .timer(Duration::from_millis(220))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let area = ws.sequence_hint_area().unwrap();
            let pages = |ws: &Workspace, cx: &Context<Workspace>| {
                ws.popup_panel.read(cx).row_labels(area.h - 3).concat()
            };
            ensure!(
                pages(ws, cx).contains("F9/F10 1/"),
                "rebound paging keys missing"
            );
            ensure!(
                ws.popup_panel
                    .read(cx)
                    .row_labels(area.h - 2)
                    .concat()
                    .contains("F11 F11"),
                "cancel chord clipped"
            );
            for k in ["pagedown", "pageup", "escape"] {
                key(ws, k, false, w, cx)?;
            }
            ensure!(pages(ws, cx).contains("1/"));
            key(ws, "f10", false, w, cx)?;
            ensure!(pages(ws, cx).contains("2/"));
            key(ws, "f9", false, w, cx)?;
            ensure!(pages(ws, cx).contains("1/"));
            key(ws, "f11", false, w, cx)?;
            ensure!(ws.sequence_hint_area().is_some());
            key(ws, "f11", false, w, cx)?;
            ensure!(ws.sequence_hint_area().is_none() && ws.keymap.resolver.prefix().is_none());
            ensure!(!ws.projects.active().editor.buffer().pinned());
            Ok(())
        })??;
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_shows_unbound_footer_and_explains_masked_keys_without_dispatching() -> Result<()>
{
    use nanobug::i18n;
    use std::time::Duration;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut keys = super::super::defaults();
            let mut timeout = Binding::new(Layer::User, "F7", "buffer.pin")?;
            timeout.timeout = Some(Duration::from_millis(230));
            keys.extend([
                timeout,
                Binding::new(Layer::User, "F7 F9", "buffer.unpin")?,
                Binding::unbind(Layer::User, "Down")?.modal("palette"),
                Binding::unbind(Layer::User, "Enter")?.modal("palette"),
                Binding::unbind(Layer::User, "Alt+F")?,
                Binding::new(Layer::User, "F6", "buffer.pin")?.modal("key_inspector"),
            ]);
            ws.replace_keymap(Keymap::new(keys), cx);
            key(ws, "ctrl-shift-p", false, w, cx)?;
            let area = ws.palette_area().unwrap();
            let footer = ws.popup_panel.read(cx).row_labels(area.h - 2).concat();
            ensure!(
                footer.contains(&format!("Up/{}", i18n::text("palette.unbound")))
                    && !footer.contains("Enter")
                    && !footer.contains("Down"),
                "incorrect unbound controls {footer}"
            );
            key(ws, "ctrl-d", false, w, cx)?;
            key(ws, "alt-f", false, w, cx)?;
            let labels = visible_palette(ws, cx);
            ensure!(
                labels.contains(i18n::text("diagnosis.unbound"))
                    && labels.contains("workspace.toggle_fullscreen")
            );
            key(ws, "ctrl-d", false, w, cx)?;
            key(ws, "f7", false, w, cx)?;
            Ok(())
        })??;
        app.background_executor()
            .timer(Duration::from_millis(360))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let report = visible_palette(ws, cx);
            ensure!(
                report.contains(i18n::text("palette.report"))
                    && report.contains("buffer.pin")
                    && report.contains("F7 F9")
            );
            ensure!(!ws.projects.active().editor.buffer().pinned());
            key(ws, "f6", false, w, cx)?;
            ensure!(
                !ws.projects.active().editor.buffer().pinned() && report == visible_palette(ws, cx),
                "the passive diagnosis report ran a non-inspector binding"
            );
            key(ws, "escape", false, w, cx)?;
            ensure!(!ws.modal_open());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_cancels_preedit_in_both_directions_and_restores_text_focus() -> Result<()> {
    use gpui::{MouseButton, MouseDownEvent};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "i", false, w, cx)?;
            ws.replace_and_mark_text_in_range(None, "未提交", Some(3..3), w, cx);
            ensure!(ws.has_active_composition());
            ws.execute_command("palette.open", json!({}), Call::user(Source::Menu), w, cx)
                .into_ready()
                .unwrap()?;
            ensure!(
                ws.accepts_native_text()
                    && !ws.has_active_composition()
                    && !visible_palette(ws, cx).contains("未提交")
            );
            ws.replace_and_mark_text_in_range(None, "查找", Some(2..2), w, cx);
            ensure!(ws.has_active_composition());
            let area = ws.palette_area().unwrap();
            ws.mouse_down(
                &MouseDownEvent {
                    position: ws.metrics.at(area.x as f32 - 0.5, area.y as f32 + 2.),
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                },
                w,
                cx,
            );
            ensure!(
                ws.palette_area().is_none()
                    && !ws.has_active_composition()
                    && ws.accepts_native_text()
            );
            ws.replace_text_in_range(None, "提交", w, cx);
            key(ws, "escape", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "提交abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_exact_keys_keep_vim_case_and_win_over_title_fragments() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let mut bindings = super::super::defaults();
            bindings.extend([
                Binding::new(Layer::User, "X", "buffer.pin")?,
                Binding::new(Layer::User, "x", "buffer.unpin")?,
            ]);
            ws.replace_keymap(Keymap::new(bindings), cx);
            for (query, pinned) in [("X", true), ("x", false)] {
                key(ws, "ctrl-shift-p", false, w, cx)?;
                ws.replace_text_in_range(None, query, w, cx);
                key(ws, "enter", false, w, cx)?;
                ensure!(
                    ws.projects.active().editor.buffer().pinned() == pinned,
                    "exact shortcut {query} lost its case"
                );
            }
            Ok(())
        })?
    })
}
