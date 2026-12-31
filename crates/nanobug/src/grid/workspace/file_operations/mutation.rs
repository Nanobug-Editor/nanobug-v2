//! A filename or destructive confirmation belongs to a single invocation and set of paths.
//! The actual disk command runs only after revalidating both the target and the user's answer.
use super::super::{Workspace, command_bus::HostRegistry, input_fields, layout::Focus};
use crate::grid::windows::manager::{FileRequest, ManagerDialog};
use gpui::{Context, Task, Window};
use nanobug::{
    commands::{
        Alias, Call, CommandResult, Completion, Definition, Execution, Failure, FocusTarget,
        History, Interaction, Invocation, NoArgs, Origin, OriginKind, Parameter, Risk, Source,
        Status, TargetKind, Type, Ui,
    },
    filesystem::changes::FileIdentity,
    shortcuts::bindings::{Binding, Layer},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Args {
    name: Option<String>,
    folder: bool,
    root: bool,
}

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    registry.register_named::<input_fields::FieldArgs, ()>(
        "files.text",
        input_fields::definition("files.text", "file_actions.text", TargetKind::Global),
        |ws, inv, _| {
            input_fields::permit(
                ws,
                inv,
                ws.shortcut_modal() == Some("explorer_dialog") && ws.file_question.is_some(),
            )
        },
        |ws, ui, _, args| {
            ws.manager_dialog
                .as_mut()
                .unwrap()
                .edit(args.action, args.extend);
            ws.sync(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    for (id, label) in [
        ("files.create", "create"),
        ("files.rename", "rename"),
        ("files.trash", "trash"),
        ("files.delete", "delete"),
    ] {
        let mut def = Definition::new(format!("file_actions.{label}"), TargetKind::FileSelection)
            .permission(id)
            .history(History::Irreversible)
            .risk(Risk::Medium);
        if id == "files.create" {
            def = def
                .parameter(Parameter::new("folder", Type::Bool).default_value(false))
                .parameter(Parameter::new("root", Type::Bool).default_value(false))
                .alias(Alias::new("files.create_folder", json!({"folder":true})))
                .preset_name(json!({"folder":true}), "file_actions.create_folder");
        }
        if matches!(id, "files.trash" | "files.delete") {
            def = def.risk(Risk::High).confirm_each_time();
        } else {
            def = def.parameter(Parameter::new("name", Type::String).optional());
        }
        registry.register_named::<Args, Value>(id, def, available, execute)?;
    }
    for (id, label) in [
        ("files.confirm", "confirm"),
        ("files.cancel", "cancel"),
        ("files.paste_text", "paste_text"),
    ] {
        let mut def = Definition::new(format!("file_actions.{label}"), TargetKind::Global)
            .sources([OriginKind::User])
            .permission(id)
            .risk(Risk::Low);
        if id == "files.paste_text" {
            def = def.permission("clipboard.read");
        }
        registry.register_named::<NoArgs, Value>(
            id,
            def,
            |ws, inv, _| {
                if !matches!(
                    inv.call.origin(),
                    Origin::User(Source::Keyboard | Source::Pointer | Source::Menu)
                ) || inv.call.chain().count() != 1
                {
                    return Err(Failure::denied("user_response_required"));
                }
                if let Some(q) = &ws.file_question
                    && let Some(session) = ws
                        .file_picker
                        .as_ref()
                        .filter(|s| s.owns(q.completion.invocation()))
                    && inv.id != "files.paste_text"
                    && ws.shortcut_context().modal == Some("picker")
                    && session.state.composition.is_empty()
                    && (session.state.prompt.is_some() || session.state.delete.is_some())
                {
                    return Ok(());
                }
                if ws.shortcut_context().modal != Some("explorer_dialog")
                    || ws.file_question.is_none()
                    || !ws.manager_dialog.as_ref().is_some_and(|dialog| {
                        !dialog.busy
                            && dialog.composition.is_empty()
                            && (inv.id != "files.paste_text" || dialog.accepts_text())
                    })
                {
                    return Err(Failure::unavailable("inactive_focus"));
                }
                Ok(())
            },
            |ws, ui, inv, _| {
                if inv.id == "files.paste_text" {
                    let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text())
                    else {
                        return Execution::failure(Failure::unavailable("empty_clipboard"));
                    };
                    ws.manager_dialog.as_mut().unwrap().insert(&text);
                    ws.sync(ui.window, ui.cx);
                    Execution::success(Value::Null)
                } else {
                    ws.answer_file_question(inv.id == "files.confirm", ui.window, ui.cx)
                }
            },
        )?;
    }
    Ok(())
}

pub(super) fn default_bindings(bindings: &mut Vec<Binding>) {
    bindings.extend(input_fields::bindings("explorer_dialog", "files.text"));
    bindings.push(
        Binding::new(Layer::Profile, "Delete", "files.trash")
            .unwrap()
            .modal("menu")
            .when("host.explorer_menu")
            .unwrap(),
    );
    for (key, id) in [
        ("Enter", "files.confirm"),
        ("Escape", "files.cancel"),
        ("y", "files.confirm"),
        ("n", "files.cancel"),
        ("Ctrl+v", "files.paste_text"),
    ] {
        let mut b = Binding::new(Layer::Profile, key, id)
            .unwrap()
            .modal("explorer_dialog");
        b.text = match key {
            "y" | "n" => Some(false),
            "Ctrl+v" => Some(true),
            _ => None,
        };
        bindings.push(b);
    }
}

fn available(ws: &Workspace, req: &Invocation, args: &Args) -> CommandResult<()> {
    if !matches!(req.id.as_str(), "files.trash" | "files.delete")
        && args.name.is_none()
        && !req.call.interactive()
    {
        return Err(Failure::failed("missing_parameter").field("name"));
    }
    if let Some(session) = &ws.file_picker {
        return session
            .allows_file_action(req, args.root, false)
            .then_some(())
            .ok_or_else(|| Failure::unavailable("inactive_focus"));
    }
    if req.id == "files.delete" {
        return Err(Failure::unavailable("inactive_focus"));
    }
    if ws.vim_menu.is_some() && (req.id != "files.trash" || !ws.manager_delete_available()) {
        return Err(Failure::unavailable("inactive_focus"));
    }
    if req.target.focus != Some(FocusTarget::Manager)
        || ws.plugins.owns_input()
        || ws.file_question.is_some()
    {
        return Err(Failure::unavailable("inactive_focus"));
    }
    let tree = ws.projects.active().manager.as_ref().unwrap().tree();
    if req.id == "files.create" {
        return Ok(());
    }
    let entry = tree
        .entries
        .get(tree.selected)
        .ok_or_else(|| Failure::unavailable("no_selection"))?;
    if (tree.marked.is_empty() && entry.path == tree.root)
        || (req.id == "files.rename"
            && !tree.marked.is_empty()
            && (tree.marked.len() != 1 || !tree.marked.contains(&entry.path)))
    {
        return Err(Failure::unavailable("no_selection"));
    }
    Ok(())
}

fn dialog(ws: &Workspace, id: &str, args: &Args) -> ManagerDialog {
    let p = ws.projects.active();
    let tree = p.manager.as_ref().unwrap().tree();
    let directory = if args.root {
        p.root.clone()
    } else {
        tree.directory().to_owned()
    };
    let request = match id {
        "files.create" if args.folder => FileRequest::NewFolder,
        "files.create" => FileRequest::NewFile,
        "files.rename" => {
            let entry = &tree.entries[tree.selected];
            FileRequest::Rename(entry.path.clone(), entry.directory)
        }
        _ => {
            let mut paths = if tree.marked.is_empty() {
                vec![tree.entries[tree.selected].path.clone()]
            } else {
                tree.marked.iter().cloned().collect()
            };
            paths.sort();
            FileRequest::trash(paths)
        }
    };
    ManagerDialog::new(p.plugin_scope, directory, request)
}

fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    args: Args,
) -> Execution {
    if args.name.is_none() && matches!(req.id.as_str(), "files.create" | "files.rename") {
        let (job, completion) = req.pending();
        ws.ask_file_question(completion, None, &args, ui);
        return job;
    }
    if ws.file_picker.is_some() {
        return ws.run_picker_mutation(req, args.name, args.folder, ui);
    }
    let mut dialog = dialog(ws, &req.id, &args);
    let (job, completion) = req.pending();
    if let Some(name) = args.name {
        dialog.value = name;
    }
    ws.run_manager_mutation(dialog, completion, ui.window, ui.cx);
    job
}

#[derive(PartialEq)]
pub(in crate::grid::workspace) struct Stamp {
    pub(in crate::grid::workspace) path: PathBuf,
    identity: Option<FileIdentity>,
    modified: Option<SystemTime>,
    len: u64,
    kind: fs::FileType,
}

impl Stamp {
    pub(super) fn unchanged(&self) -> bool {
        Self::read(&self.path).is_ok_and(|other| *self == other)
    }

    pub(in crate::grid::workspace) fn read(path: &Path) -> CommandResult<Self> {
        let meta = fs::symlink_metadata(path).map_err(|_| Failure::unavailable("stale_path"))?;
        Ok(Self {
            path: path.to_owned(),
            identity: FileIdentity::at(path),
            modified: meta.modified().ok(),
            len: meta.len(),
            kind: meta.file_type(),
        })
    }
}

pub(in crate::grid::workspace) struct Question {
    completion: Completion<Value>,
    approval: Option<Interaction>,
    files: Vec<Stamp>,
    directory: PathBuf,
    parent: Option<FileIdentity>,
    root: bool,
    folder: bool,
    _cancel: Task<()>,
}

impl Question {
    fn valid(&self, directory: &Path, paths: &[PathBuf]) -> bool {
        self.directory == directory
            && FileIdentity::at(directory) == self.parent
            && self.files.iter().map(|s| &s.path).eq(paths)
            && self.files.iter().all(Stamp::unchanged)
    }
}

fn paths(request: &FileRequest) -> &[PathBuf] {
    match request {
        FileRequest::Rename(path, _) => std::slice::from_ref(path),
        FileRequest::Trash(paths) => paths,
        _ => &[],
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn ask_delete(
        &mut self,
        approval: Interaction,
        ui: Ui<'_, '_, Self>,
    ) -> Execution {
        if !matches!(
            approval.review().target.focus,
            Some(FocusTarget::Manager | FocusTarget::FilePicker { .. })
        ) {
            return Execution::failure(Failure::unavailable("inactive_focus"));
        }
        if let Some(menu) = self.vim_menu.take()
            && !menu.manager.as_ref().is_some_and(|m| m.identities_match())
        {
            self.sync(ui.window, ui.cx);
            return Execution::failure(Failure::unavailable("stale_path"));
        }
        let (job, completion) = approval.pending();
        self.ask_file_question(completion, Some(approval), &Args::default(), ui);
        job
    }

    fn ask_file_question(
        &mut self,
        completion: Completion<Value>,
        approval: Option<Interaction>,
        args: &Args,
        ui: Ui<'_, '_, Self>,
    ) {
        let inv = completion.invocation();
        let id = inv.id.clone();
        let (directory, targets, view) =
            if let Some(session) = self.file_picker.as_ref().filter(|s| s.owns(inv)) {
                (
                    session.state.directory().unwrap().to_owned(),
                    session.picker_mutation_paths(&id),
                    None,
                )
            } else {
                let view = dialog(self, &id, args);
                (
                    view.directory.clone(),
                    paths(&view.request).to_vec(),
                    Some(view),
                )
            };
        let files = match targets
            .iter()
            .map(|path| Stamp::read(path))
            .collect::<CommandResult<_>>()
        {
            Ok(files) => files,
            Err(error) => {
                completion.finish(Err(error));
                return;
            }
        };
        let cancellation = inv.call.cancellation().clone();
        let cancel = ui.cx.spawn_in(ui.window, async move |workspace, cx| {
            cancellation.cancelled().await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |ws, cx| {
                    if ws
                        .file_question
                        .as_ref()
                        .is_some_and(|q| q.completion.is_cancelled())
                    {
                        ws.answer_file_question(false, window, cx);
                    }
                })
            });
        });
        self.file_question = Some(Question {
            completion,
            approval,
            files,
            root: args.root,
            folder: args.folder,
            parent: FileIdentity::at(&directory),
            directory,
            _cancel: cancel,
        });
        if let Some(view) = view {
            self.manager_dialog = Some(view);
            self.sync(ui.window, ui.cx);
        } else {
            self.start_picker_question(&id, targets, ui);
        }
    }

    pub(in crate::grid::workspace) fn cancel_manager_question(&mut self) {
        if self.manager_dialog.take().is_some()
            && let Some(q) = self.file_question.take()
        {
            q.completion.finish(Err(Failure::cancelled()));
        }
    }

    pub(in crate::grid::workspace) fn cancel_picker_question(&mut self) {
        if self.file_question.as_ref().is_some_and(|q| {
            matches!(
                q.completion.invocation().target.focus,
                Some(FocusTarget::FilePicker { .. })
            )
        }) && let Some(q) = self.file_question.take()
        {
            q.completion.finish(Err(Failure::cancelled()));
        }
    }

    fn answer_file_question(
        &mut self,
        accept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        let Some(q) = self.file_question.take() else {
            return Execution::failure(Failure::unavailable("inactive_focus"));
        };
        let inv = q.completion.invocation();
        if !accept || q.completion.is_cancelled() {
            if matches!(inv.target.focus, Some(FocusTarget::FilePicker { .. })) {
                if let Some(session) = self.file_picker.as_mut().filter(|s| s.owns(inv)) {
                    session.finish_picker_question();
                }
            } else {
                self.manager_dialog = None;
            }
            q.completion.finish(Err(Failure::cancelled()));
            self.sync(window, cx);
            return Execution::success(Value::Null);
        }
        let args = Args {
            folder: q.folder,
            root: q.root,
            ..Default::default()
        };
        let (name, valid) = if matches!(inv.target.focus, Some(FocusTarget::FilePicker { .. })) {
            if let Some(session) = self.file_picker.as_mut().filter(|s| s.owns(inv)) {
                let name = session.finish_picker_question();
                let valid = session.state.directory().is_some_and(|directory| {
                    q.valid(directory, &session.picker_mutation_paths(&inv.id))
                });
                (
                    name,
                    valid
                        && self.shortcut_context().modal == Some("picker")
                        && self.projects.active_project().map(|p| p.plugin_scope)
                            == inv.target.project,
                )
            } else {
                (None, false)
            }
        } else if let Some(view) = self.manager_dialog.take() {
            let valid = self.projects.active_project().is_some_and(|p| {
                p.plugin_scope == view.scope && p.focus == Focus::Manager && p.manager.is_some()
            }) && available(self, inv, &args).is_ok()
                && {
                    let current = dialog(self, &inv.id, &args);
                    q.valid(&current.directory, paths(&current.request))
                };
            (Some(view.value), valid)
        } else {
            (None, false)
        };
        if !valid || available(self, inv, &args).is_err() {
            q.completion.finish(Err(Failure::unavailable("stale_path")));
            self.sync(window, cx);
            return Execution::failure(Failure::unavailable("stale_path"));
        }
        let registry = self.command_registry.clone();
        let job = if let Some(approval) = q.approval {
            approval.approve(&registry, self, Ui::new(window, cx))
        } else {
            let args = if inv.id == "files.create" {
                json!({"name":name,"root":q.root,"folder":args.folder})
            } else {
                json!({"name":name})
            };
            self.execute_command(&inv.id, args, inv.call.clone(), window, cx)
        };
        let (result, reply) = inv.pending();
        if job.status() == Status::Running {
            cx.spawn(async move |_, _| {
                let outcome = job.wait().await;
                q.completion.finish(outcome.clone());
                reply.finish(outcome);
            })
            .detach();
        } else if let Some(outcome) = job.into_ready() {
            q.completion.finish(outcome.clone());
            reply.finish(outcome);
        }
        self.sync(window, cx);
        result
    }

    pub(in crate::grid::workspace) fn press_file_response(
        &mut self,
        accept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_user_command(
            if accept {
                "files.confirm"
            } else {
                "files.cancel"
            },
            json!({}),
            Call::user(Source::Pointer),
            window,
            cx,
        );
    }
}

impl super::super::keymap::Hints<'_> {
    pub(in crate::grid::workspace) fn file_responses(
        &self,
        destructive: bool,
    ) -> crate::ui::components::grid_confirm::GridConfirm<bool> {
        use crate::grid::windows::file_picker::delete_buttons;
        use crate::ui::components::{grid_confirm::GridConfirm, grid_shortcut::GridShortcut};
        GridConfirm::new(delete_buttons().map(|(yes, label)| {
            let (id, symbol) = if yes {
                ("files.confirm", "✓")
            } else {
                ("files.cancel", "✕")
            };
            let key = self.primary(id);
            let button = if destructive && key.as_ref().is_some_and(|k| label.matches(k)) {
                label
            } else {
                let key = key.map(|k| if k == "Escape" { "Esc".into() } else { k });
                GridShortcut::assigned_button(symbol, key)
            };
            (yes, button)
        }))
    }
}
