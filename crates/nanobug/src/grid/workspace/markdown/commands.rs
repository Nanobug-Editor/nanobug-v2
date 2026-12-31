//! Profile mappings and semantic requests for the painted preview.
use super::{MarkdownViewMode, Workspace};
use crate::grid::workspace::{command_bus::HostRegistry, layout::Focus, preview_scroll};
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{
        CommandResult, Definition, Execution, Failure, History, Invocation, NoArgs, Origin,
        Parameter, Repeat, Risk, Source, TargetKind, Type,
    },
    shortcuts::bindings::{Binding, Layer},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct View {
    view: Layout,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Layout {
    Edit,
    Preview,
    Split,
}

#[derive(Deserialize)]
struct Pixels {
    delta: isize,
}

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    let key = |keys: &str, id: &str| {
        Binding::new(Layer::Profile, keys, id)
            .unwrap()
            .focus("editor")
            .when("host.markdown_preview")
            .unwrap()
    };
    bindings.push(key("Meta+s", "file.save"));
    for leader in ["<Leader>", "\\"] {
        for (suffix, view) in [("a", "split"), ("e", "edit"), ("p", "preview")] {
            bindings.push(
                Binding::new(
                    Layer::Profile,
                    &format!("{leader} m {suffix}"),
                    "markdown.view",
                )
                .unwrap()
                .focus("editor")
                .mode("normal")
                .when("host.markdown_editor && !vim.pending")
                .unwrap()
                .args(json!({"view":view})),
            );
        }
    }
    for &(to, shortcuts) in preview_scroll::DEFAULTS {
        for (index, &shortcut) in shortcuts.iter().enumerate() {
            let mut binding = if shortcut == "g g" {
                key(shortcut, "markdown.preview_top")
            } else {
                key(shortcut, "markdown.scroll").args(json!({"to":to}))
            };
            binding.primary = index == 0;
            bindings.push(binding);
        }
    }
    for (keys, direction) in [
        ("g t", "next"),
        ("g T", "previous"),
        ("g Tab", "last_used"),
        ("g Ctrl+i", "last_used"),
    ] {
        bindings.push(key(keys, "tabpage.navigate").args(json!({"direction":direction})));
    }
    for (id, letter) in [("buffer.navigate", "b"), ("arguments.navigate", "a")] {
        for (prefix, step, edge) in [("[", "previous", "first"), ("]", "next", "last")] {
            bindings.push(key(&format!("{prefix} {letter}"), id).args(json!({"direction":step})));
            bindings.push(
                key(&format!("{prefix} {}", letter.to_uppercase()), id)
                    .args(json!({"direction":edge})),
            );
        }
    }
}

fn current(ws: &Workspace, r: &Invocation) -> CommandResult<MarkdownViewMode> {
    ws.projects
        .active_project()
        .filter(|p| {
            !ws.modal_open()
                && !ws.plugins.owns_input()
                && !ws.native_overlay_focused()
                && p.focus == Focus::Editor
                && Some(p.plugin_scope) == r.target.project
                && Some(p.active_editor_id()) == r.target.pane
                && Some(p.editor.buffer().id) == r.target.buffer
                && p.editor.composition().is_empty()
        })
        .and_then(|p| p.editor.markdown_view_mode())
        .ok_or_else(|| Failure::unavailable("inactive_target"))
}

fn preview(ws: &Workspace, r: &Invocation) -> CommandResult<()> {
    if current(ws, r)? == MarkdownViewMode::Preview {
        Ok(())
    } else {
        Err(Failure::unavailable("no_preview"))
    }
}

fn action(id: &str, name: &str) -> Definition {
    Definition::new(name, TargetKind::Document)
        .permission(id)
        .risk(Risk::Low)
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    registry.register_named::<View, ()>(
        "markdown.view",
        action("markdown.view", "commands.markdown_view").parameter(Parameter::new(
            "view",
            Type::choices(["edit", "preview", "split"]),
        )),
        |ws, r, _| {
            current(ws, r)?;
            let vim = ws.projects.active().editor.vim();
            if vim.mode == nanobug::vim::Mode::Normal && !vim.awaiting_key() {
                Ok(())
            } else {
                Err(Failure::unavailable("inactive_target"))
            }
        },
        |ws, ui, _, args| {
            let mode = match args.view {
                Layout::Split => MarkdownViewMode::Split,
                Layout::Edit => MarkdownViewMode::Edit,
                Layout::Preview => MarkdownViewMode::Preview,
            };
            if ws.projects.active_mut().editor.set_markdown_view_mode(mode) {
                ws.dismiss_completion(ui.cx);
                ws.last_cursor_space = None;
                ws.sync(ui.window, ui.cx);
            }
            Execution::success(())
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        "markdown.preview_top",
        action("markdown.preview_top", "vim_hint.first_line"),
        |ws, r, _| preview(ws, r),
        |ws, ui, _, _| {
            ws.scroll_markdown_preview(ScrollInput::Position(0), ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<preview_scroll::Scroll, ()>(
        "markdown.scroll",
        action("markdown.scroll", "commands.markdown_scroll")
            .parameter(preview_scroll::parameter())
            .repeat(Repeat::Allowed),
        |ws, r, _| preview(ws, r),
        |ws, ui, _, args| {
            let input = args.to.input(ws.markdown_preview_page_rows());
            ws.scroll_markdown_preview(input, ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<Pixels, ()>(
        "markdown.scroll_pixels",
        action("markdown.scroll", "commands.markdown_pixels")
            .parameter(Parameter::new("delta", Type::Integer))
            .repeat(Repeat::Allowed),
        |ws, r, _| {
            let pane = r
                .target
                .pane
                .ok_or_else(|| Failure::unavailable("inactive_target"))?;
            let editor = ws
                .projects
                .active_project()
                .filter(|p| Some(p.plugin_scope) == r.target.project)
                .and_then(|p| p.editor_by_id(pane))
                .ok_or_else(|| Failure::unavailable("inactive_target"))?;
            if !ws.modal_open()
                && Some(editor.buffer().id) == r.target.buffer
                && editor.composition().is_empty()
                && ws
                    .editor_rects()
                    .into_iter()
                    .any(|(id, area)| id == pane && editor.markdown_preview_area(area).is_some())
            {
                Ok(())
            } else {
                Err(Failure::unavailable("inactive_target"))
            }
        },
        |ws, ui, r, args| {
            let Some((pane, area)) = ws
                .editor_rects()
                .into_iter()
                .find(|&(id, _)| Some(id) == r.target.pane)
            else {
                return Execution::failure(Failure::unavailable("inactive_target"));
            };
            ws.update_markdown_scroll(pane, area, ScrollInput::Wheel(args.delta), ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<NoArgs, Value>(
        "markdown.open_link",
        action("markdown.open_link", "commands.markdown_open_link")
            .navigates()
            .risk(Risk::Medium)
            .history(History::Irreversible),
        |ws, r, _| {
            if current(ws, r)? != MarkdownViewMode::Edit
                && r.call.origin() == &Origin::User(Source::Pointer)
                && ws.markdown_pointer.confirmed.is_some()
            {
                Ok(())
            } else {
                Err(Failure::unavailable("no_markdown_link"))
            }
        },
        |ws, ui, r, _| {
            let Some(href) = ws.markdown_pointer.confirmed.take() else {
                return Execution::failure(Failure::unavailable("no_markdown_link"));
            };
            ws.open_markdown_link(&href, r, ui.window, ui.cx)
        },
    )
}
