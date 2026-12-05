//! Timer and drawing integration for transient picker feedback.

use super::*;
use crate::grid::workspace::native_test;
use anyhow::{Context as _, Result, ensure};
use nanobug::plugins::session::Options;
use std::time::Duration;

/// Real workspace routing shares GridView geometry across clipped layers and fractional clicks.
#[test]
#[ignore = "requires the Windows DirectWrite and DirectX renderer"]
fn native_grid_view_picker_scroll_and_pointer_share_clips() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    for index in 0..80 {
        fs::write(
            project.join(format!("file-{index:03}.rs")),
            "fn main() {}\n",
        )?;
    }
    let options = Options::take(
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
        |_| {},
        async move |handle, app| {
            let _temp = temp;
            handle.update(app, |workspace, window, cx| {
                let root = workspace.projects.active().root.clone();
                workspace.start_file_picker(
                    PickerMode::Open,
                    Some(Browse::Path(root, None)),
                    None,
                    window,
                    cx,
                );
            })?;
            let mut ready = false;
            for _ in 0..40 {
                app.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
                ready = handle.update(app, |workspace, _, _| {
                    workspace.file_picker.as_ref().is_some_and(|session| {
                        !session.state.busy && session.state.visible.len() == 80
                    })
                })?;
                if ready {
                    break;
                }
            }
            ensure!(ready, "picker scan did not finish");
            handle.update(app,|workspace,window,cx|->Result<()> {
                let session=workspace.file_picker.as_mut().context("picker")?;
                let owner=session.panel.entity_id();let old=session.scan_request;
                session.scan_request+=1;session.state.busy=true;
                ensure!(!workspace.complete_picker_scan(owner,old,Err(anyhow::anyhow!("stale result")),window,cx));
                let session=workspace.file_picker.as_mut().unwrap();
                ensure!(session.state.busy&&session.state.visible.len()==80,"stale result replaced current listing");
                session.state.busy=false;Ok(())
            })??;
            handle.update(app, |workspace, window, cx| -> Result<()> {
                let layout = workspace.file_picker_layout();
                let now = workspace.scroll_epoch.elapsed().as_secs_f64();
                let session = workspace.file_picker.as_mut().context("picker")?;
                session.state.selected = 10;
                session.state.views[1]
                    .y_mut()
                    .follow(6.5, 80 - layout.current.h, true, now);
                let editor_top = workspace
                    .projects
                    .active()
                    .editor
                    .buffer()
                    .scroll
                    .y()
                    .target();
                workspace.refresh_file_picker(cx);
                let session = workspace
                    .file_picker
                    .as_ref()
                    .context("picker after refresh")?;
                let scroll = session.state.views[1].y().position();
                ensure!(
                    scroll.fract() > 0.,
                    "test must exercise a partial row: position={scroll}, height={}",
                    layout.current.h
                );
                let local = layout.current;
                let clip = Rect {
                    x: layout.area.x + local.x,
                    y: layout.area.y + local.y,
                    ..local
                }
                .pixels(workspace.metrics);
                let layers = workspace.file_picker_layers().context("picker layers")?;
                let layer = layers
                    .iter()
                    .find(|layer| layer.clip == Some(clip))
                    .context("separate list clip")?;
                ensure!(
                    (f32::from(
                        layer.bounds.origin.y - layout.area.pixels(workspace.metrics).origin.y
                    ) + scroll.fract() * workspace.metrics.lh)
                        .abs()
                        < 0.01
                );
                let expected = (scroll + 0.75).floor() as usize;
                let event = MouseDownEvent {
                    position: workspace.metrics.at(
                        (layout.area.x + local.x) as f32 + 2.,
                        (layout.area.y + local.y) as f32 + 0.75,
                    ),
                    click_count: 1,
                    ..Default::default()
                };
                workspace.press_file_picker(&event, window, cx);
                ensure!(
                    workspace
                        .file_picker
                        .as_ref()
                        .context("clicked picker")?
                        .state
                        .selected
                        == expected,
                    "fractional row click chose another file"
                );
                ensure!(
                    workspace
                        .projects
                        .active()
                        .editor
                        .buffer()
                        .scroll
                        .y()
                        .target()
                        == editor_top,
                    "picker scroll moved the editor"
                );
                Ok(())
            })??;
            Ok(())
        },
    )
}

/// A blank message clears the old timer and the replacement stays up until its own deadline.
#[test]
#[ignore = "requires the Windows native renderer"]
fn native_picker_toast_replacement_has_its_own_deadline() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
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
        async |handle, app| {
            app.update(|app| {
                handle.update(app, |workspace, window, cx| {
                    workspace.open_file_picker(window, cx);
                    workspace.show_picker_message(MessageLevel::Info, "First".into(), window, cx);
                })
            })?;
            app.background_executor()
                .timer(Duration::from_millis(1100))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, window, cx| -> Result<()> {
                    workspace.show_picker_message(MessageLevel::Warning, "   ".into(), window, cx);
                    ensure!(workspace.file_picker.as_ref().unwrap().message.is_none());
                    workspace.show_picker_message(
                        MessageLevel::Error,
                        "确认\n第二条消息".into(),
                        window,
                        cx,
                    );
                    let message = &workspace
                        .file_picker
                        .as_ref()
                        .unwrap()
                        .message
                        .as_ref()
                        .context("replacement toast")?
                        .toast;
                    let viewport = Rect {
                        x: 3,
                        y: 7,
                        w: 60,
                        h: 10,
                    };
                    let (area, lines) = message.layout(viewport, 54, &workspace.spacing);
                    ensure!(lines.as_slice() == ["确认 第二条消息"]);
                    ensure!(
                        area.x + area.w == viewport.x + viewport.w - 1 && area.y == viewport.y + 1
                    );
                    let (tiny, _) =
                        message.layout(Rect { h: 1, ..viewport }, 2, &workspace.spacing);
                    ensure!(tiny.w == 2 && tiny.h == 1 && tiny.y == viewport.y);
                    Ok(())
                })
            })??;
            app.background_executor()
                .timer(Duration::from_millis(1100))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, _, _| -> Result<()> {
                    let message = workspace
                        .file_picker
                        .as_ref()
                        .unwrap()
                        .message
                        .as_ref()
                        .context("first timer dismissed replacement")?;
                    ensure!(message.toast.level == MessageLevel::Error);
                    Ok(())
                })
            })??;
            app.background_executor()
                .timer(Duration::from_millis(1100))
                .await;
            app.update(|app| {
                handle.update(app, |workspace, _, _| -> Result<()> {
                    ensure!(
                        workspace.file_picker.as_ref().unwrap().message.is_none(),
                        "replacement did not expire"
                    );
                    Ok(())
                })
            })??;
            Ok(())
        },
    )
}
