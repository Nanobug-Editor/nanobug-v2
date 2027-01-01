//! Reserve separate title-bar hit regions for the menu, project picker and system controls.
use super::Workspace;
use crate::grid::windows::vim_menu::VimMenu;
use crate::ui::{
    icons::{Icon, IconCache},
    theme::{self, style},
};
#[cfg(windows)]
use gpui::WindowControlArea;
use gpui::{
    Bounds, Context, Image, ImageFormat, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, StatefulInteractiveElement, Styled, Window, canvas, div, img, point, px,
    rgba, size,
};
use std::sync::{Arc, LazyLock};

/// Share the application's multi-resolution icon with the native window.
static APP_ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Ico,
        include_bytes!(concat!(
            env!("NANOBUG_WORKSPACE_DIR"),
            "/assets/nanobug.ico"
        ))
        .to_vec(),
    ))
});

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Menu,
    Recent,
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl Button {
    fn icon(self, color: u32) -> Icon {
        let path = match self {
            Self::Menu => "M8.4 4H21M8.4 12H21M8.4 20H21",
            Self::Recent => "M5 8.5l7 7 7-7",
            Self::Minimize => "M4 12h16",
            Self::Maximize => "M5 5h14v14H5z",
            Self::Restore => "M8 8V4h12v12h-4M4 8h12v12H4z",
            Self::Close => "M5 5l14 14M19 5 5 19",
        };
        let bullets = if self == Self::Menu {
            r#"<circle cx="4" cy="4" r="1.6"/><circle cx="4" cy="12" r="1.6"/><circle cx="4" cy="20" r="1.6"/>"#
        } else {
            ""
        };
        let stroke = if self == Self::Recent { 2.4 } else { 1.65 };
        Icon::svg(&format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="#{color:06x}">{bullets}<path d="{path}" fill="none" stroke="#{color:06x}" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
        ))
    }
}

impl Workspace {
    #[cfg(windows)]
    pub(in crate::grid::workspace) fn system_control_at(&self, point: gpui::Point<Pixels>) -> bool {
        !self.screen_fullscreen()
            && point.y < self.caption_height()
            && point.x >= self.layout.viewport_size.width - self.control_width() * 3.
    }

    /// The file manager's left stroke runs down the middle of its first grid column.
    pub(super) fn caption_menu_bounds(&self) -> Bounds<Pixels> {
        let viewport = self.layout.viewport_size.width;
        let width = px(self.metrics.lh + 12.).min(viewport / 5.);
        let left = if self.activity_width() > 0. {
            self.metrics.at(0.5, 0.).x - width / 2.
        } else {
            width
        };
        let limit = (viewport - self.control_width() * 3. - width).max(px(0.));
        Bounds::new(
            point(left.max(px(0.)).min(limit), px(0.)),
            size(width, self.caption_height()),
        )
    }

    /// Keep the logo over the activity buttons, or center it in the available launcher slot.
    fn caption_icon(&self, slot: Pixels) -> impl IntoElement {
        let height = self.caption_height();
        let center = self
            .activity_bounds()
            .map_or(slot / 2., |bar| bar.center().x);
        let edge = px(self.metrics.font_size * 1.4).min(height).min(slot);
        img(APP_ICON.clone())
            .absolute()
            .size(edge)
            .left((center - edge / 2.).max(px(0.)).min(slot - edge))
            .top((height - edge) / 2.)
    }

    pub(in crate::grid::workspace) fn control_width(&self) -> Pixels {
        px((self.metrics.lh * 1.9)
            .clamp(38., 56.)
            .min(f32::from(self.layout.viewport_size.width) / 5.))
    }

    pub(in crate::grid::workspace) fn show_caption_menu(
        &mut self,
        recent: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(menu) = self.vim_menu.take()
            && menu.caption_recent().is_none_or(|open| open == recent)
        {
            self.sync(window, cx);
            return;
        }
        if !self.caption_enabled()
            || self.picker_operation_pending()
            || !self.leave_settings(window, cx)
        {
            return;
        }
        if recent {
            self.recent_projects.refresh();
        }
        let anchor = (0, self.layout.pane_area().y);
        let commands = [
            ("caption.palette", super::super::palette::OPEN.id),
            ("caption.shortcuts", super::super::palette::SETTINGS.id),
            ("caption.diagnose", super::super::palette::DIAGNOSE.id),
        ];
        let menu = VimMenu::caption(
            anchor,
            self.projects.active_project().map(|p| p.plugin_scope),
            self.projects.indexed().next().is_some(),
            recent.then_some(self.recent_projects.roots.as_slice()),
            self.software_update.caption(),
            &commands,
        );
        match menu {
            Ok(mut menu) => {
                self.apply_menu_shortcuts(&mut menu);
                self.cancel_pending_pane_input();
                self.dismiss_completion(cx);
                self.dismiss_sequence_hint(cx);
                self.dismiss_definition_hover(cx);
                self.vim_menu = Some(menu);
                self.sync(window, cx);
            }
            Err(error) => self.warn_file_change(error, window, cx),
        }
    }

