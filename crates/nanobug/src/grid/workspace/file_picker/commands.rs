//! Commands address one live picker session. Scans and preview loads answer only after installation.
use super::{Browse, PickerMode, PickerSession, Preview, PromptKind, Workspace};
use crate::grid::windows::file_picker::jump_path;
use crate::grid::{
    render::MessageLevel,
    workspace::{command_bus::HostRegistry, input_fields},
};
use nanobug::{
    commands::{
        Alias, Call, CommandResult, Completion, Definition, Execution, Failure, FocusTarget,
        Invocation, Origin, Parameter, Repeat, Risk, Source, TargetKind, Type, Ui,
    },
    i18n,
    shortcuts::bindings::{Binding, Layer},
};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Args {
    all: bool,
    to: String,
    count: usize,
    path: Option<String>,
    text: Option<String>,
    row: usize,
    parent: bool,
    rows: isize,
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    super::editing::register(registry)?;
    super::preview_commands::register(registry)?;
    registry.register_named::<input_fields::FieldArgs, ()>(
        "picker.text",
        input_fields::definition(
            "picker.text",
            "file_browser.text",
            TargetKind::FileSelection,
        ),
        |ws, req, _| {
            let active = ws.shortcut_modal() == Some("picker")
                && ws.file_picker.as_ref().is_some_and(|session| {
                    session.owns(req)
                        && !session.operation
                        && !session.state.busy
                        && !session.previewing_file()
                        && session.state.prompt.is_some()
                });
            input_fields::permit(ws, req, active)
        },
        |ws, ui, _, args| {
            let state = &mut ws.file_picker.as_mut().unwrap().state;
            let preferred = state.entry().map(|entry| entry.path.clone());
            if state
                .prompt
                .as_mut()
                .unwrap()
                .edit(args.action, args.extend)
            {
                state.update_prompt_matches(preferred.as_deref());
                ws.update_picker(ui.window, ui.cx);
            } else {
                ws.sync(ui.window, ui.cx);
            }
            Execution::success(())
        },
    )?;
    for (id, label) in [
        ("picker.open", "open"),
        ("picker.close", "close"),
        ("picker.parent", "parent"),
        ("picker.enter", "enter"),
        ("picker.accept", "accept"),
        ("picker.select", "select"),
        ("picker.move", "move_row"),
        ("picker.edge", "edge"),
        ("picker.location", "location"),
        ("picker.jump", "jump"),
        ("picker.filter", "filter"),
        ("picker.search", "search"),
        ("picker.repeat_search", "repeat_search"),
        ("picker.mark", "mark"),
        ("picker.clear_marks", "clear_marks"),
        ("picker.scroll", "scroll"),
        ("picker.back", "back"),
        ("picker.external", "external"),
        ("picker.confirm", "confirm"),
        ("picker.cancel", "cancel"),
        ("picker.paste_text", "paste_text"),
    ] {
        let target = if id == "picker.open" {
            TargetKind::Global
        } else {
            TargetKind::FileSelection
        };
        let mut def = Definition::new(format!("file_browser.{label}"), target)
            .permission(id)
            .risk(Risk::Low);
        let variants: &[(&str, &str)] = match id {
            "picker.move" => &[("down", "file_browser.down"), ("up", "file_browser.up")],
            "picker.edge" => &[
                ("first", "file_browser.first"),
                ("last", "file_browser.last"),
            ],
            "picker.location" => &[
                ("home", "file_browser.home"),
                ("downloads", "file_browser.downloads"),
            ],
            "picker.repeat_search" => &[
                ("next", "file_browser.next"),
                ("previous", "file_browser.previous"),
            ],
            "picker.scroll" => &[
                ("preview", "file_browser.scroll_preview"),
                ("list", "file_browser.scroll_list"),
            ],
            _ => &[],
        };
        if let Some((to, _)) = variants.first() {
            def = def.parameter(
                Parameter::new("to", Type::choices(variants.iter().map(|v| v.0)))
                    .default_value(*to),
            );
            for (to, label) in variants {
                let alias = label.trim_start_matches("file_browser.");
                def = def
                    .alias(Alias::new(format!("picker.{alias}"), json!({"to":to})))
                    .preset_name(json!({"to":to}), label);
            }
        }
        def = match id {
            "picker.move" => def
                .parameter(Parameter::new("count", Type::Unsigned).default_value(1))
                .repeat(Repeat::Allowed),
            "picker.repeat_search" => def.repeat(Repeat::Allowed),
            "picker.scroll" => def
                .parameter(Parameter::new("rows", Type::Integer).default_value(5))
                .repeat(Repeat::Allowed)
                .alias(Alias::new("picker.scroll_up", json!({"rows":-5})))
                .preset_name(json!({"rows":-5}), "file_browser.scroll_up"),
            "picker.open" | "picker.jump" => {
                def.parameter(Parameter::new("path", Type::String).optional())
            }
            "picker.filter" | "picker.search" => {
                def.parameter(Parameter::new("text", Type::String).optional())
            }
            "picker.select" => def
                .parameter(Parameter::new("row", Type::Unsigned))
                .parameter(Parameter::new("parent", Type::Bool).default_value(false)),
            "picker.external" => def.risk(Risk::High).confirm_each_time(),
            "picker.close" => def.parameter(Parameter::new("all", Type::Bool).default_value(false)),
            "picker.accept" => def
                .risk(Risk::Medium)
                .permission("file.open")
                .parameter(Parameter::new("path", Type::String).optional()),
            "picker.paste_text" => def.permission("clipboard.read"),
            _ => def,
        };
        registry.register_named::<Args, Value>(id, def, available, execute)?;
    }
    Ok(())
}

