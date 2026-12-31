//! Route language-related Ex commands through the existing editor and plugin Session.

use super::Workspace;
use crate::grid::workspace::command_bus::HostRegistry;
use gpui::{Context, Window};
use nanobug::commands::{
    CommandResult, Definition, Execution, Failure, History, Invocation, Parameter, Risk,
    TargetKind, Type,
};
use nanobug::{
    i18n,
    plugins::session::{LanguageServerOperation, LanguageServerTarget},
    vim::{Action, FiletypeCommand, LspCommand, Mode},
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Filetype {
    operation: FiletypeCommand,
}

#[derive(Deserialize)]
struct Server {
    operation: LspCommand,
    name: Option<String>,
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<Filetype, ()>(
        "language.filetype",
        Definition::new("commands.language_filetype", TargetKind::Focused)
            .permission("language.filetype")
            .risk(Risk::Low)
            .parameter(
                Parameter::new(
                    "operation",
                    Type::choices(["status", "detect", "on", "off"]),
                )
                .default_value("status"),
            ),
        |ws, r, _| ws.language_editor(r),
        |ws, _, _, args| {
            ws.run_filetype_command(args.operation);
            Execution::success(())
        },
    )?;
    registry.register_named::<Server, usize>(
        "language.server",
        Definition::new("commands.language_server", TargetKind::Focused)
            .permission("language.server")
            .risk(Risk::Medium)
            .history(History::Irreversible)
            .parameter(Parameter::new(
                "operation",
                Type::choices(["enable", "disable", "stop", "restart"]),
            ))
            .parameter(Parameter::new("name", Type::String).optional())
            .returns(Type::Unsigned),
        |ws, r, _| ws.language_editor(r),
        |ws, ui, r, args| ws.control_language_server(r, args, ui.window, ui.cx),
    )
}

impl Workspace {
    /// Apply Vim filetype detection and publish any changed provider route to the host.
    fn run_filetype_command(&mut self, command: FiletypeCommand) {
        if let Some(project) = self.projects.active_project_mut() {
            project.editor.edit(|vim, register| {
                vim.apply_filetype_command(command, register);
                Action::None
            });
            if command == FiletypeCommand::Detect {
                self.sync_plugin_projects();
            }
        }
    }

    /// Give the Ex prompt the current Session's available language server and filetype identifiers.
    pub(in crate::grid::workspace) fn refresh_ex_language_completion(&mut self) {
        let Some(project) = self.projects.active_project_mut() else {
            return;
        };
        if project.editor.vim().mode == Mode::Command {
            let servers = self
                .plugins
                .view
                .language_server_targets(project.plugin_scope)
                .collect();
            let filetypes = self
                .plugins
                .view
                .installed
                .iter()
                .filter(|record| record.enabled)
                .flat_map(|record| &record.release.manifest.modules)
                .flat_map(|module| &module.document_filetypes)
                .cloned()
                .collect();
            project.editor.set_language_completion(servers, filetypes);
        }
    }

    /// Acknowledge only the response from the original Session and document.
    fn control_language_server(
        &mut self,
        request: &Invocation,
        Server {
            operation: command,
            name,
        }: Server,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<usize> {
        let project = self.projects.active();
        let doc = &project.editor.vim().doc;
        let target = LanguageServerTarget {
            project: project.plugin_scope,
            document: doc.path.clone().map(|path| (doc.opening, path)),
            name,
        };
        let (operation, success) = match command {
            LspCommand::Enable => (LanguageServerOperation::Enable, "ex.lsp_enabled"),
            LspCommand::Disable => (LanguageServerOperation::Disable, "ex.lsp_disabled"),
            LspCommand::Stop => (LanguageServerOperation::Stop, "ex.lsp_stopped"),
            LspCommand::Restart => (LanguageServerOperation::Restart, "ex.lsp_restarted"),
        };
        let silence = self.input_mappings.ex_silence();
        let show_success = silence.is_none() && self.ex_source_depth == 0;
        self.sync_plugin_projects();
        let result = self
            .plugins
            .session
            .as_ref()
            .ok_or_else(|| i18n::text("ex.lsp_unavailable").to_string())
            .and_then(|session| {
                session
                    .control_language_server(operation, target)
                    .map_err(|error| error.to_string())
            });
        let receiver = match result {
            Ok(receiver) => receiver,
            Err(error) => {
                self.report_lsp_failure(silence, error);
                return Execution::failure(Failure::failed("language_server_unavailable"));
            }
        };
        let (pending, done) = request.pending();
        cx.spawn_in(window, async move |view, cx| {
            let result = receiver
                .recv()
                .await
                .unwrap_or_else(|_| Err(i18n::text("ex.lsp_unavailable").to_string()));
            let _ = cx.update(|window, cx| {
                view.update(cx, |workspace, cx| {
                    if let Err(error) = done.invocation().revalidate(workspace) {
                        done.finish(Err(error));
                        return;
                    }
                    match result {
                        Ok(count) => {
                            if show_success {
                                workspace.set_status(i18n::format(success, &[("count", &count)]));
                            }
                            done.finish(Ok(count));
                        }
                        Err(error) => {
                            let error = i18n::format("ex.lsp_failed", &[("error", &error)]);
                            workspace.report_lsp_failure(silence, error);
                            done.finish(Err(Failure::failed("language_server_failed")));
                        }
                    }
                    workspace.sync(window, cx);
                })
            });
        })
        .detach();
        pending
    }

    fn report_lsp_failure(&mut self, silence: Option<bool>, error: String) {
        if silence == Some(true) {
            self.input_mappings.remember_ex_error(&error);
        } else {
            self.set_status(error);
        }
    }
}
