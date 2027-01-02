use super::*;

#[cfg(windows)]
#[test]
#[ignore = "requires the isolated Windows renderer"]
fn native_activity_remaps_builtin_commands_and_replays_drag_order() -> anyhow::Result<()> {
    use crate::grid::workspace::native_test;
    use anyhow::ensure;
    use nanobug::{
        commands::{Call, Source},
        plugins::session::Options,
    };
    use serde_json::json;
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("profile");
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let settings = temp.path().join("ui.toml");
    std::fs::write(
        &settings,
        "[ui]\nactivity_order = ['files','unavailable/open','file_history','|','plugins','settings']",
    )?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            profile.into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app,|ws,w,cx|->anyhow::Result<()>{
            ws.activity=ActivityBar::from_path(Some(settings.clone()));
            let call=Call::user(Source::Palette);
            let press=|ws:&mut Workspace,k:&'static str,w:&mut Window,cx:&mut Context<Workspace>|->anyhow::Result<()>{
                ws.key_down(&gpui::KeyDownEvent{keystroke:gpui::Keystroke::parse(k)?,is_held:false,prefer_character_input:false},w,cx);Ok(())
            };
            let original=ws.activity.order.clone();
            for rows in [1,-1] {
                ws.execute_command("activity.scroll",json!({"rows":rows}),call.clone(),w,cx).into_ready().unwrap()?;
            }
            ensure!(ws.activity.order==original);
            ensure!(ws.execute_command("activity.scroll",json!({"rows":100001}),call.clone(),w,cx)
                .into_ready().unwrap().is_err());
            ws.verify_activity_drag(w,cx)?;
            let moved=ws.activity.order.clone();
            ensure!(moved[0]=="settings" && moved[2]=="unavailable/open");
            ws.click_activity_for_test(1,w,cx)?;
            ensure!(ws.settings.is_none() && ws.projects.active().focus==Focus::Manager);
            ws.execute_command("workspace.undo_layout",json!({}),call.clone(),w,cx).into_ready().unwrap()?;
            ensure!(ActivityBar::from_path(Some(settings.clone())).order==original);
            ensure!(ws.execute_command("workspace.undo_layout",json!({}),call.clone(),w,cx).into_ready().unwrap().is_err());
            ws.execute_command("workspace.redo_layout",json!({}),call.clone(),w,cx).into_ready().unwrap()?;
            ensure!(ActivityBar::from_path(Some(settings.clone())).order==moved);
            for binding in [
                json!({"keys":"Alt+s","unbind":true}),
                json!({"keys":"F11","command":"activity.activate","args":{"id":"settings"}}),
                json!({"keys":"F12","command":"activity.move","args":{"id":"settings","before":"|"}}),
            ] {
                ws.execute_command("keymap.edit",json!({"scope":"session","binding":binding}),call.clone(),w,cx).into_ready().unwrap()?;
            }
            press(ws,"alt-s",w,cx)?;
            ensure!(ws.settings.is_none());
            let buttons=ws.activity_layout(ScrollInput::Advance).unwrap().buttons;
            ensure!(ws.activity_shortcut_labels(&buttons)[0].as_deref()==Some("F11"));
            press(ws,"f11",w,cx)?;
            ensure!(ws.settings.is_some());
            press(ws,"alt-e",w,cx)?;
            ensure!(ws.settings.is_none()&&ws.projects.active().focus==Focus::Manager);
            press(ws,"f12",w,cx)?;
            ensure!(ActivityBar::from_path(Some(settings)).order==["files","unavailable/open","file_history","settings","|","plugins"]);
            Ok(())
        })?
        },
    )
}

#[test]
fn activity_tooltip_shows_the_localized_title_and_available_shortcut() {
    let mut buttons = builtins();
    buttons[1].title = i18n::text("file_history.title").into();
    let key = format!("Alt+{}", shortcuts::letters(&buttons)[1].unwrap());
    let expected = match i18n::locale() {
        i18n::Locale::SimplifiedChinese => "文件历史（Alt+H）",
        i18n::Locale::English => "Local history (Alt+H)",
    };
    assert_eq!(buttons[1].tooltip(Some(&key)), expected);
    assert_eq!(buttons[1].tooltip(None), buttons[1].title);
}

