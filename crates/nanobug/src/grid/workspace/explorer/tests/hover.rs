//! A stationary pointer must not need another move to open a submenu.
use super::*;
use serde_json::json;
use std::time::Instant;

/// Leave the final assertion to the caller so that it can also report the cursor and focus.
pub(super) async fn observe_hover(
    handle: WindowHandle<Workspace>,
    app: &mut AsyncApp,
    hover_started: Instant,
    ready: impl Fn(&Workspace) -> bool,
) -> Result<()> {
    loop {
        let opened = app.update(|app| -> Result<_> {
            let ws = handle.read(app)?;
            Ok(!ws.cursor_menu().context("hovered menu")?.root_active() && ready(ws))
        })?;
        if opened || hover_started.elapsed() >= Duration::from_secs(4) {
            return Ok(());
        }
        app.background_executor()
            .timer(Duration::from_millis(12))
            .await;
    }
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_manager_menu_hover_survives_an_unrelated_keymap_edit() -> Result<()> {
    exercise_hover(true)
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_manager_menu_hover_survives_initial_session_publication() -> Result<()> {
    exercise_hover(false)
}

fn exercise_hover(edit: bool) -> Result<()> {
    let (_temp, root, options) = project()?;
    let file = root.join("demo.rs");
    fs::write(&file, "fn main() {}")?;
    // Even a paused session publishes an empty installation list on startup. Arm on
    // the first UI turn, before the supervisor can deliver that view to the window.
    native_test::run_async_visible(
        root,
        options,
        |_| {},
        async move |handle, app| {
            let started = handle.update(app, |ws, w, cx| -> Result<_> {
                ensure!(!ws.preview_session_view().installations_loaded);
                ws.update_layout(w, cx);
                let project = ws.projects.active_mut();
                project.focus_pane(Focus::Manager);
                ensure!(project.manager.as_mut().unwrap().select_path(&file));
                press(ws, "m", w, cx)?;
                let body = native_test::check_menu_cursor(ws, cx, 0)?;
                let position = gpui::point(body.center().x, body.top() + px(8.5 * ws.metrics.lh));
                let started = Instant::now();
                ws.mouse_move(
                    &gpui::MouseMoveEvent {
                        position,
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                native_test::check_menu_cursor(ws, cx, 8)?;
                if edit {
                    bind(
                        ws,
                        json!({"keys":"F8","command":"palette.open","focus":"editor"}),
                        w,
                        cx,
                    )?;
                }
                let menu = ws.cursor_menu().context("manager menu")?;
                ensure!(menu.root_active());
                ensure!(menu.selected().context("parent")?.id == "manager_menu.special_copy");
                Ok(started)
            })??;
            observe_hover(handle, app, started, |ws| {
                ws.preview_session_view().installations_loaded
            })
            .await?;
            handle.update(app, |ws, w, cx| {
                ensure!(
                    ws.preview_session_view().installations_loaded,
                    "initial session view did not arrive"
                );
                ensure!(
                    !ws.cursor_menu().context("hovered child")?.root_active(),
                    "stationary Copy Special hover lost (editor shortcut edit: {edit})"
                );
                ensure!(started.elapsed() >= Duration::from_millis(200));
                native_test::check_menu_cursor(ws, cx, 0)?;
                let child = ws
                    .cursor_menu()
                    .and_then(|menu| menu.selected())
                    .context("child")?;
                ensure!(child.id == "manager_menu.absolute");
                press(ws, "left", w, cx)?;
                native_test::check_menu_cursor(ws, cx, 8)?;
                ensure!(ws.projects.active().focus == Focus::Manager);
                Ok(())
            })?
        },
    )
}

#[test]
#[ignore = "uses an isolated native Windows workspace"]
fn native_manager_menu_late_hover_respects_pointer_and_menu_identity() -> Result<()> {
    let (_temp, root, options) = project()?;
    let file = root.join("demo.rs");
    fs::write(&file, "fn main() {}")?;
    native_test::run_async(
        root,
        options,
        |_| {},
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, w, cx| -> Result<()> {
                let project = ws.projects.active_mut();
                project.focus_pane(Focus::Manager);
                ensure!(project.manager.as_mut().unwrap().select_path(&file));
                press(ws, "m", w, cx)?;
                let body = native_test::check_menu_cursor(ws, cx, 0)?;
                let metrics = ws.vim_menu_metrics();
                let viewport = ws.vim_menu_viewport();
                let point = |row: f32| {
                    gpui::point(body.center().x, body.top() + px((row + 0.5) * metrics.lh))
                };
                let now = Instant::now();
                let late = now + Duration::from_secs(60);
                let hover = |ws: &mut Workspace, row, time| {
                    ws.vim_menu.as_mut().unwrap().menu.hover(
                        point(row),
                        viewport,
                        &ws.spacing,
                        metrics,
                        time,
                    )
                };
                let finish = |ws: &mut Workspace, ticket, time| {
                    ws.vim_menu
                        .as_mut()
                        .unwrap()
                        .menu
                        .finish_hover(ticket, time)
                };
                // Two identical menus opened within one clock tick must have separate timers.
                let old = hover(ws, 8., now).context("first menu")?;
                press(ws, "escape", w, cx)?;
                ensure!(ws.cursor_menu().is_none());
                press(ws, "m", w, cx)?;
                let current = hover(ws, 8., now).context("reopened menu")?;
                ensure!(!finish(ws, old, late));
                // Empty Paste, a leaf and a point outside the menu each cancel a pending open.
                let mut ticket = current;
                for row in [9., 0., -2.] {
                    hover(ws, row, now);
                    ensure!(
                        !finish(ws, ticket, late),
                        "stale hover after moving to {row}"
                    );
                    ticket = hover(ws, 8., now).context("return to Copy Special")?;
                }
                bind(
                    ws,
                    json!({"keys":"F7","modal":"menu","command":"files.trash","primary":true}),
                    w,
                    cx,
                )?;
                ensure!(
                    !finish(ws, ticket, late),
                    "changed menu shortcuts kept a stale hover"
                );
                let ticket = hover(ws, 8., now).context("fresh hover")?;
                let early = now + Duration::from_millis(199);
                ensure!(hover(ws, 8., early).is_none());
                ensure!(!finish(ws, ticket, early));
                ensure!(finish(ws, ticket, late));
                ensure!(!finish(ws, ticket, late));
                ensure!(
                    ws.cursor_menu().unwrap().selected().unwrap().id == "manager_menu.absolute"
                );
                Ok(())
            })?
        },
    )
}
