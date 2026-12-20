use super::*;
use crate::ui::components::grid_dialog::PopupRegion;
use gpui::{point, px, size};

#[test]
fn overlays_never_move_their_cutouts_during_fades() {
    let bounds = Bounds::new(point(px(14.), px(7.)), size(px(90.), px(35.)));
    for effect in [Effect::Dialog, Effect::Menu, Effect::Hint, Effect::Toast] {
        let mut slot = Overlay::default();
        for (visible, now) in [(true, 0.), (true, 0.04), (false, 0.2), (false, 0.24)] {
            slot.advance(visible, effect, now, false);
            assert_eq!(
                PopupMask::new(bounds, 10.).motion(slot.pose()).bounds,
                bounds
            );
        }
        assert!((0.0..1.0).contains(&slot.pose().opacity));
    }
}

#[test]
fn transitioning_cutout_preserves_the_window_material_and_tracks_the_picture() {
    let pane = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(200.)));
    let dialog = Bounds::new(point(px(60.), px(40.)), size(px(180.), px(120.)));
    let mask = PopupMask::new(dialog, 10.);
    let sample = |visibility| {
        let m = mask.motion(Effect::Dialog.pose(visibility));
        let regions = m.regions(pane, 1.);
        regions
            .into_iter()
            .find(|r| r.bounds.contains(&dialog.center()))
    };
    let PopupRegion { bounds, feather } = sample(0.5).unwrap();
    assert_eq!(bounds.top(), dialog.top());
    assert!(feather.is_empty());
    assert_eq!(feather.opacity(), 0.5);
    assert!(sample(1.).is_none());
    assert_eq!(sample(0.).unwrap().feather.opacity(), 1.);
}

#[cfg(windows)]
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_motion_switching_titles_keeps_the_same_pane_opaque() -> anyhow::Result<()> {
    use super::super::native_test;
    use anyhow::ensure;
    use gpui::AppContext;
    use nanobug::{document::Document, plugins::session::Options};
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    std::fs::create_dir(&project)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            let ids = handle.update(app, |ws, w, cx| {
                let editor = &mut ws.projects.active_mut().editor;
                for name in ["first.rs", "第二个.rs"] {
                    let mut doc = Document::new("fn main() {}");
                    doc.path = Some(_temp.path().join(name));
                    editor.retain_document(doc);
                }
                let ids = editor.buffers().iter().map(|b| b.id).collect::<Vec<_>>();
                ws.sync(w, cx);
                ids
            })?;
            ensure!(ids.len() >= 2);
            app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            for &id in ids.iter().cycle().take(ids.len() * 2) {
                handle.update(app, |ws, w, cx| -> anyhow::Result<()> {
                    let now = ws.scroll_epoch.elapsed().as_secs_f64();
                    ws.projects.active_mut().editor.select_buffer(id, now);
                    ws.sync(w, cx);
                    ensure!(ws.projects.active().editor.buffer().id == id);
                    ensure!(ws.begin_motion(w, cx).opacity == 1.);
                    ensure!(ws.layout_motion.opacity() == 1.);
                    Ok(())
                })??;
                app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))?;
            }
            Ok(())
        },
    )
}

#[cfg(windows)]
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_motion_dialog_reverses_without_holding_focus() -> anyhow::Result<()> {
    use super::super::{layout::Focus, native_test};
    use anyhow::ensure;
    use gpui::AppContext;
    use nanobug::plugins::session::Options;
    use std::{fs, time::Duration};
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("project");
    fs::create_dir(&path)?;
    let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
    native_test::run_async(
        path,
        options,
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(960.), px(640.))))?;
            app.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let draw = |app: &mut gpui::AsyncApp, name: &str| -> anyhow::Result<()> {
                app.update_window(handle.into(), |_, w, cx| -> anyhow::Result<()> {
                    w.draw(cx).clear(cx);
                    if let Some(path) = std::env::var_os("NANOBUG_MOTION_CAPTURE") {
                        w.render_to_image()?
                            .save(std::path::PathBuf::from(path).join(format!("{name}.png")))?;
                    }
                    Ok(())
                })??;
                Ok(())
            };
            draw(app, "before")?;
            let reduced = handle.update(app, |ws, w, cx| {
                ws.open_shortcut_help(Focus::Manager, w, cx);
                cx.reduce_motion()
            })?;
            draw(app, "enter")?;
            app.background_executor()
                .timer(Duration::from_millis(190))
                .await;
            draw(app, "opened")?;
            handle.update(app, |ws, w, cx| -> anyhow::Result<()> {
                ensure!(ws.help.is_open());
                ensure!(ws.motion.dialog.pose().opacity == 1.);
                ws.help.close();
                ws.sync(w, cx);
                Ok(())
            })??;
            draw(app, "exit")?;
            handle.update(app, |ws, w, cx| -> anyhow::Result<()> {
                ensure!(!ws.modal_open());
                ensure!(ws.motion.dialog.closing() != reduced);
                ws.open_shortcut_help(Focus::Manager, w, cx);
                Ok(())
            })??;
            draw(app, "reopen")?;
            handle.update(app, |ws, w, cx| -> anyhow::Result<()> {
                ensure!(ws.help.is_open() && !ws.motion.dialog.closing());
                ws.help.close();
                ws.sync(w, cx);
                Ok(())
            })??;
            draw(app, "closing")?;
            app.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            draw(app, "closed")?;
            handle.update(app, |ws, _, _| -> anyhow::Result<()> {
                ensure!(!ws.modal_open() && ws.motion.cuts().is_empty());
                ensure!(
                    ws.motion.dialog.pictures.is_empty() && ws.motion.dialog.pose().opacity == 0.
                );
                Ok(())
            })??;
            handle.update(app, |ws, w, cx| {
                let mut prefs = ws.appearance;
                prefs.reduce_motion = true;
                ws.apply_appearance(prefs, w, cx);
                ws.open_shortcut_help(Focus::Manager, w, cx);
            })?;
            draw(app, "reduced-open")?;
            handle.update(app, |ws, w, cx| -> anyhow::Result<()> {
                ensure!(cx.reduce_motion());
                ensure!(ws.motion.dialog.pose() == Effect::Dialog.pose(1.));
                ws.help.close();
                ws.sync(w, cx);
                Ok(())
            })??;
            draw(app, "reduced-close")?;
            handle.update(app, |ws, _, _| -> anyhow::Result<()> {
                ensure!(ws.motion.exits().is_empty() && ws.motion.cuts().is_empty());
                Ok(())
            })??;
            Ok(())
        },
    )
}