#[test]
fn activity_letters_follow_identity_and_reserve_workspace_keys() {
    let mut buttons = builtins();
    for (module, id) in [
        ("git", "open"),
        ("git", "commit-files"),
        ("graph", "open"),
        ("files", "help"),
    ] {
        buttons.push(Button {
            action: Action::Command(
                Key {
                    namespace: module.into(),
                    instance: nanobug_plugin_sdk::Instance {
                        project: 1,
                        module: module.into(),
                    },
                },
                id.into(),
                ActivityIcon::Branch,
            ),
            title: String::new(),
            enabled: true,
        });
    }
    let keys = shortcuts::letters(&buttons);
    assert_eq!(
        &keys[..6],
        &[
            Some('E'),
            Some('H'),
            Some('P'),
            Some('S'),
            Some('G'),
            Some('C')
        ]
    );
    let available = keys
        .iter()
        .flatten()
        .copied()
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(available.len(), buttons.len());
    assert!(!"FJKLZ".chars().any(|ch| available.contains(&ch)));
    buttons.reverse();
    buttons[1].enabled = false;
    assert_eq!(
        shortcuts::letters(&buttons),
        keys.into_iter().rev().collect::<Vec<_>>()
    );
}

#[cfg(windows)]
#[test]
#[ignore = "requires the Windows native renderer"]
fn native_activity_alt_shows_legends_and_switches_without_a_mouse() -> anyhow::Result<()> {
    use crate::grid::workspace::native_test;
    use anyhow::{Context as _, ensure};
    use gpui::{
        AppContext, KeyDownEvent, Keystroke, Modifiers, ModifiersChangedEvent, PlatformInput,
    };
    use nanobug::plugins::session::Options;

    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    let store = nanobug::file_history::HistoryStore::open(temp.path().join("history"))?;
    native_test::run_async(
        project,
        options,
        move |ws| ws.file_history.store = Some(std::sync::Arc::new(store)),
        async move |handle, app| {
            let _temp = temp;
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(600.), px(360.))))?;
            app.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            let bounds = handle
                .update(app, |ws, w, cx| {
                    ws.sync(w, cx);
                    ws.activity_bounds()
                })?
                .context("activity bar")?;
            let render = |app: &mut gpui::AsyncApp, modifiers| {
                app.update_window(handle.into(), |_, w, cx| {
                    w.draw(cx).clear(cx);
                    w.dispatch_event(
                        PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                            modifiers,
                            capslock: Default::default(),
                        }),
                        cx,
                    );
                    w.draw(cx).clear(cx);
                    let scale = w.scale_factor();
                    let image = w.render_to_image()?;
                    Ok::<_, anyhow::Error>(
                        image::imageops::crop_imm(
                            &image,
                            (f32::from(bounds.left()) * scale) as u32,
                            (f32::from(bounds.top()) * scale) as u32,
                            (f32::from(bounds.size.width) * scale) as u32,
                            (f32::from(bounds.size.height) * scale) as u32,
                        )
                        .to_image(),
                    )
                })?
            };
            let plain = render(app, Modifiers::default())?;
            if let Some(path) = std::env::var_os("NANOBUG_ACTIVITY_COLORS_CAPTURE") {
                plain.save(path)?;
            }
            // Inspect the actual composited icons, including the native image paint path.
            let (accent, muted, step) = handle.update(app, |ws, w, cx| {
                use crate::ui::theme;
                let palette = theme::style(cx);
                let layout = ws.activity_layout(ScrollInput::Advance).unwrap();
                (
                    palette.foreground(theme::ACCENT),
                    palette.foreground(theme::MUTED),
                    (f32::from(layout.step) * w.scale_factor()).round() as u32,
                )
            })?;
            let has_ink = |row: u32, rgb: u32| {
                let [_, r, g, b] = rgb.to_be_bytes();
                plain.enumerate_pixels().any(|(_, y, p)| {
                    y / step == row
                        && p[0].abs_diff(r) <= 4
                        && p[1].abs_diff(g) <= 4
                        && p[2].abs_diff(b) <= 4
                })
            };
            ensure!(has_ink(0, accent), "active explorer icon lost its accent");
            ensure!(
                has_ink(1, muted),
                "inactive history icon must match unfocused pane borders"
            );
            ensure!(
                accent == muted || !has_ink(1, accent),
                "inactive icon still painted in accent"
            );
            let held = render(app, Modifiers::alt())?;
            if let Some(path) = std::env::var_os("NANOBUG_ACTIVITY_KEYS_CAPTURE") {
                held.save(path)?;
            }
            ensure!(plain != held, "Alt didn't paint any activity letters");
            handle.update(app, |ws, _, cx| -> anyhow::Result<()> {
                use nanobug::shortcuts::bindings::{Binding, Keymap, Layer};
                let mut changed = super::super::keymap::defaults();
                changed.push(Binding::unbind(Layer::User, "Alt+h")?);
                ws.replace_keymap(Keymap::new(changed), cx);
                Ok(())
            })??;
            let masked = render(app, Modifiers::alt())?;
            let icon = |img: &image::RgbaImage| {
                image::imageops::crop_imm(img, 0, step, img.width(), step).to_image()
            };
            ensure!(
                icon(&masked) == icon(&plain),
                "Alt+H still advertised after unbinding"
            );
            handle.update(app, |ws, _, cx| {
                ws.replace_keymap(
                    nanobug::shortcuts::bindings::Keymap::new(super::super::keymap::defaults()),
                    cx,
                );
            })?;
            ensure!(
                icon(&render(app, Modifiers::alt())?) == icon(&held),
                "restoring Alt+H did not restore the legend"
            );
            ensure!(
                render(app, Modifiers::default())? == plain,
                "Alt release left stale letters"
            );
            ensure!(
                render(
                    app,
                    Modifiers {
                        control: true,
                        ..Modifiers::alt()
                    }
                )? == plain
            );
            let press = |app: &mut gpui::AsyncApp, key| -> anyhow::Result<()> {
                let keystroke = Keystroke::parse(key)?;
                app.update_window(handle.into(), |_, w, cx| {
                    w.dispatch_event(
                        PlatformInput::KeyDown(KeyDownEvent {
                            keystroke,
                            is_held: false,
                            prefer_character_input: false,
                        }),
                        cx,
                    );
                })?;
                Ok(())
            };
            render(app, Modifiers::alt())?;
            press(app, "alt-s")?;
            ensure!(handle.update(app, |ws, _, _| ws.settings.is_some())?);
            press(app, "alt-e")?;
            ensure!(handle.update(app, |ws, _, _| ws.settings.is_none()
                && ws.projects.active().focus == Focus::Manager)?);
            press(app, "alt-h")?;
            ensure!(handle.update(app, |ws, _, _| ws.file_history.window.is_some())?);
            press(app, "alt-s")?;
            ensure!(
                handle.update(app, |ws, _, _| ws.file_history.window.is_none()
                    && ws.settings.is_some())?
            );
            handle.update(app, |ws, w, cx| -> anyhow::Result<()> {
                ws.click_activity_for_test(1, w, cx)?;
                ensure!(ws.settings.is_none() && ws.file_history.window.is_some());
                ensure!(
                    ws.plugin_surface_area()
                        == Some(ws.layout.visible_region(ws.layout.pane_area()))
                );
                ws.click_activity_for_test(0, w, cx)?;
                ensure!(
                    ws.file_history.window.is_none()
                        && ws.projects.active().focus == Focus::Manager
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}

#[cfg(windows)]
#[test]
#[ignore = "requires the Windows native renderer"]
fn native_activity_tooltip_clears_the_hand_pointer() -> anyhow::Result<()> {
    use crate::grid::workspace::native_test;
    use anyhow::{Context as _, ensure};
    use gpui::{AppContext, PlatformInput};
    use nanobug::plugins::session::Options;
    use std::time::Duration;

    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let options = Options::take(
        &mut vec!["--plugin-profile".into(), "profile".into()],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(360.), px(300.))))?;
            app.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            let bar = handle
                .update(app, |ws, w, cx| {
                    ws.sync(w, cx);
                    ws.activity_layout(ScrollInput::Advance)
                })?
                .context("activity bar")?;
            ensure!(bar.buttons[2].enabled, "plugin manager is not ready");
            for (index, (pointer_x, expected_gap)) in [
                (bar.bounds.right() - px(1.), 19.),
                (bar.bounds.center().x, PANE_GAP),
                (bar.bounds.left() + px(1.), PANE_GAP),
            ]
            .into_iter()
            .enumerate()
            {
                let position = point(pointer_x, bar.bounds.top() + bar.top(index) + bar.step / 2.);
                let move_pointer = |w: &mut Window, cx: &mut gpui::App| {
                    w.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position,
                            ..Default::default()
                        }),
                        cx,
                    );
                };
                let (before, scale) = app.update_window(handle.into(), |_, w, cx| {
                    w.draw(cx).clear(cx);
                    move_pointer(w, cx);
                    w.draw(cx).clear(cx);
                    (w.render_to_image(), w.scale_factor())
                })?;
                let before = before?;
                // Native activation can deliver a cursor update after this synthetic move.
                // Wait for the actual anchored label, including its deferred layout report.
                for _ in 0..60 {
                    app.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    let ready = handle.update(app, |ws, w, _| {
                        w.mouse_position() == position
                            && ws.activity.tooltip.is_some_and(|(_, bounds)| {
                                (bounds.center().y - position.y).abs() < px(1.)
                            })
                    })?;
                    if ready {
                        break;
                    }
                    app.update_window(handle.into(), |_, w, cx| {
                        if w.mouse_position() != position {
                            move_pointer(w, cx);
                        }
                        w.draw(cx).clear(cx);
                    })?;
                }
                let after = app.update_window(handle.into(), |_, w, cx| {
                    w.draw(cx).clear(cx);
                    w.render_to_image()
                })??;
                if let Some(path) = std::env::var_os("NANOBUG_ACTIVITY_TOOLTIP_CAPTURE") {
                    let dir = PathBuf::from(path);
                    std::fs::create_dir_all(&dir)?;
                    after.save(dir.join(format!("{}-{index}.png", i18n::locale().tag())))?;
                }
                let (_, bounds) = handle
                    .update(app, |ws, _, _| ws.activity.tooltip)?
                    .context("missing activity tooltip outline")?;
                // The feather can also change ink before the left edge of the tooltip.
                let x = (f32::from(bounds.left()) * scale).floor() as u32;
                let y = (f32::from(position.y) * scale).round() as u32;
                let left = (x..x + (160. * scale) as u32)
                    .find(|&col| {
                        (y..y + (32. * scale) as u32)
                            .filter(|&row| before.get_pixel(col, row) != after.get_pixel(col, row))
                            .count()
                            > 5
                    })
                    .context("no activity tooltip rendered")?;
                let tooltip_x = left as f32 / scale;
                let gap = tooltip_x - f32::from(bar.bounds.right());
                let clearance = tooltip_x - f32::from(pointer_x);
                ensure!(
                    (gap - expected_gap).abs() <= 1. && clearance >= 19.,
                    "activity tooltip {index} is {gap}px from the button and {clearance}px from the pointer"
                );
            }
            app.update_window(handle.into(), |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(320.), px(220.)),
                        ..Default::default()
                    }),
                    cx,
                );
                w.draw(cx).clear(cx);
            })?;
            app.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            ensure!(
                handle.update(app, |ws, _, _| ws.activity.tooltip.is_none())?,
                "tooltip outline remained after the pointer left"
            );
            Ok(())
        },
    )
}

