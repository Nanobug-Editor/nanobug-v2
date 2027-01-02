//! Windows renderer and real workspace input coverage for the settings panes.

use super::super::{Workspace, native_test};
use crate::{grid::windows::settings::Action, ui::components::grid_shortcut::GridShortcut};
use anyhow::{Context as _, Result, ensure};
use gpui::{
    AppContext, AsyncApp, Context, EntityInputHandler, KeyDownEvent, Keystroke, MouseButton,
    MouseDownEvent, PlatformInput, ScrollDelta, ScrollEvent, Window, WindowHandle, point, px, size,
};
use nanobug::{
    i18n::{self, Locale},
    plugins::session::Options,
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

/// Exercise selection and draft editing through native key events.
pub(super) fn keys(
    ws: &mut Workspace,
    sequence: &[&'static str],
    win: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    for key in sequence {
        ws.key_down(
            &KeyDownEvent {
                keystroke: Keystroke::parse(key)?,
                is_held: false,
                prefer_character_input: false,
            },
            win,
            cx,
        );
    }
    Ok(())
}

/// A single click folds a settings branch. Late plugin pages respect its fold and keep their stable IDs.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_settings_tree_clicks_follow_late_pages() -> Result<()> {
    use crate::grid::windows::settings::{Page, Settings};

    let temp = tempfile::tempdir()?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            "profile".into(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        temp.path().to_owned(),
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            handle.update(app, |ws, win, cx| -> Result<()> {
                ws.sync(win, cx);
                let page = |id: &str, root: &str, leaf: &str| Page {
                    id: id.into(),
                    path: vec![root.into(), leaf.into()],
                    fields: vec![],
                };
                let mut settings = Settings::new(
                    vec![
                        page("indent", "Editor", "Indent"),
                        page("build", "Plugins", "Build"),
                    ],
                    ws.metrics,
                    cx,
                );
                let area = ws.settings_area();
                ensure!(
                    area.w >= 32 && area.h >= 9,
                    "unmeasured settings viewport {area:?}"
                );
                let click = |settings: &mut Settings, row: usize| {
                    let point = ws
                        .metrics
                        .at((area.x + 2) as f32, (area.y + 1 + row) as f32 + 0.5);
                    let action = settings
                        .hit(point, area, ws.metrics, &ws.spacing, &|_| None)
                        .unwrap();
                    settings.operate(action, area, &ws.spacing, 0.);
                };
                click(&mut settings, 0);
                ensure!(
                    settings.selected_tree_path() == ["Editor"],
                    "root click landed on {:?}",
                    settings.selected_tree_path()
                );
                settings.append_pages(vec![page("theme", "Editor", "Theme")]);
                click(&mut settings, 1);
                ensure!(
                    settings.selected_tree_path() == ["Plugins"],
                    "collapsed row hit {:?}",
                    settings.selected_tree_path()
                );
                click(&mut settings, 0);
                click(&mut settings, 2);
                ensure!(
                    settings.selected_page_id() == "theme",
                    "expanded row opened {}",
                    settings.selected_page_id()
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires the Windows native renderer"]
fn native_settings_divider_and_status_bar() -> Result<()> {
    use gpui::{MouseMoveEvent, MouseUpEvent};

    let temp = tempfile::tempdir()?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            "profile".into(),
        ],
        temp.path(),
    )?;
    let output = std::env::var_os("NANOBUG_SETTINGS_CAPTURE").map(PathBuf::from);
    native_test::run_async_visible(
        temp.path().to_owned(),
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(1440.), px(900.))))?;
            app.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            handle.update(app, |ws, win, cx| -> Result<()> {
                ws.sync(win, cx);
                let explorer = ws.layout.tree;
                ws.open_settings(win, cx);
                let area = ws.settings_area();
                let (initial, band) = ws.settings_divider().context("settings divider")?;
                ensure!(band.size.width == px(6.));
                let footer = |ws: &Workspace, cx: &Context<Workspace>| {
                    ws.footer_panel.read(cx).row_labels(0).join("")
                };
                ensure!(footer(ws, cx).contains(&ws.settings_hint(ws.settings.as_ref().unwrap())));
                keys(ws, &["tab", "j", "enter"], win, cx)?;
                ensure!(footer(ws, cx).contains(&ws.settings_hint(ws.settings.as_ref().unwrap())));
                let press = band.center() + point(px(2.), px(0.));
                ws.mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Left,
                        position: press,
                        click_count: 1,
                        ..Default::default()
                    },
                    win,
                    cx,
                );
                ensure!(ws.pane_resize.is_some());
                let target = press + point(px(ws.metrics.cw * 10.), px(0.));
                for (position, expected) in [
                    (press, initial),
                    (point(px(0.), press.y), area.x + 10),
                    (
                        point(win.viewport_size().width, press.y),
                        area.x + area.w - 22,
                    ),
                    (target, initial + 10),
                ] {
                    ws.mouse_move(
                        &MouseMoveEvent {
                            pressed_button: Some(MouseButton::Left),
                            position,
                            ..Default::default()
                        },
                        win,
                        cx,
                    );
                    ensure!(ws.settings_divider().context("drag")?.0 == expected);
                    ensure!(ws.accepts_native_text() && ws.layout.tree == explorer);
                }
                ws.mouse_up(
                    &MouseUpEvent {
                        button: MouseButton::Left,
                        position: target,
                        ..Default::default()
                    },
                    win,
                    cx,
                );
                ensure!(ws.pane_resize.is_none());
                keys(ws, &["escape"], win, cx)?;
                click_button(ws, "settings.cancel", win, cx)?;
                ensure!(ws.settings.is_none() && ws.layout.tree == explorer);
                ws.open_settings(win, cx);
                ensure!(ws.settings_divider().context("reopen")?.0 == initial + 10);
                ensure!(footer(ws, cx).contains(&ws.settings_hint(ws.settings.as_ref().unwrap())));
                Ok(())
            })??;
            capture(handle, app, output.as_deref(), "settings-resized.png").await
        },
    )
}

/// Locate a footer button by the visible widths of its translated character spans.
fn button_event(ws: &Workspace, target: &str) -> Result<MouseDownEvent> {
    let area = ws.settings_area();
    let mut right = area.x + area.w - 2;
    for key in [
        "settings.confirm",
        "settings.apply",
        "settings.restore",
        "settings.reset",
        "settings.cancel",
    ] {
        let width = GridShortcut::localized_button(i18n::text(key)).columns(&ws.spacing);
        if key == target {
            let position = ws.metrics.at(
                (right - width) as f32 + 0.5,
                (area.y + area.h - 2) as f32 + 0.5,
            );
            return Ok(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            });
        }
        right -= width + 1;
    }
    anyhow::bail!("Unknown button {target}")
}

fn click_button(
    ws: &mut Workspace,
    target: &str,
    win: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.mouse_down(&button_event(ws, target)?, win, cx);
    Ok(())
}

/// Find a capability through its localized tree using only normal navigation and disclosure keys.
pub(super) fn browse_to(
    ws: &mut Workspace,
    page: &str,
    win: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    let target = ws
        .settings
        .as_ref()
        .context("settings")?
        .pages()
        .find(|p| p.id == page)
        .context("catalog page")?
        .path
        .clone();
    keys(ws, &["home"], win, cx)?;
    for _ in 0..128 {
        let current = ws.settings.as_ref().unwrap().selected_tree_path();
        if current == target {
            return Ok(());
        }
        keys(
            ws,
            &[if target.starts_with(current) {
                "l"
            } else {
                "j"
            }],
            win,
            cx,
        )?;
    }
    anyhow::bail!("Could not reach {}", target.join(" / "))
}

/// Read the actual DirectX client image after the requested animation interval.
async fn native_image(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    after_ms: u64,
) -> Result<image::RgbaImage> {
    app.background_executor()
        .timer(Duration::from_millis(after_ms))
        .await;
    app.update_window(handle.into(), |_, win, cx| {
        win.draw(cx).clear(cx);
        win.render_to_image()
    })?
}

