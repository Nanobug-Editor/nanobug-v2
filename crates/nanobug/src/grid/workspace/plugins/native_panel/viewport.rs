//! Share user navigation between native panels and built-in comparisons.
//! Pixel accumulation and hit testing stay in the input adapter.
use super::{NativePanel, ScrollInput, Workspace};
use crate::grid::workspace::command_bus::HostRegistry;
use nanobug::commands::{
    CommandResult, Definition, Execution, Failure, Invocation, Origin, OriginKind, Parameter,
    Repeat, Risk, Source, TargetKind, Type,
};

#[derive(serde::Deserialize)]
struct Scroll {
    pane: Option<String>,
    rows: isize,
    columns: isize,
}

#[derive(serde::Deserialize)]
struct Selection {
    cursor: usize,
    anchor: Option<usize>,
}

impl Workspace {
    pub(in crate::grid::workspace::plugins) fn history_view_active(&self) -> bool {
        self.file_history.window.is_some() && self.file_changes.conflict.is_none()
    }

    fn viewport_panel(&self, req: &Invocation, history: bool) -> CommandResult<&NativePanel> {
        let inactive = || Failure::unavailable("inactive_focus");
        if self.modal_open()
            || !req.call.interactive()
            || req.call.chain().count() != 1
            || self.history_view_active() != history
            || self.plugins.protects_input()
            || self
                .projects
                .active_project()
                .is_none_or(|p| Some(p.plugin_scope) != req.target.project)
        {
            return Err(inactive());
        }
        if history {
            if !self.history_view_available(req.target.project) {
                return Err(inactive());
            }
        } else if !self.current_panel(req) {
            return Err(inactive());
        }
        self.native_overlay()
            .filter(|p| !p.menu_open())
            .ok_or_else(inactive)
    }
}

pub(super) fn register(registry: &mut HostRegistry) -> CommandResult<()> {
    for (history, scroll, select, scroll_label, select_label) in [
        (
            false,
            "panel.scroll",
            "panel.select_range",
            "commands.scroll_panel",
            "commands.panel_range",
        ),
        (
            true,
            "history.scroll_panel",
            "history.select_range",
            "commands.scroll_history_panel",
            "commands.history_panel_range",
        ),
    ] {
        let definition = |id: &'static str, label: &'static str| {
            Definition::new(label, TargetKind::Project)
                .sources([OriginKind::User])
                .risk(Risk::Low)
                .permission(id)
        };
        registry.register_named::<Scroll, ()>(
            scroll,
            definition(scroll, scroll_label)
                .repeat(Repeat::Allowed)
                .parameter(Parameter::new("pane", Type::String).optional())
                .parameter(Parameter::new("rows", Type::Integer).default_value(0))
                .parameter(Parameter::new("columns", Type::Integer).default_value(0)),
            move |ws, req, args| {
                let panel = ws.viewport_panel(req, history)?;
                if args.rows.unsigned_abs() > 100_000 || args.columns.unsigned_abs() > 100_000 {
                    return Err(Failure::failed("invalid_parameter"));
                }
                if !ws.native_overlay_focused()
                    && !matches!(req.call.origin(), Origin::User(Source::Pointer))
                    || !panel.can_scroll_pane(args.pane.as_deref().unwrap_or(panel.focus()))
                {
                    return Err(Failure::unavailable("inactive_target"));
                }
                Ok(())
            },
            |ws, ui, _, args| {
                let scroll = ws.native_cursor_scroll();
                let [rows, cols] = [args.rows, args.columns].map(|n| {
                    if n == 0 {
                        ScrollInput::Advance
                    } else {
                        ScrollInput::Wheel(n)
                    }
                });
                let effects = ws
                    .with_native_navigation(ui.cx, |panel, spacing, _, now| {
                        let id = args.pane.unwrap_or_else(|| panel.focus().to_owned());
                        panel.scroll_pane(&id, spacing, rows, cols, now)
                    })
                    .unwrap_or_default();
                ws.native_plugin_effects(effects);
                ws.follow_history_scroll(ui.window, ui.cx);
                ws.follow_native_cursor_scroll(scroll, ui.cx);
                ws.cursor
                    .update(ui.cx, |cursor, cx| cursor.activity(ui.window, cx));
                ws.plugin_refresh(ui.window, ui.cx);
                Execution::success(())
            },
        )?;
        registry.register_named::<Selection, ()>(
            select,
            definition(select, select_label)
                .parameter(Parameter::new("cursor", Type::Unsigned))
                .parameter(Parameter::new("anchor", Type::Unsigned).optional()),
            move |ws, req, args| {
                let editor = ws
                    .viewport_panel(req, history)?
                    .unlocked_editor()
                    .filter(|e| {
                        ws.native_overlay_focused()
                            && e.composition().is_empty()
                            && ws.native_input_current()
                    })
                    .ok_or_else(|| Failure::unavailable("inactive_focus"))?;
                let text = &editor.vim().doc.text;
                if !text.is_char_boundary(args.cursor)
                    || args.anchor.is_some_and(|n| !text.is_char_boundary(n))
                {
                    return Err(Failure::failed("invalid_position"));
                }
                Ok(())
            },
            |ws, ui, _, args| {
                ws.native_overlay_mut()
                    .and_then(NativePanel::editor_mut)
                    .expect("validated selection owner")
                    .select_bytes(args.anchor, args.cursor);
                ws.advance_native_plugin(ScrollInput::Reveal, ScrollInput::Reveal, ui.cx);
                ws.plugin_refresh(ui.window, ui.cx);
                Execution::success(())
            },
        )?;
    }
    Ok(())
}
