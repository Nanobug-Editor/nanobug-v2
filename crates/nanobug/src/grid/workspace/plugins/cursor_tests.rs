//! Exercise retained plugin fields, character buttons and images in a native workspace.
mod browser_actions;
mod browser_selection;
mod config_hints;
mod info;
mod readme;
mod readme_syntax;
mod wheel;
pub(super) use wheel::check_list_wheel;

use super::{Input, Prompt, Workspace};
use crate::grid::windows::plugin_manager::layout::ListLayout;
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use gpui::{
    App, AppContext, AsyncApp, Bounds, Context, KeyDownEvent, Keystroke, MouseButton,
    MouseDownEvent, Pixels, Point, RenderImage, Window, WindowHandle, point, px, size,
};
use nanobug::{
    animation::cursor::Effect,
    i18n::{self, Locale},
    plugins::{
        drawing::{Asset, PreparedCanvas},
        session,
    },
};
use nanobug_plugin_sdk::{GridSurface, Instance};
use std::{collections::BTreeMap, fs, path::Path, sync::Arc, time::Duration};

#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn both_plugin_fields_render_all_shared_cursor_presets() -> Result<()> {
    run_workspace(async |handle, cx| cx.update(|cx| verify(handle, cx)))
}

#[test]
#[ignore = "requires Windows font loading and DirectX native painting"]
fn editor_appearance_changes_reach_the_same_grid_and_canvas() -> Result<()> {
    use crate::ui::theme::{AppearanceSettings, GridFont, ThemeChoice, style};
    use gpui::EntityInputHandler;

    run_workspace(async |handle, cx| {
        cx.update(|cx| {
            let before = handle.update(cx, |workspace, window, cx| -> Result<_> {
                install_surface(workspace, true)?;
                semantic_field(workspace, window, "Segoe UI", 17., 3.5)?;
                let key = workspace
                    .plugins
                    .surface
                    .key
                    .as_ref()
                    .context("Canvas owner")?;
                Arc::make_mut(
                    &mut Arc::make_mut(&mut workspace.plugins.view)
                        .surfaces
                        .get_mut(key)
                        .context("Canvas surface")?
                        .frame,
                )
                .canvas
                .as_mut()
                .context("Canvas drawing")?
                .text_input
                .as_mut()
                .context("Canvas input")?
                .font = None;
                Arc::make_mut(&mut workspace.plugins.view)
                    .surfaces
                    .get_mut(key)
                    .unwrap()
                    .revision += 1;
                workspace.sync_native_plugin_panel();
                workspace.invalidate_plugin_appearance();
                workspace.sync(window, cx);
                Ok((
                    workspace.metrics,
                    workspace.plugins.surface.draft.clone(),
                    workspace.projects.active().editor.vim().doc.text.clone(),
                    workspace
                        .current_native_field()
                        .context("Canvas field")?
                        .caret_bounds(),
                    window.scale_factor(),
                    workspace
                        .current_native_field()
                        .context("Canvas field")?
                        .font_at_start(),
                ))
            })??;
            cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            let old =
                cx.update_window(handle.into(), |_, window, _| window.render_to_image())??;

            handle.update(cx, |workspace, window, cx| -> Result<()> {
                workspace.clear_canvas_focus();
                for command in ["theme light", "font maple", "fontsize 18", "zoom 125%"] {
                    press(workspace, ":", window, cx)?;
                    workspace.replace_text_in_range(None, command, window, cx);
                    press(workspace, "enter", window, cx)?;
                }
                ensure!(workspace.appearance.theme == ThemeChoice::Light);
                ensure!(workspace.appearance.font == GridFont::MapleMono);
                let saved = workspace
                    .appearance_settings_path
                    .as_deref()
                    .context("Fixture settings path")?;
                ensure!(AppearanceSettings::load(saved)? == workspace.appearance);
                ensure!(style(cx).light && style(cx).font == GridFont::MapleMono);
                ensure!(workspace.metrics.font_size == 22.5 && workspace.metrics != before.0);
                // Retained panels use their element bounds for placement; the workspace
                // independently centers its grid origin after measuring the shared font.
                for panel in [&workspace.editor_panels.text, workspace.plugin_panel()] {
                    let metrics = panel.read(cx).metrics();
                    ensure!(
                        (metrics.cw, metrics.lh, metrics.font_size)
                            == (
                                workspace.metrics.cw,
                                workspace.metrics.lh,
                                workspace.metrics.font_size
                            )
                    );
                }
                ensure!(window.scale_factor() == before.4);
                ensure!(workspace.plugins.surface.draft == before.1);
                ensure!(workspace.projects.active().editor.vim().doc.text == before.2);
                let field = workspace
                    .current_native_field()
                    .context("resized Canvas field")?;
                ensure!(field.caret_bounds() != before.3);
                let font = workspace
                    .glyphs
                    .font_id(&GridFont::MapleMono.descriptor())?;
                ensure!(field.font_at_start() == Some(font) && before.5 != Some(font));
                Ok(())
            })??;
            cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            let new =
                cx.update_window(handle.into(), |_, window, _| window.render_to_image())??;
            ensure!(
                old.get_pixel(2, 20) != new.get_pixel(2, 20),
                "native editor background did not change"
            );
            Ok(())
        })
    })
}

#[test]
#[ignore = "requires a native Windows window for DPI notifications"]
fn plugin_field_reflows_after_native_dpi_notification() -> Result<()> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{GetWindowRect, SendMessageW, WM_DPICHANGED},
    };

    run_workspace(async |handle, cx| {
        let (hwnd, original) = cx.update(|cx| {
            handle.update(cx, |workspace, window, cx| -> Result<_> {
                workspace.projects.active_mut().focus =
                    crate::grid::workspace::layout::Focus::Editor;
                press(workspace, "i", window, cx)?;
                let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window)
                    .ok()
                    .context("native window handle")?
                    .as_raw()
                else {
                    anyhow::bail!("native HWND is missing");
                };
                Ok((
                    raw.hwnd.get() as windows_sys::Win32::Foundation::HWND,
                    window.scale_factor(),
                ))
            })?
        })?;
        let targets = if original == 1.25 {
            [192, 120, 192]
        } else {
            [120, 192, 120]
        };
        for (kind, dpi) in ["editor", "grid", "semantic"].into_iter().zip(targets) {
            let before = cx.update(|cx| {
                handle.update(cx, |workspace, window, cx| -> Result<_> {
                    if kind != "editor" {
                        install_surface(workspace, kind == "semantic")?;
                        if kind == "semantic" {
                            semantic_field(workspace, window, "Segoe UI", 17., 3.5)?;
                        }
                        workspace.plugins.surface.focused = true;
                    }
                    workspace.sync(window, cx);
                    ensure!(workspace.accepts_native_text());
                    Ok((
                        workspace.metrics,
                        workspace.projects.active().editor.vim().doc.text.clone(),
                        workspace.plugins.surface.draft.clone(),
                        workspace.current_native_field().cloned(),
                    ))
                })?
            })?;
            if kind == "semantic" {
                cx.update(|cx| {
                    handle.update(cx, |workspace, window, _| -> Result<()> {
                        // With a replacement layout outstanding, the old scene remains drawable
                        // and its host field usable, while guest actions reject that scene.
                        let key = workspace
                            .plugins
                            .surface
                            .key
                            .clone()
                            .context("Canvas owner")?;
                        let viewport = |id| nanobug_plugin_sdk::canvas::Viewport {
                            id,
                            width: 480.,
                            height: 180.,
                            scale: window.scale_factor(),
                            apple_surface: false,
                            shaped_line: true,
                            appearance: None,
                        };
                        Arc::make_mut(
                            &mut Arc::make_mut(&mut workspace.plugins.view)
                                .surfaces
                                .get_mut(&key)
                                .context("Canvas scene")?
                                .frame,
                        )
                        .canvas
                        .as_mut()
                        .context("Canvas frame")?
                        .viewport = Some(1);
                        Arc::make_mut(&mut workspace.plugins.view)
                            .surfaces
                            .get_mut(&key)
                            .unwrap()
                            .revision += 1;
                        workspace.sync_native_plugin_panel();
                        workspace.plugins.surface.viewport = Some(viewport(2));
                        ensure!(workspace.current_plugin_surface().is_none());
                        ensure!(
                            super::canvas::element(
                                workspace
                                    .displayed_plugin_surface()
                                    .context("last prepared scene")?,
                                None,
                                None
                            )
                            .is_some()
                        );
                        Ok(())
                    })?
                })?;
            }
            let mut suggested = RECT::default();
            // A different client size makes Windows publish its new native scale through GPUI.
            unsafe {
                ensure!(GetWindowRect(hwnd, &mut suggested) != 0);
                suggested.right += 1;
                SendMessageW(
                    hwnd,
                    WM_DPICHANGED,
                    dpi | (dpi << 16),
                    &suggested as *const RECT as isize,
                );
            }
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            cx.update(|cx| {
                cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
                handle.update(cx, |workspace, window, cx| -> Result<()> {
                    let scale = dpi as f32 / 96.;
                    ensure!(window.scale_factor() == scale && workspace.display_scale == scale);
                    let metrics = workspace.metrics;
                    for logical in [metrics.cw, metrics.lh] {
                        ensure!((logical * scale - (logical * scale).round()).abs() < 0.001);
                    }
                    ensure!(metrics != before.0 && metrics.font_size == before.0.font_size);
                    for panel in [&workspace.editor_panels.text, workspace.plugin_panel()] {
                        let retained = panel.read(cx).metrics();
                        ensure!(
                            (retained.cw, retained.lh, retained.font_size)
                                == (metrics.cw, metrics.lh, metrics.font_size)
                        );
                    }
                    ensure!(workspace.accepts_native_text());
                    ensure!(workspace.projects.active().editor.vim().doc.text == before.1);
                    ensure!(workspace.plugins.surface.draft == before.2);
                    if let Some(before) = &before.3 {
                        let after = workspace
                            .current_native_field()
                            .context("retained semantic layout")?;
                        ensure!(!std::rc::Rc::ptr_eq(before, after));
                        ensure!(
                            workspace
                                .canvas_input_caret_bounds()
                                .is_some_and(|caret| after.clip.contains(&caret.origin))
                        );
                    }
                    Ok(())
                })?
            })?;
        }
        Ok(())
    })
}

pub(super) fn run_workspace(
    test: impl AsyncFnOnce(WindowHandle<Workspace>, &mut AsyncApp) -> Result<()> + 'static,
) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    fs::write(project.join("README.md"), "Cursor field fixture")?;
    let options = session::Options::take(
        &mut vec![
            "--plugin-dev-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        project,
        options,
        |workspace| workspace.plugins.options = None,
        async move |handle, cx| {
            cx.update(|cx| {
                handle.update(cx, |_, window, _| window.resize(size(px(920.), px(580.))))
            })?;
            // Win32 applies the size on a subsequent foreground message.
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            test(handle, cx).await
        },
    )
}

