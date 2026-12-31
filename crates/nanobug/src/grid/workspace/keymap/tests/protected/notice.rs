//! Compare the same question before, during and after a native toast.
mod exit;

use super::*;
use crate::grid::render::MessageLevel;
use crate::ui::theme::{TEXT, WARNING_TEXT, style};
use anyhow::Context as _;
use gpui::{AppContext as _, AsyncApp, Bounds, Pixels, WindowHandle, px, size};
use image::RgbaImage;
use nanobug::commands::{Definition, Execution, Parameter, Risk, TargetKind, Type};
use std::{sync::Arc, time::Duration};

const REVIEW: &str = "example.review_a_long_command_identifier_covering_the_warning_text";

fn open_review(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<Execution> {
    Arc::make_mut(&mut ws.command_registry).register_named::<serde_json::Value, ()>(
        REVIEW,
        Definition::new("Review", TargetKind::Global)
            .parameter(Parameter::new("details", Type::String))
            .risk(Risk::High)
            .confirm_each_time(),
        |_, _, _| Ok(()),
        |_, _, _, _| Execution::success(()),
    )?;
    Ok(ws.execute_command(
        REVIEW,
        json!({"details":"sample"}),
        Call::user(Source::Palette),
        w,
        cx,
    ))
}

fn open_argument(
    ws: &mut Workspace,
    w: &mut Window,
    cx: &mut Context<Workspace>,
    sensitive: bool,
) -> Result<Execution> {
    let id = if sensitive {
        "example.masked"
    } else {
        "example.ordinary"
    };
    let mut field = Parameter::new("input", Type::String);
    if sensitive {
        field = field.sensitive("example.read");
    }
    Arc::make_mut(&mut ws.command_registry).register_named::<serde_json::Value, ()>(
        id,
        Definition::new("Example", TargetKind::Global)
            .parameter(field)
            .risk(Risk::Low),
        |_, _, _| Ok(()),
        |_, _, _, _| Execution::success(()),
    )?;
    Ok(ws.execute_command(id, json!({}), Call::user(Source::Palette), w, cx))
}

pub(super) async fn resize(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    cols: usize,
    rows: usize,
) -> Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(1);
    loop {
        let ready = handle.update(app, |ws, w, cx| -> Result<_> {
            ws.update_layout(w, cx);
            let area = ws.layout.visible_region(ws.layout.pane_area());
            if (area.w, area.h) == (cols, rows) {
                ws.sync(w, cx);
                return Ok(true);
            }
            ensure!(
                std::time::Instant::now() < deadline,
                "viewport {}x{} instead of {cols}x{rows}",
                area.w,
                area.h
            );
            let size = w.viewport_size()
                - size(
                    px((area.w as f32 - cols as f32) * ws.metrics.cw),
                    px((area.h as f32 - rows as f32) * ws.metrics.lh),
                );
            w.resize(size);
            Ok(false)
        })??;
        if ready {
            return Ok(());
        }
        app.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
}

fn pixels(region: Bounds<Pixels>, scale: f32) -> impl Iterator<Item = (u32, u32)> {
    let device = |p: Pixels| (f32::from(p) * scale).round() as u32;
    let cols = device(region.left())..device(region.right());
    (device(region.top())..device(region.bottom()))
        .flat_map(move |y| cols.clone().map(move |x| (x, y)))
}

pub(super) fn count_ink(
    frame: &RgbaImage,
    region: Bounds<Pixels>,
    scale: f32,
    color: u32,
) -> usize {
    let rgb = color.to_be_bytes();
    pixels(region, scale)
        .filter(|&(x, y)| frame.get_pixel(x, y).0[..3] == rgb[1..])
        .count()
}

pub(super) fn changed_pixels(
    before: &RgbaImage,
    after: &RgbaImage,
    region: Bounds<Pixels>,
    scale: f32,
) -> usize {
    pixels(region, scale)
        .filter(|&(x, y)| before.get_pixel(x, y) != after.get_pixel(x, y))
        .count()
}

async fn draw(handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<RgbaImage> {
    app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    app.background_executor()
        .timer(Duration::from_millis(230))
        .await;
    // Hidden windows do not get every animation tick. Sample the settled pane fade.
    handle.update(app, |ws, w, cx| {
        ws.layout_motion
            .advance(ws.scroll_epoch.elapsed().as_secs_f64());
        ws.cursor
            .update(cx, |cursor, cx| cursor.settle_for_capture(w, cx));
        cx.notify();
    })?;
    app.update_window(handle.into(), |_, w, cx| {
        w.draw(cx).clear(cx);
        w.render_to_image()
    })?
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_review_warning_masks_only_the_overlapping_text() -> Result<()> {
    run_key_test(async move |handle, app| {
        resize(handle, app, 60, 14).await?;
        let (job, dialog, scale, theme) = handle.update(app, |ws, w, cx| -> Result<_> {
            session_keys(
                ws,
                json!([{
                    "keys":"F8 F9","modal":"command_prompt","command":"prompt.cancel"
                }]),
                w,
                cx,
            )?;
            let job = open_review(ws, w, cx)?;
            Ok((
                job,
                ws.command_prompt_area().context("review")?,
                w.scale_factor(),
                style(cx),
            ))
        })??;
        let before = draw(handle, app).await?;
        let (body, left) = handle.update(app, |ws, w, cx| -> Result<_> {
            key(ws, "f8", false, w, cx)?;
            key(ws, "f11", false, w, cx)?;
            ensure!(!ws.accepts_native_text() && ws.command_prompt_area() == Some(dialog));
            let warning = ws.notification_layer(cx).context("expected a warning")?;
            let body = warning.bounds.dilate(-px(ws.metrics.lh));
            let mut left = body;
            left.origin.x = dialog.pixels(ws.metrics).left() + px(ws.metrics.cw);
            left.size.width = warning.bounds.left() - px(ws.metrics.cw) - left.left();
            Ok((body, left))
        })??;
        let during = draw(handle, app).await?;
        super::super::palette::capture(handle, app, "review-warning").await?;
        let ink = |frame, region, role| count_ink(frame, region, scale, theme.foreground(role));
        ensure!(
            ink(&before, body, TEXT) > 0 && ink(&before, left, TEXT) > 0,
            "missing review text"
        );
        ensure!(ink(&during, body, WARNING_TEXT) > 0, "missing warning ink");
        let overlap = ink(&during, body, TEXT);
        ensure!(overlap == 0, "{overlap} review pixels crossed the warning");
        ensure!(
            changed_pixels(&before, &during, left, scale) == 0,
            "uncovered review text changed"
        );
        app.background_executor()
            .timer(Duration::from_secs(2))
            .await;
        let after = draw(handle, app).await?;
        ensure!(
            ink(&after, body, WARNING_TEXT) == 0
                && changed_pixels(&before, &after, body, scale) == 0
        );
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(
                ws.notification_layers(cx).is_empty() && ws.command_prompt_area() == Some(dialog)
            );
            ensure!(job.status() == Status::Running && !ws.accepts_native_text());
            key(ws, "escape", false, w, cx)?;
            ensure!(job.status() == Status::Cancelled);
            Ok(())
        })?
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_review_keeps_background_notices_below_the_question() -> Result<()> {
    run_key_test(async move |handle, app| {
        resize(handle, app, 60, 14).await?;
        let (job, scale, warning, area, ink) = handle.update(app, |ws, w, cx| -> Result<_> {
            let job = open_review(ws, w, cx)?;
            ensure!(job.status() == Status::Running && !ws.accepts_native_text());
            ws.show_notice(MessageLevel::Warning, "background".to_owned(), w, cx);
            let layer = ws.notification_layer(cx).context("background warning")?;
            let area = layer.bounds.dilate(-px(ws.metrics.lh));
            Ok((
                job,
                w.scale_factor(),
                layer.panel,
                area,
                style(cx).foreground(WARNING_TEXT),
            ))
        })??;
        let covered = draw(handle, app).await?;
        ensure!(
            count_ink(&covered, area, scale, ink) == 0,
            "background warning appeared over the review"
        );
        // A larger viewport leaves this same notification above the top of the dialog.
        resize(handle, app, 100, 26).await?;
        let area = handle.update(app, |ws, _, cx| -> Result<_> {
            let layer = ws
                .notification_layer(cx)
                .context("background at full size")?;
            ensure!(
                layer.panel == warning
                    && layer.bounds.bottom()
                        < ws.command_prompt_area().unwrap().pixels(ws.metrics).top()
            );
            Ok(layer.bounds.dilate(-px(ws.metrics.lh)))
        })??;
        let wide = draw(handle, app).await?;
        ensure!(
            count_ink(&wide, area, scale, ink) > 0,
            "uncovered background warning disappeared"
        );
        handle.update(app, |ws, w, cx| -> Result<()> {
            key(ws, "escape", false, w, cx)?;
            let layer = ws.notification_layer(cx).context("background remains")?;
            ensure!(job.status() == Status::Cancelled && layer.panel == warning);
            Ok(())
        })??;
        let returned = draw(handle, app).await?;
        ensure!(
            count_ink(&returned, area, scale, ink) > 0,
            "background warning did not return"
        );
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_argument_warning_covers_the_moving_caret_without_losing_input() -> Result<()> {
    run_key_test(async move |handle, app| {
        resize(handle, app, 32, 8).await?;
        for sensitive in [false, true] {
            let (job, dialog, covered, scale, ink) =
                handle.update(app, |ws, w, cx| -> Result<_> {
                    let job = open_argument(ws, w, cx, sensitive)?;
                    let dialog = ws.command_prompt_area().context("argument")?;
                    ws.replace_text_in_range(None, "sample", w, cx);
                    let before = ws.caret();
                    ws.replace_text_in_range(None, "\n", w, cx);
                    let warning = ws.notification_layer(cx).context("validation warning")?;
                    ensure!(
                        ws.notifications
                            .latest()
                            .is_some_and(|notice| notice.message()
                                == nanobug::i18n::text("command_prompt.invalid"))
                    );
                    let covered = warning.bounds.dilate(-px(ws.metrics.lh));
                    ensure!(
                        covered.contains(&ws.metrics.at(before.0, before.1 + 0.5))
                            && ws.caret() == before,
                        "multi-line warning must cover the input caret"
                    );
                    ensure!(ws.accepts_text_input(w, cx) && job.status() == Status::Running);
                    let labels = visible_prompt(ws, cx);
                    ensure!(
                        labels.contains("sample") != sensitive
                            && labels.contains("••••••") == sensitive
                    );
                    Ok((
                        job,
                        dialog,
                        covered,
                        w.scale_factor(),
                        style(cx).foreground(WARNING_TEXT),
                    ))
                })??;
            let first = draw(handle, app).await?;
            if !sensitive {
                super::super::palette::capture(handle, app, "argument-first").await?;
            }
            ensure!(count_ink(&first, covered, scale, ink) > 0);
            handle.update(app, |ws, w, cx| -> Result<()> {
                let start = ws.caret();
                ws.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx);
                ensure!(
                    ws.has_active_composition()
                        && visible_prompt(ws, cx).contains("zhong") != sensitive
                );
                ws.replace_text_in_range(None, "中", w, cx);
                ensure!(ws.caret().0 > start.0 && ws.command_prompt_area() == Some(dialog));
                ensure!(ws.accepts_text_input(w, cx) && !ws.has_active_composition());
                Ok(())
            })??;
            let next = draw(handle, app).await?;
            if !sensitive {
                super::super::palette::capture(handle, app, "argument-next").await?;
            }
            let changed = changed_pixels(&first, &next, covered, scale);
            ensure!(
                changed == 0,
                "{changed} pixels changed inside the warning while typing"
            );
            app.background_executor()
                .timer(Duration::from_secs(2))
                .await;
            let after = draw(handle, app).await?;
            ensure!(count_ink(&after, covered, scale, ink) == 0);
            handle.update(app, |ws, w, cx| -> Result<()> {
                ensure!(
                    ws.notification_layers(cx).is_empty()
                        && ws.command_prompt_area() == Some(dialog)
                );
                let labels = visible_prompt(ws, cx);
                ensure!(
                    labels.contains("sample中") != sensitive
                        && labels.contains("•••••••") == sensitive
                );
                ensure!(ws.accepts_text_input(w, cx) && job.status() == Status::Running);
                key(ws, "escape", false, w, cx)?;
                ensure!(
                    job.status() == Status::Cancelled
                        && ws.projects.active().editor.vim().doc.text == "abcd"
                );
                Ok(())
            })??;
        }
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_review_preserves_warning_order_on_the_first_exit_frame() -> Result<()> {
    run_key_test(async move |handle, app| {
        resize(handle, app, 60, 14).await?;
        let (job, scale, theme, reduced) = handle.update(app, |ws, w, cx| -> Result<_> {
            Ok((
                open_review(ws, w, cx)?,
                w.scale_factor(),
                style(cx),
                cx.reduce_motion(),
            ))
        })??;
        for own in [false, true] {
            let show =
                |ws: &mut Workspace, w: &mut Window, cx: &mut Context<Workspace>, text: &str| {
                    if own {
                        ws.warn_command_prompt(text.into(), w, cx);
                    } else {
                        ws.show_notice(MessageLevel::Warning, text.into(), w, cx);
                    }
                };
            let body = handle.update(app, |ws, w, cx| -> Result<_> {
                show(ws, w, cx, "sample warning");
                Ok(ws
                    .notification_layer(cx)
                    .context("warning")?
                    .bounds
                    .dilate(-px(ws.metrics.lh)))
            })??;
            let before = draw(handle, app).await?;
            ensure!((count_ink(&before, body, scale, theme.foreground(WARNING_TEXT)) > 0) == own);
            handle.update(app, |ws, w, cx| show(ws, w, cx, ""))?;
            let exit = app.update_window(handle.into(), |_, w, cx| {
                w.draw(cx).clear(cx);
                w.render_to_image()
            })??;
            if own {
                let exposed = count_ink(&exit, body, scale, theme.foreground(TEXT));
                ensure!(
                    (exposed > 0) == reduced,
                    "{exposed} review pixels returned before the warning faded"
                );
            } else {
                let changes = changed_pixels(&before, &exit, body, scale);
                ensure!(changes == 0, "{changes} covered pixels flashed on exit");
            }
        }
        handle.update(app, |ws, w, cx| -> Result<()> {
            ensure!(job.status() == Status::Running && ws.notification_layers(cx).is_empty());
            key(ws, "escape", false, w, cx)?;
            ensure!(job.status() == Status::Cancelled);
            Ok(())
        })?
    })
}
