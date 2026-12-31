//! Vim history queries and option sheets resolve their data at dispatch.
//! No public request may supply a pane identity or executable Ex text.
use super::{HostRegistry, Workspace, active_document};
use crate::grid::{windows::editor::Buffer, workspace::projects::SplitDocument};
use gpui::{Context, Window};
use nanobug::{
    commands::{
        CommandResult, Definition, Execution, Failure, History, NoArgs, Parameter, Risk,
        TargetKind, Type,
    },
    document::Document,
    i18n,
    vim::{Action, ViewInformation},
};
use serde::Deserialize;
use serde_json::json;

const SHEET: &str = "vim.options.open";
const APPLY: &str = "vim.options.apply";
const OPTION_HELP: &str = "vim.options.help";
const EX: &str = "vim.help.ex";
const INTRO: &str = "vim.help.intro";
const VERSION: &str = "vim.help.version";
const OLD: &str = "vim.files.recent";
const LIST: &str = "vim.messages.list";
const CLEAR: &str = "vim.messages.clear";

#[derive(Deserialize)]
struct Messages {
    count: Option<usize>,
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    for (id, title) in [
        (SHEET, "commands.vim_options"),
        (APPLY, "commands.vim_options_apply"),
        (OPTION_HELP, "commands.vim_option_help"),
        (EX, "commands.vim_ex_usage"),
        (INTRO, "commands.vim_intro"),
        (VERSION, "commands.vim_version"),
        (OLD, "commands.vim_oldfiles"),
    ] {
        let mut def = Definition::new(title, TargetKind::Document)
            .permission(id)
            .risk(Risk::Low);
        if id == APPLY {
            def = def.permission("edit.vim").risk(Risk::Medium);
        } else {
            def = def.navigates();
        }
        registry.register_named::<NoArgs, ()>(
            id,
            def,
            move |ws, request, _| {
                active_document(ws, request)?;
                let project = ws.projects.active();
                let vim = project.editor.vim();
                if id == APPLY
                    && vim
                        .selected_option()
                        .is_none_or(|(pane, _)| project.editor_by_id(pane).is_none())
                {
                    return Err(Failure::unavailable("inactive_target"));
                }
                if id == OPTION_HELP && vim.selected_option_help().is_none() {
                    return Err(Failure::unavailable("invalid_option"));
                }
                Ok(())
            },
            move |ws, ui, _, _| ws.show_vim_info(id, ui.window, ui.cx),
        )?;
    }
    for (id, title) in [
        (LIST, "commands.vim_messages"),
        (CLEAR, "commands.vim_clear_messages"),
    ] {
        let mut def = Definition::new(title, TargetKind::Document)
            .permission(id)
            .parameter(Parameter::new("count", Type::Unsigned).optional());
        if id == LIST {
            def = def.navigates().risk(Risk::Low);
        } else {
            def = def.history(History::Irreversible).risk(Risk::Medium);
        }
        registry.register_named::<Messages, ()>(
            id,
            def,
            |ws, request, _| active_document(ws, request),
            move |ws, ui, _, args| {
                let listing = ws.input_mappings.ex_messages(args.count, id == CLEAR);
                if !listing.text.is_empty() {
                    ws.ex_styled_output_listing(listing, ui.window, ui.cx);
                }
                Execution::success(())
            },
        )?;
    }
    Ok(())
}

impl Workspace {
    pub(in crate::grid::workspace) fn show_ex_information(
        &mut self,
        info: ViewInformation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut args = json!({});
        let id = match info {
            ViewInformation::ExUsage => EX,
            ViewInformation::ViUsage => "shortcuts.open",
            ViewInformation::Intro => INTRO,
            ViewInformation::Version => VERSION,
            ViewInformation::OldFiles => OLD,
            ViewInformation::Options => SHEET,
            ViewInformation::OptionHelp => OPTION_HELP,
            ViewInformation::Messages { count, clear } => {
                if let Some(count) = count {
                    args["count"] = count.into();
                }
                if clear { CLEAR } else { LIST }
            }
        };
        self.vim_destination(id, args, window, cx);
    }

    fn show_vim_info(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        match id {
            APPLY => {
                let project = self.projects.active_mut();
                let Some((pane, line)) = project.editor.vim().selected_option() else {
                    return Execution::failure(Failure::unavailable("invalid_option"));
                };
                let setting = line.to_owned();
                let Some(source) = project.editor_by_id_mut(pane) else {
                    self.set_status(i18n::text("vim_bracket.no_buffer").into());
                    return Execution::failure(Failure::unavailable("inactive_target"));
                };
                let mut success = false;
                source.edit(|vim, register| {
                    success = vim.apply_sheet_setting(&setting, register);
                    Action::None
                });
                if !success {
                    let error = source.vim().message.clone();
                    self.set_status(error);
                    return Execution::failure(Failure::failed("invalid_option"));
                }
                self.set_status(String::new());
                self.sync(window, cx);
            }
            EX | SHEET | OPTION_HELP => {
                let project = self.projects.active_mut();
                let mut page = String::new();
                project.editor.edit(|vim, register| {
                    page = match id {
                        SHEET => vim.options_document(register),
                        EX => vim.ex_usage(register),
                        _ => vim.selected_option_help().unwrap_or_default(),
                    };
                    Action::None
                });
                let doc = Document::new(&page);
                let view = if id == SHEET {
                    SplitDocument::SharedView(Box::new(Buffer::options_sheet(
                        doc,
                        project.active_editor_id(),
                    )))
                } else {
                    SplitDocument::Help(doc)
                };
                self.open_editor_split_at(true, true, view, None, window, cx);
            }
            INTRO | VERSION => {
                let version = env!("CARGO_PKG_VERSION");
                let details = if id == INTRO {
                    i18n::text("commands.vim_intro_text").to_owned()
                } else {
                    format!(
                        "{} {}\n{}",
                        std::env::consts::OS,
                        std::env::consts::ARCH,
                        i18n::text("commands.vim_version_text")
                    )
                };
                self.ex_output_listing(&format!("Nanobug {version}\n\n{details}\n"), window, cx);
            }
            OLD => {
                use std::{collections::HashSet, fmt::Write as _};
                let mut visited = HashSet::new();
                let mut listing = String::new();
                for mark in self
                    .numbered_marks
                    .iter()
                    .filter(|mark| !mark.path.as_os_str().is_empty())
                {
                    if visited.insert(&mark.path) {
                        let _ = writeln!(
                            listing,
                            "{}: {}",
                            visited.len(),
                            nanobug::filesystem::display_path(&mark.path)
                        );
                    }
                }
                if !listing.is_empty() {
                    self.ex_output_listing(&listing, window, cx);
                }
            }
            _ => return Execution::failure(Failure::unavailable("unknown_command")),
        }
        Execution::success(())
    }
}