pub(in crate::grid::workspace) fn default_bindings(bindings: &mut Vec<Binding>) {
    super::editing::defaults(bindings);
    for mode in ["input", "filename"] {
        bindings.extend(
            input_fields::bindings("picker", "picker.text")
                .into_iter()
                .map(|b| b.mode(mode)),
        );
    }
    for (focus, mode) in [
        ("editor", "normal"),
        ("explorer", "browse"),
        ("terminal", "browse"),
        ("start", "browse"),
    ] {
        bindings.push(
            Binding::new(Layer::Profile, "<Leader> E", "picker.open")
                .unwrap()
                .focus(focus)
                .mode(mode),
        );
    }
    for (keys, id) in [
        ("j", "picker.down"),
        ("k", "picker.up"),
        ("Down", "picker.down"),
        ("Up", "picker.up"),
        ("g g", "picker.first"),
        ("Home", "picker.first"),
        ("End", "picker.last"),
        ("G", "picker.last"),
        ("g h", "picker.home"),
        ("g d", "picker.downloads"),
        ("g Space", "picker.jump"),
        ("h", "picker.parent"),
        ("Left", "picker.parent"),
        ("l", "picker.enter"),
        ("Right", "picker.enter"),
        ("Enter", "picker.accept"),
        ("O", "picker.external"),
        ("J", "picker.scroll_preview"),
        ("K", "picker.scroll_up"),
        ("f", "picker.filter"),
        ("/", "picker.search"),
        ("n", "picker.next"),
        ("N", "picker.previous"),
        ("s", "picker.mark"),
        ("Escape", "picker.close"),
        ("a", "files.create"),
        ("r", "files.rename"),
        ("c", "files.copy"),
        ("y", "files.copy"),
        ("x", "files.cut"),
        ("v", "files.paste"),
        ("p", "files.paste"),
        ("d", "files.trash"),
        ("D", "files.delete"),
    ] {
        let mut binding = Binding::new(Layer::Profile, keys, id)
            .unwrap()
            .modal("picker")
            .mode("browse");
        if keys.contains(' ') {
            binding.timeout = Some(std::time::Duration::from_secs(5));
        }
        bindings.push(binding);
    }
    for (keys, id, mode) in [
        ("Enter", "picker.confirm", "input"),
        ("Escape", "picker.cancel", "input"),
        ("Ctrl+v", "picker.paste_text", "input"),
        ("Ctrl+v", "picker.paste_text", "command"),
        ("Ctrl+v", "picker.paste_text", "search"),
        ("O", "picker.external", "preview"),
        ("J", "picker.scroll_preview", "confirm"),
        ("K", "picker.scroll_up", "confirm"),
        ("Enter", "files.confirm", "confirm"),
        ("Escape", "files.cancel", "confirm"),
        ("y", "files.confirm", "confirm"),
        ("n", "files.cancel", "confirm"),
        ("Enter", "files.confirm", "filename"),
        ("Escape", "files.cancel", "filename"),
        ("Ctrl+v", "picker.paste_text", "filename"),
    ] {
        let mut b = Binding::new(Layer::Profile, keys, id)
            .unwrap()
            .modal("picker")
            .mode(mode);
        if matches!(mode, "input" | "command" | "search" | "filename") {
            b.text = Some(true);
        }
        bindings.push(b);
    }
    for mode in ["normal", "plain", "preview"] {
        bindings.push(
            Binding::new(Layer::Profile, "Escape", "picker.back")
                .unwrap()
                .focus("picker")
                .modal("picker")
                .mode(mode)
                .when("host.picker_can_leave")
                .unwrap(),
        );
    }
}

