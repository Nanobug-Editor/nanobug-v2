//! Parsed Ex and public command parameters address the same sign definitions
//! and placements. A filename stays a literal operand, including spaces.
use super::{HostRegistry, Workspace};
use gpui::{Context, Window};
use nanobug::{
    commands::{CommandResult, Definition, Execution, Failure, Parameter, Risk, TargetKind, Type},
    document::SignGroup,
    vim::{SignCommand, SignDefinitionUpdate, SignId, SignTarget},
};
use serde::Deserialize;
use serde_json::json;

const DEFINE: &str = "vim.sign.define";
const REMOVE: &str = "vim.sign.undefine";
const LIST: &str = "vim.sign.list";
const PLACE: &str = "vim.sign.place";
const PLACEMENTS: &str = "vim.sign.list_placed";
const UNPLACE: &str = "vim.sign.unplace";
const JUMP: &str = "vim.sign.jump";

#[derive(Deserialize)]
struct Args {
    name: Option<String>,
    id: Option<u64>,
    line: Option<usize>,
    group: Option<String>,
    file: Option<String>,
    buffer: Option<u64>,
    #[serde(flatten)]
    attributes: SignDefinitionUpdate,
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    for (id, title) in [
        (DEFINE, "commands.sign_define"),
        (REMOVE, "commands.sign_undefine"),
        (LIST, "commands.sign_list"),
        (PLACE, "commands.sign_place"),
        (PLACEMENTS, "commands.sign_placements"),
        (UNPLACE, "commands.sign_remove"),
        (JUMP, "commands.sign_jump"),
    ] {
        let mut def = Definition::new(title, TargetKind::Document)
            .permission(id)
            .risk(Risk::Low);
        let name = Parameter::new("name", Type::String);
        if matches!(id, DEFINE | REMOVE | LIST | PLACE) {
            def = def.parameter(if id == LIST { name.optional() } else { name });
        }
        if id == DEFINE {
            for key in ["icon", "text", "linehl", "texthl", "numhl", "culhl"] {
                def = def.parameter(Parameter::new(key, Type::String).optional());
            }
        }
        if matches!(id, PLACE | PLACEMENTS | UNPLACE | JUMP) {
            def = def
                .parameter(Parameter::new("file", Type::String).optional())
                .parameter(Parameter::new("buffer", Type::Unsigned).optional())
                .parameter(Parameter::new("group", Type::String).optional());
            if id != PLACEMENTS {
                let selector = Parameter::new("id", Type::Unsigned);
                def = def.parameter(if id == UNPLACE {
                    selector.optional()
                } else {
                    selector
                });
            }
        }
        if matches!(id, DEFINE | PLACE) {
            def = def.parameter(Parameter::new("priority", Type::Integer).optional());
        }
        if id == PLACE {
            def = def.parameter(Parameter::new("line", Type::Unsigned).optional());
        }
        if matches!(id, JUMP | LIST | PLACEMENTS) {
            def = def.navigates();
        }
        if id == JUMP {
            def = def.permission("file.open");
        }
        registry.register_named::<Args, ()>(
            id,
            def,
            |ws, request, _| super::active_document(ws, request),
            move |ws, ui, _, args| {
                let Some(command) = args.command(id) else {
                    return Execution::failure(Failure::failed("invalid_sign"));
                };
                if ws.execute_sign(command, ui.window, ui.cx) {
                    Execution::success(())
                } else {
                    Execution::failure(Failure::failed("sign_failed"))
                }
            },
        )?;
    }
    Ok(())
}

impl Args {
    fn command(self, command: &str) -> Option<SignCommand> {
        let Self {
            name,
            id,
            line,
            group,
            file,
            buffer,
            attributes,
        } = self;
        if name
            .as_ref()
            .is_some_and(|v| v.is_empty() || v.chars().any(char::is_whitespace))
            || group.as_ref().is_some_and(|v| {
                v.is_empty()
                    || v.chars().any(char::is_whitespace)
                    || matches!(command, PLACE | JUMP) && v.starts_with('*')
            })
            || line == Some(0)
        {
            return None;
        }
        let target = match (file, buffer) {
            (None, None) => None,
            (Some(name), None) if !name.is_empty() => Some(SignTarget::File(name)),
            (None, Some(n)) if n > 0 => Some(SignTarget::Buffer(n)),
            _ => return None,
        };
        let selected = || match group.as_deref() {
            None => SignGroup::Global,
            Some("*") => SignGroup::All,
            Some(group) => SignGroup::Named(group.into()),
        };
        Some(match command {
            DEFINE => SignCommand::Define {
                name: name?,
                definition: attributes,
            },
            REMOVE => SignCommand::Undefine { name: name? },
            LIST => SignCommand::List { name },
            PLACE => SignCommand::Place {
                id: id.filter(|n| *n > 0)?,
                name: name?,
                line,
                group,
                priority: attributes.priority,
                target,
            },
            PLACEMENTS => SignCommand::ListPlaced {
                group: selected(),
                target,
            },
            UNPLACE => SignCommand::Unplace {
                id: match id {
                    Some(0) => SignId::All,
                    Some(id) => SignId::One(id),
                    None if target.is_none() => SignId::Cursor,
                    None => return None,
                },
                group: selected(),
                target,
            },
            JUMP => SignCommand::Jump {
                id: id.filter(|n| *n > 0)?,
                group,
                target,
            },
            _ => return None,
        })
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn sign_action(
        &mut self,
        command: SignCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let group_name = |group: SignGroup| match group {
            SignGroup::Global => None,
            SignGroup::Named(group) => Some(group),
            SignGroup::All => Some("*".to_owned()),
        };
        let (id, mut args, target) = match command {
            SignCommand::Define { name, definition } => {
                let mut args = json!(definition);
                args["name"] = name.into();
                (DEFINE, args, None)
            }
            SignCommand::Undefine { name } => (REMOVE, json!({"name":name}), None),
            SignCommand::List { name } => (LIST, json!({"name":name}), None),
            SignCommand::Place {
                id,
                name,
                line,
                group,
                priority,
                target,
            } => (
                PLACE,
                json!({"id":id,"name":name,"line":line,"group":group,"priority":priority}),
                target,
            ),
            SignCommand::ListPlaced { group, target } => {
                (PLACEMENTS, json!({"group":group_name(group)}), target)
            }
            SignCommand::Unplace { id, group, target } => {
                let id = match id {
                    SignId::Cursor => None,
                    SignId::All => Some(0),
                    SignId::One(id) => Some(id),
                };
                (UNPLACE, json!({"id":id,"group":group_name(group)}), target)
            }
            SignCommand::Jump { id, group, target } => {
                (JUMP, json!({"id":id,"group":group}), target)
            }
        };
        match target {
            None => {}
            Some(SignTarget::File(name)) => args["file"] = name.into(),
            Some(SignTarget::Buffer(buffer)) => args["buffer"] = buffer.into(),
        }
        args.as_object_mut()
            .unwrap()
            .retain(|_, value| !value.is_null());
        self.vim_destination(id, args, window, cx);
    }
}