/// Measure adjacent RGB differences in a native crop to detect blurred content.
fn edge_energy(image: &image::RgbaImage) -> u64 {
    let mut energy = 0;
    for (x, y, pixel) in image.enumerate_pixels() {
        for (next_x, next_y) in [(x + 1, y), (x, y + 1)] {
            if next_x < image.width() && next_y < image.height() {
                let next = image.get_pixel(next_x, next_y);
                for channel in 0..3 {
                    energy += (i64::from(pixel[channel]) - i64::from(next[channel])).pow(2) as u64;
                }
            }
        }
    }
    energy
}

/// Export the client image when a capture directory is requested for visual verification.
async fn capture(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    directory: Option<&Path>,
    name: &str,
) -> Result<()> {
    let Some(directory) = directory else {
        return Ok(());
    };
    let image = native_image(handle, app, 220).await?;
    fs::create_dir_all(directory)?;
    image.save(directory.join(name))?;
    Ok(())
}

/// Sample the pixels between both logical carets, where only the travelling cursor should change.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_settings_cursor_travels_between_regions() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    // Slow the standard fluid preset so there is a wide sampling window for the intermediate frame.
    fs::write(
        project.join("cursor-effects.toml"),
        "[stages.prepare]\nduration_ms = 0\n[stages.travel]\nresponse_ms = 600\n",
    )?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            "profile".into(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.cursor.update(cx, |cursor, cx| {
                    cursor.select_effect(nanobug::animation::cursor::Effect::Fluid, w, cx)
                });
                ws.open_settings(w, cx);
                browse_to(ws, "core.vim.display", w, cx)?;
                keys(ws, &["tab", "j", "j", "tab"], w, cx)
            })??;
            app.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            let mut missing = Vec::new();
            for (key, route) in [
                (Some("tab"), "tree → form"),
                (Some("enter"), "form → choices"),
                (Some("escape"), "choices → form"),
                (None, "click form → choices"),
                (None, "click choices → form"),
                (Some("tab"), "form → tree"),
            ] {
                let (left, right, top, bottom) =
                    handle.update(app, |ws, w, cx| -> Result<_> {
                        let (x0, y0, ..) = ws.caret();
                        if let Some(key) = key {
                            keys(ws, &[key], w, cx)?;
                        } else {
                            let viewport = ws
                                .settings
                                .as_ref()
                                .context("settings")?
                                .cursor_viewport(ws.settings_area());
                            let position = gpui::point(
                                viewport.clip(ws.metrics).right() - px(ws.metrics.cw * 2.),
                                ws.metrics.at(x0, y0 + 0.5).y,
                            );
                            ws.mouse_down(
                                &MouseDownEvent {
                                    position,
                                    button: MouseButton::Left,
                                    click_count: 1,
                                    ..Default::default()
                                },
                                w,
                                cx,
                            );
                        }
                        let (x1, y1, _, _, visible) = ws.caret();
                        ensure!(
                            visible && (x1 - x0).abs() > 5.,
                            "expected two visible positions for {route}"
                        );
                        let device =
                            |p: gpui::Pixels| (f32::from(p) * w.scale_factor()).round() as u32;
                        let span = (x1 - x0).abs();
                        let start = ws.metrics.at(x0.min(x1) + span * 0.15, y0.min(y1) - 0.5);
                        let end = ws.metrics.at(x0.max(x1) - span * 0.15, y0.max(y1) + 1.5);
                        Ok((
                            device(start.x),
                            device(end.x),
                            device(start.y),
                            device(end.y),
                        ))
                    })??;
                let moving = native_image(handle, app, 120).await?;
                let settled = native_image(handle, app, 850).await?;
                let mut changed = 0;
                for y in top..bottom {
                    for x in left..right {
                        let during = moving[(x, y)];
                        let after = settled[(x, y)];
                        if (0..3).any(|channel| during[channel].abs_diff(after[channel]) > 40) {
                            changed += 1;
                        }
                    }
                }
                if changed < 6 {
                    missing.push((route, changed));
                }
            }
            ensure!(
                missing.is_empty(),
                "no visible cursor between endpoints: {missing:?}"
            );
            Ok(())
        },
    )
}

