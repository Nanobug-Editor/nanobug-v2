//! Built-ins are collected once per application. Each workspace may extend its own snapshot.
mod composites;
#[cfg(test)]
mod coverage;
mod prompt;
#[cfg(test)]
mod reference;
mod target;
pub(super) use prompt::{CommandPrompt, prompt_bindings, prompt_controls};
#[cfg(all(test, windows))]
mod tests;

use super::{Workspace, fullscreen, tab_menu};
use gpui::{Context, Window};
use nanobug::commands::{
    Call, Command, CommandResult, Execution, GuardedValue, Invocation, Registry, Ui,
};
use serde::Serialize;
use serde_json::Value;
use std::sync::{Arc, OnceLock};

pub(super) type HostRegistry = Registry<Workspace>;

fn builtins() -> CommandResult<HostRegistry> {
    let mut registry = HostRegistry::new();
    super::plugins::register_credentials(&mut registry)?;
    super::plugins::register_workspace_request(&mut registry)?;
    prompt::register_commands(&mut registry)?;
    super::keymap::register_commands(&mut registry)?;
    super::palette::register_commands(&mut registry)?;
    super::palette::center::register_commands(&mut registry)?;
    super::projects::history::register_commands(&mut registry)?;
    super::window_keys::register_commands(&mut registry)?;
    super::tabs::register_commands(&mut registry)?;
    super::markdown::register_commands(&mut registry)?;
    super::plugins::hover::register_commands(&mut registry)?;
    super::plugins::language::register_commands(&mut registry)?;
    super::terminal::register_commands(&mut registry)?;
    super::start_page::register_commands(&mut registry)?;
    super::start_page::launcher::register_commands(&mut registry)?;
    super::activity::register_commands(&mut registry)?;
    tab_menu::register_commands(&mut registry)?;
    tab_menu::register_operations(&mut registry)?;
    super::vim_menu::register_commands(&mut registry)?;
    super::plugins::manager_commands::register_commands(&mut registry)?;
    super::plugins::panel_commands::register_commands(&mut registry)?;
    super::plugins::surface_commands::register_commands(&mut registry)?;
    super::leader_hint::register_commands(&mut registry)?;
    super::settings::register_commands(&mut registry)?;
    super::plugins::trust::register_commands(&mut registry)?;
    super::app_commands::register_commands(&mut registry)?;
    super::notifications::register_commands(&mut registry)?;
    super::software_update::register_commands(&mut registry)?;
    super::shortcut_help::register_commands(&mut registry)?;
    super::language::register_commands(&mut registry)?;
    fullscreen::register_commands(&mut registry)?;
    super::explorer::register_commands(&mut registry)?;
    super::file_picker::register_commands(&mut registry)?;
    super::file_history::register_commands(&mut registry)?;
    super::file_operations::register_commands(&mut registry)?;
    super::edit_history::register_commands(&mut registry)?;
    super::plain::register_commands(&mut registry)?;
    super::pointer::register_commands(&mut registry)?;
    super::pointer::register_scroll(&mut registry)?;
    super::quickfix::register_commands(&mut registry)?;
    super::selection_edit::register_commands(&mut registry)?;
    super::vim_commands::register_commands(&mut registry)?;
    super::macros::register_commands(&mut registry)?;
    super::command_window::register_commands(&mut registry)?;
    super::keyboard::register_commands(&mut registry)?;
    super::literal_input::register_commands(&mut registry)?;
    super::file_commands::register_commands(&mut registry)?;
    super::editor_close::register_commands(&mut registry)?;
    super::file_changes::register_commands(&mut registry)?;
    super::recovery::register_commands(&mut registry)?;
    super::session_export::register_commands(&mut registry)?;
    Ok(registry)
}

pub(super) fn initial_registry() -> Arc<HostRegistry> {
    static BUILTINS: OnceLock<Arc<HostRegistry>> = OnceLock::new();
    BUILTINS
        .get_or_init(|| Arc::new(builtins().expect("valid built-in command definitions")))
        .clone()
}

impl Workspace {
    /// The control has no result fields. Forward the exact child status and
    /// cancellation, without exposing any protected return value to a caller.
    pub(super) fn control_result(
        task: Execution,
        req: &Invocation,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        if task.status() != nanobug::commands::Status::Running {
            return Execution::ready(task.into_guarded().expect("finished command").map(drop));
        }
        let (result, done) = req.pending();
        cx.spawn(async move |_, _| {
            done.finish(task.wait_guarded().await.map(drop));
        })
        .detach();
        result
    }

    pub(super) fn command_registry(&self) -> &HostRegistry {
        &self.command_registry
    }

    fn prepare_command_input(
        &mut self,
        id: &str,
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        if self.vim_command_disabled(id) {
            return Err(nanobug::commands::Failure::unavailable("vim_unavailable"));
        }
        // A late guest request can have a user at the root of the chain.
        // It does not own the keys the user has typed since starting it.
        if call.interactive() {
            if id != "workspace.resize" {
                self.layout_history.boundary();
            }
            // Retire a delayed stop before the job changes. The text owner
            // records a forced release even when mouse capture got there first.
            if id == "execution.cancel" && !self.running_shells.is_empty() {
                self.retire_background_prefix(window, cx);
            }
            if !super::pointer::pointer_scroll(id, call) && !self.retains_sequence_text(id, call) {
                self.flush_pending_text(window, cx);
            }
        }
        Ok(())
    }

    pub(super) fn invoke_command<A: Serialize + 'static, R: 'static>(
        &mut self,
        command: Command<A, R>,
        args: A,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<R> {
        if let Err(error) = self.prepare_command_input(command.id, &call, window, cx) {
            return Execution::failure(error);
        }
        let registry = self.command_registry.clone();
        let observer = self.plugin_command_observer(command.id, &call);
        let result = registry.invoke(command, args, call, self, Ui::new(window, cx));
        if let Some(observer) = observer {
            observer.attach(&result);
        }
        result
    }

    pub(super) fn execute_command(
        &mut self,
        id: &str,
        args: Value,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        self.execute_guarded_command(id, GuardedValue::public(args), call, window, cx)
    }

    pub(super) fn execute_guarded_command(
        &mut self,
        id: &str,
        args: GuardedValue,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        if let Err(error) = self.prepare_command_input(id, &call, window, cx) {
            return Execution::failure(error);
        }
        self.execute_prepared_command(id, args, call, window, cx)
    }

    pub(super) fn execute_recorded_command(
        &mut self,
        id: &str,
        args: Value,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        if let Err(error) = self.prepare_command_input(id, &call, window, cx) {
            return Execution::failure(error);
        }
        // A pending printable prefix belongs before this choice, even if
        // the command will leave the editor or stop the recording.
        self.record_command_choice(id, &args, &call);
        self.execute_prepared_command(id, GuardedValue::public(args), call, window, cx)
    }

    fn execute_prepared_command(
        &mut self,
        id: &str,
        args: GuardedValue,
        call: Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        let registry = self.command_registry.clone();
        let observer = self.plugin_command_observer(id, &call);
        let result = registry.execute_guarded(id, args, call, self, Ui::new(window, cx));
        if let Some(observer) = observer {
            observer.attach(&result);
        }
        result
    }
}