    pub(in crate::grid::workspace) fn caption_controls(
        &mut self,
        show_labels: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let ink = style(cx).foreground(theme::TEXT);
        let height = self.caption_height();
        let width = self.control_width();
        let controls = window.viewport_size().width - width * 3.;
        let menu = self.caption_menu_bounds();
        let current = self
            .tabs
            .current_width(self.metrics)
            .min((controls - menu.right()).max(px(0.)));
        let mut row = div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(height)
            .child(self.caption_icon(menu.left()));
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        #[cfg(windows)]
        let native_height = self.native_caption_height();
        let mut make = |kind: Button, left: Pixels, width: Pixels| {
            let close = kind == Button::Close;
            let recent = kind == Button::Recent;
            let icon = kind.icon(ink);
            let edge = px(self.metrics.font_size * if recent { 0.85 } else { 1.05 }).min(width);
            let button = div()
                .id(("caption-button", kind as usize))
                .absolute()
                .left(left)
                .top_0()
                .h(height)
                .w(width)
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            cx.global::<IconCache>().paint(icon, bounds, window, cx);
                        },
                    )
                    .absolute()
                    .size(edge)
                    .left(if recent {
                        (width - edge - px(4.)).max(px(0.))
                    } else {
                        (width - edge) / 2.
                    })
                    .top((height - edge) / 2.),
                );
            let button = if recent {
                button
            } else {
                let hovered = window.is_window_hovered()
                    && Bounds::new(point(left, px(0.)), size(width, height))
                        .contains(&window.mouse_position());
                let amount = super::super::motion::control(
                    &mut self.motion.caption[kind as usize],
                    hovered,
                    now,
                    window,
                    cx,
                );
                let color = if close { 0xe81123ff } else { (ink << 8) | 0x14 };
                button
                    .on_hover(cx.listener(|_, _: &bool, _, cx| cx.notify()))
                    .bg(rgba(
                        (color & !255) | (amount * (color & 255) as f32).round() as u32,
                    ))
            };
            if matches!(kind, Button::Menu | Button::Recent) {
                return button
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        ws.menu_request(
                            serde_json::json!({"kind":if recent {"recent"} else {"caption"}}),
                            nanobug::commands::Source::Pointer,
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }));
            }
            #[cfg(windows)]
            {
                // Let Windows handle snap layouts, restore and the normal WM_CLOSE confirmation.
                button.window_control_area(match kind {
                    Button::Minimize => WindowControlArea::Min,
                    Button::Close => WindowControlArea::Close,
                    _ => WindowControlArea::Max,
                })
            }
            #[cfg(not(windows))]
            {
                button
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        let id = match kind {
                            Button::Minimize => "window.minimize",
                            Button::Close => "app.quit",
                            _ => "window.zoom",
                        };
                        ws.vim_menu = None;
                        ws.run_user_command(
                            id,
                            serde_json::json!({}),
                            nanobug::commands::Call::user(nanobug::commands::Source::Pointer),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }))
            }
        };
        if show_labels {
            row = row.child(make(Button::Menu, menu.left(), menu.size.width));
            if current >= px(self.metrics.font_size) {
                row = row.child(make(Button::Recent, menu.right(), current));
            }
        }
        #[cfg(windows)]
        {
            let drag = |left: Pixels, right: Pixels| {
                div()
                    .absolute()
                    .left(left)
                    .top_0()
                    .w((right - left).max(px(0.)))
                    .h(native_height)
                    .window_control_area(WindowControlArea::Drag)
            };
            row = if show_labels {
                row.child(drag(px(0.), menu.left()))
                    .child(drag(menu.right() + current, controls))
            } else {
                row.child(drag(px(0.), controls))
            };
        }
        row.child(make(Button::Minimize, controls, width))
            .child(make(
                if window.is_maximized() {
                    Button::Restore
                } else {
                    Button::Maximize
                },
                controls + width,
                width,
            ))
            .child(make(Button::Close, controls + width * 2., width))
    }
}