/// Check independent pane frames, sharp project tabs and real pointer routing through the selector.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_settings_floating_selector_keeps_form_and_tracks_cursor() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("nanobug");
    fs::create_dir_all(&project)?;
    fs::write(project.join("main.rs"), "fn main() {}\n")?;
    let profile = temp.path().join("profile");
    fs::create_dir(&profile)?;
    if let Some(index) = std::env::var_os("NANOBUG_SETTINGS_TEST_INDEX") {
        fs::copy(index, profile.join("installed.json"))?;
    }
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            profile.into_os_string(),
            "--no-plugins".into(),
        ],
        temp.path(),
    )?;
    let path = temp.path().join("settings.toml");
    fs::write(
        &path,
        "[vim.options.window]\nnumber = true\nrelativenumber = false\n",
    )?;
    let output = std::env::var_os("NANOBUG_SETTINGS_CAPTURE").map(PathBuf::from);
    let previous = i18n::locale();
    i18n::set_locale(Locale::SimplifiedChinese);
    let result = native_test::run_async_visible(
        project,
        options,
        move |ws| {
            ws.appearance_settings_path = Some(path.clone());
            ws.vim_settings_path = Some(path);
            ws.load_vim_config();
        },
        async move |handle, app| {
            let _temp = temp;
            app.update_window(handle.into(), |_, win, _| {
                win.resize(size(px(1440.), px(900.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            let (tab_sample, scale) = handle.update(app, |ws, w, cx| -> Result<_> {
                let mut appearance = ws.appearance;
                appearance.zoom = 1.35;
                ws.apply_appearance(appearance, w, cx);
                ws.execute_ex_input("edit main.rs", "settings QA", 1, false, w, cx);
                let (_, tab) = ws
                    .tabs
                    .click_targets(ws.tab_metrics())
                    .next()
                    .context("visible project tab")?;
                let scale = w.scale_factor();
                // Stay inside the selected tab's fill so only its lettering contributes edges.
                let sample = (
                    ((f32::from(tab.left()) + ws.metrics.cw) * scale).ceil() as u32,
                    ((f32::from(tab.top()) + ws.metrics.lh * 0.2) * scale).ceil() as u32,
                    ((f32::from(tab.size.width) - 2. * ws.metrics.cw) * scale).floor() as u32,
                    (ws.metrics.lh * 0.6 * scale).floor() as u32,
                );
                Ok((sample, scale))
            })??;
            let workspace_image = native_image(handle, app, 220).await?;
            let background_sample = (workspace_image.width() - 3, 2);
            let background_color = workspace_image[background_sample];
            let (wrap_row, labels, settings_samples) =
                handle.update(app, |ws, w, cx| -> Result<_> {
                    keys(ws, &["space", ","], w, cx)?;
                    browse_to(ws, "core.vim.display", w, cx)?;
                    let (tree_x, _, _, insert, visible) = ws.caret();
                    ensure!(visible && !insert, "tree needs a navigation cursor");
                    keys(ws, &["tab", "j", "j"], w, cx)?;
                    let (x, y, _, insert, visible) = ws.caret();
                    ensure!(visible && !insert && x > tree_x && !ws.accepts_native_text());
                    let settings = ws.settings.as_ref().context("settings")?;
                    ensure!(settings.selected_field_id() == Some("wrap"));
                    let panes = settings.layers(ws.settings_area(), ws.metrics);
                    ensure!(ws.settings_area() == ws.layout.visible_region(ws.layout.pane_area()));
                    ensure!(panes[0].bounds.right() < panes[1].bounds.left());
                    ensure!(panes[0].bounds.top() == panes[1].bounds.top());
                    ensure!(panes[0].bounds.bottom() == panes[1].bounds.bottom());
                    let form = panes[3].clip.context("form viewport")?;
                    // Sample text on the left of the controls, from the next field through the value legend.
                    let scale = w.scale_factor();
                    let sample = (
                        ((f32::from(form.left()) + 2. * ws.metrics.cw) * scale).ceil() as u32,
                        (f32::from(ws.metrics.at(0., y + 1.).y) * scale).ceil() as u32,
                        (16. * ws.metrics.cw * scale).floor() as u32,
                        (3. * ws.metrics.lh * scale).floor() as u32,
                    );
                    let area = ws.settings_area();
                    let samples = [(area.w - 2, 2), (2, area.h - 3)].map(|(col, row)| {
                        let p = ws
                            .metrics
                            .at((area.x + col) as f32, (area.y + row) as f32 + 0.5);
                        (
                            (f32::from(p.x) * scale) as u32,
                            (f32::from(p.y) * scale) as u32,
                        )
                    });
                    Ok((y, sample, samples))
                })??;
            let closed = native_image(handle, app, 220).await?;
            for sample in settings_samples {
                ensure!(
                    closed[sample] == background_color,
                    "settings blank {:?} must keep the shared window background {background_color:?}",
                    closed[sample]
                );
            }
            ensure!(
                closed[background_sample] == background_color,
                "opening settings must preserve the window background"
            );
            let (tab_x, tab_y, tab_width, tab_height) = tab_sample;
            let sharp_tab =
                image::imageops::crop_imm(&workspace_image, tab_x, tab_y, tab_width, tab_height)
                    .to_image();
            let settings_tab =
                image::imageops::crop_imm(&closed, tab_x, tab_y, tab_width, tab_height).to_image();
            let sharp_energy = edge_energy(&sharp_tab);
            let settings_energy = edge_energy(&settings_tab);
            ensure!(
                sharp_energy > 0 && settings_energy * 10 >= sharp_energy * 9,
                "project tabs must remain sharp: {sharp_energy} -> {settings_energy}"
            );
            let selector_sample = handle.update(app, |ws, w, cx| -> Result<_> {
                keys(ws, &["enter"], w, cx)?;
                let (_, y, _, insert, visible) = ws.caret();
                ensure!(visible && !insert && y > wrap_row && !ws.accepts_native_text());
                let (_, layers) = ws
                    .settings
                    .as_ref()
                    .context("settings selector")?
                    .selector_layers(ws.settings_area(), ws.metrics)
                    .context("selector layers")?;
                let options = layers[1].clip.context("selector options clip")?;
                Ok((
                    (f32::from(options.left()) * scale).ceil() as u32,
                    (f32::from(options.top()) * scale).ceil() as u32,
                    (f32::from(options.size.width) * scale).floor() as u32,
                    (f32::from(options.size.height) * scale).floor() as u32,
                ))
            })??;
            let opened = native_image(handle, app, 220).await?;
            if let Some(directory) = &output {
                fs::create_dir_all(directory)?;
                workspace_image.save(directory.join("settings-background-before.png"))?;
                closed.save(directory.join("settings-background-panes.png"))?;
                closed.save(directory.join("settings-switches-zh.png"))?;
                opened.save(directory.join("settings-floating-selector-zh.png"))?;
            }
            let (x, y, width, height) = labels;
            let before = image::imageops::crop_imm(&closed, x, y, width, height).to_image();
            let after = image::imageops::crop_imm(&opened, x, y, width, height).to_image();
            ensure!(
                before == after,
                "opening selector moved or obscured the field labels"
            );
            ensure!(
                before.pixels().any(|p| p != before.get_pixel(0, 0)),
                "sampled area must contain the painted field and legend"
            );
            let (x, y, width, height) = selector_sample;
            let options = image::imageops::crop_imm(&opened, x, y, width, height).to_image();
            for (name, crop) in [("field labels", &before), ("selector choices", &options)] {
                let softened = image::imageops::blur(crop, 2. * scale);
                ensure!(
                    edge_energy(crop) > edge_energy(&softened) * 3,
                    "settings {name} must retain sharp text and selection edges"
                );
            }
            let border = handle.update(app, |ws, _, _| MouseDownEvent {
                position: ws.metrics.at(ws.caret().0 + 2.5, wrap_row + 1.5),
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            })?;
            app.update_window(handle.into(), |_, w, cx| {
                w.dispatch_event(PlatformInput::MouseDown(border), cx);
            })?;
            let click = handle.update(app, |ws, w, cx| -> Result<_> {
                let old = ws.caret().1;
                ensure!(
                    old > wrap_row + 1. && !ws.accepts_native_text(),
                    "menu border activated the text width behind it"
                );
                keys(ws, &["j"], w, cx)?;
                let (x, y, _, insert, visible) = ws.caret();
                ensure!(visible && !insert && (y - old - 1.).abs() < 0.01);
                Ok(MouseDownEvent {
                    position: ws.metrics.at(x + 1.5, y + 1.5),
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                })
            })??;
            app.update_window(handle.into(), |_, w, cx| {
                w.draw(cx).clear(cx);
                w.dispatch_event(PlatformInput::MouseDown(click), cx);
            })?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let settings = ws.settings.as_ref().context("settings after choice")?;
                ensure!(settings.selected_field_id() == Some("wrap") && ws.caret().1 == wrap_row);
                let plan = settings.plan(Action::Apply);
                ensure!(
                    plan.len() == 1 && plan[0].1 == [("wrap".into(), json!("off"))],
                    "native click must select the overlay option: {plan:?}"
                );
                keys(ws, &["j", "enter"], w, cx)?;
                let (_, y, _, insert, visible) = ws.caret();
                ensure!(visible && insert && y == wrap_row + 1. && ws.accepts_native_text());
                keys(ws, &["escape", "escape"], w, cx)?;
                ensure!(ws.settings.is_none());
                Ok(())
            })??;
            let restored = native_image(handle, app, 220).await?;
            let restored_tab =
                image::imageops::crop_imm(&restored, tab_x, tab_y, tab_width, tab_height)
                    .to_image();
            ensure!(
                restored_tab == sharp_tab,
                "closing settings must restore sharp project lettering"
            );
            ensure!(
                restored[background_sample] == background_color,
                "closing settings must preserve the shared window background"
            );
            if let Some(directory) = &output {
                restored.save(directory.join("settings-background-closed.png"))?;
            }
            Ok(())
        },
    );
    i18n::set_locale(previous);
    result
}

/// Exercise all five actions across independent pages and observe their actual portable values.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_settings_five_actions_edit_real_pages() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("nanobug");
    fs::create_dir_all(project.join("src"))?;
    fs::write(
        project.join("src/main.rs"),
        "fn main() {\n    println!(\"Nanobug\");\n}\n",
    )?;
    fs::write(
        project.join("Cargo.toml"),
        "[package]\nname = 'nanobug'\nversion = '0.1.0'\n",
    )?;
    let profile = temp.path().join("profile");
    fs::create_dir_all(&profile)?;
    // An optional installed index supplies real catalog rows for visual QA without running workers.
    if let Some(index) = std::env::var_os("NANOBUG_SETTINGS_TEST_INDEX") {
        fs::copy(index, profile.join("installed.json"))?;
    }
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            profile.into_os_string(),
            "--no-plugins".into(),
        ],
        temp.path(),
    )?;
    let persistent = temp.path().join("settings.toml");
    let initial = "[vim.options.buffer]\nshiftwidth = 8\n";
    fs::write(&persistent, initial)?;
    let path = persistent.clone();
    let output = std::env::var_os("NANOBUG_SETTINGS_CAPTURE").map(PathBuf::from);
    let original_locale = i18n::locale();
    i18n::set_locale(Locale::SimplifiedChinese);
    let result = native_test::run_async_visible(
        project,
        options,
        move |ws| {
            ws.appearance_settings_path = Some(path.clone());
            ws.vim_settings_path = Some(path);
            ws.load_vim_config();
        },
        async move |handle, app| {
            let _temp = temp;
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(1440.), px(900.))))?;
            app.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            handle.update(app, |ws, win, cx| -> Result<()> {
                let mut appearance = ws.appearance;
                appearance.zoom = 1.35;
                ws.apply_appearance(appearance, win, cx);
                ws.execute_ex_input("edit src/main.rs", "settings QA", 1, false, win, cx);
                let start = ws.projects.add_start();
                ws.projects.select(start);
                ws.sync(win, cx);
                keys(ws, &["c"], win, cx)?;
                ensure!(ws.settings.is_some(), "launcher c must open settings");
                let hints = ws.footer_panel.read(cx).row_labels(0).join("");
                ensure!(hints.contains(&ws.settings_hint(ws.settings.as_ref().unwrap())));
                click_button(ws, "settings.cancel", win, cx)?;
                ensure!(ws.settings.is_none(), "mouse cancel failed");
                ws.projects.select(0);
                ws.sync(win, cx);
                ws.click_activity_for_test(3, win, cx)?;
                ensure!(ws.settings.is_some(), "settings activity opens both panes");
                ws.click_activity_for_test(3, win, cx)?;
                ensure!(
                    ws.settings.is_some(),
                    "reselecting settings must keep it open"
                );
                keys(ws, &["alt-k"], win, cx)?;
                ensure!(ws.settings.is_some(), "first tab has no previous project");
                keys(ws, &["tab", "j", "j"], win, cx)?;
                ensure!(ws.input_mappings.options().preference("expandtab")? == true);
                Ok(())
            })??;
            capture(
                handle,
                app,
                output.as_deref(),
                "settings-tab-default-zh.png",
            )
            .await?;
            handle.update(app, |ws, win, cx| -> Result<()> {
                ws.click_activity_for_test(0, win, cx)?;
                ensure!(
                    ws.settings.is_none(),
                    "clean settings allow switching to files"
                );
                keys(ws, &["space", ",", "tab", "j", "enter"], win, cx)?;
                ensure!(
                    ws.settings.is_some() && ws.accepts_native_text(),
                    "numeric editor must receive IME"
                );
                ws.replace_and_mark_text_in_range(None, "２", Some(1..1), win, cx);
                ensure!(ws.marked_text_range(win, cx).is_some(), "preedit missing");
                ws.replace_text_in_range(None, "10000", win, cx);
                keys(ws, &["enter"], win, cx)?;
                ensure!(ws.accepts_native_text(), "invalid width left input");
                keys(ws, &["ctrl-a"], win, cx)?;
                ws.replace_text_in_range(None, "2", win, cx);
                keys(ws, &["enter", "j", "space", "k"], win, cx)?;
                ensure!(
                    !ws.accepts_native_text(),
                    "navigation must exit native input immediately"
                );
                ws.click_activity_for_test(0, win, cx)?;
                ensure!(ws.settings.is_some(), "switching must preserve the draft");
                keys(ws, &["alt-l"], win, cx)?;
                ensure!(ws.projects.selected == 0 && ws.settings.is_some());
                let changes = ws.settings.as_ref().unwrap().plan(Action::Apply);
                ensure!(
                    changes.len() == 1 && changes[0].1.len() == 2,
                    "two draft indentation settings expected: {changes:?}"
                );
                Ok(())
            })??;
            capture(handle, app, output.as_deref(), "settings-indent-zh.png").await?;
            handle.update(app, |ws, win, cx| -> Result<()> {
                keys(ws, &["tab", "j", "tab", "space", "a"], win, cx)?;
                ensure!(
                    ws.input_mappings.options().preference("number")? == false,
                    "apply displayed page"
                );
                ensure!(
                    ws.input_mappings.options().preference("shiftwidth")? == 8,
                    "indentation draft applied from another page"
                );
                keys(ws, &["tab", "k"], win, cx)?;
                click_button(ws, "settings.apply", win, cx)?;
                ensure!(ws.input_mappings.options().preference("shiftwidth")? == 2);
                ensure!(ws.input_mappings.options().preference("expandtab")? == false);
                keys(ws, &["d", "a"], win, cx)?;
                ensure!(
                    ws.input_mappings.options().preference("shiftwidth")? == 4
                        && ws.input_mappings.options().preference("expandtab")? == true,
                    "reset must use system default"
                );
                keys(ws, &["r", "a"], win, cx)?;
                ensure!(
                    ws.input_mappings.options().preference("shiftwidth")? == 8,
                    "restore must use opening value"
                );
                click_button(ws, "settings.cancel", win, cx)?;
                ensure!(
                    ws.settings.is_none()
                        && ws.input_mappings.options().preference("number")? == true
                );
                ensure!(
                    fs::read_to_string(&persistent)? == initial,
                    "cancel must restore applied pages on disk"
                );
                keys(
                    ws,
                    &[
                        "space", ",", "tab", "j", "j", "space", "tab", "j", "tab", "space", "o",
                    ],
                    win,
                    cx,
                )?;
                ensure!(ws.settings.is_none(), "confirm must close");
                ensure!(ws.input_mappings.options().preference("expandtab")? == false);
                ensure!(ws.input_mappings.options().preference("number")? == false);
                let saved = fs::read_to_string(&persistent)?;
                ensure!(saved.contains("expandtab = false") && saved.contains("number = false"));
                keys(ws, &["space", ","], win, cx)?;
                browse_to(ws, "core.highlight.Comment", win, cx)?;
                ensure!(
                    ws.settings.as_ref().unwrap().selected_page_id() == "core.highlight.Comment"
                );
                keys(
                    ws,
                    &[
                        "tab", "j", "j", "enter", "space", "j", "space", "enter", "enter", "j",
                    ],
                    win,
                    cx,
                )?;
                ensure!(ws.settings.as_ref().unwrap().selected_field_id() == Some("decorations"));
                Ok(())
            })??;
            capture(handle, app, output.as_deref(), "settings-highlight-zh.png").await?;
            handle.update(app, |ws, win, cx| -> Result<()> {
                keys(ws, &["enter"], win, cx)?;
                let changes = ws.settings.as_ref().unwrap().plan(Action::Apply);
                ensure!(
                    changes.len() == 1
                        && changes[0].0.id == "core.highlight.Comment"
                        && changes[0].1[0].1 == json!(["bold", "italic"]),
                    "multi-select changed {changes:?}"
                );
                keys(ws, &["a"], win, cx)?;
                let attributes = ws
                    .input_mappings
                    .highlight_override("Comment")
                    .context("applied style")?
                    .attributes;
                ensure!(attributes.bold && attributes.italic);
                keys(ws, &["tab"], win, cx)?;
                browse_to(ws, "core.highlight.DocComment", win, cx)?;
                let child = ws
                    .input_mappings
                    .highlight_style("DocComment")
                    .context("child style")?;
                ensure!(child.attributes.bold && child.attributes.italic);
                keys(ws, &["tab", "j", "j", "j"], win, cx)?;
                ensure!(ws.settings.as_ref().unwrap().selected_field_id() == Some("foreground"));
                keys(ws, &["enter"], win, cx)?;
                ws.replace_text_in_range(None, "#12ab34", win, cx);
                keys(ws, &["enter", "a"], win, cx)?;
                ensure!(
                    ws.input_mappings
                        .highlight_style("@comment.documentation")
                        .unwrap()
                        .foreground
                        == Some(0x12ab34)
                );
                ensure!(fs::read_to_string(&persistent)?.contains("#12ab34"));
                Ok(())
            })??;
            capture(
                handle,
                app,
                output.as_deref(),
                "settings-syntax-color-zh.png",
            )
            .await?;
            handle.update(app, |ws, win, cx| -> Result<()> {
                keys(ws, &["escape"], win, cx)?;
                ensure!(
                    ws.input_mappings
                        .highlight_foreground("DocComment")
                        .is_none()
                );
                ensure!(ws.input_mappings.highlight_override("Comment").is_none());
                i18n::set_locale(Locale::English);
                keys(ws, &["space", ","], win, cx)?;
                ensure!(ws.settings.is_some());
                Ok(())
            })??;
            let click = handle.update(app, |ws, _, _| button_event(ws, "settings.cancel"))??;
            app.update_window(handle.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                window.dispatch_event(PlatformInput::MouseDown(click), cx);
            })?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(
                    ws.settings.is_none(),
                    "English cancel blocked by native scrim hit testing"
                );
                Ok(())
            })??;
            Ok(())
        },
    );
    i18n::set_locale(original_locale);
    result
}

