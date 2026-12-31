//! Copy and reveal a captured editor tab or the Explorer selection. Never rewrite the real path.
use super::super::{Workspace, command_bus::HostRegistry, layout::Focus};
use crate::grid::{render::MessageLevel, windows::vim_menu::tabs::TabAction};
use gpui::ClipboardItem;
use nanobug::{
    commands::{
        Alias, CommandResult, Definition, Execution, Failure, Invocation, Parameter, Risk,
        TargetKind, Type, Ui,
    },
    filesystem::display_path,
    i18n,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Args {
    format: String,
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    for (id, label) in [
        ("file.copy_path", "copy_path"),
        ("file.reveal_system", "system"),
        ("explorer.reveal", "reveal"),
    ] {
        let mut def = Definition::new(format!("file_actions.{label}"), TargetKind::Project)
            .permission(id)
            .risk(Risk::Low);
        if id == "file.copy_path" {
            def = def
                .permission("clipboard.write")
                .parameter(
                    Parameter::new(
                        "format",
                        Type::choices(["absolute", "relative", "name", "directory"]),
                    )
                    .default_value("absolute"),
                )
                .alias(Alias::new(
                    "file.copy_relative_path",
                    json!({"format":"relative"}),
                ))
                .preset_name(json!({"format":"relative"}), "file_actions.copy_relative")
                .preset_name(json!({"format":"name"}), "file_actions.copy_name")
                .preset_name(json!({"format":"directory"}), "file_actions.copy_directory");
        } else if id == "file.reveal_system" {
            def = def.risk(Risk::Medium);
        }
        registry.register_named::<Args, ()>(
            id,
            def,
            |ws, req, args| selection(ws, req, args).map(|_| ()),
            run,
        )?;
    }
    Ok(())
}

pub(in crate::grid::workspace) fn tab_path_command(
    action: TabAction,
) -> Option<(&'static str, Value)> {
    use TabAction::*;
    Some(match action {
        Absolute => ("file.copy_path", json!({})),
        Relative => ("file.copy_path", json!({"format":"relative"})),
        Name => ("file.copy_path", json!({"format":"name"})),
        Directory => ("file.copy_path", json!({"format":"directory"})),
        System => ("file.reveal_system", json!({})),
        Reveal => ("explorer.reveal", json!({})),
        _ => return None,
    })
}

pub(in crate::grid::workspace) fn path_text(
    format: &str,
    path: &Path,
    root: &Path,
) -> Option<String> {
    let part = match format {
        "name" => Path::new(path.file_name()?),
        "directory" => path.parent()?,
        "relative" => path.strip_prefix(root).ok()?,
        "absolute" => path,
        _ => return None,
    };
    Some(if part.as_os_str().is_empty() {
        ".".into()
    } else {
        display_path(part).into_owned()
    })
}

struct Selection {
    paths: Vec<PathBuf>,
    explorer: bool,
}

fn selection(ws: &Workspace, req: &Invocation, args: &Args) -> CommandResult<Selection> {
    let inactive = || Failure::unavailable("inactive_target");
    let target = &req.target;
    let p = ws
        .projects
        .active_project()
        .filter(|p| Some(p.plugin_scope) == target.project)
        .ok_or_else(inactive)?;
    if ws.modal_open() || ws.native_overlay_focused() || ws.plugins.owns_input() {
        return Err(inactive());
    }
    let explorer =
        target.pane.is_none() && p.focus == Focus::Manager && req.id != "explorer.reveal";
    let paths = if explorer {
        let tree = p.manager.as_ref().ok_or_else(inactive)?.tree();
        if tree.marked.is_empty() {
            vec![
                tree.entries
                    .get(tree.selected)
                    .ok_or_else(inactive)?
                    .path
                    .clone(),
            ]
        } else {
            let mut paths: Vec<_> = tree.marked.iter().cloned().collect();
            paths.sort();
            paths
        }
    } else {
        let editor = p
            .editor_by_id(target.pane.unwrap_or_else(|| p.active_editor_id()))
            .ok_or_else(inactive)?;
        let buffer = if let Some(id) = target.buffer {
            editor
                .buffers()
                .iter()
                .find(|b| b.id == id)
                .ok_or_else(inactive)?
        } else {
            editor.buffer()
        };
        if buffer.terminal().is_some() {
            return Err(inactive());
        }
        vec![
            buffer
                .vim
                .doc
                .path
                .clone()
                .ok_or_else(|| Failure::unavailable("missing_filename"))?,
        ]
    };
    if req.id == "explorer.reveal" && (p.manager.is_none() || !paths[0].starts_with(&p.root))
        || req.id == "file.reveal_system" && paths.len() != 1
        || req.id == "file.copy_path"
            && paths
                .iter()
                .any(|p0| path_text(&args.format, p0, &p.root).is_none())
    {
        return Err(inactive());
    }
    Ok(Selection { paths, explorer })
}

fn run(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    args: Args,
) -> Execution<()> {
    Execution::ready((|| {
        let Selection { paths, explorer } = selection(ws, req, &args)?;
        let (window, cx) = (ui.window, ui.cx);
        let p = ws.projects.active();
        let path = &paths[0];
        match req.id.as_str() {
            "file.copy_path" => {
                let text = paths
                    .iter()
                    .map(|path| path_text(&args.format, path, &p.root).unwrap())
                    .collect::<Vec<_>>()
                    .join("\n");
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                if explorer {
                    ws.manager_notice(
                        p.plugin_scope,
                        MessageLevel::Info,
                        i18n::format("manager_menu.copied_paths", &[("count", &paths.len())]),
                        window,
                        cx,
                    );
                } else {
                    ws.show_notice(
                        MessageLevel::Info,
                        i18n::text("tab_menu.copied").into(),
                        window,
                        cx,
                    );
                }
            }
            _ if !path.exists() => return Err(Failure::unavailable("stale_path")),
            "file.reveal_system" => cx.reveal_path(path),
            _ => {
                ws.finish_editor_input(window, cx);
                let project = ws.projects.active_mut();
                if !project
                    .manager
                    .as_mut()
                    .unwrap()
                    .reveal_path(path)
                    .unwrap_or(false)
                {
                    return Err(Failure::failed("explorer_reveal_failed"));
                }
                project.hidden_pane = project.hidden_pane.filter(|p| *p != Focus::Manager);
                project.focus_pane(Focus::Manager);
            }
        }
        ws.sync(window, cx);
        Ok(())
    })())
}
