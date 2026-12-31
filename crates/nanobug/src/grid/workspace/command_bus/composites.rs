//! Register validated sequences atomically. Only the actual dispatch borrows GPUI or the host.
use super::{HostRegistry, Workspace};
use nanobug::commands::{
    CommandResult, Execution, Failure, GuardedValue, Invocation, Status, Ui,
    composites::{Advance, Catalog, Run},
};
#[cfg(all(test, windows))]
use std::sync::Arc;

enum Turn {
    Wait(Execution),
    Done(GuardedValue),
}

impl Workspace {
    #[cfg(all(test, windows))]
    pub(in crate::grid::workspace) fn replace_composites(
        &mut self,
        catalog: &Catalog,
    ) -> CommandResult<()> {
        self.command_registry = Arc::new(Self::registry_with_composites(
            self.command_registry(),
            catalog,
        )?);
        Ok(())
    }

    pub(in crate::grid::workspace) fn registry_with_composites(
        registry: &HostRegistry,
        catalog: &Catalog,
    ) -> CommandResult<HostRegistry> {
        registry.with_composites(catalog, |ws, plan, invocation, args, ui| {
            let run = plan.start(invocation, args, ws.command_registry());
            ws.run_composite(run, invocation, ui)
        })
    }

    fn drive_composite(&mut self, run: &mut Run, ui: Ui<'_, '_, Self>) -> CommandResult<Turn> {
        loop {
            match run.advance(&self.shortcut_context(), self, self.command_registry())? {
                Advance::Invoke { id, args, call } => {
                    let execution =
                        self.execute_guarded_command(&id, args, *call, ui.window, ui.cx);
                    if execution.status() == Status::Running {
                        return Ok(Turn::Wait(execution));
                    }
                    run.accept(execution.into_guarded().expect("settled step"), self)?;
                }
                Advance::Done(output) => return Ok(Turn::Done(output)),
            }
        }
    }

    fn composite_failure(&mut self, run: &Run, failure: Failure, ui: Ui<'_, '_, Self>) -> Failure {
        if let Some((scope, id)) = run.rollback_group()
            && let Err(conflict) = self.rollback_invocation(scope, id, ui)
        {
            return conflict;
        }
        failure
    }

    fn run_composite(
        &mut self,
        mut run: Run,
        invocation: &Invocation,
        ui: Ui<'_, '_, Self>,
    ) -> Execution {
        let id = invocation.id.clone();
        let Some(registration) = self.command_registry().registration(&id) else {
            return Execution::failure(Failure::unavailable("changed_command"));
        };
        let mut pending = match self.drive_composite(&mut run, Ui::new(ui.window, ui.cx)) {
            Ok(Turn::Wait(job)) => job,
            Ok(Turn::Done(output)) => return Execution::guarded(output),
            Err(failure) => return Execution::failure(self.composite_failure(&run, failure, ui)),
        };
        let (execution, finish) = invocation.pending();
        ui.cx
            .spawn_in(ui.window, async move |workspace, cx| {
                loop {
                    finish.report(run.progress());
                    let result = pending.wait_guarded().await;
                    let Ok(Ok(turn)) = cx.update(|window, cx| {
                        workspace.update(cx, |ws, cx| {
                            run.accept(result, ws)
                                .and_then(|_| {
                                    if !registration.current(ws.command_registry(), &id) {
                                        return Err(Failure::unavailable("changed_command"));
                                    }
                                    ws.drive_composite(&mut run, Ui::new(window, cx))
                                })
                                .map_err(|error| {
                                    ws.composite_failure(&run, error, Ui::new(window, cx))
                                })
                        })
                    }) else {
                        return;
                    };
                    match turn {
                        Ok(Turn::Wait(job)) => pending = job,
                        Ok(Turn::Done(output)) => return finish.finish_guarded(Ok(output)),
                        Err(error) => return finish.finish_guarded(Err(error)),
                    }
                }
            })
            .detach();
        execution
    }
}