/// A real language-plugin catalog and project TOML participate in the same Cancel as core settings.
#[test]
#[ignore = "requires Windows DirectX and an installed Rust language plugin index"]
fn native_settings_rust_scan_applies_and_rolls_back() -> Result<()> {
    let sandbox = tempfile::tempdir()?;
    let root = sandbox.path().join("nanobug");
    let scan = root.join(".nb/plugin-setting/rust.toml");
    fs::create_dir_all(scan.parent().unwrap())?;
    let opening = "# QA workspace\nexcludeDirs = [\"test-output\"] # keep\n";
    fs::write(&scan, opening)?;
    fs::write(
        root.join("main.rs"),
        "fn main() {\n    println!(\"Nanobug\");\n}\n",
    )?;
    let profile = sandbox.path().join("profile");
    fs::create_dir_all(&profile)?;
    let index = std::env::var_os("NANOBUG_SETTINGS_TEST_INDEX")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("NANOBUG_WORKSPACE_DIR")).join("dist/plugins/installed.json")
        });
    fs::copy(&index, profile.join("installed.json"))
        .with_context(|| format!("Supply a Rust plugin index at {}", index.display()))?;
    let opts = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            profile.into_os_string(),
            "--no-plugins".into(),
        ],
        sandbox.path(),
    )?;
    let path = sandbox.path().join("settings.toml");
    let initialized = path.clone();
    fs::write(&path, "# opening\n")?;
    let output = std::env::var_os("NANOBUG_SETTINGS_CAPTURE").map(PathBuf::from);
    let original_locale = i18n::locale();
    i18n::set_locale(Locale::SimplifiedChinese);
    let result = native_test::run_async_visible(
        root,
        opts,
        move |ws| {
            ws.appearance_settings_path = Some(initialized.clone());
            ws.vim_settings_path = Some(initialized);
        },
        async move |handle, app| {
            let _sandbox = sandbox;
            app.update_window(handle.into(), |_, window, _| {
                window.resize(size(px(1440.), px(900.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let mut appearance = ws.appearance;
                appearance.zoom = 1.25;
                ws.apply_appearance(appearance, w, cx);
                ws.execute_ex_input("edit main.rs", "settings QA", 1, false, w, cx);
                keys(ws, &["space", ",", "tab", "j", "j", "space", "tab"], w, cx)
            })??;
            let deadline = std::time::Instant::now() + Duration::from_secs(8);
            let page = loop {
                let found = handle.update(app, |ws, _, _| {
                    ws.settings.as_ref().and_then(|settings| {
                        settings
                            .pages()
                            .find(|p| {
                                p.id.ends_with(".scan") && p.path.iter().any(|part| part == "Rust")
                            })
                            .map(|p| p.id.clone())
                    })
                })?;
                if let Some(page) = found {
                    break page;
                }
                ensure!(
                    std::time::Instant::now() < deadline,
                    "Rust scan page unavailable in installed index"
                );
                app.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
            };
            handle.update(app, |ws, w, cx| -> Result<()> {
                browse_to(ws, &page, w, cx)?;
                keys(ws, &["tab", "enter"], w, cx)?;
                ensure!(ws.accepts_native_text());
                ws.replace_text_in_range(None, r#"["test-output","generated"]"#, w, cx);
                keys(ws, &["enter"], w, cx)
            })??;
            capture(handle, app, output.as_deref(), "settings-rust-zh.png").await?;
            handle.update(app, |ws, w, cx| click_button(ws, "settings.apply", w, cx))??;
            wait_for_write(handle, app).await?;
            let applied: toml::Value = toml::from_str(&fs::read_to_string(&scan)?)?;
            let expected = vec![
                toml::Value::from("test-output"),
                toml::Value::from("generated"),
            ];
            ensure!(
                applied["excludeDirs"].as_array() == Some(&expected),
                "wrong project scan exclusions: {applied}"
            );
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    ws.settings.is_some()
                        && ws.input_mappings.options().preference("expandtab")? == true
                );
                keys(ws, &["tab"], w, cx)?;
                browse_to(ws, "core.vim.indent", w, cx)?;
                keys(ws, &["a"], w, cx)?;
                ensure!(ws.input_mappings.options().preference("expandtab")? == false);
                keys(ws, &["escape"], w, cx)
            })??;
            wait_for_write(handle, app).await?;
            ensure!(
                fs::read_to_string(&scan)? == opening,
                "plugin rollback changed project TOML"
            );
            ensure!(
                fs::read_to_string(&path)? == "# opening\n",
                "core rollback changed disk baseline"
            );
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(
                    ws.settings.is_none()
                        && ws.input_mappings.options().preference("expandtab")? == true
                );
                Ok(())
            })??;
            Ok(())
        },
    );
    i18n::set_locale(original_locale);
    result
}

