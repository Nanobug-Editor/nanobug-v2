//! Sample the actual composite while Escape retires the question and its warning.
use super::*;

fn sample(handle: WindowHandle<Workspace>, app: &mut AsyncApp) -> Result<RgbaImage> {
    app.update_window(handle.into(), |_, w, cx| {
        w.draw(cx).clear(cx);
        w.render_to_image()
    })?
}

// Keep image readback and PNG encoding time out of the sampled intervals.
fn sample_at(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    start: Duration,
    ms: u64,
) -> Result<RgbaImage> {
    handle.update(app, |ws, _, cx| {
        ws.scroll_epoch = std::time::Instant::now() - start - Duration::from_millis(ms);
        cx.notify();
    })?;
    sample(handle, app)
}

fn save_frames(name: &str, frames: &[(&str, &RgbaImage)]) -> Result<()> {
    let Some(dir) = std::env::var_os("NANOBUG_PALETTE_SCREENSHOTS") else {
        return Ok(());
    };
    let dir = std::path::PathBuf::from(dir);
    let lang = match nanobug::i18n::locale() {
        nanobug::i18n::Locale::English => "en",
        nanobug::i18n::Locale::SimplifiedChinese => "zh",
    };
    for (stage, frame) in frames {
        frame.save(dir.join(format!("{name}-{stage}-{lang}.png")))?;
    }
    Ok(())
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_review_and_warning_fade_out_together() -> Result<()> {
    check_exit(Question::Review)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_argument_and_warning_fade_out_together() -> Result<()> {
    check_exit(Question::Argument)
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_masked_argument_and_warning_fade_out_together() -> Result<()> {
    check_exit(Question::Masked)
}

enum Question {
    Review,
    Argument,
    Masked,
}

fn check_exit(prompt: Question) -> Result<()> {
    run_key_test(async move |handle, app| {
        let (name, cols, rows) = match prompt {
            Question::Review => ("review", 60, 14),
            Question::Argument => ("argument", 32, 8),
            Question::Masked => ("masked", 32, 8),
        };
        resize(handle, app, cols, rows).await?;
        let caret = handle.update(app, |ws, _, _| ws.caret())?;
        let baseline = draw(handle, app).await?;
        let (job, warning, body, dialog, scale, theme, reduced) =
            handle.update(app, |ws, w, cx| -> Result<_> {
                let job = match prompt {
                    Question::Review => {
                        session_keys(
                            ws,
                            json!([{
                                "keys":"F8 F9","modal":"command_prompt","command":"prompt.cancel"
                            }]),
                            w,
                            cx,
                        )?;
                        let job = open_review(ws, w, cx)?;
                        key(ws, "f8", false, w, cx)?;
                        key(ws, "f11", false, w, cx)?;
                        ensure!(!ws.accepts_native_text());
                        job
                    }
                    Question::Argument | Question::Masked => {
                        let sensitive = matches!(prompt, Question::Masked);
                        let job = open_argument(ws, w, cx, sensitive)?;
                        ws.replace_text_in_range(None, "sample", w, cx);
                        ws.replace_text_in_range(None, "\n", w, cx);
                        ensure!(ws.accepts_text_input(w, cx));
                        let labels = visible_prompt(ws, cx);
                        ensure!(
                            labels.contains("sample") != sensitive
                                && labels.contains("••••••") == sensitive
                        );
                        job
                    }
                };
                let warning = ws.notification_layer(cx).context("warning")?;
                let contour = warning
                    .panel
                    .read(cx)
                    .popup_mask(warning.bounds, w, cx)
                    .bounds;
                let dialog = ws
                    .command_prompt_area()
                    .context("question")?
                    .pixels(ws.metrics);
                let outline = ws.popup_panel.read(cx).popup_mask(dialog, w, cx).bounds;
                Ok((
                    job,
                    contour,
                    warning.bounds.dilate(-px(ws.metrics.lh)),
                    outline,
                    w.scale_factor(),
                    style(cx),
                    cx.reduce_motion(),
                ))
            })??;
        let before = draw(handle, app).await?;
        let ink = |frame, role| count_ink(frame, body, scale, theme.foreground(role));
        ensure!(ink(&before, WARNING_TEXT) > 0 && ink(&before, TEXT) == 0);
        let start = handle.update(app, |ws, w, cx| -> Result<_> {
            ensure!(job.status() == Status::Running);
            key(ws, "escape", false, w, cx)?;
            ensure!(job.status() == Status::Cancelled && ws.command_prompt_area().is_none());
            ensure!(ws.notification_layers(cx).is_empty() && !ws.accepts_native_text());
            ensure!(ws.projects.active().focus == Focus::Editor && ws.caret() == caret);
            ensure!(ws.projects.active().editor.vim().doc.text == "abcd");
            Ok(ws.scroll_epoch.elapsed())
        })??;
        let first = sample(handle, app)?;
        let frames = [
            ("15", sample_at(handle, app, start, 15)?),
            ("40", sample_at(handle, app, start, 40)?),
            ("70", sample_at(handle, app, start, 70)?),
        ];
        let after = draw(handle, app).await?;
        if !matches!(prompt, Question::Masked) {
            save_frames(
                name,
                &[
                    ("baseline", &baseline),
                    ("before", &before),
                    ("first", &first),
                    ("after", &after),
                ],
            )?;
            for (stage, frame) in &frames {
                save_frames(name, &[(stage, frame)])?;
            }
        }
        let overlap = warning.intersect(&dialog);
        let flash = |frame: &RgbaImage| {
            // Identical endpoints exclude the returning editor. Allow the last bit of
            // an antialiased channel to round differently during alpha blending.
            pixels(overlap, scale)
                .filter(|&(x, y)| {
                    let previous = before.get_pixel(x, y);
                    previous == after.get_pixel(x, y)
                        && previous
                            .0
                            .into_iter()
                            .zip(frame.get_pixel(x, y).0)
                            .any(|(a, b)| a.abs_diff(b) > 1)
                })
                .count()
        };
        let changes = changed_pixels(&before, &first, overlap, scale);
        let exposed = ink(&first, TEXT);
        let restored = changed_pixels(&baseline, &after, warning, scale);
        eprintln!("{name} first: exposed {exposed}, changed {changes}, restored diff {restored}");
        for (ms, frame) in &frames {
            eprintln!("{name} {ms} ms: {} new pixels", flash(frame));
        }
        if reduced {
            ensure!(changed_pixels(&first, &after, warning, scale) == 0);
        } else {
            ensure!(
                changes == 0,
                "{changes} pixels changed on the first exit frame"
            );
            ensure!(changed_pixels(&before, &first, dialog, scale) == 0);
            for (ms, frame) in frames {
                ensure!(flash(&frame) == 0, "covered pixels flashed at {ms} ms");
                ensure!(changed_pixels(&before, &frame, body, scale) > 0);
                ensure!(changed_pixels(&after, &frame, body, scale) > 0);
            }
        }
        ensure!(restored == 0 && ink(&after, WARNING_TEXT) == 0);
        Ok(())
    })
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_protected_review_closes_midway_through_its_warning_fade() -> Result<()> {
    run_key_test(async move |handle, app| {
        resize(handle, app, 60, 14).await?;
        let baseline = draw(handle, app).await?;
        let job = handle.update(app, open_review)??;
        let plain = draw(handle, app).await?;
        let (body, scale, theme, reduced) = handle.update(app, |ws, w, cx| -> Result<_> {
            ws.warn_command_prompt("sample warning".into(), w, cx);
            let layer = ws.notification_layer(cx).context("warning")?;
            Ok((
                layer.bounds.dilate(-px(ws.metrics.lh)),
                w.scale_factor(),
                style(cx),
                cx.reduce_motion(),
            ))
        })??;
        let covered = draw(handle, app).await?;
        let start = handle.update(app, |ws, w, cx| {
            ws.warn_command_prompt(String::new(), w, cx);
            ws.scroll_epoch.elapsed()
        })?;
        sample(handle, app)?;
        let partial = sample_at(handle, app, start, 40)?;
        let start = handle.update(app, |ws, w, cx| -> Result<_> {
            ensure!(job.status() == Status::Running);
            key(ws, "escape", false, w, cx)?;
            ensure!(job.status() == Status::Cancelled);
            Ok(ws.scroll_epoch.elapsed())
        })??;
        let first = sample(handle, app)?;
        let tail = sample_at(handle, app, start, 70)?;
        let after = draw(handle, app).await?;
        save_frames(
            "staggered",
            &[
                ("baseline", &baseline),
                ("plain", &plain),
                ("covered", &covered),
                ("before", &partial),
                ("first", &first),
                ("70", &tail),
                ("after", &after),
            ],
        )?;
        ensure!(changed_pixels(&baseline, &after, body, scale) == 0);
        if reduced {
            ensure!(changed_pixels(&plain, &partial, body, scale) == 0);
            return Ok(());
        }
        // Check only one source of ink at a time. Toast pixels have already
        // faded for 40 ms when the dialog starts its own 100 ms exit.
        let isolated = |frame: &RgbaImage, other: &RgbaImage, role| {
            let rgb = theme.foreground(role).to_be_bytes();
            pixels(body, scale)
                .filter(|&(x, y)| {
                    frame.get_pixel(x, y).0[..3] == rgb[1..]
                        && other.get_pixel(x, y) == baseline.get_pixel(x, y)
                })
                .collect::<Vec<_>>()
        };
        let text = isolated(&plain, &covered, TEXT);
        let warning = isolated(&covered, &plain, WARNING_TEXT);
        let changed = |coords: &[(u32, u32)], a: &RgbaImage, b: &RgbaImage| {
            coords
                .iter()
                .filter(|&&(x, y)| a.get_pixel(x, y) != b.get_pixel(x, y))
                .count()
        };
        eprintln!(
            "staggered first: {} changed review pixels, tail: {} warning and {} review pixels",
            changed(&text, &partial, &first),
            changed(&warning, &tail, &after),
            changed(&text, &tail, &after)
        );
        ensure!(changed(&text, &partial, &plain) > 0 && changed(&text, &partial, &covered) > 0);
        ensure!(
            changed(&text, &partial, &first) == 0,
            "partially hidden letters regained full opacity on Escape"
        );
        ensure!(changed(&warning, &partial, &after) > 0 && changed(&warning, &tail, &after) == 0);
        ensure!(
            changed(&text, &tail, &after) > 0,
            "dialog ended with the earlier toast"
        );
        Ok(())
    })
}