fn available(ws: &Workspace, req: &Invocation, args: &Args) -> CommandResult<()> {
    let inactive = || Failure::unavailable("inactive_focus");
    if req.id == "picker.open" {
        return if ws.modal_open() || ws.file_picker.is_some() || ws.plugins.owns_input() {
            Err(inactive())
        } else {
            Ok(())
        };
    }
    let Some(session) = ws.file_picker.as_ref().filter(|s| s.owns(req)) else {
        return Err(inactive());
    };
    let state = &session.state;
    let id = req.id.as_str();
    if session.operation || state.busy && id != "picker.close" {
        return Err(inactive());
    }
    if id == "picker.close" && args.all && ws.file_question.is_none() && state.delete.is_none() {
        return Ok(());
    }
    if id == "picker.accept"
        && let Some(path) = &args.path
    {
        return (session.focused_editor().is_some() && !path.trim().is_empty())
            .then_some(())
            .ok_or_else(inactive);
    }
    if matches!(id, "picker.confirm" | "picker.cancel" | "picker.paste_text") {
        if !matches!(
            req.call.origin(),
            Origin::User(Source::Keyboard | Source::Pointer | Source::Menu)
        ) || req.call.chain().count() != 1
        {
            return Err(Failure::denied("user_response_required"));
        }
        return if (id == "picker.paste_text" && ws.accepts_native_text()
            || (state.prompt.is_some() && ws.file_question.is_none()))
            && state.composition.is_empty()
        {
            Ok(())
        } else {
            Err(inactive())
        };
    }
    if state.prompt.is_some()
        || state.delete.is_some() && !(id == "picker.scroll" && args.to == "preview")
    {
        return Err(inactive());
    }
    if session.previewing_file() {
        return if (id == "picker.back" && session.can_leave_preview())
            || (id == "picker.external" && session.unavailable_preview_path().is_some())
        {
            Ok(())
        } else {
            Err(inactive())
        };
    }
    if id == "picker.back"
        || id == "picker.move" && !(1..=9999).contains(&args.count)
        || args.rows.unsigned_abs() > 100000
    {
        return Err(Failure::failed("invalid_parameter"));
    }
    let valid = match id {
        "picker.enter" => state.entry().is_some(),
        "picker.mark" => state.entry().is_some() && state.directory().is_some(),
        "picker.parent" => state.directory().is_some(),
        "picker.accept" => {
            state.entry().is_some()
                || matches!(session.mode, PickerMode::ChooseDirectory { .. })
                    && state.directory().is_some()
        }
        "picker.external" => {
            state.entry().is_some_and(|entry| !entry.directory)
                && matches!(state.preview, Preview::Unavailable)
        }
        "picker.select" if args.parent => state
            .listing
            .as_ref()
            .and_then(|l| l.parent.get(args.row))
            .is_some_and(|entry| entry.directory),
        "picker.select" => state.entry_at(args.row).is_some(),
        _ => true,
    };
    if valid {
        Ok(())
    } else {
        Err(Failure::unavailable("no_selection"))
    }
}