/// Edit actual module rules through native keys, rejecting bad scripts and restoring applied changes on Cancel.
#[test]
#[ignore = "requires Windows DirectX and an installed plugin index"]
fn native_settings_plugin_rules_edit_validate_and_roll_back() -> Result<()> {
    use crate::grid::windows::settings::CursorRegion;
    use nanobug::plugins::session::Config;

    let sandbox = tempfile::tempdir()?;
    let root = sandbox.path().join("project");
    fs::create_dir(&root)?;
    let editor_source = (0..240)
        .map(|line| format!("// covered editor row {line}\n"))
        .collect::<String>();
    fs::write(root.join("main.rs"), editor_source + "fn main() {}\n")?;
    let configuration = root.join(".nb/plugins.json");
    let profile = sandbox.path().join("profile");
    fs::create_dir(&profile)?;
    let index = std::env::var_os("NANOBUG_SETTINGS_TEST_INDEX")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("NANOBUG_WORKSPACE_DIR")).join("dist/plugins/installed.json")
        });
    fs::copy(&index, profile.join("installed.json"))
        .with_context(|| format!("Supply an installed plugin index at {}", index.display()))?;
    let options = Options::take(
        &mut vec![
            "--plugin-profile".into(),
            profile.into_os_string(),
            "--no-plugins".into(),
        ],
        sandbox.path(),
    )?;
    let output = std::env::var_os("NANOBUG_SETTINGS_CAPTURE").map(PathBuf::from);
    let original_locale = i18n::locale();
    i18n::set_locale(Locale::SimplifiedChinese);
    let result = native_test::run_async_visible(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let _sandbox = sandbox;
            app.update_window(handle.into(), |_, win, _| {
                win.resize(size(px(1440.), px(900.)))
            })?;
            app.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            handle.update(app, |ws, win, cx| -> Result<()> {
                ws.execute_ex_input("edit main.rs", "settings rules QA", 1, false, win, cx);
                keys(ws, &["5", "0", "j", "z", "z", "space", ","], win, cx)
            })??;
            let page = wait_for_rule_page(handle, app).await?;
            let (owner, module) = page
                .strip_prefix("plugin.")
                .unwrap()
                .split_once(".rules.project.")
                .unwrap();
            let read_rule = || -> Result<Option<nanobug::plugins::session::Rule>> {
                if !configuration.exists() {
                    return Ok(None);
                }
                let config: Config = serde_json::from_slice(&fs::read(&configuration)?)?;
                Ok(config
                    .plugin(owner)
                    .and_then(|plugin| plugin.rules.get(module))
                    .cloned())
            };
            let source = "// 中文加载条件\n    return true;";
            handle.update(app, |ws, win, cx| -> Result<()> {
                browse_to(ws, &page, win, cx)?;
                keys(
                    ws,
                    &["tab", "enter", "end", "enter", "j", "enter", "ctrl-a"],
                    win,
                    cx,
                )?;
                ensure!(
                    ws.accepts_native_text(),
                    "code editor must own native text input"
                );
                ws.replace_and_mark_text_in_range(None, "中文", Some(2..2), win, cx);
                ensure!(
                    ws.marked_text_range(win, cx).is_some(),
                    "code preedit missing"
                );
                ws.replace_text_in_range(None, "// 中文加载条件", win, cx);
                keys(ws, &["enter", "tab"], win, cx)?;
                ws.replace_text_in_range(None, "return true;", win, cx);
                keys(ws, &["ctrl-enter", "k"], win, cx)?;
                ensure!(
                    !ws.accepts_native_text(),
                    "Ctrl+Enter must leave native input"
                );
                ensure!(
                    ws.settings.as_ref().unwrap().selected_field_id() == Some("mode"),
                    "first navigation key after code editing was lost"
                );
                keys(ws, &["j", "enter", "ctrl-a"], win, cx)?;
                ws.replace_text_in_range(None, "discard this edit", win, cx);
                keys(ws, &["escape"], win, cx)?;
                let plan = ws.settings.as_ref().unwrap().plan(Action::Apply);
                ensure!(
                    plan.len() == 1
                        && plan[0]
                            .1
                            .iter()
                            .any(|(id, value)| id == "script" && value == source),
                    "multiline code or Esc rollback was lost: {plan:?}"
                );
                Ok(())
            })??;
            let (code_frame, code_body, editor_scroll, click) =
                handle.update(app, |ws, _, _| {
                    let (_, code) = ws
                        .settings
                        .as_ref()
                        .unwrap()
                        .code_window(ws.settings_area())
                        .context("JavaScript child window")?;
                    let bounds = code.bounds();
                    let body = code.body();
                    ensure!(
                        body.x > bounds.x
                            && body.y > bounds.y
                            && body.x + body.w < bounds.x + bounds.w
                            && body.y + body.h < bounds.y + bounds.h,
                        "code viewport must remain inside all four borders"
                    );
                    let editor_scroll = ws.projects.active().editor.buffer().scroll.y().target();
                    ensure!(
                        editor_scroll > 0,
                        "covered editor must be scrollable in both directions"
                    );
                    Ok((
                        bounds,
                        body,
                        editor_scroll,
                        MouseDownEvent {
                            position: ws.metrics.at(body.x as f32 + 3.5, body.y as f32 + 0.5),
                            button: MouseButton::Left,
                            click_count: 1,
                            ..Default::default()
                        },
                    ))
                })??;
            app.update_window(handle.into(), |_, win, cx| {
                win.draw(cx).clear(cx);
                win.dispatch_event(PlatformInput::MouseDown(click), cx);
            })?;
            handle.update(app, |ws, _, _| -> Result<()> {
                let settings = ws.settings.as_ref().unwrap();
                ensure!(
                    ws.accepts_native_text() && settings.cursor_region() == CursorRegion::Code,
                    "click inside the child window must enter its code editor"
                );
                ensure!(
                    settings
                        .cursor_viewport(ws.settings_area())
                        .clip(ws.metrics)
                        == code_body.pixels(ws.metrics),
                    "code cursor effects must clip to the child body"
                );
                Ok(())
            })??;
            capture(
                handle,
                app,
                output.as_deref(),
                "settings-plugin-rules-zh.png",
            )
            .await?;
            // A long draft scrolls only its child body; its border and the covered editor stay fixed.
            let long_source = (0..160)
                .map(|line| format!("// JavaScript rule row {line}\n"))
                .collect::<String>()
                + "return true;";
            let last_scroll = long_source.lines().count().saturating_sub(code_body.h);
            handle.update(app, |ws, win, cx| -> Result<()> {
                // Paste above the return line so there is room to animate the
                // caret margin. At EOF the sole visible top row is last_scroll.
                let (prefix, last) = long_source.rsplit_once('\n').unwrap();
                keys(ws, &["ctrl-a"], win, cx)?;
                ws.replace_text_in_range(None, &format!("\n{last}"), win, cx);
                keys(ws, &["up"], win, cx)?;
                ws.replace_text_in_range(None, prefix, win, cx);
                let settings = ws.settings.as_ref().unwrap();
                let (_, code) = settings.code_window(ws.settings_area()).unwrap();
                ensure!(
                    code.bounds() == code_frame && code.body() == code_body,
                    "long code moved the fixed child border"
                );
                let viewport = settings.cursor_viewport(ws.settings_area());
                ensure!(
                    last_scroll > 0 && viewport.scroll.y().target() == last_scroll,
                    "native paste must reveal the final code line"
                );
                ensure!(
                    viewport.scroll.is_active(),
                    "code reveal must animate smoothly"
                );
                Ok(())
            })??;
            wait_for_code_scroll(handle, app).await?;
            handle.update(app, |ws, win, cx| -> Result<()> {
                // A complete replacement still has to reveal the final line.
                keys(ws, &["ctrl-a"], win, cx)?;
                ws.replace_text_in_range(None, &long_source, win, cx);
                let settings = ws.settings.as_ref().unwrap();
                let viewport = settings.cursor_viewport(ws.settings_area());
                ensure!(viewport.scroll.y().target() == last_scroll);
                let (_, y) = settings
                    .caret(ws.settings_area(), &ws.spacing)
                    .context("last code line caret after scrolling")?;
                ensure!(
                    (y - (code_body.y + code_body.h - 1) as f32).abs() < 0.01,
                    "last line must align with the final visible child row"
                );
                Ok(())
            })??;
            capture(
                handle,
                app,
                output.as_deref(),
                "settings-plugin-rules-scrolled-zh.png",
            )
            .await?;
            handle.update(app, |ws, win, cx| -> Result<()> {
                let position = code_body.pixels(ws.metrics).center();
                for (delta, expected) in [
                    (-500., last_scroll),
                    (-1., last_scroll),
                    (3., last_scroll - 3),
                    (500., 0),
                    (1., 0),
                ] {
                    ws.scroll(
                        &ScrollEvent {
                            position,
                            delta: ScrollDelta::Lines(point(0., delta)),
                            ..Default::default()
                        },
                        win,
                        cx,
                    );
                    let settings = ws.settings.as_ref().unwrap();
                    let (_, code) = settings.code_window(ws.settings_area()).unwrap();
                    ensure!(
                        settings
                            .cursor_viewport(ws.settings_area())
                            .scroll
                            .y()
                            .target()
                            == expected,
                        "code wheel did not reverse or stop at its own boundary"
                    );
                    ensure!(
                        code.bounds() == code_frame && code.body() == code_body,
                        "code wheel moved the child frame"
                    );
                    ensure!(
                        ws.projects.active().editor.buffer().scroll.y().target() == editor_scroll,
                        "code wheel escaped into the covered editor"
                    );
                }
                Ok(())
            })??;
            wait_for_code_scroll(handle, app).await?;
            handle.update(app, |ws, win, cx| -> Result<()> {
                keys(ws, &["ctrl-a"], win, cx)?;
                ws.replace_text_in_range(None, source, win, cx);
                keys(ws, &["ctrl-enter"], win, cx)
            })??;
            handle.update(app, |ws, win, cx| {
                click_button(ws, "settings.apply", win, cx)
            })??;
            wait_for_write(handle, app).await?;
            ensure!(
                read_rule()? == Some(nanobug::plugins::session::Rule::Script(source.into())),
                "Apply did not persist native code input"
            );

            handle.update(app, |ws, win, cx| -> Result<()> {
                keys(ws, &["enter", "ctrl-a"], win, cx)?;
                ws.replace_text_in_range(None, "return (", win, cx);
                keys(ws, &["ctrl-enter"], win, cx)?;
                click_button(ws, "settings.apply", win, cx)
            })??;
            wait_for_write(handle, app).await?;
            ensure!(
                read_rule()? == Some(nanobug::plugins::session::Rule::Script(source.into())),
                "invalid code changed the saved rule"
            );
            handle.update(app, |ws, win, cx| -> Result<()> {
                ensure!(ws.settings.is_some(), "invalid rule closed settings");
                ensure!(
                    !ws.settings.as_ref().unwrap().plan(Action::Apply).is_empty(),
                    "invalid draft was acknowledged as saved"
                );
                keys(ws, &["enter", "ctrl-a"], win, cx)?;
                ws.replace_text_in_range(None, "// 第二次应用\r\nreturn false;", win, cx);
                keys(ws, &["ctrl-enter"], win, cx)?;
                click_button(ws, "settings.apply", win, cx)
            })??;
            wait_for_write(handle, app).await?;
            ensure!(
                read_rule()?
                    == Some(nanobug::plugins::session::Rule::Script(
                        "// 第二次应用\nreturn false;".into()
                    )),
                "repeat Apply or newline normalization failed"
            );
            handle.update(app, |ws, win, cx| {
                click_button(ws, "settings.cancel", win, cx)
            })??;
            wait_for_write(handle, app).await?;
            ensure!(
                read_rule()?.is_none(),
                "Cancel must restore inherited rules after repeated Apply"
            );

            handle.update(app, |ws, win, cx| -> Result<()> {
                ensure!(ws.settings.is_none(), "Cancel left settings open");
                i18n::set_locale(Locale::English);
                ws.open_settings(win, cx);
                Ok(())
            })??;
            let reopened = wait_for_rule_page(handle, app).await?;
            handle.update(app, |ws, win, cx| -> Result<()> {
                browse_to(ws, &reopened, win, cx)?;
                let page = ws
                    .settings
                    .as_ref()
                    .unwrap()
                    .pages()
                    .find(|p| p.id == reopened)
                    .unwrap();
                ensure!(
                    page.fields
                        .iter()
                        .any(|f| f.id == "mode" && f.value == "inherit"),
                    "reopen did not recover inheritance"
                );
                Ok(())
            })??;
            capture(
                handle,
                app,
                output.as_deref(),
                "settings-plugin-rules-en.png",
            )
            .await?;
            handle.update(app, |ws, win, cx| {
                click_button(ws, "settings.cancel", win, cx)
            })??;
            wait_for_write(handle, app).await?;
            Ok(())
        },
    );
    i18n::set_locale(original_locale);
    result
}