/// Retained diff panes keep their leading characters after zoom or client-origin changes.
#[test]
#[ignore = "requires Windows native GPUI and font metrics"]
fn native_diff_text_prefix_survives_metrics_changes() -> Result<()> {
    use crate::grid::{
        render::{Metrics, Rect},
        windows::plugin_surface::native::NativePanel,
    };
    use crate::ui::text::TextSpacing;
    use nanobug::vim::InputMappings;
    use serde_json::json;

    run_workspace(async |handle, app| {
        app.update(|cx| handle.update(cx, |workspace, window, cx| -> Result<()> {
            let frame = serde_json::from_value(json!({
                "id":"metrics-diff", "focus":"current",
                "layout":{"type":"frame","title":"History","child":{
                    "type":"split","axis":"horizontal","children":[
                        {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"message"}},
                        {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"current"}},
                        {"size":{"type":"flex","value":1},"node":{"type":"pane","id":"previous"}}
                    ]}},
                "panes":[
                    {"id":"message","title":"Message","content":{"type":"text","document":{
                        "id":"message","text":"commit: leading text", "read_only":true}}},
                    {"id":"current","title":"Current","content":{"type":"text","document":{
                        "id":"current","text":"use std::path::Path;", "read_only":true,
                        "presentation":{"gutter":"right","rows":[0]}}}},
                    {"id":"previous","title":"Previous","content":{"type":"text","document":{
                        "id":"previous","text":"use std::path::PathBuf;", "read_only":true,
                        "presentation":{"gutter":"left","rows":[0]}}}}
                ]
            }))?;
            let mut native = NativePanel::new(&frame, 1, "");
            native.layout(Rect { x: 5, y: 2, w: 80, h: 15 });
            for (cw, lh, font_size, origin) in [
                (10., 24., 18., point(px(19.), px(13.))),
                (9., 22., 16., point(px(7.), px(5.))),
                (10.5, 25., 19., point(px(4.), px(3.))),
            ] {
                let metrics = Metrics { cw, lh, font_size, origin };
                let spacing = TextSpacing::new(workspace.glyphs.clone(),
                    workspace.glyphs.font_id(&crate::ui::theme::GridFont::default().descriptor())?,
                    font_size, cw);
                let layers = native.layers(metrics, &spacing, &InputMappings::default(), Some(window), cx);
                let mut text_layers = 0;
                for layer in &layers {
                    let panel = layer.panel.read(cx);
                    if let Some(clip) = panel.text_clip(window) {
                        text_layers += 1;
                        let first_cell = layer.bounds.left()..layer.bounds.left() + px(cw);
                        ensure!(first_cell.start + px(0.75) >= clip.start
                            && first_cell.end <= clip.end + px(0.75),
                            "leading text is clipped: first={first_cell:?}, glyph_clip={clip:?}, cw={cw}");
                    }
                }
                ensure!(text_layers == 3, "both diff gutters and commit message must be tested");
                for layer in &layers {
                    ensure!(layer.panel.read(cx).metrics() == metrics,
                        "retained pane uses stale text metrics");
                }
                let before: Vec<_> = layers.iter().filter_map(|layer| {
                    layer.panel.read(cx).text_clip(window).map(|clip| (clip, layer.bounds.left()))
                }).collect();
                native.editor_mut().unwrap().buffer_mut().scroll.x_mut().snap(4, 1.);
                let displacement = native.editor().unwrap().buffer().text_displacement();
                let after: Vec<_> = native.layers(metrics, &spacing, &InputMappings::default(), Some(window), cx)
                    .iter().filter_map(|layer| {
                        layer.panel.read(cx).text_clip(window).map(|clip| (clip, layer.bounds.left()))
                    }).collect();
                for (before, after) in before.iter().zip(&after) {
                    ensure!(before.0 == after.0, "horizontal scroll moved the source clip");
                }
                ensure!((f32::from(before[1].1 - after[1].1) - displacement * cw).abs() < 0.001,
                    "horizontal scroll did not move the current pane's text");
                native.editor_mut().unwrap().buffer_mut().scroll.x_mut().snap(0, 2.);
            }
            Ok(())
        }))?
    })
}

fn verify(handle: WindowHandle<Workspace>, cx: &mut App) -> Result<()> {
    let evidence =
        Path::new(env!("NANOBUG_WORKSPACE_DIR")).join("test-output/plugin-cursor-parity");
    fs::create_dir_all(&evidence)?;
    for (surface, canvas) in [("grid", false), ("canvas", true), ("semantic", true)] {
        handle.update(cx, |workspace, window, cx| -> Result<()> {
            install_surface(workspace, canvas)?;
            if surface == "semantic" {
                semantic_field(workspace, window, "Segoe UI", 17., 3.5)?;
            }
            workspace.sync(window, cx);
            Ok(())
        })??;
        // A pointer can target only a scene already painted, just as in the production window.
        cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
        handle.update(cx, |workspace, window, cx| -> Result<()> {
            let area = workspace.plugin_surface_area().context("visible surface")?;
            let label = area.pixels(workspace.metrics).origin + point(px(15.), px(2.));
            ensure!(workspace.plugin_click(
                &MouseDownEvent {
                    position: label,
                    ..Default::default()
                },
                window,
                cx
            ));
            ensure!(
                !workspace.plugins.surface.focused,
                "Static labels must not capture native text input"
            );

            let field = workspace
                .plugin_input_bounds(area)
                .context("host text field")?;
            let position = field.origin + point(px(2.), px(5.));
            ensure!(workspace.plugin_click(
                &MouseDownEvent {
                    position,
                    ..Default::default()
                },
                window,
                cx
            ));
            ensure!(
                workspace.accepts_native_text(),
                "The declared field must own native text"
            );
            workspace.end_plugin_field_drag();
            press(workspace, "home", window, cx)?;
            let (_, at_start) = caret(workspace)?;
            press(workspace, "right", window, cx)?;
            let (_, after_latin) = caret(workspace)?;
            press(workspace, "shift-right", window, cx)?;
            let (_, after_chinese) = caret(workspace)?;
            ensure!(at_start.x < after_latin.x && after_latin.x < after_chinese.x);
            press(workspace, "end", window, cx)?;
            let (clip, at_end) = caret(workspace)?;
            ensure!(at_end.x > after_chinese.x && clip.contains(&at_end));

            let status = workspace.projects.active().status.clone();
            let original = workspace.cursor.read(cx).effect();
            workspace.plugins.composition.mark(None, "ni", Some(2..2));
            press(workspace, "f6", window, cx)?;
            ensure!(workspace.projects.active().status == status);
            ensure!(workspace.cursor.read(cx).effect() == original);
            ensure!(workspace.plugins.composition.text == "ni");
            workspace.plugins.composition.clear();
            Ok(())
        })??;

        for (effect, name) in [
            (Effect::Ripple, "ripple"),
            (Effect::Fluid, "fluid"),
            (Effect::Elastic, "elastic"),
            (Effect::Afterglow, "afterglow"),
        ] {
            handle.update(cx, |workspace, window, cx| -> Result<()> {
                press(workspace, "f6", window, cx)?;
                ensure!(workspace.cursor.read(cx).effect() == effect);
                native_test::check_cursor_notice(workspace, effect)?;
                ensure!(workspace.accepts_native_text());
                // The upper-right toast can cover the field crop. Dismiss it through
                // the public command before comparing the animated cursor pixels.
                let before = caret(workspace)?;
                workspace
                    .execute_command(
                        "notification.dismiss",
                        serde_json::json!({}),
                        nanobug::commands::Call::user(nanobug::commands::Source::Menu),
                        window,
                        cx,
                    )
                    .into_ready()
                    .context("synchronous toast dismissal")??;
                ensure!(workspace.accepts_native_text() && caret(workspace)? == before);
                press(workspace, "home", window, cx)
            })??;
            cx.update_window(handle.into(), |_, window, cx| {
                advance_frames(window, cx, 16)
            })?;
            let (clip, target, scale) =
                handle.update(cx, |workspace, window, cx| -> Result<_> {
                    press(workspace, "end", window, cx)?;
                    caret(workspace).map(|(clip, target)| (clip, target, window.scale_factor()))
                })??;
            let moving = capture_field(handle, cx, clip, 3)?;
            let image = capture_field(handle, cx, clip, 16)?;
            ensure!(
                moving != image,
                "{surface} {name} did not animate across the field"
            );
            let device = |value: Pixels| (f32::from(value) * scale).round() as u32;
            let x = device(target.x) - device(clip.origin.x);
            let row = image.height() / 2;
            ensure!(
                (x.saturating_sub(2)..(x + 5).min(image.width())).any(|x| {
                    let pixel = image.get_pixel(x, row);
                    pixel[1] >= 100 && pixel[1] > pixel[2]
                }),
                "{surface} {name} cursor did not paint at the native input anchor"
            );
            moving.save(evidence.join(format!("{surface}-{name}-moving.png")))?;
            image.save(evidence.join(format!("{surface}-{name}.png")))?;
            println!(
                "{surface} {name}: native caret remains visible at the field's layout position"
            );
        }
        if surface == "semantic" {
            handle.update(cx, |workspace, window, cx| -> Result<()> {
                let (old_clip, old_caret) = caret(workspace)?;
                semantic_field(workspace, window, "Consolas", 23., 8.5)?;
                workspace.sync(window, cx);
                let (clip, target) = caret(workspace)?;
                ensure!(clip != old_clip && target != old_caret);
                ensure!(clip.contains(&target));
                ensure!(workspace.canvas_input_caret_bounds().is_some_and(|native| {
                    (f32::from(native.origin.x - target.x)).abs() < 0.01
                        && native.size.height == clip.size.height
                }));
                let previous = workspace
                    .current_native_field()
                    .cloned()
                    .context("native layout")?;
                let initial_scale = window.scale_factor();
                for scale in [1., 1.25, 1.5, 2.] {
                    window.set_scale_factor(scale);
                    workspace.sync(window, cx);
                    let field = workspace
                        .current_native_field()
                        .context("scaled native layout")?;
                    ensure!(field.clip == clip);
                    let logical = workspace
                        .canvas_input_caret_bounds()
                        .context("scaled logical caret")?;
                    ensure!(clip.contains(&logical.origin));
                    if scale != initial_scale {
                        ensure!(!std::rc::Rc::ptr_eq(&previous, field));
                    }
                }
                window.set_scale_factor(initial_scale);
                workspace.sync(window, cx);
                Ok(())
            })??;
        }
    }
    Ok(())
}

fn semantic_field(
    workspace: &mut Workspace,
    window: &Window,
    font: &str,
    size: f32,
    x: f32,
) -> Result<()> {
    let key = workspace
        .plugins
        .surface
        .key
        .as_ref()
        .context("Canvas owner")?;
    let view = Arc::make_mut(&mut workspace.plugins.view);
    let surface = view.surfaces.get_mut(key).context("Canvas surface")?;
    let canvas = Arc::make_mut(&mut surface.frame)
        .canvas
        .as_mut()
        .context("Canvas scene")?;
    canvas.input = None;
    canvas.text_input = Some(serde_json::from_value(serde_json::json!({
        "bounds": [x, 49.5, 179.25, 25.5],
        "font": font, "size": size,
    }))?);
    surface.revision += 1;
    workspace.sync_native_plugin_panel();
    workspace.update_canvas_text_layout(window);
    Ok(())
}

fn advance_frames(window: &mut Window, cx: &mut App, frames: usize) {
    for _ in 0..frames {
        std::thread::sleep(Duration::from_millis(22));
        window.simulate_next_frame(cx);
    }
}

fn capture_field(
    handle: WindowHandle<Workspace>,
    cx: &mut App,
    clip: Bounds<Pixels>,
    frames: usize,
) -> Result<image::RgbaImage> {
    cx.update_window(handle.into(), |_, window, cx| {
        advance_frames(window, cx, frames);
        window.draw(cx).clear(cx);
        let image = window.render_to_image()?;
        let scale = window.scale_factor();
        let device = |value: Pixels| (f32::from(value) * scale).round() as u32;
        let (left, top) = (device(clip.left()), device(clip.top()));
        let (right, bottom) = (device(clip.right()), device(clip.bottom()));
        ensure!(
            right <= image.width() && bottom <= image.height() && right > left && bottom > top,
            "The hidden DirectX target has not reached the field viewport"
        );
        Ok(image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image())
    })?
}

