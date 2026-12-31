//! Exercise the shared cursor through real frame callbacks, including its first visible frame.
use super::{
    notice::{changed_pixels, count_ink, resize},
    *,
};
use crate::ui::theme::{CURSOR_TEXT, ThemeComponent, style};
use gpui::{AppContext, AsyncApp, Bounds, WindowHandle, px, size};
use image::RgbaImage;
use std::time::Duration;

async fn frame_after(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    frames: usize,
) -> Result<RgbaImage> {
    // Hidden windows can skip ticks. Dispatch the queued GPUI callbacks on the normal clock.
    for _ in 0..frames {
        app.background_executor()
            .timer(Duration::from_millis(16))
            .await;
        app.update_window(handle.into(), |_, w, cx| w.simulate_next_frame(cx))?;
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
    }
    app.update_window(handle.into(), |_, w, cx| {
        w.draw(cx).clear(cx);
        w.render_to_image()
    })?
}

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_command_review_returns_the_caret_without_crossing_the_caption() -> Result<()> {
    run_key_test(async move |handle, app| {
        resize(handle, app, 60, 14).await?;
        let (caption, cell, scale, ink, before) =
            handle.update(app, |ws, w, cx| -> Result<_> {
                register_review(ws)?;
                let m = ws.metrics;
                let before = ws.caret();
                ensure!(ws.projects.active().focus == Focus::Editor && before.4);
                let grid = |x, y, cols| Bounds::new(m.at(x, y), size(px(m.cw * cols), px(m.lh)));
                let ink = style(cx)
                    .for_component(ThemeComponent::Editor)
                    .foreground(CURSOR_TEXT);
                Ok((
                    grid(0., 0., 12.),
                    grid(before.0, before.1, 1.),
                    w.scale_factor(),
                    ink,
                    before,
                ))
            })??;
        let baseline = frame_after(handle, app, 24).await?;
        let caret_ink = |image: &RgbaImage| count_ink(image, cell, scale, ink);
        ensure!(caret_ink(&baseline) > 0, "missing editor block cursor");
        for (answer, status) in [
            ("escape", Status::Cancelled),
            ("n", Status::Cancelled),
            ("y", Status::Success),
        ] {
            let job = handle.update(app, |ws, w, cx| -> Result<_> {
                let details = if answer == "escape" {
                    "sample".repeat(100)
                } else {
                    "sample".into()
                };
                let job = ws.execute_command(
                    "example.review",
                    json!({"details":details}),
                    Call::user(Source::Palette),
                    w,
                    cx,
                );
                ensure!(job.status() == Status::Running && ws.modal_open());
                ensure!(!ws.accepts_native_text() && !ws.caret().4);
                Ok(job)
            })??;
            let opened = frame_after(handle, app, 16).await?;
            ensure!(
                caret_ink(&opened) == 0,
                "editor caret visible during review"
            );
            handle.update(app, |ws, w, cx| -> Result<()> {
                key(ws, answer, false, w, cx)?;
                ensure!(job.status() == status && !ws.modal_open());
                ensure!(ws.projects.active().focus == Focus::Editor && ws.caret() == before);
                Ok(())
            })??;
            let first = frame_after(handle, app, 0).await?;
            let next = frame_after(handle, app, 1).await?;
            let after = frame_after(handle, app, 20).await?;
            let images = [
                ("before", &baseline),
                ("opened", &opened),
                ("first", &first),
                ("next", &next),
                ("after", &after),
            ];
            if let Some(dir) = std::env::var_os("NANOBUG_PALETTE_SCREENSHOTS") {
                let locale = match nanobug::i18n::locale() {
                    nanobug::i18n::Locale::English => "en",
                    nanobug::i18n::Locale::SimplifiedChinese => "zh",
                };
                for (name, image) in images {
                    image.save(
                        std::path::PathBuf::from(&dir)
                            .join(format!("caret-{answer}-{name}-{locale}.png")),
                    )?;
                }
            }
            for (name, image) in &images[2..] {
                let changes = changed_pixels(&baseline, image, caption, scale);
                eprintln!(
                    "{answer} {name}: {changes} changed caption pixels, {} editor cursor pixels",
                    caret_ink(image)
                );
                ensure!(changes == 0, "cursor crossed caption on {answer} at {name}");
                ensure!(
                    caret_ink(image) > 0,
                    "missing editor cursor on {answer} at {name}"
                );
            }
        }
        Ok(())
    })
}
