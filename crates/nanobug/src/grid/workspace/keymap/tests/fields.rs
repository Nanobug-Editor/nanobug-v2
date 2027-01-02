//! Only the active field may handle an editing command or consume a physical shortcut.
use super::*;
use gpui::EntityInputHandler;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_command_coverage_field_commit_checks_origin_and_owner() -> Result<()> {
    use nanobug::commands::{Origin, Status};
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let args = json!({"text":"甲乙"});
            let id = "text.commit_field";
            ensure!(
                ws.execute_command(id, args.clone(), Call::user(Source::Keyboard), w, cx)
                    .status()
                    == Status::Unavailable
            );
            key(ws, "ctrl-shift-p", false, w, cx)?;
            let unprivileged = Call::restricted(Origin::User(Source::Keyboard), ["palette.open"]);
            ensure!(
                ws.execute_command(id, args.clone(), unprivileged, w, cx)
                    .status()
                    == Status::Denied
            );
            ensure!(
                ws.execute_command(id, args.clone(), Call::background(["edit.input"]), w, cx)
                    .status()
                    == Status::Denied
            );
            ensure!(!palette::visible_palette(ws, cx).contains("甲乙"));
            ws.execute_command(id, args, Call::user(Source::Keyboard), w, cx)
                .into_ready()
                .unwrap()?;
            ws.replace_text_in_range(None, "丙", w, cx);
            ensure!(palette::visible_palette(ws, cx).contains("甲乙丙"));
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_filename_text_prefix_survives_a_failed_multikey_control() -> Result<()> {
    use crate::grid::windows::manager::ManagerAction;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"<Leader> b F12", "modal":"explorer_dialog", "text":true,
                     "command":"buffer.pin", "timeout_ms":4000},
                    {"keys":"F8 F9", "modal":"sequence", "command":"sequence.back"}
                ]),
                w,
                cx,
            )?;
            ws.open_manager_menu(None, w, cx);
            ws.activate_manager_action(ManagerAction::NewFile, Call::user(Source::Menu), w, cx);
            ws.replace_text_in_range(None, "file", w, cx);
            for name in ["space", "b", "f8"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(ws.manager_dialog.as_ref().unwrap().value == "file");
            key(ws, "f10", false, w, cx)?;
            let name = &ws.manager_dialog.as_ref().unwrap().value;
            ensure!(name == "file b", "control mismatch left {name:?}");
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_text_prefix_can_back_out_of_a_group_and_complete_the_parent() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"<Leader> b F12", "modal":"palette", "text":true,
                     "command":"palette.close", "timeout_ms":4000},
                    {"keys":"<Leader> Right", "modal":"palette", "text":true,
                     "command":"palette.close", "timeout_ms":4000}
                ]),
                w,
                cx,
            )?;
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "buffer.pin", w, cx);
            for name in ["space", "b"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(ws.palette.is_some() && ws.registered_hint().is_some());
            Ok(())
        })??;
        native_test::wait_for_hint(handle, app).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "backspace", false, w, cx)?;
            key(ws, "right", false, w, cx)?;
            ensure!(
                ws.palette.is_none(),
                "parent binding lost in palette search"
            );
            let editor = &ws.projects.active().editor;
            ensure!(!editor.buffer().pinned() && editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_edits_only_bound_actions_and_replaces_a_whole_grapheme() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "甲👩‍💻乙", w, cx);
            ws.replace_keymap(Keymap::new([]), cx);
            key(ws, "backspace", false, w, cx)?;
            ensure!(
                palette::visible_palette(ws, cx).contains("甲👩‍💻乙"),
                "an empty keymap still edited the command query"
            );
            ws.replace_keymap(Keymap::new(super::super::defaults()), cx);
            ws.execute_command(
                "keymap.edit",
                json!({"scope":"session","bindings":[
                    {"keys":"Shift+Left","modal":"palette","unbind":true},
                    {"keys":"F8","modal":"palette","command":"palette.text",
                     "args":{"action":"left","extend":true}}
                ]}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            for name in ["left", "shift-left", "f8"] {
                key(ws, name, false, w, cx)?;
            }
            ws.replace_text_in_range(None, "新", w, cx);
            ensure!(palette::visible_palette(ws, cx).contains("甲新乙"));
            key(ws, "ctrl-a", false, w, cx)?;
            ws.replace_text_in_range(None, "buffer.pinn", w, cx);
            key(ws, "backspace", false, w, cx)?;
            key(ws, "enter", false, w, cx)?;
            ensure!(ws.projects.active().editor.buffer().pinned());
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

pub(super) fn session_keys(
    ws: &mut Workspace,
    bindings: serde_json::Value,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.execute_command(
        "keymap.edit",
        json!({"scope":"session","bindings":bindings}),
        Call::user(Source::Menu),
        w,
        cx,
    )
    .into_ready()
    .unwrap()?;
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_paste_needs_a_direct_authorized_binding_and_never_repeats() -> Result<()> {
    use nanobug::commands::Origin;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "甲", w, cx);
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("乙".into()));
            ws.replace_keymap(Keymap::new([]), cx);
            key(ws, "ctrl-v", false, w, cx)?;
            ensure!(
                !palette::visible_palette(ws, cx).contains("甲乙"),
                "palette read the clipboard without a binding"
            );
            ws.replace_keymap(Keymap::new(super::super::defaults()), cx);
            session_keys(
                ws,
                json!([
                    {"keys":"Ctrl+v","modal":"palette","unbind":true},
                    {"keys":"F8","modal":"palette","command":"palette.paste"}
                ]),
                w,
                cx,
            )?;
            for call in [
                Call::restricted(Origin::User(Source::Keyboard), ["palette.paste"]),
                Call::restricted(Origin::Macro, ["palette.paste", "clipboard.read"]),
                Call::user(Source::Direct),
            ] {
                ensure!(
                    ws.execute_command("palette.paste", json!({}), call, w, cx)
                        .into_ready()
                        .unwrap()
                        .is_err()
                );
            }
            key(ws, "ctrl-v", false, w, cx)?;
            key(ws, "f8", false, w, cx)?;
            key(ws, "f8", true, w, cx)?;
            ws.replace_text_in_range(None, "末", w, cx);
            ensure!(palette::visible_palette(ws, cx).contains("甲乙末"));
            key(ws, "escape", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_filename_fields_require_a_binding_and_keep_selection_on_filtered_paste() -> Result<()> {
    use crate::grid::windows::manager::ManagerAction;

    run_key_test(async move |handle, app| {
        for (id, modal) in [("files.text", "explorer_dialog"), ("picker.text", "picker")] {
            if modal == "picker" {
                let open = handle.update(app, |ws, w, cx| {
                    ws.execute_command(
                        "picker.open",
                        json!({"path":ws.projects.active().root}),
                        Call::user(Source::Menu),
                        w,
                        cx,
                    )
                })?;
                open.wait().await?;
            }
            handle.update(app, |ws, w, cx| -> Result<()> {
                if modal == "explorer_dialog" {
                    ws.open_manager_menu(None, w, cx);
                    ws.activate_manager_action(ManagerAction::NewFile, Call::user(Source::Menu), w, cx);
                } else {
                    key(ws, "a", false, w, cx)?;
                }
                ensure!(ws.shortcut_modal() == Some(modal) && ws.accepts_text_input(w, cx));
                let value = |ws: &Workspace| {
                    match &ws.manager_dialog {
                        Some(dialog) => dialog.value.clone(),
                        None => ws.file_picker.as_ref().unwrap().state.prompt.as_ref().unwrap().value.clone(),
                    }
                };
                ws.replace_text_in_range(None, "甲👩‍💻乙", w, cx);
                ws.replace_keymap(Keymap::new([]), cx);
                key(ws, "backspace", false, w, cx)?;
                ensure!(value(ws) == "甲👩‍💻乙", "{modal} has a second editing path");
                ws.replace_keymap(Keymap::new(super::super::defaults()), cx);
                session_keys(ws, json!([
                    {"keys":"Shift+Left","modal":modal,"unbind":true},
                    {"keys":"F8","modal":modal,"command":id,"args":{"action":"left","extend":true}}
                ]), w, cx)?;
                for name in ["left", "shift-left", "f8"] {
                    key(ws, name, false, w, cx)?;
                }
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("\r\n".into()));
                key(ws, "ctrl-v", false, w, cx)?;
                ensure!(value(ws) == "甲👩‍💻乙", "empty filtered paste changed {modal}");
                ws.replace_text_in_range(None, "新", w, cx);
                ensure!(value(ws) == "甲新乙", "selection lost in {modal}");
                key(ws, "escape", false, w, cx)?;
                ensure!(!ws.accepts_text_input(w, cx));
                ensure!(!ws.projects.active().root.join("甲新乙").exists());
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_recent_filter_rebinds_edits_without_resetting_the_selection_on_motion() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            let root = ws.projects.active().root.clone();
            let a = root.join("项目甲");
            let b = root.join("项目乙");
            fs::create_dir(&a)?;
            fs::create_dir(&b)?;
            ws.recent_projects.roots = vec![a.clone(), b.clone()];
            let selected = |ws: &Workspace| {
                ws.projects.start().unwrap().picker.as_ref().unwrap().selected_root().map(|p| p.to_owned())
            };
            for name in ["space", "p", "r", "/"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(ws.shortcut_modal() == Some("recent") && ws.accepts_text_input(w, cx));
            ws.replace_text_in_range(None, "项目甲", w, cx);
            ensure!(selected(ws).as_ref() == Some(&a));
            ws.replace_keymap(Keymap::new([]), cx);
            key(ws, "backspace", false, w, cx)?;
            ws.replace_text_in_range(None, "乙", w, cx);
            ensure!(selected(ws).is_none(), "old key changed the recent filter");
            ws.replace_keymap(Keymap::new(super::super::defaults()), cx);
            session_keys(ws, json!([
                {"keys":"Ctrl+a","modal":"recent","unbind":true},
                {"keys":"F8","modal":"recent","command":"project.recent_text","args":{"action":"select_all"}}
            ]), w, cx)?;
            key(ws, "ctrl-a", false, w, cx)?;
            ws.replace_text_in_range(None, "项目", w, cx);
            ensure!(selected(ws).is_none());
            key(ws, "f8", false, w, cx)?;
            ws.replace_text_in_range(None, "项目", w, cx);
            ensure!(selected(ws).as_ref() == Some(&a));
            for name in ["down", "home", "shift-end"] {
                key(ws, name, false, w, cx)?;
                ensure!(selected(ws).as_ref() == Some(&b), "{name} changed which row is selected");
            }
            ws.replace_text_in_range(None, "甲", w, cx);
            ensure!(selected(ws).as_ref() == Some(&a));
            key(ws, "ctrl-u", false, w, cx)?;
            key(ws, "escape", false, w, cx)?;
            key(ws, "j", false, w, cx)?;
            ensure!(selected(ws).as_ref() == Some(&b));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_palette_prefix_flushes_before_selection_preedit_and_reload() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([{
                    "keys":"j j", "modal":"palette", "text":true,
                    "command":"palette.text", "args":{"action":"select_all"}
                }]),
                w,
                cx,
            )?;
            key(ws, "ctrl-shift-p", false, w, cx)?;
            ws.replace_text_in_range(None, "甲", w, cx);
            key(ws, "j", false, w, cx)?;
            ensure!(ws.registered_hint().is_some());
            key(ws, "k", false, w, cx)?;
            ws.replace_text_in_range(None, "k", w, cx);
            ensure!(
                palette::visible_palette(ws, cx).contains("甲jk"),
                "invalid suffix lost the first letter"
            );
            key(ws, "j", false, w, cx)?;
            key(ws, "left", false, w, cx)?;
            ws.replace_text_in_range(None, "乙", w, cx);
            ensure!(
                palette::visible_palette(ws, cx).contains("甲jk乙j"),
                "motion overtook retained text"
            );
            for name in ["j", "j"] {
                key(ws, name, false, w, cx)?;
            }
            ws.replace_text_in_range(None, "丙", w, cx);
            key(ws, "j", false, w, cx)?;
            ws.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx);
            ws.replace_text_in_range(None, "中", w, cx);
            ensure!(
                palette::visible_palette(ws, cx).contains("丙j中"),
                "preedit swallowed a physical prefix"
            );
            key(ws, "j", false, w, cx)?;
            session_keys(ws, json!([]), w, cx)?;
            ws.replace_text_in_range(None, "末", w, cx);
            ensure!(palette::visible_palette(ws, cx).contains("丙j中j末"));
            key(ws, "escape", false, w, cx)?;
            ensure!(ws.registered_hint().is_none());
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_modal_fields_leave_undo_with_the_covered_document() -> Result<()> {
    use crate::grid::windows::manager::ManagerAction;
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "x", false, w, cx)?;
            let doc = &ws.projects.active().editor.vim().doc;
            ensure!(doc.text == "bcd" && doc.can_undo(false));
            let revision = doc.revision;
            for (modal, open, close) in [
                ("palette", "ctrl-shift-p", "escape"),
                ("help", "space shift-/ /", "escape q"),
                ("settings", "f8 tab j enter", "escape escape"),
                ("explorer_dialog", "", "escape"),
            ] {
                session_keys(
                    ws,
                    json!([
                        {"keys":"F7","modal":modal,"command":"edit.undo"},
                        {"keys":"F8","command":"settings.open"}
                    ]),
                    w,
                    cx,
                )?;
                if modal == "explorer_dialog" {
                    ws.open_manager_menu(None, w, cx);
                    ws.activate_manager_action(
                        ManagerAction::NewFile,
                        Call::user(Source::Menu),
                        w,
                        cx,
                    );
                }
                for name in open.split_ascii_whitespace() {
                    key(ws, name, false, w, cx)?;
                }
                ensure!(
                    ws.shortcut_modal() == Some(modal) && ws.accepts_native_text(),
                    "not in {modal}"
                );
                key(ws, "f7", false, w, cx)?;
                ensure!(
                    ws.execute_command("edit.undo", json!({}), Call::user(Source::Menu), w, cx)
                        .into_ready()
                        .unwrap()
                        .is_err(),
                    "direct undo behind {modal}"
                );
                let doc = &ws.projects.active().editor.vim().doc;
                ensure!(
                    doc.text == "bcd" && doc.revision == revision && doc.can_undo(false),
                    "a field key undid a document edit in {modal}"
                );
                for name in close.split_ascii_whitespace() {
                    key(ws, name, false, w, cx)?;
                }
                ensure!(!ws.modal_open(), "{modal} did not close");
            }
            ensure!(ws.projects.active().focus == Focus::Manager);
            for name in ["ctrl-w", "l"] {
                key(ws, name, false, w, cx)?;
            }
            ensure!(ws.projects.active().focus == Focus::Editor);
            key(ws, "u", false, w, cx)?;
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(())
        })?
    })
}