/// Wait for the native frame loop to settle the independently clipped JavaScript viewport.
async fn wait_for_code_scroll(handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(6);
    loop {
        let (position, target, active) = handle.update(app, |ws, _, _| {
            let viewport = ws
                .settings
                .as_ref()
                .unwrap()
                .cursor_viewport(ws.settings_area());
            (
                viewport.scroll.y().position(),
                viewport.scroll.y().target(),
                viewport.scroll.is_active(),
            )
        })?;
        if !active && (position - target as f32).abs() < 0.001 {
            return Ok(());
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "code scroll did not settle: position={position}, target={target}"
        );
        app.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
}

/// Wait for a module's shared-project rule page while its catalog arrives asynchronously.
async fn wait_for_rule_page(handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        let page = handle.update(app, |ws, _, _| {
            ws.settings.as_ref().and_then(|settings| {
                settings
                    .pages()
                    .find(|page| {
                        page.id.contains(".rules.project.")
                            && page.fields.iter().any(|field| field.id == "mode")
                    })
                    .map(|page| page.id.clone())
            })
        })?;
        if let Some(page) = page {
            return Ok(page);
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "plugin rules page unavailable in installed index"
        );
        app.background_executor()
            .timer(Duration::from_millis(30))
            .await;
    }
}