#[test]
fn buttons_follow_the_grid_edge_with_symmetric_vertical_padding() {
    for inset in [14., 16., 18.5] {
        assert_eq!(pane_origin(px(0.), px(inset)), px(inset));
        let left = pane_origin(px(40.), px(inset));
        let area = Bounds::new(point(left, px(32.)), size(px(800.), px(500.)));
        let bar = button_bounds(area, px(40.));
        assert!((f32::from(bar.left()) - (inset - 4.) / 3.).abs() < 0.001);
        assert_eq!(area.left() - bar.right(), px(4.));
        assert_eq!(bar.top() - area.top(), px(12.));
        assert_eq!(area.bottom() - bar.bottom(), px(12.));
        let short = Bounds::new(area.origin, size(px(800.), px(48.)));
        assert_eq!(button_bounds(short, px(40.)).size.height, px(40.));
    }
}

fn builtins() -> Vec<Button> {
    [
        Action::Files,
        Action::History,
        Action::Plugins,
        Action::Settings,
    ]
    .into_iter()
    .map(|action| Button {
        action,
        title: String::new(),
        enabled: true,
    })
    .collect()
}

#[test]
fn portable_order_round_trips_and_ignores_malformed_settings() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings.toml");
    let mut bar = ActivityBar::from_path(Some(path.clone()));
    bar.place("settings".into(), Some("files")).unwrap();
    let mut restored = ActivityBar::from_path(Some(path.clone()));
    assert_eq!(restored.order, bar.order);
    assert_eq!(restored.arrange(&mut builtins()), 3);
    std::fs::write(
        &path,
        "[ui]\nactivity_order = ['plugins','files','git/open','|','settings']",
    )?;
    let mut upgraded = ActivityBar::from_path(Some(path.clone()));
    assert_eq!(
        upgraded.order,
        [
            "plugins",
            "files",
            "file_history",
            "git/open",
            "|",
            "settings"
        ]
    );
    upgraded.place("file_history".into(), None).unwrap();
    assert_eq!(
        ActivityBar::from_path(Some(path.clone())).order,
        upgraded.order
    );
    std::fs::write(&path, "[ui]\nactivity_order = ['settings','settings']")?;
    assert_eq!(
        ActivityBar::from_path(Some(path)).order,
        ActivityBar::new(false).order
    );
    Ok(())
}

