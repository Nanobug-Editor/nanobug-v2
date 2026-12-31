//! File operations pin an opening and version before any callback may run.
mod batch;
mod buffers;
mod navigation;
mod overwrite;
mod save;
#[cfg(all(test, windows))]
mod tests;
use super::{Workspace, command_bus::HostRegistry};
use nanobug::{
    commands::{
        Alias, Definition, History, OriginKind, Parameter, Risk, TargetKind, Type, Visibility,
        declare_commands,
    },
    shortcuts::{
        bindings::{Binding, Layer},
        editor,
    },
};
pub(super) use overwrite::Overwrite;
pub(super) use save::{PendingSave, SaveArgs, SaveMode, SaveScope};
use serde_json::json;

/// A fallback completed the disk write and reported its own warning. Stop all continuations.
pub(super) const UNFORMATTED: &str = "written_without_format";

pub(super) fn default_bindings(bindings: &mut Vec<Binding>) {
    for owner in ["editor", "native"] {
        bindings.push(
            Binding::new(Layer::Profile, editor::SAVE, SAVE.id)
                .expect("save key")
                .focus(owner)
                .when("!vim.pending")
                .expect("save context"),
        );
    }
}

pub(super) fn register_commands(
    registry: &mut HostRegistry,
) -> nanobug::commands::CommandResult<()> {
    register_save(registry)?;
    // These entry points require a path. The command bus collects it against the
    // captured target before forwarding the request to the same file.save handler.
    registry.register_named::<save::Destination, ()>(
        "file.save_as",
        Definition::new("commands.file_save_as", TargetKind::File)
            .permission(SAVE.id)
            .parameter(Parameter::new("path", Type::String))
            .parameter(Parameter::new("copy", Type::Bool).default_value(false))
            .alias(Alias::new("file.write_copy", json!({"copy":true})))
            .preset_name(json!({"copy":true}), "commands.file_write_copy")
            .history(History::Irreversible)
            .risk(Risk::Medium),
        |ws, invocation, destination| save::available(ws, invocation, &destination.args()),
        |ws, ui, invocation, destination| {
            ws.invoke_command(
                SAVE,
                destination.args(),
                invocation.call.clone(),
                ui.window,
                ui.cx,
            )
        },
    )?;
    buffers::register_commands(registry)?;
    navigation::register_commands(registry)
}

declare_commands! {
    fn register_save(registry: &mut HostRegistry) {
        pub(super) const SAVE: Command<SaveArgs, ()> = "file.save" {
            definition: Definition::new("commands.file_save", TargetKind::File)
                .permission("file.save")
                .visibility(Visibility::Public)
                .sources([OriginKind::User,OriginKind::Macro, OriginKind::Composite,OriginKind::Plugin,OriginKind::Background])
                .parameter(Parameter::new("scope", Type::choices(["document","project","all","repository"])).default_value("document"))
                .parameter(Parameter::new("mode", Type::choices(["write","as","copy"])).default_value("write"))
                .parameter(Parameter::new("path", Type::String).optional())
                .parameter(Parameter::new("force", Type::Bool).default_value(false).risk_when(true, Risk::High))
                .parameter(Parameter::new("close", Type::Bool).default_value(false))
                .alias(Alias::new("file.save_and_close", json!({"close":true})))
                .preset_name(json!({"close":true}), "commands.file_save_and_close")
                .history(History::Irreversible)
                .risk(Risk::Medium),
            available: save::available,
            handler: save::save,
        }
    }
}