/// Let the plugin supervisor finish the page write and notify the real workspace.
async fn wait_for_write(handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while handle.update(app, |ws, _, _| ws.settings_writing)? {
        ensure!(
            std::time::Instant::now() < deadline,
            "settings write timed out"
        );
        app.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
    Ok(())
}

async fn wait_history_page(handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<()> {
    for _ in 0..100 {
        if handle.update(app, |ws, _, _| {
            ws.settings
                .as_ref()
                .is_some_and(|s| s.pages().any(|p| p.id == "core.file_history"))
        })? {
            return Ok(());
        }
        app.background_executor()
            .timer(Duration::from_millis(10))
            .await;
    }
    anyhow::bail!("history page did not load")
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_settings_prefix_stays_with_the_original_field() -> Result<()> {
    use crate::grid::windows::settings::Intent;
    use nanobug::{
        commands::{Call, Source},
        file_history::HistoryStore,
    };
    use std::sync::Arc;

    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let store = Arc::new(HistoryStore::open(temp.path().join("store"))?);
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                ws.file_history.store = Some(store);
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","bindings":[
                        {"keys":"F8","modal":"settings","mode":"input","command":"settings.discard_edit"},
                        {"keys":"F8 F9","modal":"settings","mode":"input","command":"settings.discard_edit"}
                    ]}),
                    Call::user(Source::Menu),
                    w,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                ws.open_settings(w, cx);
                Ok(())
            })??;
            wait_history_page(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                browse_to(ws, "core.file_history", w, cx)?;
                keys(ws, &["tab", "j", "enter"], w, cx)?;
                ensure!(ws.settings.as_ref().unwrap().selected_field_id() == Some("days"));
                Ok(())
            })??;
            for (index, field, timeout, editing) in [
                (2, "hours", false, true),
                (1, "days", true, true),
                (1, "days", false, false),
            ] {
                let point = handle.update(app, |ws, w, cx| -> Result<_> {
                    keys(ws, &["f8"], w, cx)?;
                    ensure!(ws.keymap.resolver.prefix().is_some());
                    let form = ws.settings.as_ref().context("settings")?;
                    let area = ws.settings_area();
                    (area.y..area.y + area.h)
                        .map(|row| ws.metrics.at((area.x + area.w - 5) as f32, row as f32 + 0.5))
                        .find(|&point| matches!(
                            form.hit(point, area, ws.metrics, &ws.spacing, &|_| None),
                            Some(Intent::Field(i, true) | Intent::Caret(i, None, _)) if i == index
                        ))
                        .context("visible history value")
                })??;
                native_test::click(handle, app, point)?;
                handle.update(app, |ws, w, cx| -> Result<()> {
                    ensure!(ws.settings.as_ref().unwrap().selected_field_id() == Some(field));
                    ensure!(ws.accepts_native_text());
                    if timeout {
                        ws.expire_registered_prefix(
                            std::time::Instant::now() + Duration::from_secs(5),
                            w,
                            cx,
                        );
                    } else {
                        keys(ws, &["f9"], w, cx)?;
                    }
                    ensure!(
                        ws.accepts_native_text() == editing,
                        "unexpected discard state after clicking {field} (timeout={timeout})"
                    );
                    ensure!(
                        ws.keymap.resolver.prefix().is_none() && ws.sequence_hint_area().is_none()
                    );
                    ensure!(!w.is_window_active());
                    Ok(())
                })??;
            }
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_file_history_settings_require_a_fresh_capacity_decision() -> Result<()> {
    use nanobug::file_history::{HistorySource, HistoryStore, MAX_HISTORY_BYTES};
    use std::sync::Arc;
    let original = i18n::locale();
    let result = (|| -> Result<()> {
        for locale in [Locale::SimplifiedChinese, Locale::English] {
            i18n::set_locale(locale);
            let temp = tempfile::tempdir()?;
            let project = temp.path().join("project");
            fs::create_dir(&project)?;
            let root = temp.path().join("store");
            let store = Arc::new(HistoryStore::open(&root)?);
            let a = store
                .capture(
                    &project,
                    &project.join("first.txt"),
                    b"keep me",
                    HistorySource::Saved,
                    None,
                )?
                .unwrap();
            let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
            native_test::run_async(
                project.clone(),
                options,
                |_| {},
                async move |handle, app| {
                    let _temp = temp;
                    app.update_window(handle.into(), |_, w, _| {
                        w.resize(size(px(1240.), px(740.)))
                    })?;
                    app.background_executor()
                        .timer(Duration::from_millis(90))
                        .await;
                    let edit = |ws: &mut Workspace,
                                w: &mut Window,
                                cx: &mut Context<Workspace>,
                                value: &str|
                     -> Result<()> {
                        keys(ws, &["enter"], w, cx)?;
                        ensure!(ws.accepts_native_text());
                        ws.replace_text_in_range(None, value, w, cx);
                        keys(ws, &["enter"], w, cx)?;
                        Ok(())
                    };
                    handle.update(app, |ws, w, cx| {
                        ws.file_history.store = Some(store.clone());
                        ws.open_settings(w, cx);
                    })?;
                    wait_history_page(handle, app).await?;
                    handle.update(app, |ws, w, cx| -> Result<()> {
                        let form = ws.settings.as_ref().context("settings")?;
                        let page = form
                            .pages()
                            .find(|p| p.id == "core.file_history")
                            .context("page")?;
                        ensure!(
                            page.path.last().unwrap()
                                == if locale == Locale::English {
                                    "Local File History"
                                } else {
                                    "本地文件历史"
                                }
                        );
                        ensure!(
                            page.fields.len() == 5 && page.fields[0].value.as_f64() == Some(10.0)
                        );
                        ensure!(
                            page.fields[4]
                                .value
                                .as_str()
                                .is_some_and(|s| s.contains("10 GB")
                                    && s.contains(&store.usage().unwrap().used_bytes.to_string()))
                        );
                        browse_to(ws, "core.file_history", w, cx)?;
                        keys(ws, &["tab"], w, cx)?;
                        edit(ws, w, cx, "11")?;
                        ensure!(
                            ws.accepts_native_text(),
                            "11 GB must keep the invalid control active"
                        );
                        keys(ws, &["escape"], w, cx)?;
                        edit(ws, w, cx, "0")?;
                        keys(ws, &["a"], w, cx)?;
                        ensure!(!ws.settings_writing && !root.join("policy.json").exists());
                        edit(ws, w, cx, "0.0000001")?;
                        ensure!(!ws.accepts_native_text());
                        for value in ["7", "12", "99"] {
                            keys(ws, &["j"], w, cx)?;
                            edit(ws, w, cx, value)?;
                        }
                        click_button(ws, "settings.apply", w, cx)?;
                        Ok(())
                    })??;
                    wait_for_write(handle, app).await?;
                    handle.update(app, |ws, w, cx| -> Result<()> {
                        let (_, layers) = ws
                            .settings
                            .as_ref()
                            .context("settings")?
                            .selector_layers(ws.settings_area(), ws.metrics)
                            .context("cleanup prompt")?;
                        let text = (0..5)
                            .flat_map(|n| layers[1].panel.read(cx).row_labels(n))
                            .collect::<String>();
                        ensure!(
                            text.contains("1")
                                && text.contains(&store.usage()?.used_bytes.to_string()),
                            "unexpected preview {text}"
                        );
                        ensure!(!ws.accepts_native_text());
                        keys(ws, &["escape"], w, cx)?;
                        ensure!(
                            !root.join("policy.json").exists() && store.read(&a)? == b"keep me"
                        );
                        keys(ws, &["a"], w, cx)?;
                        Ok(())
                    })??;
                    wait_for_write(handle, app).await?;
                    let b = store
                        .capture(
                            &project,
                            &project.join("second.txt"),
                            b"next",
                            HistorySource::Saved,
                            None,
                        )?
                        .unwrap();
                    handle.update(app, |ws, w, cx| keys(ws, &["y"], w, cx))??;
                    wait_for_write(handle, app).await?;
                    ensure!(
                        store.usage()?.policy.max_bytes == MAX_HISTORY_BYTES
                            && store.read(&a)? == b"keep me"
                            && store.read(&b)? == b"next"
                    );
                    handle.update(app, |ws, w, cx| -> Result<()> {
                        if ws
                            .settings
                            .as_ref()
                            .context("settings")?
                            .selector_layers(ws.settings_area(), ws.metrics)
                            .is_none()
                        {
                            keys(ws, &["a"], w, cx)?;
                        }
                        Ok(())
                    })??;
                    wait_for_write(handle, app).await?;
                    handle.update(app, |ws, w, cx| -> Result<()> {
                        let (_, layers) = ws
                            .settings
                            .as_ref()
                            .context("settings")?
                            .selector_layers(ws.settings_area(), ws.metrics)
                            .context("revised cleanup")?;
                        let text = (0..5)
                            .flat_map(|n| layers[1].panel.read(cx).row_labels(n))
                            .collect::<String>();
                        ensure!(
                            text.contains("2")
                                && text.contains(&store.usage()?.used_bytes.to_string()),
                            "new estimate {text}"
                        );
                        let bounds = layers[1].bounds;
                        let cancel = GridShortcut::localized_button(i18n::text("settings.cancel"))
                            .columns(&ws.spacing);
                        let position = point(
                            bounds.left() + px(ws.metrics.cw * (cancel as f32 + 3.5)),
                            bounds.bottom() - px(ws.metrics.lh * 0.5),
                        );
                        let press = |position, click_count| MouseDownEvent {
                            position,
                            button: MouseButton::Left,
                            click_count,
                            ..Default::default()
                        };
                        // A confirmation owns even the cells above the divider behind it.
                        let (_, divider) = ws.settings_divider().context("settings divider")?;
                        ws.mouse_down(&press(divider.center(), 1), w, cx);
                        ensure!(ws.pane_resize.is_none(), "cleanup started a pane resize");
                        ws.mouse_down(&press(position, 2), w, cx);
                        ensure!(
                            ws.history_settings.pending.is_some() && !ws.settings_writing,
                            "a repeated click accepted a new cleanup estimate"
                        );
                        ws.mouse_down(&press(position, 1), w, cx);
                        Ok(())
                    })??;
                    wait_for_write(handle, app).await?;
                    let saved = HistoryStore::open(&root)?.usage()?;
                    ensure!(
                        (
                            saved.policy.max_age_days,
                            saved.policy.max_snapshot_hours,
                            saved.policy.max_entries_per_file
                        ) == (7, 12, 99)
                    );
                    ensure!(saved.policy.max_bytes < 110 && saved.used_bytes == 0);
                    handle.update(app, |ws, w, cx| -> Result<()> {
                        keys(ws, &["home"], w, cx)?;
                        edit(ws, w, cx, "10")?;
                        keys(ws, &["a"], w, cx)
                    })??;
                    wait_for_write(handle, app).await?;
                    ensure!(
                        HistoryStore::open(&root)?.usage()?.policy.max_bytes == MAX_HISTORY_BYTES
                    );
                    handle.update(app, |ws, w, cx| -> Result<()> {
                        keys(ws, &["o"], w, cx)?;
                        ensure!(ws.settings.is_none());
                        ws.open_settings(w, cx);
                        Ok(())
                    })??;
                    wait_history_page(handle, app).await?;
                    handle.update(app, |ws, w, cx| -> Result<()> {
                        browse_to(ws, "core.file_history", w, cx)?;
                        keys(ws, &["tab"], w, cx)?;
                        edit(ws, w, cx, "9")?;
                        keys(ws, &["a"], w, cx)
                    })??;
                    wait_for_write(handle, app).await?;
                    handle.update(app, |ws, w, cx| -> Result<()> {
                        ensure!(
                            ws.settings
                                .as_ref()
                                .context("settings")?
                                .selector_layers(ws.settings_area(), ws.metrics)
                                .is_some(),
                            "zero-removal decrease must ask"
                        );
                        keys(ws, &["y"], w, cx)
                    })??;
                    wait_for_write(handle, app).await?;
                    ensure!(
                        HistoryStore::open(&root)?.usage()?.policy.max_bytes
                            == 9 * 1024 * 1024 * 1024
                    );
                    Ok(())
                },
            )?;
        }
        Ok(())
    })();
    i18n::set_locale(original);
    result
}