fn install_surface(workspace: &mut Workspace, canvas: bool) -> Result<()> {
    let project = workspace.projects.active().plugin_scope;
    let key = session::Key {
        namespace: "cursor-test".into(),
        instance: Instance {
            project,
            module: "field".into(),
        },
    };
    let revision = workspace
        .plugins
        .view
        .surfaces
        .get(&key)
        .map_or(1, |surface| surface.revision + 1);
    let drawing = canvas.then(|| {
        Arc::new(PreparedCanvas {
            paths: Vec::new(),
            assets: BTreeMap::new(),
            resource_bytes: 0,
            reports_underlines: false,
        })
    });
    let canvas = canvas
        .then(|| {
            serde_json::from_value(serde_json::json!({
                "input": [28, 54, 180, 22],
                "draw": [{"op":"text","origin":[20,6],"text":"Static Canvas label","size":16,
                          "line_height":20,"runs":[]}],
            }))
        })
        .transpose()?;
    let frame = Arc::new(GridSurface {
        title: "Plugin field".into(),
        lines: vec!["Static grid label".into()],
        input: Some(String::new()),
        canvas,
        panel: None,
    });
    let draft = "A中文👩‍💻".repeat(80);
    workspace.plugins.view = Arc::new(session::View {
        surfaces: BTreeMap::from([(
            key.clone(),
            session::Surface {
                publication: None,
                generation: 1,
                revision,
                frame,
                drawing,
                draft: draft.clone(),
            },
        )]),
        ..session::View::default()
    });
    workspace.plugins.active = Some(project);
    workspace.plugins.open = false;
    workspace.plugins.surface.key = Some(key);
    workspace.plugins.surface.focused = false;
    workspace.plugins.surface.field = Default::default();
    workspace.plugins.surface.draft = draft;
    workspace.sync_native_plugin_panel();
    Ok(())
}

/// Inspect the manager's actual retained shortcut row after publishing a new keymap.
pub(super) fn result_hints(ws: &Workspace, cx: &mut Context<Workspace>) -> Result<String> {
    let area = ws.plugin_manager_area();
    let (frame, _) = ws.plugin_manager_view().manager_frame(area);
    ws.plugins
        .panel
        .update(cx, |panel, cx| panel.set(frame, cx));
    let panel = ws.plugins.panel.read(cx);
    let row = area.h - 2;
    let labels = panel.row_labels(row).concat();
    ensure!(
        labels.is_empty() || matches!(panel.first_label_ink(row), Some((_, true))),
        "expected dimmed result hints: {labels}"
    );
    Ok(labels)
}

pub(super) fn press(
    workspace: &mut Workspace,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    workspace.key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(key)?,
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
    Ok(())
}

fn caret(workspace: &Workspace) -> Result<(Bounds<Pixels>, Point<Pixels>)> {
    let (_, area, field) = workspace
        .plugin_cursor_panel()
        .context("plugin cursor viewport")?;
    let field = field.context("cursor head must use the host field's clip")?;
    ensure!(area.pixels(workspace.metrics).contains(&field.origin));
    let (x, y, _, insert, visible) = workspace.plugin_caret().context("plugin caret")?;
    ensure!(insert && visible);
    let metrics = workspace.metrics;
    Ok((field, metrics.at(x, y)))
}

/// Restore the application's locale after native layout assertions or image capture.
struct RestoreLocale(Locale);

impl Drop for RestoreLocale {
    fn drop(&mut self) {
        i18n::set_locale(self.0);
    }
}

/// Module state and other pages cannot replace the package description.
fn verify_fixed_plugin_description(
    workspace: &mut Workspace,
    expected: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    let area = workspace.plugin_manager_area();
    let layout = workspace.plugin_manager_view().plugin_list_layout(area);
    let description = (layout.summary.x + 2, layout.summary.y + 2);
    let check = |ws: &Workspace, cx: &mut Context<Workspace>| -> Result<()> {
        let (frame, _) = ws.plugin_manager_view().manager_frame(area);
        ws.plugins
            .panel
            .update(cx, |panel, cx| panel.set(frame, cx));
        let labels = ws.plugins.panel.read(cx).row_labels(description.1);
        ensure!(
            labels.iter().any(|text| text == expected),
            "{expected:?} missing in {labels:?}"
        );
        Ok(())
    };
    press(workspace, "home", window, cx)?;
    check(workspace, cx)?;
    press(workspace, "j", window, cx)?;
    ensure!(workspace.plugins.manager.selection == 1);
    check(workspace, cx)?;
    click_manager(workspace, description, 2, window, cx)?;
    ensure!(workspace.plugins.manager.detail.is_some());
    ensure!(workspace.plugins.manager.selection == 1);
    click_manager(
        workspace,
        (layout.detail.x + 2, layout.detail.y + 1),
        1,
        window,
        cx,
    )?;
    ensure!(workspace.plugins.manager.selection == 0);
    for key in ["4", "5", "3", "6"] {
        press(workspace, key, window, cx)?;
        check(workspace, cx)?;
    }
    Ok(())
}

/// The same live manager keeps commands and drafts intact while all host captions change locale.
#[test]
#[ignore = "requires the Windows native renderer and serialized locale changes"]
fn plugin_i18n_switch_preserves_commands_settings_and_permission_layout() -> Result<()> {
    use super::{
        Detail,
        rows::Target,
        settings_data::{Data, Source},
    };
    use crate::grid::windows::settings::{Field, Kind, Page};
    use nanobug::plugins::package::Installed;
    use nanobug_plugin_sdk::Permission;
    use serde_json::json;

    run_workspace(async |handle, app| {
        let _locale = RestoreLocale(i18n::locale());
        let installed: Installed = serde_json::from_value(json!({
            "release": {
                "manifest": {
                    "name": "Canonical SQL", "id": "sql", "version": "1.0.0",
                    "engines": {"nanobug": "*"}, "description": "SQL support",
                    "modules": [{"id": "sql"}],
                    "commands": [{"id": "dialect", "module": "sql", "title": "Switch dialect", "key": "F10"}],
                    "settings": {"query": {"title": "Query", "default": "SELECT * FROM users"}},
                    "translations": {"zh-CN": {
                        "name": "SQL 插件", "description": "SQL 语言支持",
                        "commands": {"dialect": "切换方言"},
                        "settings": {"query": {"title": "查询"}}
                    }}
                },
                "digest": "fixture", "files": {}, "source": "fixture.zip"
            },
            "grants": [], "enabled": true
        }))?;
        let namespace = installed.release.manifest.identity().namespace();
        let key = session::Key {
            namespace: namespace.clone(),
            instance: Instance {
                project: 7,
                module: "sql".into(),
            },
        };
        app.update(|app| {
            handle.update(app, |workspace, window, cx| {
                workspace.plugins.view = Arc::new(session::View {
                    installed: Arc::new(vec![installed.clone()]),
                    modules: BTreeMap::from([(key.clone(), session::State::Ready)]),
                    ..Default::default()
                });
                workspace.plugins.active = Some(7);
                workspace.plugins.projects = vec![session::Project {
                    id: 7,
                    root: "C:/i18n-fixture".into(),
                    document: None,
                    open_documents: vec![],
                }];
                workspace.plugins.open = true;
                workspace.sync(window, cx);
            })
        })?;

        for (locale, name, command, field, ready) in [
            (
                Locale::English,
                "Canonical SQL",
                "Switch dialect",
                "Query",
                "Ready",
            ),
            (
                Locale::SimplifiedChinese,
                "SQL 插件",
                "切换方言",
                "查询",
                "就绪",
            ),
            (
                Locale::English,
                "Canonical SQL",
                "Switch dialect",
                "Query",
                "Ready",
            ),
        ] {
            app.update(|app| handle.update(app, |workspace, window, cx| -> Result<()> {
                i18n::set_locale(locale);
                workspace.plugins.manager.detail = None;
                workspace.plugins.manager.search.clear();
                workspace.plugins.manager.prompt = None;
                ensure!(workspace.plugin_manager_view().rows()[0].label == name);
                workspace.plugins.manager.search = name.into();
                ensure!(workspace.plugin_manager_view().rows().len() >= 1);
                workspace.plugins.manager.search = "Canonical SQL".into();
                ensure!(workspace.plugin_manager_view().rows()[0].label == name);
                workspace.plugins.manager.search.clear();
                workspace.plugins.manager.selection = 0;
                press(workspace, "6", window, cx)?;
                ensure!(workspace.plugins.manager.detail_page == Detail::Info);
                let collapsed = workspace.plugin_manager_view().rows().len();
                ensure!(matches!(workspace.plugin_manager_view().rows()[0].target, Target::ToggleModules));
                press(workspace, "enter", window, cx)?;
                let view = workspace.plugin_manager_view();
                let rows = view.rows();
                ensure!(rows.len() == collapsed + 1 && rows[1].label.ends_with(ready));
                ensure!(!(0..rows.len()).any(|i| matches!(rows[i].target, Target::Command(..))));
                press(workspace, "c", window, cx)?;
                let view = workspace.plugin_manager_view();
                let rows = view.rows();
                ensure!(rows.len() == 1 && rows[0].label.contains(command)
                    && matches!(&rows[0].target, Target::Command(target, id) if target == &key && id == "dialect"));
                press(workspace, "escape", window, cx)?;
                ensure!(workspace.plugins.manager.detail_page == Detail::Info);
                let declared = installed.release.manifest.commands.iter().find(|item| item.id == "dialect")
                    .context("dialect command")?;
                ensure!(installed.release.command_title(declared, locale.tag()) == command);
                ensure!(installed.release.command_key(declared) == Some("F10"));
                verify_fixed_plugin_description(
                    workspace, installed.release.manifest.display(locale.tag()).1, window, cx,
                )?;

                let page_id = format!("plugin.{namespace}.global");
                workspace.plugins.settings_sources.insert(page_id.clone(), Source {
                    namespace: namespace.clone(), digest: "fixture".into(),
                    data: Data::Manifest {scope: session::ConfigScope::AllProjects, owner_was_absent: true, fields: BTreeMap::new()}
                });
                let mut pages = vec![Page {
                    id: page_id, path: vec!["Plugins".into(), "Canonical SQL".into(), "Global".into()],
                    fields: vec![Field {id: "query".into(), label: "Query".into(), kind: Kind::Text,
                        value: json!("SELECT '用户草稿'"), default: json!("SELECT * FROM users")}]
                }];
                workspace.localized_plugin_settings_pages(&mut pages);
                ensure!(pages[0].path[1] == name && pages[0].fields[0].label == field);
                ensure!(pages[0].fields[0].value == json!("SELECT '用户草稿'"));

                workspace.plugins.manager.prompt = Some(Input::new(Prompt::Credential {
                    target: nanobug::plugins::session::CredentialTarget {
                        namespace: namespace.clone(), slot: "token".into(), digest: String::new(),
                    },
                    value: zeroize::Zeroizing::new("secret".repeat(8)),
                }, String::new()));
                let (label, masked) = workspace.plugin_manager_view().plugin_prompt_text(24);
                ensure!(masked.chars().all(|ch| ch == '•'));
                ensure!(workspace.spacing.columns(&label) + masked.chars().count() == 23);
                workspace.plugins.manager.prompt = None;
                workspace.sync(window, cx);
                Ok(())
            }))??;
            if let Some(evidence) = std::env::var_os("NANOBUG_PLUGIN_I18N_EVIDENCE") {
                let path = Path::new(&evidence).join(format!("modules-{}.png", locale.tag()));
                fs::create_dir_all(Path::new(&evidence))?;
                app.update(|app| {
                    app.update_window(handle.into(), |_, window, cx| -> Result<()> {
                        window.draw(cx).clear(cx);
                        window.render_to_image()?.save(&path)?;
                        Ok(())
                    })
                })??;
            }
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    let review = session::InstallReview {
                        token: 1,
                        readmes: Default::default(),
                        manifest: installed.release.manifest.clone(),
                        additional: [
                            Permission::ReadDocument,
                            Permission::RunTool,
                            Permission::ReadRulePaths,
                        ]
                        .into(),
                        additional_rule_paths: vec!["C:/用户/{raw}/config.toml".into()],
                    };
                    let (pages, _) = workspace
                        .plugin_manager_view()
                        .install_review_page(&review, workspace.plugin_manager_area());
                    let text = pages.into_iter().flatten().collect::<String>();
                    ensure!(text.contains(if locale == Locale::English {
                        "Read open documents"
                    } else {
                        "读取已打开的文档"
                    }));
                    ensure!(text.contains("C:/用户/{raw}/config.toml"));
                    Arc::make_mut(&mut workspace.plugins.view).review = Some(review);
                    workspace.sync(window, cx);
                    Ok(())
                })
            })??;
            if let Some(evidence) = std::env::var_os("NANOBUG_PLUGIN_I18N_EVIDENCE") {
                let path = Path::new(&evidence).join(format!("permissions-{}.png", locale.tag()));
                app.update(|app| {
                    app.update_window(handle.into(), |_, window, cx| -> Result<()> {
                        window.draw(cx).clear(cx);
                        window.render_to_image()?.save(&path)?;
                        Ok(())
                    })
                })??;
            }
            app.update(|app| {
                handle.update(app, |workspace, _, _| {
                    Arc::make_mut(&mut workspace.plugins.view).review = None;
                })
            })?;
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires the Windows native renderer and serialized locale changes"]
fn plugin_search_buttons_keep_key_underline_and_pointer_actions_in_both_languages() -> Result<()> {
    run_workspace(async |handle, cx| {
        cx.update(|cx| {
            let _locale = RestoreLocale(i18n::locale());
            for (locale, title) in [
                (Locale::English, "Plugins"),
                (Locale::SimplifiedChinese, "插件"),
            ] {
                i18n::set_locale(locale);
                ensure!(i18n::text("plugin_manager.title") == title);
                let actions = handle.update(cx, |workspace, window, cx| {
                    workspace.plugins.open = true;
                    search(workspace);
                    workspace.sync(window, cx);
                    let area = workspace.plugin_manager_area();
                    let layout = workspace.plugin_manager_view().plugin_list_layout(area);
                    let mut actions = layout.action_area();
                    actions.x += area.x;
                    actions.y += area.y;
                    actions.pixels(workspace.metrics)
                })?;
                let underlines = cx.update_window(handle.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                    let scale = window.scale_factor();
                    let columns = actions.left().scale(scale)..actions.right().scale(scale);
                    let row = actions.top().scale(scale)..actions.bottom().scale(scale);
                    window
                        .painted_underlines()
                        .into_iter()
                        .filter(|line| {
                            columns.contains(&line.bounds.origin.x)
                                && row.contains(&line.bounds.origin.y)
                        })
                        .collect::<Vec<_>>()
                })?;
                ensure!(
                    underlines.len() == 2,
                    "{title} did not draw both underlined key names"
                );
                ensure!(underlines[0].bounds.size.width > underlines[1].bounds.size.width);

                handle.update(cx, |workspace, window, cx| -> Result<()> {
                    verify_search_buttons(workspace, window, cx)
                })??;
            }
            Ok(())
        })
    })
}