#[test]
fn overflow_scroll_reverses_clamps_and_uses_the_painted_offset_for_hits() {
    let mut view = GridView::default();
    let mut layout = Layout {
        bounds: Bounds::new(point(px(0.), px(0.)), size(px(40.), px(80.))),
        step: px(40.),
        offset: 0.,
        buttons: builtins(),
        split: 2,
        capacity: 2,
    };
    let mut now = 0.;
    let mut track = |input| {
        now += 1. / 60.;
        view.y_mut().track_rows(input, None, 2, 4, now);
        view.y().position()
    };
    track(ScrollInput::Wheel(1));
    let moved = track(ScrollInput::Wheel(1));
    assert!(moved > 0. && moved < 1.);
    layout.offset = moved;
    assert!(
        layout
            .hit(point(px(10.), layout.top(1) + px(1.)))
            .unwrap()
            .action
            == Action::History
    );
    track(ScrollInput::Wheel(-2));
    for _ in 0..90 {
        layout.offset = track(ScrollInput::Advance);
    }
    assert_eq!(layout.offset, 0.);
    track(ScrollInput::Wheel(8));
    for _ in 0..90 {
        layout.offset = track(ScrollInput::Advance);
    }
    assert_eq!(layout.offset, 2.);
    assert!(layout.hit(point(px(10.), px(79.))).unwrap().action == Action::Settings);
}

