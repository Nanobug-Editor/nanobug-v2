//! Workspace-owned help, script catalog and numbered positions.
use super::{HostRegistry, active_document};
use nanobug::{
    commands::{
        Definition, Execution, Failure, History, NoArgs, Parameter, Risk, TargetKind, Type,
        declare_commands,
    },
    i18n,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Help {
    topic: String,
}

#[derive(Deserialize)]
struct Index {
    directory: Option<String>,
    all: bool,
    list_self: bool,
}

#[derive(Deserialize)]
struct Health {
    components: String,
}

#[derive(Deserialize)]
struct Script {
    address: Option<usize>,
    path: Option<String>,
}

#[derive(Deserialize)]
struct Slots {
    slots: Vec<usize>,
}

fn definition(title: &'static str, id: &'static str) -> Definition {
    Definition::new(title, TargetKind::Document)
        .permission(id)
        .risk(Risk::Low)
}

fn outcome(success: bool, code: &'static str) -> Execution<()> {
    if success {
        Execution::success(())
    } else {
        Execution::failure(Failure::failed(code))
    }
}

declare_commands! {
    pub(super) fn register_commands(registry:&mut HostRegistry){
        const HELP: Command<Help, ()> = "vim.help" {
            definition: definition("commands.vim_help","vim.help").permission("file.open").navigates()
                .parameter(Parameter::new("topic",Type::String).default_value("")),
            available: |ws, request, _| active_document(ws,request),
            handler: |ws, ui, request, args| outcome(
                ws.open_vim_help(&args.topic, request.is_command_line(), ui.window, ui.cx), "help_unavailable"
            ),
        }
        const INDEX: Command<Index, ()> = "vim.help.index" {
            definition: definition("commands.vim_help_index","vim.help.index")
                .parameter(Parameter::new("directory", Type::String).optional())
                .parameter(Parameter::new("all", Type::Bool).default_value(false))
                .parameter(Parameter::new("list_self", Type::Bool).default_value(false))
                .history(History::Irreversible).risk(Risk::Medium),
            available: |ws, request, args| {
                active_document(ws,request)?;
                if args.all==args.directory.is_some() { return Err(Failure::failed("invalid_path")); }
                Ok(())
            },
            handler: |ws, _, request, args| {
                let directory = match args.directory.map(|path| ws.command_operand(request, &path)).transpose() {
                    Ok(path)=>path,
                    Err(error)=>return Execution::failure(error),
                };
                outcome(ws.index_ex_help(directory,args.list_self), "help_index_failed")
            },
        }
        const HEALTH: Command<Health, ()> = "vim.health" {
            definition: definition("commands.vim_health","vim.health").navigates()
                .parameter(Parameter::new("components", Type::String).default_value("")),
            available: |ws, request, _| active_document(ws,request),
            handler: |ws, ui, _, args| outcome(ws.show_ex_health(&args.components,ui.window,ui.cx),"health_unavailable"),
        }
        const LIST: Command<NoArgs, ()> = "vim.scripts.list" {
            definition: definition("commands.vim_scripts","vim.scripts.list").navigates(),
            available: |ws, request, _| active_document(ws, request),
            handler: |ws, ui, _, _| {
                ws.list_sourced_scripts(ui.window,ui.cx);
                Execution::success(())
            },
        }
        const OPEN: Command<Script, ()> = "vim.scripts.open" {
            definition: definition("commands.vim_script_open","vim.scripts.open").permission("file.open").navigates()
                .parameter(Parameter::new("address",Type::Unsigned).optional())
                .parameter(Parameter::new("path",Type::String).optional()),
            available: |ws, request, args| {
                active_document(ws,request)?;
                if args.address.is_some()==args.path.is_some() {return Err(Failure::failed("invalid_script"));}
                Ok(())
            },
            handler: |ws, ui, request, args| {
                let path = if let Some(name)=args.path {
                    match ws.command_operand(request,&name) {
                        Ok(path)=>Some(path),
                        Err(error)=>return Execution::failure(error),
                    }
                } else {
                    args.address.and_then(|n| n.checked_sub(1)).and_then(|n|ws.ex_sourced_files.get(n)).cloned()
                };
                let Some(path)=path.as_deref().and_then(std::path::Path::to_str) else {
                    ws.set_status(i18n::text("ex.invalid_script").into());
                    return Execution::failure(Failure::failed("invalid_script"));
                };
                ws.dispatch_vim(request, |ws| {
                    let result=ws.execute_command("file.open",json!({"mode":"name","path":path}),request.call.clone(),ui.window,ui.cx);
                    ws.follow_ex_command(result,ui.window,ui.cx);
                })
            },
        }
        const CLEAR: Command<Slots, ()> = "vim.marks.clear" {
            definition: definition("commands.vim_marks_clear","vim.marks.clear")
                .parameter(Parameter::new("slots", Type::List(Box::new(Type::Unsigned))))
                .history(History::Irreversible).risk(Risk::Medium),
            available: |ws, request, args| {
                active_document(ws,request)?;
                if args.slots.is_empty() || args.slots.iter().any(|slot|*slot>9) {return Err(Failure::failed("invalid_mark"));}
                Ok(())
            },
            handler: |ws, _, _, args| outcome(ws.delete_numbered_marks(&args.slots),"mark_delete_failed"),
        }
    }
}