/// Verify the moved input row shares its actions with the keyboard and retains IME ownership.
fn verify_search_buttons(
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    use gpui::EntityInputHandler;

    let area = workspace.plugin_manager_area();
    let layout = workspace.plugin_manager_view().plugin_list_layout(area);
    for (button, key, result) in [(0, "enter", "编辑器"), (1, "escape", "previous")] {
        search(workspace);
        press(workspace, key, window, cx)?;
        ensure!(workspace.plugins.manager.search == result && !workspace.accepts_native_text());
        search(workspace);
        let slot = &layout.prompt_actions(&workspace.spacing).button_columns()[button];
        click_manager(
            workspace,
            (slot.start + slot.len() / 2, layout.action_area().y),
            1,
            window,
            cx,
        )?;
        ensure!(workspace.plugins.manager.search == result && !workspace.accepts_native_text());
    }

    // Switch tabs through their blank cells before reopening the filter.
    let tabs = layout.tabs(&workspace.plugins.manager, &workspace.spacing);
    ensure!(tabs.visible().count() == 2);
    let market = tabs.hit_columns(1);
    click_manager(workspace, (market.end - 1, layout.list.y), 1, window, cx)?;
    ensure!(
        workspace.plugins.manager.page == super::Page::Marketplace
            && !workspace.accepts_native_text()
    );
    let installed = tabs.hit_columns(0);
    let divider = installed.end;
    click_manager(workspace, (divider, layout.list.y), 1, window, cx)?;
    ensure!(workspace.plugins.manager.page == super::Page::Marketplace);
    click_manager(workspace, (installed.start, layout.list.y), 1, window, cx)?;
    ensure!(workspace.plugins.manager.page == super::Page::Installed);
    press(workspace, "/", window, cx)?;
    ensure!(workspace.accepts_native_text());
    ensure!(workspace.plugin_manager_area() == area);
    let input = workspace
        .plugins
        .manager
        .prompt
        .as_ref()
        .context("Filter prompt")?;
    ensure!(matches!(input.kind, Prompt::Search) && input.value == "previous");
    let field = layout.filter.text_area();
    let bounds = layout.filter.bounds();
    ensure!(field.y == bounds.y + 1 && field.h == 1 && bounds.h == 3);
    let (x, y, _, insert, visible) = workspace.plugin_caret().context("Filter caret")?;
    ensure!(insert && visible && y == (area.y + field.y) as f32);
    ensure!(((area.x + field.x) as f32..(area.x + field.x + field.w) as f32).contains(&x));
    workspace.replace_and_mark_text_in_range(None, "ni", Some(2..2), window, cx);
    press(workspace, "escape", window, cx)?;
    ensure!(!workspace.accepts_native_text() && workspace.plugins.composition.is_empty());
    ensure!(workspace.plugins.manager.search == "previous");
    let hints = workspace.footer_panel.read(cx).row_labels(0).join("");
    ensure!(hints.contains(i18n::text("picker.hint_clear_filter")));
    press(workspace, "escape", window, cx)?;
    ensure!(workspace.plugins.open && workspace.plugins.manager.search.is_empty());
    let hints = workspace.footer_panel.read(cx).row_labels(0).join("");
    ensure!(hints.contains(i18n::text("plugin_manager.filter")) && hints.contains("q/Esc"));
    click_manager(workspace, (bounds.x, bounds.y), 1, window, cx)?;
    ensure!(workspace.accepts_native_text());
    workspace.replace_text_in_range(None, "测试", window, cx);
    ensure!(workspace.plugins.manager.search.is_empty());
    click_manager(workspace, (bounds.x + 1, field.y), 1, window, cx)?;
    let (x, _, _, _, _) = workspace.plugin_caret().context("Filter leading edge")?;
    ensure!(x == (area.x + field.x) as f32);
    click_manager(workspace, (field.x + field.w - 1, field.y), 1, window, cx)?;
    let (end, _, _, _, _) = workspace.plugin_caret().context("Filter trailing edge")?;
    ensure!(end > x && end < x + field.w as f32);
    let hints = workspace.footer_panel.read(cx).row_labels(0).join("");
    ensure!(hints.contains("Enter") && hints.contains("Esc") && !hints.contains("q/Esc"));
    press(workspace, "enter", window, cx)?;
    ensure!(workspace.plugins.manager.search == "测试");
    press(workspace, "escape", window, cx)?;
    ensure!(workspace.plugins.open && workspace.plugins.manager.search.is_empty());
    press(workspace, "z", window, cx)?;
    ensure!(
        workspace
            .file_picker
            .as_ref()
            .is_some_and(|picker| picker.choosing_file())
    );
    ensure!(!workspace.plugins.open && !workspace.accepts_native_text());
    press(workspace, "escape", window, cx)?;
    ensure!(workspace.file_picker.is_none() && workspace.plugins.open);
    ensure!(workspace.plugins.manager.page == super::Page::Installed);
    press(workspace, "escape", window, cx)?;
    ensure!(!workspace.plugins.open);
    let footer = workspace.footer_panel.read(cx).row_labels(0).join("");
    ensure!(!footer.contains("q/Esc"));
    Ok(())
}

#[test]
#[ignore = "requires the Windows native renderer"]
fn plugin_zip_picker_reuses_browsing_and_returns_to_the_manager() -> Result<()> {
    use gpui::EntityInputHandler;

    run_workspace(async |handle, cx| {
        let (root, nested, archive) = cx.update(|cx| {
            handle.update(cx, |workspace, window, cx| -> Result<_> {
                let root = workspace.projects.active().root.canonicalize()?;
                let nested = root.join("bundles.zip");
                fs::create_dir(&nested)?;
                let archive = nested.join("测试.ZIP");
                fs::write(&archive, b"PK\x03\x04\0")?;
                fs::write(nested.join("测试.txt"), "preview fixture")?;
                press(workspace, "space", window, cx)?;
                press(workspace, "shift-e", window, cx)?;
                Ok((root, nested, archive))
            })
        })??;

        let ordinary_location = root.parent().context("project parent")?;
        wait_for_picker_directory(handle, cx, ordinary_location).await?;
        cx.update(|cx| {
            handle.update(cx, |workspace, window, cx| -> Result<()> {
                // The manager covers the idle browser until its ZIP chooser replaces it.
                workspace.plugins.open = true;
                ensure!(workspace.shortcut_modal() == Some("plugins"));
                press(workspace, "z", window, cx)?;
                Ok(())
            })
        })??;

        wait_for_picker_directory(handle, cx, &root).await?;
        cx.update(|cx| {
            handle.update(cx, |workspace, window, cx| -> Result<()> {
                let picker = workspace.file_picker.as_ref().context("ZIP picker")?;
                ensure!(picker.choosing_file() && picker.state.visible_count() == 1);
                ensure!(
                    picker
                        .state
                        .entry()
                        .is_some_and(|entry| entry.path == nested)
                );
                press(workspace, "enter", window, cx)?;
                ensure!(workspace.projects.active().root == root);
                Ok(())
            })
        })??;

        wait_for_picker_directory(handle, cx, &nested).await?;
        cx.update(|cx| {
            handle.update(cx, |workspace, window, cx| -> Result<()> {
                press(workspace, "f", window, cx)?;
                ensure!(workspace.accepts_native_text());
                workspace.replace_and_mark_text_in_range(None, "ce", Some(2..2), window, cx);
                workspace.replace_text_in_range(None, "测试", window, cx);
                press(workspace, "enter", window, cx)?;
                ensure!(!workspace.accepts_native_text());
                let state = &workspace.file_picker.as_ref().context("ZIP picker")?.state;
                ensure!(state.filter == "测试" && state.composition.is_empty());
                ensure!(state.visible_count() == 1);
                ensure!(state.entry().is_some_and(|entry| entry.path == archive));
                press(workspace, "enter", window, cx)?;
                ensure!(workspace.file_picker.is_none() && workspace.plugins.open);
                ensure!(workspace.plugins.manager.page == super::Page::Installed);
                ensure!(workspace.projects.active().root == root);
                ensure!(workspace.file_picker_directory.as_deref() == Some(ordinary_location));

                // Feed the real supervisor's published location into this session-less window.
                Arc::make_mut(&mut workspace.plugins.view).local_zip_directory =
                    Some(nested.clone());
                press(workspace, "z", window, cx)?;
                Ok(())
            })
        })??;
        wait_for_picker_directory(handle, cx, &nested).await?;
        cx.update(|cx| {
            handle.update(cx, |workspace, window, cx| -> Result<()> {
                press(workspace, "h", window, cx)
            })
        })??;
        wait_for_picker_directory(handle, cx, &root).await?;
        cx.update(|cx| {
            handle.update(cx, |workspace, window, cx| -> Result<()> {
                press(workspace, "escape", window, cx)?;
                press(workspace, "z", window, cx)
            })
        })??;
        wait_for_picker_directory(handle, cx, &nested).await?;
        cx.update(|cx| {
            handle.update(cx, |workspace, window, cx| -> Result<()> {
                press(workspace, "escape", window, cx)?;
                press(workspace, "escape", window, cx)?;
                press(workspace, "space", window, cx)?;
                press(workspace, "shift-e", window, cx)?;
                Ok(())
            })
        })??;
        wait_for_picker_directory(handle, cx, ordinary_location).await?;
        cx.update(|cx| {
            handle.update(cx, |workspace, window, cx| {
                press(workspace, "l", window, cx)
            })
        })??;
        wait_for_picker_directory(handle, cx, &root).await?;
        cx.update(|cx| {
            handle.update(cx, |workspace, window, cx| -> Result<()> {
                let picker = workspace.file_picker.as_ref().context("ordinary picker")?;
                ensure!(!picker.choosing_file() && picker.state.visible_count() == 2);
                press(workspace, "shift-g", window, cx)?;
                press(workspace, "enter", window, cx)?;
                ensure!(workspace.file_picker.is_none());
                ensure!(
                    workspace.projects.active().editor.vim().doc.path.as_deref()
                        == Some(root.join("README.md").as_path())
                );
                Ok(())
            })
        })?
    })
}