#[test]
fn drag_between_groups_and_reorder_without_losing_hidden_entries() {
    let mut bar = ActivityBar::new(false);
    bar.order.insert(bar.rank(SPLIT), "inactive/open".into());
    let mut buttons = builtins();
    let split = bar.arrange(&mut buttons);
    let mut layout = Layout {
        bounds: Bounds::new(point(px(4.), px(30.)), size(px(40.), px(400.))),
        step: px(40.),
        offset: 0.,
        buttons,
        split,
        capacity: 10,
    };
    assert_eq!(layout.split, 2);
    assert!(layout.hit(point(px(20.), px(100.))).unwrap().action == Action::History);
    assert!(layout.hit(point(px(20.), px(130.))).is_none());
    assert!(layout.hit(point(px(20.), px(180.))).is_none());
    assert!(layout.hit(point(px(20.), px(370.))).unwrap().action == Action::Plugins);
    assert!(layout.hit(point(px(20.), px(410.))).unwrap().action == Action::Settings);
    let (before, _) = layout.insertion(point(px(20.), px(380.))).unwrap();
    bar.place("files".into(), before.as_deref()).unwrap();
    layout.split = bar.arrange(&mut layout.buttons);
    assert_eq!(layout.split, 1);
    assert_eq!(
        bar.order,
        [
            "file_history",
            "inactive/open",
            "|",
            "plugins",
            "files",
            "settings"
        ]
    );
    let (before, _) = layout.insertion(point(px(20.), px(427.))).unwrap();
    bar.place("files".into(), before.as_deref()).unwrap();
    assert_eq!(
        bar.order,
        [
            "file_history",
            "inactive/open",
            "|",
            "plugins",
            "settings",
            "files"
        ]
    );
    assert!(layout.insertion(point(px(55.), px(430.))).is_none());
}