impl PickerSession {
    pub(in crate::grid::workspace) fn owns(&self, req: &Invocation) -> bool {
        req.target.focus
            == Some(FocusTarget::FilePicker {
                session: self.panel.entity_id().as_u64(),
            })
    }
    pub(in crate::grid::workspace) fn input_mode(&self) -> Option<&'static str> {
        if self.state.delete.is_some() {
            Some("confirm")
        } else if self
            .state
            .prompt
            .as_ref()
            .is_some_and(|p| matches!(p.kind, PromptKind::Create | PromptKind::Rename(_)))
        {
            Some("filename")
        } else if self.previewing_file() && self.focused_editor().is_none() {
            Some("preview")
        } else {
            None
        }
    }
    pub(in crate::grid::workspace) fn can_leave_preview(&self) -> bool {
        self.previewing_file()
            && self.focused_editor().is_none_or(|e| {
                matches!(
                    e.vim().mode,
                    nanobug::vim::Mode::Normal | nanobug::vim::Mode::Plain
                ) && !e.vim().awaiting_key()
            })
    }

    pub(super) fn end_request(&mut self, result: CommandResult<Value>) {
        self.cancel_prompt = None;
        if let Some(completion) = self.pending.take() {
            completion.finish(result);
        }
    }
}

fn wait_for_picker(ws: &mut Workspace, req: &Invocation) -> Execution {
    let session = ws.file_picker.as_mut().unwrap();
    let (job, reply) = req.pending();
    session.end_request(Err(Failure::cancelled()));
    session.pending = Some(reply);
    job
}

