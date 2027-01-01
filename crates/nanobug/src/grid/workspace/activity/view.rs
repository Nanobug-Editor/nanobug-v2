//! The same slots drive painting, pointer hit testing and the insertion marker.
use super::{Action, ActivityIcon, ScrollInput, Workspace};
use crate::ui::{
    icons::{Icon, IconCache},
    theme::{self, style},
};
use gpui::{
    Anchor, AnyElement, AppContext, Context, InteractiveElement, IntoElement, ParentElement,
    Pixels, Point, Render, StatefulInteractiveElement, Styled, Window, anchored, canvas, div,
    point, px, rgb, rgba,
};
use std::rc::Rc;

/// Offset from the pointer hotspot, only needed near the right edge of the button.
const HAND_CLEARANCE: Pixels = px(20.);

struct Label {
    title: String,
    anchor: Point<Pixels>,
    owner: gpui::WeakEntity<Workspace>,
    started: std::time::Instant,
}

impl Render for Label {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let elapsed = self.started.elapsed().as_secs_f32();
        let progress = if cx.reduce_motion() {
            1.
        } else {
            let duration = nanobug::animation::transition::Effect::Hint.duration(true) as f32;
            1. - (1. - elapsed / duration).clamp(0., 1.).powi(3)
        };
        if progress < 1. {
            window.request_animation_frame();
        }
        let pointer_x = window.mouse_position().x;
        let x = self.anchor.x.max(pointer_x + HAND_CLEARANCE);
        let available = (window.viewport_size().width - x).max(px(0.));
        // GPUI places the tooltip after laying out the workspace. Report its actual
        // snapped rectangle so the grid can feather just the ink underneath it.
        let owner = self.owner.clone();
        let title = self.title.clone();
        let id = cx.entity_id();
        let outline = canvas(
            move |bounds, window, cx| {
                if owner
                    .upgrade()
                    .is_some_and(|ws| ws.read(cx).activity.tooltip != Some((id, bounds)))
                {
                    let owner = owner.clone();
                    let title = title.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |ws, cx| {
                            ws.activity.tooltip_title = title;
                            ws.activity.tooltip = Some((id, bounds));
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| (),
        )
        .absolute()
        .left_0()
        .top_0()
        .size_full();
        anchored()
            .anchor(Anchor::LeftCenter)
            .position(point(x, self.anchor.y))
            .snap_to_window()
            .child(
                div()
                    .opacity(progress)
                    .max_w(available)
                    .truncate()
                    .bg(rgba(style(cx).panel()))
                    .text_color(rgb(style(cx).foreground(theme::TEXT)))
                    .text_sm()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .child(outline)
                    .child(self.title.clone()),
            )
    }
}

/// Blend before rasterizing. Bound the number of SVG cache entries during transitions.
fn icon_color(muted: u32, accent: u32, selected: f32) -> u32 {
    let step = (selected.clamp(0., 1.) * 16.).round() as u32;
    let channel = |shift: u32| {
        let from = (muted >> shift) & 255;
        let to = (accent >> shift) & 255;
        ((from * (16 - step) + to * step + 8) / 16) << shift
    };
    channel(16) | channel(8) | channel(0)
}

impl Action {
    fn icon(&self, color: u32) -> Icon {
        const PUZZLE: &str = r#"<path d="M3 9Q3 6 6 6H8.5C7 1 15 1 13.5 6H16Q19 6 19 9V11C23.5 10 23.5 17 19 16V18Q19 21 16 21H6Q3 21 3 18V16C8 17.5 8 9.5 3 11Z"/>"#;
        let shape = match self {
            Self::Files => {
                r#"<path d="M2.5 8Q2.5 4 6.5 4H9C12 4 11.5 7 15 7H18Q21.5 7 21.5 10.5V16Q21.5 20 17.5 20H6.5Q2.5 20 2.5 16Z M2.5 10H21.5"/>"#
            }
            Self::History => {
                r#"<path d="M3.25 10A9 9 0 1 1 5 17.7M3 4.5V10h5.5M12 7.5V12l3.5 2.2"/>"#
            }
            Self::Plugins => PUZZLE,
            Self::Settings => {
                r#"
                <path d="M10.8 2.3H13.2Q14.6 2.3 15 3.75C15.5 5.45 16.6 6.1 18.35 5.7Q19.8 5.35 20.5 6.6
                    L21.6 8.55Q22.3 9.8 21.25 10.8Q19.9 12 21.25 13.2Q22.3 14.2 21.6 15.45
                    L20.5 17.4Q19.8 18.65 18.35 18.3C16.6 17.9 15.5 18.55 15 20.25Q14.6 21.7 13.2 21.7
                    H10.8Q9.4 21.7 9 20.25C8.5 18.55 7.4 17.9 5.65 18.3Q4.2 18.65 3.5 17.4
                    L2.4 15.45Q1.7 14.2 2.75 13.2Q4.1 12 2.75 10.8Q1.7 9.8 2.4 8.55
                    L3.5 6.6Q4.2 5.35 5.65 5.7C7.4 6.1 8.5 5.45 9 3.75Q9.4 2.3 10.8 2.3Z"/>
                <circle cx="12" cy="12" r="3.5"/>"#
            }
            Self::Command(_, _, icon) => match icon {
                ActivityIcon::Branch => {
                    r#"
                    <path d="M6 8V16 M6 16C6 10 18 15 18 8"/>
                    <circle cx="6" cy="5.25" r="2.75"/>
                    <circle cx="18" cy="5.25" r="2.75"/>
                    <circle cx="6" cy="18.75" r="2.75"/>"#
                }
                ActivityIcon::Commit => {
                    r#"<path d="M2 12H8 M16 12H22"/><circle cx="12" cy="12" r="4"/>"#
                }
                ActivityIcon::FileCheck => {
                    r#"<path d="M13 2.5H6Q4 2.5 4 4.5V19.5Q4 21.5 6 21.5H18Q20 21.5 20 19.5V9.5L13 2.5V8Q13 9.5 14.5 9.5H20 M8 14.5L11 17.5L16 12.5"/>"#
                }
                ActivityIcon::Search => {
                    r#"<circle cx="10.5" cy="10.5" r="7.5"/><path d="M16 16L21 21"/>"#
                }
                ActivityIcon::Database => {
                    r#"
                    <ellipse cx="12" cy="6.5" rx="8.5" ry="3.75"/>
                    <path d="M3.5 6.5V17.5C3.5 22.5 20.5 22.5 20.5 17.5V6.5 M3.5 12C3.5 17 20.5 17 20.5 12"/>"#
                }
                ActivityIcon::Terminal => {
                    r#"<path d="M3.5 5.5L9 10.5Q10.5 12 9 13.5L3.5 18.5 M12.5 18.5H21"/>"#
                }
                ActivityIcon::Code => {
                    r#"<path d="M7 6.5L3.5 10.5Q2 12 3.5 13.5L7 17.5 M17 6.5L20.5 10.5Q22 12 20.5 13.5L17 17.5 M14 3.5L10 20.5"/>"#
                }
                ActivityIcon::Puzzle => PUZZLE,
            },
        };
        Icon::svg(&format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><g stroke="#{color:06x}" stroke-width="1.8" fill="none" stroke-linecap="round" stroke-linejoin="round">{shape}</g></svg>"##
        ))
    }
}

#[test]
fn activity_icons_render_at_small_and_large_sizes() {
    use nanobug::plugins::session::Key;
    use nanobug_plugin_sdk::Instance;
    let svg = gpui::SvgRenderer::new(std::sync::Arc::new(()));
    let mut actions = vec![
        Action::Files,
        Action::History,
        Action::Plugins,
        Action::Settings,
    ];
    for icon in [
        ActivityIcon::Branch,
        ActivityIcon::Commit,
        ActivityIcon::FileCheck,
        ActivityIcon::Search,
        ActivityIcon::Database,
        ActivityIcon::Terminal,
        ActivityIcon::Code,
        ActivityIcon::Puzzle,
    ] {
        let key = Key {
            namespace: "test".into(),
            instance: Instance {
                project: 1,
                module: "test".into(),
            },
        };
        actions.push(Action::Command(key, "open".into(), icon));
    }
    for edge in [20, 22, 44] {
        for (index, action) in actions.iter().enumerate() {
            let image = action
                .icon(0xc8d3f5)
                .rasterize(&svg, edge)
                .expect("activity icon");
            let pixels = image.as_bytes(0).unwrap().as_chunks::<4>().0;
            // Check the silhouette, including sparse open strokes such as the terminal prompt.
            let side = edge as usize;
            let mut x = side..0;
            let mut y = side..0;
            for (i, _) in pixels.iter().enumerate().filter(|(_, p)| p[3] > 100) {
                x.start = x.start.min(i % side);
                x.end = x.end.max(i % side + 1);
                y.start = y.start.min(i / side);
                y.end = y.end.max(i / side + 1);
            }
            if matches!(action, Action::Command(_, _, ActivityIcon::Commit)) {
                let row = &pixels[side * (side / 2)..][..side];
                assert!(x.len() >= side * 4 / 5 && y.len() >= side / 3 && y.len() <= side / 2);
                assert!(row[side / 4][3] > 100 && row[3 * side / 4][3] > 100);
                assert_eq!(
                    row[side / 2][3],
                    0,
                    "commit circle must stay hollow at {edge}px"
                );
            } else {
                assert!(
                    x.len() > side / 2 && y.len() > side / 2,
                    "icon {index} at {edge}px"
                );
            }
        }
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn activity_element(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let layout = Rc::new(self.activity_layout(ScrollInput::Advance)?);
        let theme = style(cx);
        let accent = theme.foreground(theme::ACCENT);
        let ink = theme.foreground(theme::TEXT);
        let width = layout.bounds.size.width;
        let edge = width * 0.55;
        let shortcuts = if self.activity.alt_held {
            self.activity_shortcuts(&layout.buttons)
        } else {
            Vec::new()
        };
        let mut rail = div()
            .id("activity")
            .absolute()
            .left(layout.bounds.left())
            .top(layout.bounds.top())
            .w(width)
            .h(layout.bounds.size.height)
            .overflow_hidden();
        let drag = self.activity.press.as_ref().filter(|p| p.dragging);
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let hit = window
            .is_window_hovered()
            .then(|| layout.hit(window.mouse_position()))
            .flatten();
        let previous_count = self.motion.controls.len();
        self.motion
            .controls
            .resize_with(layout.buttons.len(), Default::default);
        for (i, button) in layout.buttons.iter().enumerate() {
            let top = layout.top(i);
            if top + layout.step <= px(0.) || top >= layout.bounds.size.height {
                continue;
            }
            let active = if self.settings.is_some() {
                matches!(button.action, Action::Settings)
            } else if self.file_history.window.is_some() {
                matches!(button.action, Action::History)
            } else {
                match &button.action {
                    Action::Files => {
                        !self.plugins.open
                            && self.plugins.surface.key.is_none()
                            && self.layout.tree.w > 0
                    }
                    Action::Plugins => self.docked_plugins(),
                    Action::History | Action::Settings => false,
                    Action::Command(key, id, _) => self.plugin_activity_selected(key, id),
                }
            };
            let (hover_tween, active_tween) = &mut self.motion.controls[i];
            if i >= previous_count && active {
                *active_tween = nanobug::animation::transition::Tween::settled(1.);
            }
            let hovered = hit.is_some_and(|target| target.action == button.action);
            let hover = super::super::motion::control(hover_tween, hovered, now, window, cx);
            let selected = super::super::motion::control(active_tween, active, now, window, cx);
            let icon =
                button
                    .action
                    .icon(icon_color(theme.foreground(theme::MUTED), accent, selected));
            let workspace = cx.weak_entity();
            let tooltip_layout = Rc::clone(&layout);
            let anchor = point(
                layout.bounds.right() + px(super::PANE_GAP),
                layout.bounds.top() + top + layout.step / 2.,
            );
            let mut slot = div()
                .id(("activity-button", i))
                .absolute()
                .top(top)
                .left(px(0.))
                .w(width)
                .h(layout.step)
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .on_hover(cx.listener(|ws, hovered: &bool, _, cx| {
                    // GPUI can retain the last rendered label for another frame.
                    if !hovered {
                        ws.activity.tooltip = None;
                    }
                    cx.notify();
                }))
                .tooltip(move |_, cx| {
                    // Check active bindings on hover instead of on every frame.
                    let buttons = &tooltip_layout.buttons;
                    let shortcut = workspace.upgrade().and_then(|ws| {
                        ws.read(cx)
                            .activity_shortcut_labels(buttons)
                            .into_iter()
                            .nth(i)
                            .flatten()
                    });
                    let title = buttons[i].tooltip(shortcut.as_deref());
                    cx.new(|cx| {
                        let id = cx.entity_id();
                        cx.on_release(move |tip: &mut Label, cx| {
                            let _ = tip.owner.update(cx, |ws, cx| {
                                if ws.activity.tooltip.is_some_and(|(active, _)| active == id) {
                                    ws.activity.tooltip = None;
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                        Label {
                            title,
                            anchor,
                            owner: workspace.clone(),
                            started: std::time::Instant::now(),
                        }
                    })
                    .into()
                })
                .bg(rgba((accent << 8) | (22. * selected).round() as u32))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded_md()
                        .bg(rgba((ink << 8) | (21. * hover).round() as u32)),
                );
            if !button.enabled || drag.is_some_and(|p| p.action == button.action) {
                slot = slot.opacity(0.4);
            }
            if let Some(Some(shortcut)) = shortcuts.get(i) {
                let font = width * 0.31;
                slot = slot.child(
                    div()
                        .absolute()
                        .top(px(1.))
                        .right(px(3.))
                        .text_size(font)
                        .line_height(font * 1.1)
                        .text_color(rgb(theme.foreground(theme::GOLD)))
                        .child(shortcut.legend().to_owned()),
                );
            }
            rail = rail.child(
                slot.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            cx.global::<IconCache>().paint(icon, bounds, window, cx);
                        },
                    )
                    .size(edge.min(layout.step)),
                ),
            );
        }
        if let Some(press) = drag
            && let Some((_, y)) = layout.insertion(press.position)
        {
            rail = rail.child(
                div()
                    .absolute()
                    .top(
                        (y - px(1.))
                            .max(px(0.))
                            .min((layout.bounds.size.height - px(2.)).max(px(0.))),
                    )
                    .left(px(2.))
                    .w(width - px(4.))
                    .h(px(2.))
                    .bg(rgb(accent)),
            );
        }
        Some(rail.into_any_element())
    }
}