#[cfg(windows)]
impl Workspace {
    pub(in crate::grid::workspace) fn verify_activity_drag(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        use gpui::{MouseButton, MouseDownEvent, MouseUpEvent};
        let layout = self.activity_layout(ScrollInput::Advance).unwrap();
        let start = point(
            layout.bounds.center().x,
            layout.bounds.bottom() - layout.step / 2.,
        );
        let position = point(start.x, layout.bounds.top() + layout.step / 4.);
        self.mouse_down(
            &MouseDownEvent {
                position: start,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            },
            window,
            cx,
        );
        self.mouse_move(
            &MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            },
            window,
            cx,
        );
        self.mouse_up(
            &MouseUpEvent {
                position,
                button: MouseButton::Left,
                ..Default::default()
            },
            window,
            cx,
        );
        anyhow::ensure!(self.settings.is_none());
        anyhow::ensure!(self.activity.order[0] == "settings");
        self.click_activity_for_test(0, window, cx)?;
        anyhow::ensure!(self.settings.is_some());
        Ok(())
    }

    pub(in crate::grid::workspace) fn click_activity_for_test(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        use anyhow::Context as _;
        let layout = self
            .activity_layout(ScrollInput::Advance)
            .context("project activities")?;
        let position = point(
            layout.bounds.center().x,
            layout.bounds.top() + layout.top(index) + layout.step / 2.,
        );
        anyhow::ensure!(layout.hit(position).is_some_and(|b| b.enabled));
        self.mouse_down(
            &gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            },
            window,
            cx,
        );
        self.mouse_up(
            &gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position,
                ..Default::default()
            },
            window,
            cx,
        );
        Ok(())
    }

    pub(in crate::grid::workspace) fn activity_key_for_test(
        &self,
        id: &str,
    ) -> Option<(String, String)> {
        let mut buttons = Vec::new();
        self.append_plugin_activities(&mut buttons);
        let index = buttons.iter().position(|entry| entry.action.id() == id)?;
        let label = self
            .activity_shortcut_labels(&buttons)
            .into_iter()
            .nth(index)??;
        let key = self.activity_shortcuts(&buttons).into_iter().nth(index)??;
        Some((
            buttons[index].tooltip(Some(&label)),
            key.legend().to_owned(),
        ))
    }
}
