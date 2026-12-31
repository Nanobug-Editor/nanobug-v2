//! Native shortcut settings and real per-profile files.
use super::*;
use gpui::{EntityInputHandler, MouseButton, MouseDownEvent};

fn click(
    ws: &mut Workspace,
    col: usize,
    row: usize,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    let area = ws
        .palette_area()
        .ok_or_else(|| anyhow::anyhow!("shortcut settings closed"))?;
    ws.mouse_down(
        &MouseDownEvent {
            position: ws
                .metrics
                .at((area.x + col) as f32 + 0.5, (area.y + row) as f32 + 0.5),
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        },
        w,
        cx,
    );
    Ok(())
}

fn open(
    ws: &mut Workspace,
    location: serde_json::Value,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    ws.execute_command("keymap.open", location, Call::user(Source::Menu), w, cx)
        .into_ready()
        .unwrap()?;
    Ok(())
}

fn input(
    ws: &mut Workspace,
    keys: &'static str,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    for name in keys.split_ascii_whitespace() {
        key(ws, name, false, w, cx)?;
    }
    Ok(())
}

fn last_notice(ws: &Workspace) -> String {
    ws.notifications
        .latest()
        .map(|toast| {
            toast
                .layout(
                    crate::grid::render::Rect {
                        x: 0,
                        y: 0,
                        w: 140,
                        h: 30,
                    },
                    120,
                    &ws.spacing,
                )
                .1
                .join("")
        })
        .unwrap_or_default()
}

mod editing;
mod navigation;
mod preferences;
mod prefix;
mod protection;
mod sequences;
mod transfer;
