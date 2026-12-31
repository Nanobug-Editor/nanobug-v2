//! One process invocation owns the parsed native paths. No user binding, guest
//! request or JSON payload can replace those paths or skip an interactive review.
use nanobug::commands::{
    Call, Command, CommandResult, Execution, Failure, NoArgs, Origin, Registry, Source, Ui,
};

pub(super) fn package(
    command: Command<NoArgs, ()>,
    title: &'static str,
    call: Call,
    run: impl Fn() -> CommandResult<()> + Send + Sync + 'static,
) -> CommandResult<()> {
    let mut registry = Registry::<()>::default();
    registry.register(
        command,
        nanobug::plugins::session::package_command(command.id, title),
        |_, req, _| {
            if req.call.origin() == &Origin::User(Source::Direct) && req.call.chain().count() == 1 {
                Ok(())
            } else {
                Err(Failure::denied("source_denied"))
            }
        },
        move |_, _, _, _| Execution::ready(run()),
    )?;
    registry
        .invoke(command, NoArgs {}, call, &mut (), Ui::new(&mut (), &mut ()))
        .into_ready()
        .expect("headless package commands await their own receipts")
}
