//! In-flight shortcuts belong to the page where the user started them.
use super::super::{fields::session_keys, palette::visible_palette};
use super::*;
use crate::ui::components::grid_shortcut::GridShortcut;
use gpui::{Pixels, Point};
use nanobug::i18n::text;
use std::time::{Duration, Instant};

fn footer(ws: &Workspace, preceding: &[&'static str]) -> Point<Pixels> {
    let area = ws.palette_area().unwrap();
    let offset = preceding
        .iter()
        .map(|label| GridShortcut::localized_button(text(label)).columns(&ws.spacing) + 1)
        .sum::<usize>();
    ws.metrics.at(
        (area.x + offset + 3) as f32 + 0.5,
        (area.y + area.h - 3) as f32 + 0.5,
    )
}

const COMMANDS: &str = r#"
[[commands]]
id='user.first'
name='First'
steps=[{command='buffer.pin'}]
[[commands]]
id='user.second'
name='Second'
steps=[{command='buffer.unpin'}]
"#;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_interrupt_prefix_cannot_confirm_a_new_review() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/commands/user.toml");
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, COMMANDS)?;
    run_config_test(temp.path(), async move |handle, app| {
        let (job, delete, deadline) = handle.update(app, |ws, w, cx| -> Result<_> {
            let job = background_job(ws);
            session_keys(
                ws,
                json!([
                    {"keys":"F8","modal":"keymap","command":"keymap.control","args":{"action":"confirm"},"timeout_ms":600},
                    {"keys":"F8 F9","modal":"keymap","command":"execution.cancel"},
                    {"keys":"F7","modal":"keymap","command":"keymap.control","args":{"action":"delete"},"timeout_ms":30},
                    {"keys":"F7 F9","modal":"keymap","command":"execution.cancel"}
                ]),
                w,
                cx,
            )?;
            open(ws, json!({}), w, cx)?;
            input(ws, "tab c f8", w, cx)?;
            let delete = footer(ws, &["palette.back", "key_center.edit", "key_center.more"]);
            Ok((job, delete, Instant::now() + Duration::from_millis(600)))
        })??;
        native_test::click(handle, app, delete)?;
        let review = handle.update(app, |ws, _, cx| visible_palette(ws, cx))?;
        ensure!(review.contains(text("composites.removal")) && review.contains("user.first"));
        ensure!(Instant::now() < deadline && fs::read_to_string(&path)? == COMMANDS);
        app.background_executor()
            .timer(deadline.saturating_duration_since(Instant::now()) + Duration::from_millis(50))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                fs::read_to_string(&path)? == COMMANDS,
                "the list shortcut confirmed deletion"
            );
            ensure!(visible_palette(ws, cx) == review && ws.sequence_hint_area().is_none());
            // Back to the list. Make the next Y arrive after Delete's deadline,
            // while the UI thread is still busy and has not shown the review.
            input(ws, "escape f7", w, cx)?;
            std::thread::sleep(Duration::from_millis(40));
            input(ws, "y", w, cx)?;
            ensure!(fs::read_to_string(&path)? == COMMANDS && visible_palette(ws, cx) == review);
            input(ws, "y", w, cx)?;
            let disk = fs::read_to_string(&path)?;
            ensure!(!disk.contains("user.first") && disk.contains("user.second"));
            ensure!(!job.is_cancelled());
            input(ws, "f8 f9", w, cx)?;
            ensure!(job.is_cancelled() && fs::read_to_string(&path)? == disk);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_interrupt_prefix_follows_menu_and_wheel_selection() -> Result<()> {
    run_key_test(async move |handle, app| {
        let (job, initial) = handle.update(app, |ws, w, cx| -> Result<_> {
            let job = background_job(ws);
            session_keys(
                ws,
                json!([{"keys":"F8 F9","modal":"keymap","command":"execution.cancel"}]),
                w,
                cx,
            )?;
            open(ws, json!({}), w, cx)?;
            input(ws, "tab home f8", w, cx)?;
            Ok((job, ws.palette.as_ref().unwrap().navigation_target()))
        })??;
        super::navigation::wheel(handle, app, -8.).await?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(ws.palette.as_ref().unwrap().navigation_target() != initial);
            input(ws, "f9 f8", w, cx)?;
            ensure!(!job.is_cancelled());
            for rows in [1, -1] {
                ws.execute_command(
                    "palette.move",
                    json!({"rows":rows}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
            }
            input(ws, "f9", w, cx)?;
            ensure!(!job.is_cancelled(), "an old prefix survived a round trip");
            input(ws, "f8 f9", w, cx)?;
            ensure!(job.is_cancelled());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_prefix_cannot_confirm_a_new_removal_review() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/commands/user.toml");
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, COMMANDS)?;
    run_config_test(temp.path(), async move |handle, app| {
        let (delete, deadline) = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(
                ws,
                json!([
                    {"keys":"F8","modal":"keymap","command":"keymap.control","args":{"action":"confirm"}},
                    {"keys":"F8 F9","modal":"keymap","command":"palette.move","args":{"rows":1}}
                ]),
                w,
                cx,
            )?;
            open(ws, json!({}), w, cx)?;
            input(ws, "tab c f8", w, cx)?;
            ensure!(!ws.accepts_native_text() && ws.palette_area().unwrap().w >= 72);
            Ok((
                footer(ws, &["palette.back", "key_center.edit", "key_center.more"]),
                ws.keymap.resolver.deadline().unwrap(),
            ))
        })??;
        native_test::click(handle, app, delete)?;
        let review = handle.update(app, |ws, _, cx| visible_palette(ws, cx))?;
        ensure!(
            review.contains(text("composites.removal")) && review.contains("user.first"),
            "expected to review the first command: {review}"
        );
        ensure!(Instant::now() < deadline && fs::read_to_string(&path)? == COMMANDS);
        app.background_executor()
            .timer(deadline.saturating_duration_since(Instant::now()) + Duration::from_millis(50))
            .await;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let disk = fs::read_to_string(&path)?;
            ensure!(
                disk == COMMANDS,
                "F8 on the list deleted an unconfirmed command: {disk}"
            );
            ensure!(visible_palette(ws, cx) == review && ws.sequence_hint_area().is_none());
            input(ws, "y", w, cx)?;
            let disk = fs::read_to_string(&path)?;
            ensure!(!disk.contains("user.first") && disk.contains("user.second"));
            ensure!(!w.is_window_active());
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_deadline_cannot_forward_a_late_key_to_a_new_review() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/commands/user.toml");
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, COMMANDS)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"F8","modal":"keymap","command":"keymap.control","args":{"action":"delete"},"timeout_ms":20},
                    {"keys":"F8 F9","modal":"keymap","command":"palette.move","args":{"rows":1}}
                ]),
                w,
                cx,
            )?;
            open(ws, json!({}), w, cx)?;
            input(ws, "tab c f8", w, cx)?;
            let deadline = ws.keymap.resolver.deadline().unwrap();
            // Keep the UI thread busy until the next input must handle the overdue F8.
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            input(ws, "y", w, cx)?;
            ensure!(fs::read_to_string(&path)? == COMMANDS, "a late Y silently confirmed the deletion");
            ensure!(visible_palette(ws, cx).contains(text("composites.removal")));
            input(ws, "y", w, cx)?;
            ensure!(!fs::read_to_string(&path)?.contains("user.first"));
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_deadline_keeps_typing_when_search_reorders_results() -> Result<()> {
    run_key_test(async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([{
                    "keys":"j j","modal":"keymap","text":true,
                    "command":"palette.close","timeout_ms":20
                }]),
                w,
                cx,
            )?;
            open(ws, json!({}), w, cx)?;
            input(ws, "down j", w, cx)?;
            ensure!(ws.palette.as_ref().unwrap().navigation_target() == (1, true));
            let deadline = ws.keymap.resolver.deadline().unwrap();
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            input(ws, "j", w, cx)?;
            ws.replace_text_in_range(None, "x", w, cx);
            let query = ws.popup_panel.read(cx).row_labels(2).concat();
            ensure!(query == "jjx", "lost input while filtering: {query}");
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_prefix_cannot_remove_the_next_step_at_the_same_position() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/commands/user.toml");
    fs::create_dir_all(path.parent().unwrap())?;
    let original = "[[commands]]\nid='user.steps'\nname='Two steps'\nsteps=[{command='buffer.pin'},{command='buffer.unpin'}]\n";
    fs::write(&path, original)?;
    run_config_test(temp.path(), async move |handle, app| {
        let delete = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(
                ws,
                json!([
                    {"keys":"F8","modal":"keymap","command":"keymap.control","args":{"action":"delete"}},
                    {"keys":"F8 F9","modal":"keymap","command":"palette.move","args":{"rows":1}}
                ]),
                w,
                cx,
            )?;
            open(ws, json!({}), w, cx)?;
            input(ws, "tab c enter down down down f8", w, cx)?;
            ensure!(ws.registered_hint().is_some());
            Ok(footer(ws, &["key_center.save", "palette.back", "composites.up", "composites.down"]))
        })??;
        native_test::click(handle, app, delete)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let draft = visible_palette(ws, cx);
            ensure!(
                !draft.contains("buffer.pin") && draft.contains("buffer.unpin"),
                "{draft}"
            );
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(5), w, cx);
            ensure!(
                visible_palette(ws, cx).contains("buffer.unpin"),
                "F8 deleted the next step"
            );
            input(ws, "escape", w, cx)?;
            ensure!(fs::read_to_string(&path)? == original);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_prefix_stops_when_more_opens_the_same_row_of_a_profile_list() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let profiles = temp.path().join("profile/data/keymaps/profiles");
    fs::create_dir_all(&profiles)?;
    fs::write(profiles.join("travel.toml"), "bindings=[]\n")?;
    run_config_test(temp.path(), async move |handle, app| {
        let action = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(
                ws,
                json!([{"keys":"F8 F9","modal":"keymap","command":"palette.close"}]),
                w,
                cx,
            )?;
            open(ws, json!({}), w, cx)?;
            input(ws, "tab f down enter m down f8", w, cx)?;
            ensure!(ws.shortcut_context().profile.as_ref() == "travel");
            ensure!(ws.registered_hint().is_some());
            let area = ws.palette_area().unwrap();
            Ok(ws.metrics.at((area.x + 5) as f32, area.y as f32 + 5.5))
        })??;
        native_test::click(handle, app, action)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let plan = text("key_center.plan");
            ensure!(ws.popup_panel.read(cx).row_labels(1).concat() == plan);
            input(ws, "f9", w, cx)?;
            ensure!(
                ws.popup_panel.read(cx).row_labels(1).concat() == plan,
                "More shortcut closed the new profile list"
            );
            input(ws, "f8 f9", w, cx)?;
            ensure!(ws.popup_panel.read(cx).row_labels(1).concat() != plan);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_prefix_stops_on_menu_navigation_in_the_same_modal() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/commands/user.toml");
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, COMMANDS)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([{"keys":"F8 F9","modal":"keymap","command":"palette.close"}]),
                w,
                cx,
            )?;
            open(ws, json!({}), w, cx)?;
            input(ws, "tab c", w, cx)?;
            for (command, args, row, title) in [
                ("palette.execute", json!({}), 1, "composites.editor"),
                ("palette.close", json!({}), 3, "composites.title"),
                ("palette.move", json!({"rows":1}), 3, "composites.title"),
            ] {
                input(ws, "f8", w, cx)?;
                ensure!(ws.registered_hint().is_some());
                ws.execute_command(command, args, Call::user(Source::Menu), w, cx)
                    .into_ready()
                    .unwrap()?;
                let heading = ws.popup_panel.read(cx).row_labels(row).concat();
                ensure!(heading.starts_with(text(title)), "{command}: {heading}");
                input(ws, "f9", w, cx)?;
                ensure!(
                    ws.popup_panel.read(cx).row_labels(row).concat() == heading,
                    "{command} left a pending shortcut on the new target"
                );
            }
            ensure!(
                ws.popup_panel
                    .read(cx)
                    .row_labels(3)
                    .concat()
                    .contains("2/2")
            );
            input(ws, "f8", w, cx)?;
            ws.execute_command(
                "palette.move",
                json!({"rows":1}),
                Call::user(Source::Menu),
                w,
                cx,
            )
            .into_ready()
            .unwrap()?;
            input(ws, "f9", w, cx)?;
            let status = ws.popup_panel.read(cx).row_labels(3).concat();
            ensure!(status.starts_with(text("key_center.plan")), "{status}");
            ensure!(fs::read_to_string(&path)? == COMMANDS);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_prefix_follows_the_command_when_the_scope_button_clears_a_filter() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/commands/user.toml");
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, COMMANDS)?;
    run_config_test(temp.path(), async move |handle, app| {
        handle.update(app, |ws, w, cx| -> Result<()> {
            session_keys(
                ws,
                json!([
                    {"keys":"F8 F9","modal":"keymap","command":"keymap.control","args":{"action":"execute"}},
                    {"keys":"F6 F7","modal":"keymap","command":"keymap.control","args":{"action":"delete"}}
                ]),
                w,
                cx,
            )?;
            open(ws, json!({}), w, cx)?;
            input(ws, "tab c", w, cx)
        })??;
        for (query, prefix, filtered, restored) in [
            ("no-match", "tab f8", "0/0", "1/2"),
            ("Second", "tab f6", "1/1", "2/2"),
        ] {
            let global = handle.update(app, |ws, w, cx| -> Result<_> {
                input(ws, "tab", w, cx)?;
                ws.replace_text_in_range(None, query, w, cx);
                input(ws, prefix, w, cx)?;
                ensure!(
                    ws.popup_panel
                        .read(cx)
                        .row_labels(3)
                        .concat()
                        .contains(filtered)
                );
                ensure!(ws.registered_hint().is_some());
                let area = ws.palette_area().unwrap();
                Ok(ws.metrics.at(area.x as f32 + 3.5, area.y as f32 + 1.5))
            })??;
            native_test::click(handle, app, global)?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    ws.popup_panel
                        .read(cx)
                        .row_labels(3)
                        .concat()
                        .contains(restored)
                );
                if query == "no-match" {
                    input(ws, "f9", w, cx)?;
                    ensure!(
                        !ws.projects.active().editor.buffer().pinned(),
                        "a prefix started on an empty list ran the newly visible command"
                    );
                    ensure!(ws.shortcut_modal() == Some("keymap"));
                } else {
                    input(ws, "f7", w, cx)?;
                    let review = ws.popup_panel.read(cx).row_labels(1).concat();
                    ensure!(
                        review.contains(text("composites.removal"))
                            && review.contains("user.second"),
                        "the selected command moved but lost its shortcut: {review}"
                    );
                }
                ensure!(fs::read_to_string(&path)? == COMMANDS);
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_center_prefix_stays_with_the_selected_command_and_review() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("profile/data/commands/user.toml");
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, COMMANDS)?;
    run_config_test(temp.path(), async move |handle, app| {
        let (first, second, delete) = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(
                ws,
                json!([
                    {"keys":"F6 F7","modal":"keymap","command":"keymap.control","args":{"action":"delete"}},
                    {"keys":"F8","modal":"keymap","command":"keymap.control","args":{"action":"confirm"}},
                    {"keys":"F8 F9","modal":"keymap","command":"keymap.control","args":{"action":"confirm"}}
                ]),
                w,
                cx,
            )?;
            open(ws, json!({}), w, cx)?;
            input(ws, "tab c f6", w, cx)?;
            ensure!(ws.registered_hint().is_some());
            let area = ws.palette_area().unwrap();
            let row = |n: usize| ws.metrics.at((area.x + 5) as f32, (area.y + 4 + n) as f32 + 0.5);
            Ok((row(0), row(1), footer(ws, &["palette.back", "key_center.edit", "key_center.more"])))
        })??;
        native_test::click(handle, app, second)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "f7", w, cx)?;
            ensure!(visible_palette(ws, cx).contains(text("composites.title")));
            input(ws, "f6", w, cx)
        })??;
        native_test::click(handle, app, second)?;
        let cancel = handle.update(app, |ws, w, cx| -> Result<_> {
            input(ws, "f7", w, cx)?;
            let review = visible_palette(ws, cx);
            ensure!(review.contains(text("composites.removal")) && review.contains("user.second"));
            input(ws, "f6", w, cx)?;
            ensure!(ws.registered_hint().is_some());
            Ok(footer(ws, &[]))
        })??;
        native_test::click(handle, app, cancel)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "f7", w, cx)?;
            ensure!(visible_palette(ws, cx).contains(text("composites.title")));
            input(ws, "f8", w, cx)?;
            ensure!(ws.registered_hint().is_some());
            Ok(())
        })??;
        native_test::click(handle, app, delete)?;
        let confirm = handle.update(app, |ws, w, cx| -> Result<_> {
            input(ws, "f9", w, cx)?;
            ensure!(fs::read_to_string(&path)? == COMMANDS);
            ensure!(visible_palette(ws, cx).contains(text("composites.removal")));
            Ok(footer(ws, &["palette.cancel"]))
        })??;
        native_test::click(handle, app, confirm)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            let disk = fs::read_to_string(&path)?;
            ensure!(disk.contains("user.first") && !disk.contains("user.second"));
            input(ws, "f6", w, cx)
        })??;
        native_test::click(handle, app, first)?;
        handle.update(app, |ws, w, cx| -> Result<()> {
            input(ws, "f7 f8", w, cx)?;
            ensure!(visible_palette(ws, cx).contains(text("composites.removal")));
            ws.expire_registered_prefix(Instant::now() + Duration::from_secs(5), w, cx);
            ensure!(!fs::read_to_string(&path)?.contains("user.first"));
            ensure!(!w.is_window_active());
            Ok(())
        })?
    })
}