/// Wait for the native window's background directory load to reveal `directory`.
async fn wait_for_picker_directory(
    handle: WindowHandle<Workspace>,
    cx: &mut AsyncApp,
    directory: &Path,
) -> Result<()> {
    for _ in 0..100 {
        if cx.update(|cx| {
            handle.update(cx, |workspace, _, _| {
                workspace.file_picker.as_ref().is_some_and(|picker| {
                    !picker.state.busy && picker.state.directory() == Some(directory)
                })
            })
        })? {
            return Ok(());
        }
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
    anyhow::bail!("Picker did not load {}", directory.display());
}

#[test]
#[ignore = "requires the Windows native renderer"]
fn plugin_filter_routes_the_first_outside_click_to_the_visible_control() -> Result<()> {
    use crate::grid::windows::plugin_manager::{BrowserAction, BrowserHit, Detail, Page};
    use gpui::EntityInputHandler;

    run_workspace(async |handle, app| {
        app.update(|app| {
            handle.update(app, |ws, window, cx| -> Result<()> {
                ws.plugins.view = Arc::new(manager_list_view()?);
                ws.plugins.open = true;
                ws.sync(window, cx);
                let area = ws.plugin_manager_area();
                let layout = ws.plugin_manager_view().plugin_list_layout(area);
                let rows = layout.entries;
                let tabs = layout.tabs(&ws.plugins.manager, &ws.spacing);
                let filter = layout.filter.text_area();

                press(ws, "/", window, cx)?;
                ensure!(ws.plugin_commit("Rust", window, cx));
                ws.mouse_down(
                    &MouseDownEvent {
                        position: ws.metrics.at(
                            (area.x + rows.x) as f32 + 1.5,
                            (area.y + rows.y) as f32 + 1.5,
                        ),
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    },
                    window,
                    cx,
                );
                ensure!(ws.plugins.manager.selection == 1 && !ws.accepts_native_text());
                ensure!(ws.plugins.manager.search.is_empty());

                click_manager(ws, (filter.x, filter.y), 1, window, cx)?;
                ws.replace_and_mark_text_in_range(None, "cha", Some(3..3), window, cx);
                let draft_layout = ws.plugin_manager_view().plugin_list_layout(area);
                let apply = draft_layout.prompt_actions(&ws.spacing).button_columns()[0].start;
                click_manager(ws, (apply, draft_layout.action_area().y), 1, window, cx)?;
                ensure!(
                    ws.accepts_native_text() && !ws.plugins.composition.is_empty(),
                    "a disabled pointer action must not accept an incomplete IME composition"
                );
                click_manager(
                    ws,
                    (tabs.hit_columns(1).end - 1, layout.list.y),
                    1,
                    window,
                    cx,
                )?;
                ensure!(ws.plugins.manager.page == Page::Marketplace);
                ensure!(!ws.accepts_native_text() && ws.plugins.composition.is_empty());
                press(ws, "1", window, cx)?;
                ensure!(ws.plugins.manager.page == Page::Installed);

                press(ws, "/", window, cx)?;
                ensure!(ws.plugin_commit("Rust", window, cx));
                press(ws, "enter", window, cx)?;
                press(ws, "/", window, cx)?;
                ensure!(ws.plugin_commit("x", window, cx));
                let details = ws.plugin_manager_view().inspector_tabs(&layout);
                click_manager(
                    ws,
                    (details.hit_columns(1).start, layout.detail.y),
                    1,
                    window,
                    cx,
                )?;
                ensure!(
                    ws.plugins.manager.detail_page == Detail::Rules && !ws.accepts_native_text()
                );
                ensure!(ws.plugins.manager.search == "Rust");

                press(ws, "/", window, cx)?;
                click_manager(ws, (rows.x + 1, rows.y), 2, window, cx)?;
                ensure!(ws.plugins.manager.detail.is_some() && !ws.accepts_native_text());
                press(ws, "/", window, cx)?;
                let y = layout.summary.y + 1;
                let view = ws.plugin_manager_view();
                let actions = layout.action_area();
                ensure!((actions.x..actions.x + actions.w).all(|x| !matches!(
                    view.browser_hit(area, x, actions.y, actions.y as f32),
                    Some(BrowserHit::Action(
                        BrowserAction::Commands | BrowserAction::Zip
                    ))
                )));
                let settings = (layout.summary.x..layout.summary.x + layout.summary.w)
                    .find(|&x| {
                        matches!(
                            view.browser_hit(area, x, y, y as f32),
                            Some(BrowserHit::Action(BrowserAction::Settings))
                        )
                    })
                    .context("Settings button")?;
                click_manager(ws, (settings, y), 1, window, cx)?;
                ensure!(ws.plugins.manager.detail_page == Detail::Settings);
                ensure!(!ws.accepts_native_text() && ws.plugins.manager.search == "Rust");
                Ok(())
            })
        })?
    })
}

/// Send a press to a cell of the visible manager and keep the window's real grid transform.
fn click_manager(
    workspace: &mut Workspace,
    (column, row): (usize, usize),
    count: usize,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    let area = workspace.plugin_manager_area();
    let position = workspace
        .metrics
        .at((area.x + column) as f32 + 0.5, (area.y + row) as f32 + 0.5);
    ensure!(workspace.plugin_click(
        &MouseDownEvent {
            position,
            click_count: count,
            ..Default::default()
        },
        window,
        cx
    ));
    Ok(())
}

/// Scroll to the last completion, reverse at its boundary and click the visible top candidate.
#[test]
#[ignore = "requires the Windows native renderer"]
fn native_completion_wheel_and_click_share_the_visible_rows() -> Result<()> {
    use crate::grid::workspace::layout::Focus;
    use gpui::{ScrollDelta, ScrollEvent};
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let options = session::Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            let _keep_temp = temp;
            app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<()> {
                    ws.sync(window, cx);
                    press(ws, "i", window, cx)?;
                    ws.show_insert_candidates(
                        0,
                        (0..30).map(|i| format!("item{i}")).collect(),
                        false,
                        cx,
                    );
                    let (menu, _, _) = ws
                        .completion_menu(window)
                        .context("visible completion list")?;
                    let position = menu.bounds().center();
                    for (delta, expected) in [(-64., 29), (-1., 29), (2., 27)] {
                        ws.scroll(
                            &ScrollEvent {
                                position,
                                delta: ScrollDelta::Lines(point(0., delta)),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                        ensure!(
                            ws.completion_items().context("wheel dismissed popup")?.1 == expected
                        );
                    }
                    ensure!(ws.projects.active().editor.buffer().scroll.y().target() == 0);
                    Ok(())
                })
            })??;
            let deadline = std::time::Instant::now() + Duration::from_secs(6);
            loop {
                let top = app.update(|app| {
                    handle.update(app, |ws, window, _| {
                        let (menu, ..) = ws.completion_menu(window)?;
                        let bounds = menu.bounds();
                        menu.hit(point(bounds.center().x, bounds.top() + px(1.)), ws.metrics)
                    })
                })?;
                if top.is_some_and(|index| index > 0) {
                    break;
                }
                ensure!(
                    std::time::Instant::now() < deadline,
                    "completion viewport did not scroll"
                );
                app.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
            app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<()> {
                    let (menu, labels, _) = ws.completion_menu(window).context("scrolled popup")?;
                    let bounds = menu.bounds();
                    let position = point(bounds.center().x, bounds.top() + px(1.));
                    let index = menu.hit(position, ws.metrics).context("painted top row")?;
                    let expected = labels[index].to_owned();
                    ws.mouse_down(
                        &MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            click_count: 1,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    ensure!(ws.completion_items().is_none());
                    ensure!(
                        ws.projects
                            .active()
                            .editor
                            .vim()
                            .doc
                            .text
                            .starts_with(&expected)
                    );
                    Ok(())
                })
            })?
        },
    )
}

/// Native wheel events retain the same painted cursor owner and inset after a rapid burst.
#[test]
#[ignore = "requires the Windows native renderer"]
fn native_grid_view_wheel_burst_retains_cursor_owner_and_clip() -> Result<()> {
    use crate::grid::workspace::viewport::CursorSpace;
    use gpui::{ScrollDelta, ScrollEvent};
    use serde_json::json;
    run_workspace(async |handle, app| {
        for (revision, role) in [(10, "list"), (11, "text")] {
            app.update(|app| handle.update(app, |ws, window, cx| -> Result<()> {
                install_surface(ws, false)?;
                let content = if role == "list" {
                    json!({"type":"list", "rows": (0..300).map(|i|
                        json!({"id":i.to_string(), "text":format!("item {i}")})).collect::<Vec<_>>()})
                } else {
                    json!({"type":"text","document":{"id":"diff", "read_only":true,
                        "text":(0..300).map(|i| format!("line {i}\n")).collect::<String>(),
                        "presentation":{"rows":(0..300).collect::<Vec<_>>(),"scroll_group":"diff"}}})
                };
                let key = ws.plugins.surface.key.clone().context("wheel owner")?;
                let surface = Arc::make_mut(&mut ws.plugins.view).surfaces.get_mut(&key).unwrap();
                // install_surface already published its own revision; this replacement must advance.
                let revision = revision.max(surface.revision + 1);
                surface.revision = revision;
                let frame = Arc::make_mut(&mut surface.frame);
                frame.input = None;
                frame.panel = Some(serde_json::from_value(json!({"id":"wheel-test", "revision":revision,
                    "focus":role,"focus_revision":revision,"layout":{"type":"pane","id":role},
                    "panes":[{"id":role,"title":role,"content":content}]}))?);
                ws.plugins.surface.attach(key, surface, true);
                ws.sync_native_plugin_panel();
                ws.sync(window, cx);
                // Build the retained layers even when the native test window is hidden.
                ensure!(ws.native_plugin_element(window, cx).is_some());
                let area = ws.native_overlay().context("native viewport")?.pane_area(role).context("laid-out wheel pane")?;
                for _ in 0..20 {
                    ensure!(ws.native_plugin_scroll(&ScrollEvent {
                        position: ws.metrics.at((area.x + 5) as f32, (area.y + 5) as f32),
                        delta: ScrollDelta::Lines(point(0., -3.)), ..Default::default()
                    }, window, cx));
                }
                Ok(())
            }))??;
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                let settled = app.update(|app| {
                    handle.update(app, |ws, window, cx| -> Result<bool> {
                        // Hidden native windows do not receive display frames; pump the production path.
                        ws.scroll_frame(
                            [nanobug::animation::scroll::ScrollInput::Advance; 3],
                            window,
                            cx,
                        );
                        let panel = ws.native_overlay().context("retained wheel panel")?;
                        if panel.scrolling() {
                            return Ok(false);
                        }
                        let (x, y, _, _, visible) = ws.plugin_caret().context("wheel caret")?;
                        let viewport = panel
                            .cursor_viewport(ws.metrics)
                            .with_context(|| format!("{role} wheel cursor viewport"))?;
                        ensure!(
                            visible && viewport.clip.contains(&ws.metrics.at(x, y)),
                            "{role} wheel cursor left its clip"
                        );
                        ensure!(
                            ws.last_cursor_space
                                == Some(CursorSpace::NativePlugin(viewport.panel.entity_id())),
                            "{role} wheel lost its retained cursor layer"
                        );
                        ensure!(viewport.scroll.unwrap().position() > 10.);
                        ensure!(
                            y == (viewport.area.y + 3) as f32,
                            "{role} wheel lost its fourth-row margin: {y}"
                        );
                        Ok(true)
                    })
                })??;
                if settled {
                    break;
                }
                ensure!(
                    std::time::Instant::now() < deadline,
                    "{role} wheel animation did not settle"
                );
                app.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
        }
        Ok(())
    })
}