fn execute(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    args: Args,
) -> Execution {
    let (window, cx) = (ui.window, ui.cx);
    let id = req.id.as_str();
    if id == "picker.open" {
        let initial = if let Some(path) = args.path {
            if path.trim().is_empty() {
                return Execution::failure(Failure::failed("invalid_path"));
            }
            Some(Browse::Path(PathBuf::from(path), None))
        } else {
            ws.initial_picker_location()
        };
        if !ws.start_file_picker(PickerMode::Open, initial, None, window, cx)
            || !ws.file_picker.as_ref().is_some_and(|s| s.state.busy)
        {
            return Execution::failure(Failure::unavailable("no_directory"));
        }
        return wait_for_picker(ws, req);
    }
    let height = ws.file_picker_layout().preview.h;
    let session = ws.file_picker.as_mut().unwrap();
    let state = &mut session.state;
    let mut browse = None;
    let mut prompt = None;
    let mut check = false;
    let mut result = Ok(Value::Null);
    match id {
        "picker.close" => {
            if args.all || !state.clear_search() && !state.clear_filter() {
                session.end_request(Err(Failure::cancelled()));
                ws.dismiss_file_picker("escape", window, cx);
                return Execution::success(Value::Null);
            }
        }
        "picker.back" => {
            session.end_request(Err(Failure::cancelled()));
            ws.leave_file_preview("escape", window, cx);
            return Execution::success(Value::Null);
        }
        "picker.paste_text" => {
            let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
                return Execution::failure(Failure::unavailable("empty_clipboard"));
            };
            ws.file_picker_commit(&text, false, window, cx);
            return Execution::success(Value::Null);
        }
        "picker.confirm" | "picker.cancel" => {
            let accept = id == "picker.confirm";
            let preferred = state.entry().map(|entry| entry.path.clone());
            let query = state.prompt.take().unwrap();
            state.composition.clear();
            if !accept
                || session
                    .pending
                    .as_ref()
                    .is_some_and(Completion::is_cancelled)
            {
                if matches!(query.kind, PromptKind::Filter) {
                    state.filter.clear();
                }
                state.refilter(preferred.as_deref());
                session.end_request(Err(Failure::cancelled()));
                ws.update_picker(window, cx);
                return Execution::success(Value::Null);
            }
            check = true;
            prompt = Some((query.kind, Some(query.value)));
        }
        "picker.select" if args.parent => {
            let entry = &state.listing.as_ref().unwrap().parent[args.row];
            browse = Some(Browse::Path(entry.path.clone(), None));
        }
        "picker.select" => state.select_row(args.row),
        "picker.move" => {
            let count = args.count as isize;
            state.move_selection(if args.to == "up" { -count } else { count });
        }
        "picker.scroll" if args.to == "list" => {
            let before = state.selected_row();
            state.move_selection(args.rows);
            if before != state.selected_row() && ws.keymap.resolver.prefix().is_some() {
                ws.cancel_registered_prefix(cx);
            }
        }
        "picker.scroll" => state.scroll_preview(args.rows, height),
        "picker.edge" => state.move_edge(args.to == "last"),
        "picker.parent" => {
            let directory = state.directory().unwrap().to_owned();
            if let Some(parent) = directory.parent() {
                browse = Some(Browse::Path(parent.to_owned(), Some(directory)));
            } else {
                #[cfg(windows)]
                {
                    browse = Some(Browse::Drives(Some(directory)));
                }
                #[cfg(not(windows))]
                return Execution::failure(Failure::unavailable("no_directory"));
            }
        }
        "picker.enter" => {
            let entry = state.entry().unwrap();
            let path = entry.path.clone();
            if entry.directory {
                browse = Some(Browse::Path(path, None));
            } else {
                if !path.is_file() {
                    return Execution::failure(Failure::unavailable("stale_path"));
                }
                ws.enter_file_preview(path, window, cx);
                if !ws
                    .file_picker
                    .as_ref()
                    .is_some_and(PickerSession::previewing_file)
                {
                    return Execution::failure(Failure::failed("preview_failed"));
                }
                return wait_for_picker(ws, req);
            }
        }
        "picker.accept" => {
            if let Some(name) = args.path {
                let file = &session.focused.as_ref().expect("active preview").path;
                let path = file
                    .parent()
                    .unwrap_or_else(|| std::path::Path::new("."))
                    .join(name);
                ws.open_picker_path(&path, window, cx);
            } else if state
                .entry()
                .is_some_and(|e| !e.path.exists() || e.path.is_dir() != e.directory)
            {
                return Execution::failure(Failure::unavailable("stale_path"));
            } else {
                ws.activate_picker_selection(window, cx);
            }
            return match ws.file_picker.as_ref() {
                None => Execution::success(Value::Null),
                Some(s) if s.state.busy => wait_for_picker(ws, req),
                _ => Execution::failure(Failure::failed("open_failed")),
            };
        }
        "picker.location" => {
            let path = if args.to == "home" {
                dirs::home_dir()
            } else {
                dirs::download_dir()
            };
            let Some(path) = path else {
                return Execution::failure(Failure::unavailable("no_directory"));
            };
            browse = Some(Browse::Path(path, None));
        }
        "picker.jump" => prompt = Some((PromptKind::Jump, args.path)),
        "picker.filter" => prompt = Some((PromptKind::Filter, args.text)),
        "picker.search" => prompt = Some((PromptKind::Search, args.text)),
        "picker.repeat_search" => state.repeat_search(args.to == "previous"),
        "picker.mark" => {
            let path = state.entry().unwrap().path.clone();
            if !state.marked.remove(&path) {
                state.marked.insert(path);
            }
            let message = i18n::format("manager.marked", &[("count", &state.marked.len())]);
            ws.show_picker_message(MessageLevel::Info, message, window, cx);
        }
        "picker.clear_marks" => state.marked.clear(),
        "picker.external" => {
            let path = if let Some(path) = session.unavailable_preview_path() {
                path
            } else {
                session.state.entry().unwrap().path.clone()
            };
            if !path.is_file() {
                return Execution::failure(Failure::unavailable("stale_path"));
            }
            return ws.run_picker_operation(super::Operation::External(path), req, window, cx);
        }
        _ => unreachable!(),
    }
    if let Some((kind, value)) = prompt {
        let state = &mut ws.file_picker.as_mut().unwrap().state;
        if let Some(value) = value {
            match kind {
                PromptKind::Filter => {
                    let preferred = state.entry().map(|entry| entry.path.clone());
                    state.filter = value;
                    state.refilter(preferred.as_deref());
                }
                PromptKind::Search => {
                    if !state.apply_search(value) && !state.search.is_empty() {
                        let message =
                            i18n::format("editor.search_not_found", &[("query", &state.search)]);
                        ws.show_picker_message(MessageLevel::Warning, message, window, cx);
                        result = Err(Failure::unavailable("not_found"));
                    }
                }
                PromptKind::Jump => match jump_path(&value, state.directory()) {
                    Ok(path) => browse = Some(Browse::Path(path, None)),
                    Err(error) => {
                        ws.show_picker_message(
                            MessageLevel::Warning,
                            error.to_string(),
                            window,
                            cx,
                        );
                        result = Err(Failure::failed("invalid_path"));
                    }
                },
                _ => unreachable!(),
            }
        } else {
            if !req.call.interactive() {
                return Execution::failure(Failure::failed("missing_parameter"));
            }
            let initial = match kind {
                PromptKind::Filter => state.filter.clone(),
                PromptKind::Search => state.search.clone(),
                _ => String::new(),
            };
            let end = initial.len();
            ws.start_picker_prompt(kind, initial, end);
            ws.update_picker(window, cx);
            let pending = wait_for_picker(ws, req);
            let token = req.call.cancellation().clone();
            let task = cx.spawn_in(window, async move |workspace, cx| {
                token.cancelled().await;
                let _ = cx.update(|window, cx| {
                    workspace.update(cx, |ws, cx| {
                        let Some(session) = ws.file_picker.as_mut().filter(|s| {
                            s.pending.as_ref().is_some_and(|completion| {
                                completion
                                    .invocation()
                                    .call
                                    .cancellation()
                                    .same_request(&token)
                            })
                        }) else {
                            return;
                        };
                        let Some(prompt) = session.state.prompt.take() else {
                            return;
                        };
                        let preferred = session.state.entry().map(|entry| entry.path.clone());
                        if matches!(prompt.kind, PromptKind::Filter) {
                            session.state.filter.clear();
                        }
                        session.state.composition.clear();
                        session.state.refilter(preferred.as_deref());
                        session.end_request(Err(Failure::cancelled()));
                        ws.update_picker(window, cx);
                    })
                });
            });
            ws.file_picker.as_mut().unwrap().cancel_prompt = Some(task);
            return pending;
        }
    }
    if let Some(request) = browse {
        ws.browse_picker(request, window, cx);
        if !check {
            return wait_for_picker(ws, req);
        }
    } else {
        ws.update_picker(window, cx);
        if check {
            ws.file_picker.as_mut().unwrap().end_request(result.clone());
        }
    }
    Execution::ready(result)
}

