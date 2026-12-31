//! Documentation and line diagnostics share the reader, never the document's motion keys.
use super::{HoverNavigation, Workspace};
use crate::grid::{
    windows::editor::HoverMotion,
    workspace::{
        command_bus::HostRegistry, input_fields, markdown::external_markdown_url, preview_scroll,
    },
};
use gpui::{Context, Window};
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{
        Call, CommandResult, Definition, Execution, Failure, History, NoArgs, Origin, OriginKind,
        Parameter, Repeat, Risk, Source, TargetKind, Type,
    },
    shortcuts::bindings::{Binding, Layer},
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Movement {
    to: HoverMotion,
}

const READER: &[&str] = &["read"];
const SEARCH: &[&str] = &["input"];
const DETAIL: &[&str] = &["loading", "browse", "read"];
const ALL: &[&str] = &["loading", "browse", "diagnostics", "read", "input"];

pub(in crate::grid::workspace) fn default_bindings(keys: &mut Vec<Binding>) {
    for (key, id) in [("K", "language.hover"), ("Ctrl+]", "language.definition")] {
        keys.push(
            Binding::new(Layer::Profile, key, id)
                .unwrap()
                .focus("editor")
                .mode("normal")
                .when(r#"vim.enabled && vim.position == "command""#)
                .unwrap(),
        );
    }
    let bind = |key, id, mode| {
        Binding::new(Layer::Profile, key, id)
            .unwrap()
            .modal("hover")
            .mode(mode)
    };
    for &(to, shortcuts) in preview_scroll::DEFAULTS {
        for mode in ["browse", "diagnostics", "read"] {
            let command = if mode == "read" && matches!(to, "up" | "down" | "first" | "last") {
                "hover.move"
            } else {
                "hover.scroll"
            };
            for (index, &key) in shortcuts.iter().enumerate() {
                let mut binding = bind(key, command, mode).args(json!({"to":to}));
                binding.primary = index == 0;
                keys.push(binding);
            }
        }
    }
    for (key, to) in [
        ("h", "left"),
        ("l", "right"),
        ("Left", "left"),
        ("Right", "right"),
    ] {
        keys.push(bind(key, "hover.move", "read").args(json!({"to":to})));
    }
    for mode in DETAIL {
        keys.push(bind("K", "hover.focus", mode));
        keys.push(bind("q", "hover.close", mode));
    }
    keys.push(
        Binding::new(Layer::Profile, "Escape", "hover.back")
            .unwrap()
            .modal("hover"),
    );
    for (key, id) in [
        ("/", "hover.search"),
        ("n", "hover.next"),
        ("N", "hover.previous"),
        ("g x", "hover.open_link"),
    ] {
        keys.push(bind(key, id, "read"));
    }
    keys.push(bind("Enter", "hover.submit_search", "input"));
    keys.push(bind("Ctrl+v", "hover.paste", "input"));
    keys.extend(
        input_fields::bindings("hover", "hover.text")
            .into_iter()
            .map(|binding| binding.mode("input")),
    );
}

fn available(ws: &Workspace, modes: &[&str]) -> CommandResult<()> {
    if ws.hover_mode().is_some_and(|mode| modes.contains(&mode)) {
        Ok(())
    } else {
        Err(Failure::unavailable("no_active_hover"))
    }
}

fn action(id: &str, label: &str) -> Definition {
    Definition::new(label, TargetKind::Focused)
        .permission(id)
        .risk(Risk::Low)
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<NoArgs, ()>(
        "language.hover",
        action("language.hover", "commands.language_hover"),
        |ws, r, _| {
            ws.language_editor(r)?;
            ws.definition_hover_target()
                .map(|_| ())
                .ok_or_else(|| Failure::unavailable("inactive_language_editor"))
        },
        |ws, ui, r, _| ws.plugin_definition_hover(r, ui.window, ui.cx),
    )?;
    registry.register_named::<preview_scroll::Scroll, ()>(
        "hover.scroll",
        action("hover.scroll", "commands.hover_scroll")
            .parameter(preview_scroll::parameter())
            .repeat(Repeat::Allowed),
        |ws, _, _| available(ws, &["read", "browse", "diagnostics"]),
        |ws, ui, _, args| ws.scroll_hover(|page| args.to.input(page), false, ui.window, ui.cx),
    )?;
    registry.register_named::<preview_scroll::Rows, ()>(
        "hover.scroll_rows",
        action("hover.scroll", "commands.hover_scroll_rows")
            .parameter(Parameter::new("rows", Type::Integer))
            .repeat(Repeat::Allowed),
        |ws, _, _| available(ws, &["read", "browse", "diagnostics"]),
        |ws, ui, _, args| {
            ws.scroll_hover(|_| ScrollInput::Wheel(args.rows), true, ui.window, ui.cx)
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        "hover.open_link",
        action("hover.open_link", "commands.hover_link")
            .risk(Risk::Medium)
            .history(History::Irreversible),
        |ws, request, _| {
            if request.call.origin() == &Origin::User(Source::Pointer) {
                ws.current_definition_hover()
                    .and_then(|h| h.pointer_link.as_ref())
                    .map(|_| ())
                    .ok_or_else(|| Failure::unavailable("no_hover_link"))
            } else {
                available(ws, READER)
            }
        },
        |ws, ui, request, _| {
            let url = if request.call.origin() == &Origin::User(Source::Pointer) {
                ws.plugins
                    .definition_hover
                    .as_mut()
                    .and_then(|h| h.pointer_link.take())
            } else {
                ws.definition_hover_popup(ui.window, ui.cx)
                    .and_then(|popup| {
                        ws.hover_navigation()?
                            .link(&popup)
                            .and_then(external_markdown_url)
                    })
            };
            if let Some(url) = url {
                ui.cx.open_url(url.as_str());
                Execution::success(())
            } else {
                Execution::failure(Failure::unavailable("no_hover_link"))
            }
        },
    )?;
    registry.register_named::<input_fields::FieldArgs, ()>(
        "hover.text",
        input_fields::definition("hover.text", "commands.hover_text", TargetKind::Document),
        |ws, req, _| {
            input_fields::permit(ws, req, ws.current_file(&req.target))?;
            available(ws, SEARCH)
        },
        |ws, ui, _, args| {
            ws.hover_navigation_mut()
                .unwrap()
                .edit(args.action, args.extend);
            ws.refresh_hover_cursor(ui.window, ui.cx);
            ui.cx.notify();
            Execution::success(())
        },
    )?;
    registry.register_named::<Movement, ()>(
        "hover.move",
        action("hover.move", "commands.hover_move")
            .parameter(Parameter::new(
                "to",
                Type::choices(["up", "down", "left", "right", "first", "last"]),
            ))
            .repeat(Repeat::Allowed),
        |ws, _, _| available(ws, READER),
        |ws, ui, _, args| ws.move_reader(args.to, ui.window, ui.cx),
    )?;
    for (id, name, modes) in [
        ("hover.focus", "commands.hover_focus", DETAIL),
        ("hover.back", "commands.hover_back", ALL),
        ("hover.close", "commands.hover_close", ALL),
        ("hover.search", "commands.hover_search", READER),
        ("hover.submit_search", "commands.hover_submit", SEARCH),
        ("hover.next", "commands.hover_next", READER),
        ("hover.previous", "commands.hover_previous", READER),
        ("hover.paste", "commands.hover_paste", SEARCH),
    ] {
        let mut def = action(id, name);
        // During search the field owns focus. Retain the document that owns the
        // popup without granting focus to its underlying editor.
        let can_search = modes.contains(&"input");
        if can_search {
            def.target = TargetKind::Document;
        }
        match id {
            "hover.next" | "hover.previous" => def.repeat = Repeat::Allowed,
            "hover.paste" => {
                def = def
                    .sources([OriginKind::User])
                    .permission("clipboard.read")
                    .risk(Risk::Medium)
            }
            _ => {}
        }
        registry.register_named::<NoArgs, ()>(
            id,
            def,
            move |ws, req, _| {
                if can_search && !ws.current_file(&req.target) {
                    return Err(Failure::unavailable("no_active_hover"));
                }
                if id == "hover.paste" {
                    input_fields::permit(ws, req, ws.shortcut_modal() == Some("hover"))?;
                }
                available(ws, modes)
            },
            move |ws, ui, _, _| ws.reader_action(id, ui.window, ui.cx),
        )?;
    }
    Ok(())
}

impl Workspace {
    pub(in crate::grid::workspace) fn open_hover_link_at_pointer(
        &mut self,
        url: url::Url,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(hover) = self.plugins.definition_hover.as_mut() else {
            return;
        };
        hover.pointer_link = Some(url);
        self.run_user_command(
            "hover.open_link",
            json!({}),
            Call::user(Source::Pointer),
            window,
            cx,
        );
        if let Some(hover) = self.plugins.definition_hover.as_mut() {
            hover.pointer_link = None;
        }
    }

    fn scroll_hover(
        &mut self,
        input: impl FnOnce(usize) -> ScrollInput,
        retain_wheel: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let Some(popup) = self.definition_hover_popup(window, cx) else {
            return Execution::failure(Failure::unavailable("hover_not_visible"));
        };
        let last = popup.last_first_row();
        let target = match input(popup.page_rows(self.metrics.lh)) {
            ScrollInput::Wheel(rows) => popup.scrolled_first_row(rows),
            ScrollInput::Position(row) => row.min(last),
            _ => return Execution::failure(Failure::unavailable("invalid_scroll")),
        };
        let hover = self.plugins.definition_hover.as_mut().unwrap();
        if !retain_wheel {
            hover.wheel_rows = 0.;
        }
        if let Some(nav) = &mut hover.navigation {
            nav.follow_view(&popup, target, self.metrics.lh);
        }
        self.request_definition_hover_scroll(target, last, window, cx);
        self.refresh_hover_cursor(window, cx);
        Execution::success(())
    }
    /// Leaving the reader also clears a partial movement (such as the first g).
    /// An explicitly bound continuation of the current sequence still wins.
    pub(in crate::grid::workspace) fn cancel_interrupted_hover_prefix(
        &mut self,
        event: &gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let resolver = &self.keymap.resolver;
        let Some(prefix) = resolver.prefix() else {
            return;
        };
        if self.hover_mode().is_none() {
            return;
        }
        let Ok(key) = crate::ui::keys::stroke(&event.keystroke) else {
            return;
        };
        let owner = self.shortcut_context();
        let map = resolver.map();
        if map
            .longest_match(std::slice::from_ref(&key), &owner)
            .is_some_and(|(binding, _)| {
                matches!(
                    binding.command.as_deref(),
                    Some("hover.back" | "hover.close")
                )
            })
        {
            let mut sequence = prefix.strokes().to_vec();
            sequence.push(key);
            if map.partial_match(&sequence, &owner).is_none()
                && !map
                    .longest_match(&sequence, &owner)
                    .is_some_and(|(_, n)| n == sequence.len())
            {
                self.cancel_registered_prefix(cx);
            }
        }
    }

    fn move_reader(
        &mut self,
        motion: HoverMotion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let Some(popup) = self.definition_hover_popup(window, cx) else {
            return Execution::failure(Failure::unavailable("hover_not_visible"));
        };
        let hover = self.plugins.definition_hover.as_mut().unwrap();
        if let Some(target) =
            hover
                .navigation
                .as_mut()
                .unwrap()
                .command(&popup, motion, self.metrics.lh)
        {
            hover.wheel_rows = 0.;
            self.request_definition_hover_scroll(target, popup.last_first_row(), window, cx);
        }
        self.sync_text_input(window, cx);
        self.refresh_hover_cursor(window, cx);
        cx.notify();
        Execution::success(())
    }

    fn reader_action(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        match id {
            "hover.focus" => {
                let popup = self.definition_hover_popup(window, cx);
                let nav = self
                    .plugins
                    .definition_hover
                    .as_mut()
                    .unwrap()
                    .navigation
                    .get_or_insert_with(HoverNavigation::default);
                if let Some(popup) = popup {
                    nav.follow_view(&popup, popup.scrolled_first_row(0), self.metrics.lh);
                }
            }
            "hover.back" if self.hover_mode() == Some("input") => {
                return self.move_reader(HoverMotion::CancelSearch, window, cx);
            }
            "hover.back"
                if self
                    .plugins
                    .definition_hover
                    .as_ref()
                    .unwrap()
                    .navigation
                    .is_some() =>
            {
                self.plugins.definition_hover.as_mut().unwrap().navigation = None;
            }
            "hover.back" | "hover.close" => {
                self.dismiss_definition_hover(cx);
            }
            "hover.search" => return self.move_reader(HoverMotion::Search, window, cx),
            "hover.submit_search" => {
                return self.move_reader(HoverMotion::SubmitSearch, window, cx);
            }
            "hover.next" => return self.move_reader(HoverMotion::Next, window, cx),
            "hover.previous" => return self.move_reader(HoverMotion::Previous, window, cx),
            "hover.paste" => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.hover_navigation_mut().unwrap().insert(&text);
                }
            }
            _ => unreachable!(),
        }
        self.sync_text_input(window, cx);
        self.refresh_hover_cursor(window, cx);
        cx.notify();
        Execution::success(())
    }
}