/// Replays rapid wheel input through publication, retained drawing and the workspace frame pump.
#[test]
#[ignore = "requires the Windows native renderer"]
fn native_folded_diff_rapid_wheel_does_not_jump_or_unfold() -> Result<()> {
    use gpui::{ScrollDelta, ScrollEvent};
    use nanobug::animation::scroll::ScrollInput;
    use nanobug_plugin_sdk::{
        comparison::{ComparisonPane, two_way},
        panel::{Panel, TextDocument},
    };
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    let options = session::Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |ws| ws.plugins.options = None,
        async move |handle, app| {
            let _keep_temp = temp;
            app.update(|app| {
                handle.update(app, |ws, window, cx| -> Result<()> {
                    install_surface(ws, false)?;
                    let old = (0..50_000)
                        .map(|i| format!("source line {i:05} 中文"))
                        .collect::<Vec<_>>();
                    let mut new = old.clone();
                    for i in (250..50_000).step_by(500) {
                        new[i] = format!("changed line {i:05}");
                    }
                    let (old, new) = (old.join("\n"), new.join("\n"));
                    let diff = nanobug_comparison::compare(&old, &new);
                    let pane = |id: &str, text| {
                        ComparisonPane::new(
                            id,
                            id,
                            TextDocument {
                                id: id.into(),
                                text,
                                ..Default::default()
                            },
                        )
                    };
                    let view = two_way(pane("new", new), pane("old", old), &diff.rows, "diff")
                        .with_unchanged_folding("Alt+z", 3);
                    let key = ws.plugins.surface.key.clone().context("wheel owner")?;
                    let surface = Arc::make_mut(&mut ws.plugins.view)
                        .surfaces
                        .get_mut(&key)
                        .unwrap();
                    surface.revision += 1;
                    let frame = Arc::make_mut(&mut surface.frame);
                    frame.input = None;
                    frame.panel = Some(Panel {
                        id: "folded-wheel".into(),
                        revision: surface.revision,
                        focus: Some("new".into()),
                        focus_revision: surface.revision,
                        layout: view.layout,
                        panes: view.panes,
                        ..Default::default()
                    });
                    ws.plugins.surface.attach(key, surface, true);
                    ws.sync(window, cx);
                    ensure!(ws.native_plugin_element(window, cx).is_some());
                    Ok(())
                })
            })??;
            // Frame callbacks measure the native event/render pump, not GPU presentation timestamps.
            fn sample_frames(
                window: &mut gpui::Window,
                frames: Arc<std::sync::Mutex<Vec<std::time::Instant>>>,
                active: Arc<std::sync::atomic::AtomicBool>,
            ) {
                window.on_next_frame(move |window, _| {
                    if active.load(std::sync::atomic::Ordering::Relaxed) {
                        frames.lock().unwrap().push(std::time::Instant::now());
                        sample_frames(window, frames, active);
                    }
                });
            }
            let frames = Arc::new(std::sync::Mutex::new(Vec::new()));
            let sampling = Arc::new(std::sync::atomic::AtomicBool::new(true));
            app.update_window(handle.into(), |_, window, _| {
                sample_frames(window, frames.clone(), sampling.clone())
            })?;
            let mut timings = Vec::new();
            for tick in 0..240 {
                let direction = if (tick.min(179) / 12) % 2 == 0 {
                    1.
                } else {
                    -1.
                };
                let (previous, position) = app.update(|app| {
                    handle.update(app, |ws, window, cx| -> Result<(f32, f32)> {
                        let started = std::time::Instant::now();
                        let panel = ws.native_overlay().context("folded panel")?;
                        let editor = panel.editor().context("folded editor")?;
                        // Live frame callbacks can advance the previous direction between inputs.
                        // Compare within this dispatch, after that movement and before the reversal.
                        let previous = editor.buffer().scroll.y().position();
                        ensure!(
                            editor.visual_rows(50, &ws.spacing).len() < 1_000,
                            "wheel unfolded a large source region"
                        );
                        let id = if direction > 0. { "new" } else { "old" };
                        let area = panel.pane_area(id).context("hovered comparison")?;
                        if tick < 180 {
                            ensure!(ws.native_plugin_scroll(
                                &ScrollEvent {
                                    position:
                                        ws.metrics.at((area.x + 5) as f32, (area.y + 5) as f32),
                                    delta: ScrollDelta::Lines(point(0., -3. * direction)),
                                    ..Default::default()
                                },
                                window,
                                cx
                            ));
                        }
                        ws.scroll_frame([ScrollInput::Advance; 3], window, cx);
                        ensure!(ws.native_plugin_element(window, cx).is_some());
                        timings.push(started.elapsed().as_secs_f64() * 1_000.);
                        Ok((
                            previous,
                            ws.native_overlay()
                                .unwrap()
                                .editor()
                                .unwrap()
                                .buffer()
                                .scroll
                                .y()
                                .position(),
                        ))
                    })
                })??;
                ensure!(
                    (position - previous) * direction >= -0.01,
                    "folded viewport reversed at frame {tick}: {previous} -> {position}"
                );
                app.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
            }
            timings.sort_by(f64::total_cmp);
            sampling.store(false, std::sync::atomic::Ordering::Relaxed);
            let mut intervals: Vec<_> = frames
                .lock()
                .unwrap()
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).as_secs_f64() * 1_000.)
                .collect();
            intervals.sort_by(f64::total_cmp);
            ensure!(intervals.len() > 10, "native frame samples missing");
            eprintln!(
                "folded 50k native wheel update p50={:.3}ms p95={:.3}ms p99={:.3}ms; frame callbacks={} interval_p50={:.3}ms interval_p95={:.3}ms (no pixel readback; not GPU presentation)",
                timings[119],
                timings[227],
                timings[237],
                intervals.len(),
                intervals[intervals.len() / 2],
                intervals[intervals.len() * 95 / 100]
            );
            Ok(())
        },
    )
}

#[test]
#[ignore = "requires offscreen Windows GPUI"]
fn native_manager_filter_warning_keeps_the_list_and_leaves_with_its_owner() -> Result<()> {
    use crate::grid::render::MessageLevel;
    run_workspace(async |handle, app| {
        handle.update(app, |ws, window, cx| -> Result<()> {
            ws.plugins.view = Arc::new(manager_list_view()?);
            ws.plugins.open = true;
            ws.sync(window, cx);
            press(ws, "/", window, cx)?;
            ensure!(ws.plugin_commit("Rust", window, cx));
            let area = ws.plugin_manager_area();
            let entries = ws.plugin_manager_view().entries_area(area);
            let caret = ws.plugin_caret();
            ensure!(ws.plugin_commit(&"x".repeat(65536), window, cx));
            ensure!(
                ws.plugin_manager_view().entries_area(area) == entries,
                "the rejected input removed a visible package row"
            );
            let notice = ws
                .notifications
                .latest()
                .context("missing filter warning")?;
            ensure!(notice.matches_message(
                MessageLevel::Warning,
                i18n::text("plugin_feedback.input_kept")
            ));
            ensure!(ws.notification_layers(cx)[0].1 == area);
            ensure!(ws.accepts_native_text() && ws.plugin_caret() == caret);
            press(ws, "enter", window, cx)?;
            ensure!(ws.plugins.manager.search == "Rust");
            press(ws, "escape", window, cx)?;
            press(ws, "escape", window, cx)?;
            ensure!(!ws.plugins.open && ws.notification_layer(cx).is_none());
            Ok(())
        })?
    })
}

/// Verify that the list can scroll and open the row that the cursor and mouse show as selected.
#[test]
#[ignore = "requires the Windows native renderer"]
fn plugin_list_uses_the_same_rows_for_render_caret_and_clicks() -> Result<()> {
    run_workspace(async |handle, cx| {
        cx.update(|app| {
            handle.update(app, |workspace, window, cx| -> Result<()> {
                workspace.plugins.view = Arc::new(manager_list_view()?);
                workspace.plugins.open = true;
                workspace.sync(window, cx);
                let view = workspace.plugin_manager_view();
                let initial = view.rows();
                for _ in 0..1000 {
                    let next = view.rows();
                    ensure!(
                        std::ptr::eq(&initial[0], &next[0]),
                        "unchanged list rebuilt on navigation read"
                    );
                }
                let area = workspace.plugin_manager_area();
                let list = workspace.plugin_manager_view().plugin_list_layout(area);
                ensure!(list.entries.h > 1 && list.entries.h < 30);
                press(workspace, "end", window, cx)?;
                let (x, y, _, insert, visible) = workspace.plugin_caret().context("List caret")?;
                ensure!(visible && !insert && x == (area.x + list.entries.x) as f32);
                ensure!(y == (area.y + list.entries.y + list.entries.h - 1) as f32);
                press(workspace, "/", window, cx)?;
                ensure!(workspace.plugin_commit("Rust", window, cx));
                press(workspace, "escape", window, cx)?;
                ensure!(workspace.plugins.manager.search.is_empty());
                ensure!(workspace.plugin_caret() == Some((x, y, 1., insert, visible)));
                let first = workspace
                    .plugin_manager_view()
                    .plugin_list(list.entries.h, 30)
                    .range()
                    .start;
                click_manager(workspace, (list.entries.x, list.entries.y), 2, window, cx)?;
                let record = &workspace.plugins.view.installed[first];
                let namespace = record.release.manifest.identity().namespace();
                ensure!(workspace.plugins.manager.detail.as_deref() == Some(namespace.as_str()));
                ensure!(workspace.plugin_manager_area() == area);
                let tabs = workspace.plugin_manager_view().inspector_tabs(&list);
                let overview_end = tabs.hit_columns(0).end;
                click_manager(
                    workspace,
                    (tabs.hit_columns(1).start, list.detail.y),
                    1,
                    window,
                    cx,
                )?;
                ensure!(workspace.plugins.manager.detail_page == super::Detail::Rules);
                click_manager(workspace, (overview_end, list.detail.y), 1, window, cx)?;
                ensure!(
                    workspace.plugins.manager.detail_page == super::Detail::Rules,
                    "title divider is inert"
                );
                click_manager(workspace, (overview_end - 1, list.detail.y), 1, window, cx)?;
                ensure!(workspace.plugins.manager.detail_page == super::Detail::Overview);
                press(workspace, "q", window, cx)?;
                ensure!(
                    workspace.plugins.manager.detail.is_none()
                        && workspace.plugins.manager.selection == first
                );
                press(workspace, "/", window, cx)?;
                ensure!(workspace.plugin_commit("Rust", window, cx));
                ensure!(workspace.plugin_manager_view().rows().len() == 30);
                press(workspace, "enter", window, cx)?;
                let filtered = workspace.plugin_manager_view();
                let matches = filtered.rows();
                ensure!(matches.len() == 1 && matches[0].label == "Rust");
                ensure!(workspace.plugins.manager.selection == 0);
                press(workspace, "/", window, cx)?;
                ensure!(workspace.plugin_commit("x", window, cx));
                press(workspace, "escape", window, cx)?;
                ensure!(workspace.plugin_manager_view().rows().len() == 1);
                press(workspace, "escape", window, cx)?;
                ensure!(
                    workspace.plugins.open && workspace.plugin_manager_view().rows().len() == 30
                );

                for (cols, rows) in [(30, 9), (35, 12), (56, 13), (92, 25), (142, 40), (240, 90)] {
                    let grid = crate::grid::render::Rect {
                        w: cols,
                        h: rows,
                        ..Default::default()
                    };
                    let area = super::ManagerWindow::area(grid, cols as f32, rows as f32, 0.);
                    let list = ListLayout::new(area, &workspace.spacing, None);
                    ensure!(area.x + area.w <= cols && area.y + area.h <= rows);
                    ensure!(area.w == (cols * 4 + 2) / 5 && area.h == (rows * 4 + 2) / 5);
                    ensure!((cols - area.w).abs_diff(2 * area.x) <= 1);
                    ensure!((rows - area.h).abs_diff(2 * area.y) <= 1);
                    let bounds = list.filter.bounds();
                    let filter = list.filter.text_area();
                    ensure!(list.entries.h > 0 && filter.w >= 16);
                    ensure!(list.action_area().y >= list.entries.y + list.entries.h);
                    ensure!(list.action_area().h == 1);
                    let actions = list.prompt_actions(&workspace.spacing).button_columns();
                    ensure!(actions[1].end == filter.x + filter.w);
                    ensure!(
                        list.tabs(&workspace.plugins.manager, &workspace.spacing)
                            .visible()
                            .count()
                            == 2
                    );
                    ensure!(list.list.x == 0 && list.list.y == 0 && list.list.h == area.h);
                    ensure!(bounds.y == 1 && bounds.y + bounds.h <= list.entries.y);
                    ensure!(list.summary.y == list.list.y && list.summary.x == list.detail.x);
                    ensure!(list.summary.w == list.detail.w && list.summary.h <= 5);
                    ensure!(list.summary.y + list.summary.h == list.detail.y);
                    ensure!(list.detail.y + list.detail.h == area.h);
                    if !list.compact {
                        let minimum = if i18n::locale() == Locale::English {
                            27
                        } else {
                            24
                        };
                        ensure!(list.list.w == (area.w / 5).max(minimum));
                        ensure!(list.list.x + list.list.w < list.summary.x);
                    }
                }
                Ok(())
            })?
        })?;
        if let Some(evidence) = std::env::var_os("NANOBUG_PLUGIN_LAYOUT_EVIDENCE") {
            capture_plugin_manager(handle, cx, Path::new(&evidence)).await?;
        }
        cx.update(|app| handle.update(app, verify_manager_title_closes))?
    })
}