impl Workspace {
    #[cfg(all(test, windows))]
    pub(in crate::grid::workspace) fn open_file_picker(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.run_user_command(
            "picker.open",
            json!({}),
            Call::user(Source::Menu),
            window,
            cx,
        );
    }

    pub(in crate::grid::workspace) fn picker_response(
        &mut self,
        accept: bool,
        source: Source,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let id = match (self.file_question.is_some(), accept) {
            (true, true) => "files.confirm",
            (true, false) => "files.cancel",
            (false, true) => "picker.confirm",
            (false, false) => "picker.cancel",
        };
        self.run_user_command(id, json!({}), Call::user(source), window, cx);
    }
}

impl Workspace {
    /// External launch is confirmed over this picker. Re-read the same file before approving.
    pub(in crate::grid::workspace) fn picker_external_target(
        &self,
    ) -> CommandResult<super::super::file_operations::Stamp> {
        let Some(session) = self.file_picker.as_ref() else {
            return Err(Failure::unavailable("inactive_focus"));
        };
        let path = session
            .unavailable_preview_path()
            .or_else(|| {
                session
                    .state
                    .entry()
                    .filter(|entry| {
                        !entry.directory && matches!(session.state.preview, Preview::Unavailable)
                    })
                    .map(|entry| entry.path.clone())
            })
            .ok_or_else(|| Failure::unavailable("stale_path"))?;
        super::super::file_operations::Stamp::read(&path)
    }
}
