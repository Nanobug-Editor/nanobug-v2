//! Keep a plugin field's committed selection and visible graphemes in the host.

use super::Workspace;
use crate::{
    grid::render::Rect,
    ui::{components::grid_text_field::FieldEdit, text::UNITS_PER_COLUMN, theme::SELECTION},
};
use gpui::{Context, MouseMoveEvent, Pixels, Point, Window, px};

impl Workspace {
    pub(super) fn edit_plugin_field(&mut self, action: FieldEdit, extend: bool) {
        let surface = &mut self.plugins.surface;
        if surface.field.apply(&mut surface.draft, action, extend) {
            self.plugins.request_draft();
        }
    }

    /// Place the host caret from the exact grid positions used to draw this field.
    pub(super) fn press_plugin_field(
        &mut self,
        input: Option<Rect>,
        point: Point<Pixels>,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.plugins.surface.field.dragging =
            self.position_plugin_field(input, point, shift, window, cx);
    }

    fn position_plugin_field(
        &mut self,
        input: Option<Rect>,
        point: Point<Pixels>,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use nanobug::commands::{Call, Source, Status};
        if !self.plugins.composition.is_empty() || self.plugins.protects_input() {
            return false;
        }
        let cursor = if let Some(native) = self.current_native_field() {
            native.byte_at(point)
        } else if let Some(input) = input {
            let origin = input.pixels(self.metrics).origin;
            let x = f32::from(point.x - origin.x) / self.metrics.cw;
            self.plugins
                .surface
                .field
                .layout(
                    &self.plugins.surface.draft,
                    &self.plugins.composition,
                    input.w,
                    &self.spacing,
                )
                .byte_at(x, &self.spacing)
        } else {
            return false;
        };
        self.execute_command(
            "surface.place",
            serde_json::json!({"cursor":cursor,"extend":extend}),
            Call::user(Source::Pointer),
            window,
            cx,
        )
        .status()
            == Status::Success
    }

    pub(in crate::grid::workspace) fn end_plugin_field_drag(&mut self) -> bool {
        std::mem::take(&mut self.plugins.surface.field.dragging)
    }

    pub(in crate::grid::workspace) fn drag_plugin_field(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.plugins.surface.field.dragging {
            return false;
        }
        if !event.dragging()
            || !self.plugins.surface.focused
            || !self.plugins.composition.is_empty()
        {
            self.end_plugin_field_drag();
            return false;
        }
        let input = self
            .plugin_surface_area()
            .and_then(|area| self.plugin_surface_input_area(area));
        if !self.position_plugin_field(input, event.position, true, window, cx) {
            self.end_plugin_field_drag();
            return false;
        }
        true
    }

    /// Paint the selection over the Canvas but behind the host-drawn input text.
    pub(super) fn plugin_selection(
        &self,
        area: Rect,
        input: Rect,
        cx: &gpui::App,
    ) -> Option<gpui::Div> {
        use gpui::{Styled, div, rgba};
        if !self.plugins.surface.focused {
            return None;
        }
        let selected = self
            .plugins
            .surface
            .field
            .layout(
                &self.plugins.surface.draft,
                &self.plugins.composition,
                input.w,
                &self.spacing,
            )
            .selection;
        if selected.is_empty() {
            return None;
        }
        let unit = self.metrics.cw / UNITS_PER_COLUMN as f32;
        Some(
            div()
                .absolute()
                .left(px(
                    (input.x - area.x) as f32 * self.metrics.cw + selected.start as f32 * unit
                ))
                .top(px((input.y - area.y) as f32 * self.metrics.lh))
                .w(px(selected.len() as f32 * unit))
                .h(px(self.metrics.lh))
                .bg(rgba(crate::ui::theme::style(cx).tint(SELECTION))),
        )
    }
}