/// Read the title strip from the first frame drawn after each numeric shortcut.
#[test]
#[ignore = "requires the Windows native renderer"]
fn plugin_tabs_repaint_on_the_first_keypress() -> Result<()> {
    run_workspace(async |handle, cx| {
        let (list_row, detail_row) = cx.update(|app| {
            handle.update(app, |workspace, window, cx| -> Result<_> {
                workspace.plugins.view = Arc::new(manager_list_view()?);
                workspace.plugins.open = true;
                workspace.sync(window, cx);
                let area = workspace.plugin_manager_area();
                let layout = workspace.plugin_manager_view().plugin_list_layout(area);
                Ok((layout.list.y, layout.detail.y))
            })
        })??;

        let capture = |app: &mut App, row| -> Result<image::RgbaImage> {
            let (bounds, scale) = handle.update(app, |workspace, window, _| {
                let mut area = workspace.plugin_manager_area();
                area.y += row;
                area.h = 1;
                (area.pixels(workspace.metrics), window.scale_factor())
            })?;
            app.update_window(handle.into(), |_, window, app| {
                window.draw(app).clear(app);
                let image = window.render_to_image()?;
                let to_pixel = |value: Pixels| (f32::from(value) * scale).round() as u32;
                Ok(image::imageops::crop_imm(
                    &image,
                    to_pixel(bounds.left()),
                    to_pixel(bounds.top()),
                    to_pixel(bounds.size.width),
                    to_pixel(bounds.size.height),
                )
                .to_image())
            })?
        };

        for (detail, keys) in [(false, &["2", "1"][..]), (true, &["4", "5", "6", "3"])] {
            let row = if detail { detail_row } else { list_row };
            if detail {
                cx.update(|app| {
                    handle.update(app, |workspace, window, cx| {
                        press(workspace, "enter", window, cx)?;
                        ensure!(workspace.plugins.manager.detail.is_some());
                        Ok::<_, anyhow::Error>(())
                    })
                })??;
            }
            let mut before = cx.update(|app| capture(app, row))?;
            for &binding in keys {
                cx.update(|app| {
                    handle.update(app, |workspace, window, cx| {
                        press(workspace, binding, window, cx)
                    })
                })??;
                let after = cx.update(|app| capture(app, row))?;
                ensure!(
                    before.pixels().zip(after.pixels()).any(|(before, after)| {
                        before.0[..3]
                            .iter()
                            .zip(&after.0[..3])
                            .any(|(left, right)| left.abs_diff(*right) > 30)
                    }),
                    "first press of {binding} did not repaint tabs on row {row}"
                );
                before = after;
            }
        }
        Ok(())
    })
}

/// Use the workspace's middle button route with live caption positions after each close.
fn verify_manager_title_closes(
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    use super::Page;

    for (page, next) in [
        (Page::Installed, Some(Page::Marketplace)),
        (Page::Marketplace, None),
    ] {
        let area = workspace.plugin_manager_area();
        let layout = workspace.plugin_manager_view().plugin_list_layout(area);
        let tabs = layout.tabs(&workspace.plugins.manager, &workspace.spacing);
        let hit = tabs.hit_columns(page as usize);
        ensure!(!hit.is_empty());
        let position = workspace.metrics.at(
            (area.x + hit.end - 1) as f32 + 0.5,
            (area.y + layout.list.y) as f32 + 0.5,
        );
        workspace.middle_mouse_down(
            &MouseDownEvent {
                button: MouseButton::Middle,
                position,
                click_count: 1,
                ..Default::default()
            },
            window,
            cx,
        );
        ensure!(workspace.plugins.open == next.is_some());
        if let Some(next) = next {
            ensure!(workspace.plugins.manager.page == next);
            let tabs = layout.tabs(&workspace.plugins.manager, &workspace.spacing);
            ensure!(
                tabs.hit_columns(page as usize).is_empty()
                    && !tabs.hit_columns(next as usize).is_empty()
            );
        }
    }
    Ok(())
}

/// Provide package rows with different versions, enablement, and one matching catalog update.
fn manager_list_view() -> Result<session::View> {
    let names = ["Rust", "Vue", "Markdown"];
    let versions = ["0.1.0", "0.2.1", "0.1.1"];
    let mut installed = Vec::new();
    for index in 0..30 {
        let name = names.get(index).map_or_else(|| {
            format!("Plugin {index:02} with a long display name to check the width of the Name column")
        }, |name| (*name).to_owned());
        installed.push(serde_json::from_value::<nanobug::plugins::package::Installed>(serde_json::json!({
            "release": {
                "manifest": {
                    "name": name, "id": format!("fixture-{index}"), "version": versions.get(index).unwrap_or(&"0.1.0"),
                    "engines": { "nanobug": "^0.1.0" },
                    "description": "Preview Rust files, show syntax and jump to symbols. ".repeat(6),
                    "translations": { "zh-CN": { "description": "为当前项目提供语法高亮、符号跳转与工作区导航。用于检查长描述在字符面板中能显示两行，并在空间用尽时加上省略号。".repeat(3) } }
                },
                "digest": "fixture", "files": {}, "source": "fixture.zip"
            },
            "grants": [], "enabled": index != 1
        }))?);
    }
    let catalog = vec![session::CatalogEntry {
        identity: installed[2].release.manifest.identity(),
        version: "0.2.0".parse()?,
        description: "A newer Markdown release".into(),
        translations: Default::default(),
        zip: "markdown.zip".into(),
    }];
    Ok(session::View {
        installed: Arc::new(installed),
        catalog: Arc::new(catalog),
        ..Default::default()
    })
}

/// The cleanup action changes with its checkbox in one real native frame, without executing it.
#[test]
#[ignore = "requires Windows DirectWrite/DirectX"]
fn native_reactive_cleanup_paints_and_disables_action_without_an_extra_key() -> Result<()> {
    run_workspace(async |handle, app| {
        app.update(|app| {
            handle.update(app, |ws, window, cx| -> Result<()> {
                let fixture = manager_list_view()?;
                let release = fixture.installed[0].release.clone();
                let namespace = release.manifest.identity().namespace();
                ws.plugins.view = Arc::new(session::View {
                    retained: Arc::new(BTreeMap::from([(namespace.clone(), release)])),
                    ..Default::default()
                });
                ws.plugins.open = true;
                ws.plugins.manager.detail = Some(namespace);
                ws.plugins.manager.detail_page = super::Detail::Cleanup;
                ws.plugins.manager.reset_cleanup();
                ws.sync(window, cx);
                ensure!(!ws.plugin_manager_view().rows()[1].disabled);
                press(ws, "enter", window, cx)?;
                let view = ws.plugin_manager_view();
                let rows = view.rows();
                ensure!(rows[1].disabled && matches!(rows[1].target, super::rows::Target::None));
                Ok(())
            })??;
            app.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            handle.update(app, |ws, _, _| -> Result<()> {
                ensure!(
                    ws.plugin_controls_frame().is_none(),
                    "actual paint did not finish control publication"
                );
                Ok(())
            })??;
            Ok(())
        })
    })
}

/// Save the full workspace for `handle` through DirectX in `evidence` using the native app `cx`.
async fn capture_plugin_manager(
    handle: WindowHandle<Workspace>,
    cx: &mut AsyncApp,
    evidence: &Path,
) -> Result<()> {
    fs::create_dir_all(evidence)?;
    let _locale = RestoreLocale(i18n::locale());
    for (locale, name, width, height, filtering, detail) in [
        (Locale::English, "manager-en.png", 1120., 680., false, false),
        (
            Locale::SimplifiedChinese,
            "manager-zh.png",
            1120.,
            680.,
            false,
            false,
        ),
        (
            Locale::SimplifiedChinese,
            "manager-detail-zh.png",
            1120.,
            680.,
            false,
            true,
        ),
        (
            Locale::SimplifiedChinese,
            "manager-wide-zh.png",
            1600.,
            1000.,
            false,
            false,
        ),
        (
            Locale::SimplifiedChinese,
            "manager-detail-wide-zh.png",
            1600.,
            1000.,
            false,
            true,
        ),
        (
            Locale::SimplifiedChinese,
            "manager-filter-zh.png",
            1120.,
            680.,
            true,
            false,
        ),
        (
            Locale::SimplifiedChinese,
            "manager-compact-zh.png",
            360.,
            300.,
            true,
            false,
        ),
        (
            Locale::SimplifiedChinese,
            "manager-detail-compact-zh.png",
            360.,
            300.,
            false,
            true,
        ),
    ] {
        cx.update(|cx| {
            handle.update(cx, |_, window, _| {
                window.resize(size(px(width), px(height)))
            })
        })?;
        cx.background_executor()
            .timer(Duration::from_millis(60))
            .await;
        cx.update(|cx| -> Result<()> {
            handle.update(cx, |workspace, window, cx| -> Result<()> {
                i18n::set_locale(locale);
                workspace.plugins.manager.selection = 0;
                workspace.plugins.manager.detail = None;
                workspace.plugins.manager.prompt = None;
                workspace.plugins.manager.search.clear();
                workspace.sync(window, cx);
                let area = workspace.plugin_manager_area();
                ensure!(workspace.docked_plugins());
                ensure!(
                    area == workspace
                        .layout
                        .visible_region(workspace.layout.pane_area())
                );
                // The bottom border is drawn inside its grid row. All content ends above it.
                let content_bottom =
                    area.pixels(workspace.metrics).bottom() - px(workspace.metrics.lh);
                ensure!(content_bottom <= workspace.footer_bounds().top());
                if detail {
                    press(workspace, "enter", window, cx)?;
                    ensure!(workspace.plugins.manager.detail.is_some());
                    ensure!(workspace.plugin_manager_area() == area);
                }
                if filtering && workspace.plugins.manager.prompt.is_none() {
                    press(workspace, "/", window, cx)?;
                    ensure!(workspace.plugin_commit("Rust", window, cx));
                }
                // Keep the still image focused on layout; caret geometry is verified above.
                let cell_width = workspace.metrics.cw;
                workspace.cursor.update(cx, |cursor, cx| {
                    cursor.set(Default::default(), false, cell_width, false, window, cx);
                });
                window.refresh();
                Ok(())
            })??;
            Ok(())
        })?;
        cx.update(|cx| -> Result<()> {
            cx.update_window(handle.into(), |_, window, cx| -> Result<()> {
                window.draw(cx).clear(cx);
                window.render_to_image()?.save(evidence.join(name))?;
                Ok(())
            })??;
            Ok(())
        })?;
    }
    cx.update(|cx| {
        handle.update(cx, |workspace, window, cx| {
            workspace.plugins.manager.detail = None;
            workspace.sync(window, cx);
        })
    })?;
    Ok(())
}

fn search(workspace: &mut Workspace) {
    workspace.plugins.manager.search = "previous".into();
    workspace.plugins.manager.prompt = Some(Input::new(Prompt::Search, "编辑器".into()));
}

#[test]
#[ignore = "requires a Windows desktop and a working DirectX device"]
fn canvas_svg_atlas_releases_retired_keys_in_real_workspace() -> Result<()> {
    run_workspace(async |handle, cx| cx.update(|cx| verify_svg_release(handle, cx)))
}

fn verify_svg_release(handle: WindowHandle<Workspace>, cx: &mut App) -> Result<()> {
    use crate::grid::workspace::editor_close::CloseTarget;
    use crate::ui::native_atlas::NativeAtlases;

    // A square source lets both native dimensions use the exact SVG key in the lookup.
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><rect width="20" height="20"/></svg>"#;
    let draw = |count| {
        serde_json::from_value::<Vec<nanobug_plugin_sdk::canvas::Draw>>(serde_json::Value::Array(
            [3.25, 31.25]
                .into_iter()
                .take(count)
                .map(|left| {
                    serde_json::json!({"op": "svg", "asset": "mark.svg",
                    "bounds": [left, 3.25, 20.0, 20.0], "color": 0xffffffffu32})
                })
                .collect(),
        ))
    };
    for (scale, close) in [(1., false), (1.25, true), (1.5, false), (2., true)] {
        let (root, tab_count) = handle.update(cx, |workspace, _, _| {
            (
                workspace.projects.active().root.clone(),
                workspace.projects.len(),
            )
        })?;
        let fixture = root.join(format!("atlas-project-{scale}"));
        fs::create_dir(&fixture)?;
        let key = handle.update(cx, |workspace, window, cx| -> Result<_> {
            let (index, _) = workspace.projects.add(fixture, None);
            ensure!(workspace.select_tab(index, window, cx));
            install_surface(workspace, true)?;
            let key = workspace
                .plugins
                .surface
                .key
                .clone()
                .context("active Canvas")?;
            let surface = Arc::make_mut(&mut workspace.plugins.view)
                .surfaces
                .get_mut(&key)
                .context("active Canvas frame")?;
            Arc::make_mut(&mut surface.frame)
                .canvas
                .as_mut()
                .context("Canvas drawing")?
                .draw = draw(2)?;
            surface.drawing = Some(Arc::new(PreparedCanvas {
                paths: Vec::new(),
                assets: BTreeMap::from([(
                    "mark.svg".into(),
                    Asset::Svg {
                        id: format!("nanobug-plugin-svg:probe-{scale}").into(),
                        bytes: svg.to_vec(),
                    },
                )]),
                resource_bytes: svg.len(),
                reports_underlines: false,
            }));
            surface.revision += 1;
            window.set_scale_factor(scale);
            workspace.sync_native_plugin_panel();
            workspace.sync(window, cx);
            Ok(key)
        })??;

        let (atlas, keys) = cx
            .update_window(handle.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                cx.global::<NativeAtlases>()
                    .test_atlas(window.window_handle().window_id())
            })?
            .context("real native atlas")?;
        ensure!(
            keys.len() == 1,
            "both draws must share one SVG key at {scale}"
        );
        let key_params = &keys[0];
        let cached = || atlas.get_or_insert_with(key_params.clone().into(), &mut || Ok(None));
        let tile = cached()?.context("calculated SVG key must match GPUI at native scale")?;

        handle.update(cx, |workspace, window, cx| -> Result<()> {
            let surface = Arc::make_mut(&mut workspace.plugins.view)
                .surfaces
                .get_mut(&key)
                .context("active Canvas frame")?;
            Arc::make_mut(&mut surface.frame)
                .canvas
                .as_mut()
                .context("Canvas drawing")?
                .draw = draw(1)?;
            surface.revision += 1;
            workspace.sync_native_plugin_panel();
            workspace.sync(window, cx);
            Ok(())
        })??;
        cx.update_window(handle.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx);
        })?;
        ensure!(
            cached()? == Some(tile),
            "the surviving draw still uses the shared key"
        );

        handle.update(cx, |workspace, window, cx| -> Result<()> {
            if close {
                workspace.request_close(CloseTarget::Tab, window, cx);
                ensure!(
                    workspace.projects.len() == tab_count,
                    "fixture project did not close"
                );
                // The fixture supplies views directly; the runtime would remove the closed scope.
                Arc::make_mut(&mut workspace.plugins.view)
                    .surfaces
                    .remove(&key);
            } else {
                workspace.plugins.surface.key = None;
            }
            workspace.sync_native_plugin_panel();
            workspace.sync(window, cx);
            Ok(())
        })??;
        ensure!(
            cached()? == Some(tile),
            "the old scene remains until replaced"
        );
        cx.update_window(handle.into(), |_, window, cx| -> Result<()> {
            window.draw(cx).clear(cx);
            ensure!(
                cached()? == Some(tile),
                "retirement must be deferred past paint"
            );
            window.simulate_next_frame(cx);
            ensure!(
                cached()?.is_none(),
                "closed scene left a native SVG atlas entry at {scale}"
            );
            let (_, keys) = cx
                .global::<NativeAtlases>()
                .test_atlas(window.window_handle().window_id())
                .context("real native atlas")?;
            ensure!(keys.is_empty());
            Ok(())
        })??;
    }
    Ok(())
}

#[test]
#[ignore = "requires native Windows text and the inspectable GPUI test atlas"]
fn canvas_atlas_keeps_open_images_and_releases_all_frames_when_last_scene_closes() -> Result<()> {
    run_workspace(async |native, cx| {
        let (project, glyphs) = cx.update(|cx| {
            native.update(cx, |workspace, _, _| {
                (
                    workspace.projects.active().root.clone(),
                    Arc::clone(&workspace.glyphs),
                )
            })
        })?;
        let options = session::Options::take(
            &mut vec![
                "--plugin-dev-profile".into(),
                project.join("atlas-profile").into_os_string(),
            ],
            &project,
        )?;
        // DirectX draws both frames, but its pinned atlas does not implement cache inspection.
        let mut headless = gpui::HeadlessAppContext::new(Arc::clone(&glyphs));
        headless.update(|cx| cx.set_global(crate::ui::icons::IconCache::default()));
        let handle = headless.open_window(size(px(920.), px(580.)), |window, cx| {
            cx.new(|cx| {
                let mut workspace = Workspace::new(
                    crate::grid::WorkspaceTabs::new(vec![project]),
                    glyphs,
                    Default::default(),
                    window,
                    cx,
                    crate::grid::PluginStartup {
                        options,
                        trace: None,
                        #[cfg(feature = "plugin-probe")]
                        probe: None,
                    },
                );
                workspace.plugins.options = None;
                workspace
            })
        })?;
        headless.update(|cx| verify_image_release(handle, cx))
    })
}

fn verify_image_release(handle: WindowHandle<Workspace>, cx: &mut App) -> Result<()> {
    for _ in 0..4 {
        let image = Arc::new(RenderImage::new(smallvec::smallvec![
            image::Frame::new(image::RgbaImage::from_pixel(
                4,
                4,
                image::Rgba([90, 90, 90, 255])
            )),
            image::Frame::new(image::RgbaImage::from_pixel(
                4,
                4,
                image::Rgba([170, 170, 170, 255])
            )),
        ]));
        let weak = Arc::downgrade(&image);
        let (active, other) = handle.update(cx, |workspace, window, cx| -> Result<_> {
            install_surface(workspace, true)?;
            let key = workspace
                .plugins
                .surface
                .key
                .clone()
                .context("active Canvas")?;
            let view = Arc::make_mut(&mut workspace.plugins.view);
            let surface = view.surfaces.get_mut(&key).context("active Canvas frame")?;
            let frame = Arc::make_mut(&mut surface.frame)
                .canvas
                .as_mut()
                .context("Canvas drawing")?;
            frame.draw = serde_json::from_value(serde_json::json!([
                {"op": "image", "bounds": [10, 10, 30, 30], "asset": "image.gif", "frame": 0},
                {"op": "image", "bounds": [50, 10, 30, 30], "asset": "image.gif", "frame": 1},
            ]))?;
            surface.drawing = Some(Arc::new(PreparedCanvas {
                paths: Vec::new(),
                assets: BTreeMap::from([("image.gif".into(), Asset::Image(Arc::clone(&image)))]),
                resource_bytes: 4 * 4 * 4 * 2,
                reports_underlines: false,
            }));
            surface.revision += 1;
            let mut other = key.clone();
            other.instance.project += 1;
            let retained = surface.clone();
            view.surfaces.insert(other.clone(), retained);
            workspace.sync_native_plugin_panel();
            workspace.plugins.collect_retired_images();
            workspace.sync(window, cx);
            Ok((key, other))
        })??;
        cx.update_window(handle.into(), |_, window, cx| -> Result<()> {
            window.draw(cx).clear(cx);
            ensure!(
                window.has_image_atlas_entry(&image),
                "both frame textures must be populated"
            );
            Ok(())
        })??;

        handle.update(cx, |workspace, window, cx| -> Result<()> {
            workspace.plugins.open = true;
            Arc::make_mut(&mut workspace.plugins.view)
                .surfaces
                .remove(&active);
            workspace.plugins.collect_retired_images();
            ensure!(
                window.has_image_atlas_entry(&image),
                "another open scene still retains the image"
            );
            Arc::make_mut(&mut workspace.plugins.view)
                .surfaces
                .remove(&other);
            workspace.plugins.collect_retired_images();
            ensure!(
                window.has_image_atlas_entry(&image),
                "the currently painted scene still holds frame textures until its replacement"
            );
            workspace.plugins.surface.key = None;
            workspace.sync_native_plugin_panel();
            workspace.sync(window, cx);
            Ok(())
        })??;
        cx.update_window(handle.into(), |_, window, cx| -> Result<()> {
            window.draw(cx).clear(cx);
            ensure!(window.has_image_atlas_entry(&image));
            window.simulate_next_frame(cx);
            ensure!(
                !window.has_image_atlas_entry(&image),
                "the replaced scene must release all frame textures"
            );
            Ok(())
        })??;
        drop(image);
        ensure!(
            weak.upgrade().is_none(),
            "prepared image pixels remained after the new view painted"
        );
    }
    Ok(())
}
