//! The plugin browser translates a visible row or button to one host command.
//! Resolution reads the same package and review that supplied the current frame.
mod bindings;
mod credentials;
mod drafts;
mod legends;
mod packages;
mod runtime;
mod settings;
pub(in crate::grid::workspace) use bindings::default_bindings;
pub(in crate::grid::workspace) use credentials::credential_controls;
pub(super) use packages::{PendingPackage, Removal};

use super::{Detail, Input, Page, Prompt, Workspace};
use crate::grid::{
    windows::plugin_manager::BrowserAction,
    workspace::{command_bus::HostRegistry, input_fields},
};
use gpui::{Context, Window};
use nanobug::commands::{
    Call, Command, CommandResult, Definition, Execution, Failure, History, Invocation, NoArgs,
    Origin, OriginKind, Parameter, Repeat, Risk, Source, TargetKind, Type, Ui,
};
use nanobug::plugins::session::PackageOperation;
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) const APPLY_FILES: Command<NoArgs, ()> = Command::new("plugins.apply_files");
pub(super) const APPLY_EDITS: Command<NoArgs, ()> = Command::new("plugins.apply_edits");

fn definition(id: &'static str, title: impl Into<String>) -> Definition {
    Definition::new(title, TargetKind::Global)
        .permission(id)
        .risk(Risk::Low)
}

const CONTROLS: &[(&str, &str)] = &[
    ("plugins.back", "back"),
    ("plugins.escape", "escape"),
    ("plugins.help", "help"),
    ("plugins.activate", "activate"),
    ("plugins.toggle_pane", "toggle_pane"),
    ("plugins.filter", "filter"),
    ("plugins.development", "development"),
    ("plugins.finish_input", "finish_input"),
    ("plugins.cancel_input", "cancel_input"),
    ("plugins.paste", "paste"),
    ("plugins.accept_review", "accept_review"),
    ("plugins.cancel_review", "cancel_review"),
    ("plugins.review_previous", "review_previous"),
    ("plugins.review_next", "review_next"),
    ("plugins.review_document", "review_document"),
    ("plugins.close_document", "close_document"),
];

#[derive(Deserialize)]
struct Index {
    index: usize,
}
#[derive(Deserialize)]
struct Selection {
    pane: Pane,
    index: usize,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Pane {
    Source,
    Detail,
    List,
}
#[derive(Deserialize)]
struct Move {
    to: Direction,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Direction {
    Next,
    Previous,
    First,
    Last,
    PageUp,
    PageDown,
}

impl Direction {
    fn delta(self, height: isize) -> isize {
        match self {
            Self::Next => 1,
            Self::Previous => -1,
            Self::First => isize::MIN,
            Self::Last => isize::MAX,
            Self::PageUp => -height,
            Self::PageDown => height,
        }
    }
}

#[derive(Deserialize, serde::Serialize)]
struct Package {
    namespace: Option<String>,
}
#[derive(Deserialize)]
struct Place {
    byte: usize,
    extend: bool,
}

fn check(available: bool) -> CommandResult<()> {
    available
        .then_some(())
        .ok_or_else(|| Failure::unavailable("plugin_manager_unavailable"))
}
fn genuine(req: &Invocation) -> bool {
    matches!(
        req.call.origin(),
        Origin::User(Source::Keyboard | Source::Menu | Source::Pointer)
    ) && req.call.chain().count() == 1
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    settings::register(registry)?;
    runtime::register(registry)?;
    drafts::register(registry)?;
    credentials::register(registry)?;
    registry.register(
        APPLY_EDITS,
        definition(APPLY_EDITS.id, "plugin_feedback.apply_edits")
            .sources([OriginKind::User])
            .risk(Risk::Medium)
            .history(History::Undoable("document".into())),
        |ws, req, _| {
            if !genuine(req) {
                return Err(Failure::denied("user_confirmation_required"));
            }
            check(
                ws.manager_ready()
                    && ws.plugin_manager_mode() == "browse"
                    && ws.plugins.edit_plan.is_some()
                    && matches!(
                        ws.selected_manager_action(),
                        Some(super::rows::Target::ApplyEdits)
                    ),
            )
        },
        |ws, ui, req, _| {
            let task = ws.apply_plugin_edits(req, ui.window, ui.cx);
            ws.plugin_refresh(ui.window, ui.cx);
            task
        },
    )?;
    registry.register(
        APPLY_FILES,
        definition(APPLY_FILES.id, "plugin_feedback.files_confirm")
            .sources([OriginKind::User])
            .risk(Risk::High)
            .confirm_each_time()
            .history(History::Irreversible),
        |ws, req, _| {
            if !genuine(req) {
                return Err(Failure::denied("user_confirmation_required"));
            }
            check(
                ws.manager_ready()
                    && ws.plugin_manager_mode() == "browse"
                    && ws.plugins.file_plan.is_some()
                    && matches!(
                        ws.selected_manager_action(),
                        Some(super::rows::Target::ApplyFiles)
                    ),
            )
        },
        |ws, ui, req, _| {
            let task = ws.apply_plugin_files(req, ui.window, ui.cx);
            ws.plugin_refresh(ui.window, ui.cx);
            task
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        "plugins.open_manager",
        definition("plugins.open_manager", "leader.open_plugins").navigates(),
        |ws, _, _| {
            check(
                ws.plugins.session.is_some()
                    && (ws.shortcut_modal().is_none() || ws.idle_picker_browsing())
                    && !ws.picker_operation_pending()
                    && !ws.plugins.protects_input(),
            )
        },
        |ws, ui, _, _| {
            ws.open_plugin_manager(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    for action in BrowserAction::ALL {
        let mut def = match action {
            BrowserAction::Settings | BrowserAction::Commands => {
                definition(action.id(), action.title())
            }
            _ => nanobug::plugins::session::package_command(action.id(), action.title()),
        }
        .parameter(Parameter::new("namespace", Type::String).optional());
        if action == BrowserAction::Uninstall {
            def = def.risk(Risk::High).confirm_each_time();
        }
        registry.register_named::<Package, ()>(
            action.id(),
            def,
            move |ws, _, args| {
                let view = ws.plugin_manager_view();
                check(
                    ws.manager_ready()
                        && matches!(ws.plugin_manager_mode(), "list" | "detail")
                        && (view.allows_browser_action(action)
                            || action == BrowserAction::Update
                                && ws.selected_catalog_update().is_some())
                        && args
                            .namespace
                            .as_ref()
                            .is_none_or(|ns| view.browser_namespace().as_ref() == Some(ns))
                        && (!ws.plugins.view.installing
                            || matches!(action, BrowserAction::Commands | BrowserAction::Settings)),
                )
            },
            move |ws, ui, req, _| ws.manager_package_action(action, req, ui),
        )?;
    }
    for &(id, title) in CONTROLS {
        let mut def = definition(id, format!("plugin_controls.{title}"));
        if matches!(
            id,
            "plugins.accept_review"
                | "plugins.cancel_review"
                | "plugins.finish_input"
                | "plugins.paste"
                | "plugins.activate"
        ) {
            def = def.sources([OriginKind::User]).risk(Risk::Medium);
        }
        if id == "plugins.paste" {
            def = def.permission("clipboard.read");
        }
        registry.register_named::<NoArgs, ()>(
            id,
            def,
            move |ws, req, _| check(ws.can_manage(id, req)),
            move |ws, ui, req, _| ws.manage_plugins(id, req, ui),
        )?;
    }
    registry.register_named::<Selection, ()>(
        "plugins.select",
        definition("plugins.select", "plugin_controls.select")
            .parameter(Parameter::new(
                "pane",
                Type::choices(["source", "detail", "list"]),
            ))
            .parameter(Parameter::new("index", Type::Unsigned)),
        |ws, _, args| {
            if !ws.manager_ready() {
                return check(false);
            }
            let view = ws.plugin_manager_view();
            let mode = ws.plugin_manager_mode();
            let browser = matches!(mode, "list" | "detail");
            check(match args.pane {
                Pane::Source => browser && args.index < view.source_rows().len(),
                Pane::Detail => {
                    browser && view.browser_namespace().is_some() && {
                        let state = view.browser_state(ws.plugin_manager_area());
                        !state.document && args.index < state.count
                    }
                }
                Pane::List => {
                    matches!(mode, "browse" | "results" | "completion")
                        && args.index < view.plugin_row_count(ws.plugin_manager_area())
                }
            })
        },
        |ws, ui, _, args| {
            match args.pane {
                Pane::Source => ws.plugins.manager.focus_source(),
                Pane::Detail => {
                    ws.focus_inspector(ws.plugins.manager.detail_page);
                }
                Pane::List => {}
            }
            if ws.plugins.manager.select_row(args.index) && ws.keymap.resolver.prefix().is_some() {
                ws.cancel_registered_prefix(ui.cx);
            }
            ws.plugin_refresh(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<Move, ()>(
        "plugins.move",
        definition("plugins.move", "plugin_controls.move")
            .parameter(
                Parameter::new(
                    "to",
                    Type::choices(["next", "previous", "first", "last", "page_up", "page_down"]),
                )
                .default_value("next"),
            )
            .repeat(Repeat::Allowed),
        |ws, _, _| {
            check(
                ws.manager_ready()
                    && matches!(
                        ws.plugin_manager_mode(),
                        "list" | "detail" | "browse" | "document" | "results" | "completion"
                    ),
            )
        },
        |ws, ui, _, args| {
            let view = ws.plugin_manager_view();
            let area = ws.plugin_manager_area();
            let inspector = view.uses_plugin_list_layout()
                && (view.reading_review() || ws.plugins.manager.detail.is_some());
            let height = if inspector {
                view.browser_state(area).height
            } else {
                view.entries_area(area).h
            }
            .max(1) as isize;
            let delta = args.to.delta(height);
            if inspector {
                ws.move_inspector(delta);
            } else {
                let count = view.plugin_row_count(area);
                ws.plugins.manager.reconcile_result_selection();
                ws.plugins.manager.move_list_selection(delta, count);
            }
            ws.plugin_refresh(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    for (id, title) in [
        ("plugins.source", "plugin_controls.source"),
        ("plugins.detail", "plugin_controls.detail"),
        ("plugins.close_tab", "plugin_controls.close_tab"),
    ] {
        registry.register_named::<Index, ()>(
            id,
            definition(id, title).parameter(Parameter::new("index", Type::Unsigned)),
            move |ws, _, args| {
                check(
                    ws.manager_ready()
                        && match ws.plugin_manager_mode() {
                            "list" | "detail" if id == "plugins.detail" => {
                                ws.plugin_manager_view().allows_detail(args.index)
                            }
                            "list" | "detail" => Page::ALL
                                .get(args.index)
                                .is_some_and(|page| ws.plugins.manager.list_tab_open(*page)),
                            "browse" if id == "plugins.detail" => {
                                args.index < Detail::BROWSER.len()
                                    && ws.plugins.manager.detail.is_some()
                                    && !ws.plugins.manager.showing_commands()
                                    && !ws.plugins.has_operation_rows()
                            }
                            _ => false,
                        },
                )
            },
            move |ws, ui, req, args| {
                if id == "plugins.close_tab" {
                    if ws.pending_install_visible() {
                        return ws.invoke_command(
                            runtime::CANCEL_INSTALL,
                            NoArgs {},
                            req.call.clone(),
                            ui.window,
                            ui.cx,
                        );
                    }
                    ws.close_manager_title(Page::ALL[args.index], ui.window, ui.cx);
                } else if ws.plugin_manager_mode() == "browse" {
                    ws.plugin_tab(args.index as u8);
                    ws.plugin_refresh(ui.window, ui.cx);
                } else {
                    if id == "plugins.detail" {
                        ws.focus_inspector(Detail::BROWSER[args.index]);
                    } else {
                        ws.plugins.manager.focus_source_overview();
                        ws.plugin_tab(args.index as u8);
                    }
                    ws.plugin_refresh(ui.window, ui.cx);
                }
                Execution::success(())
            },
        )?;
    }
    registry.register_named::<input_fields::FieldArgs, ()>(
        "plugins.text",
        input_fields::schema(definition("plugins.text", "plugin_controls.text")),
        |ws, _, args| {
            check(
                ws.manager_ready()
                    && ws.plugins.composition.is_empty()
                    && ws.plugins.manager.prompt.as_ref().is_some_and(|input| {
                        matches!(input.kind, Prompt::Search | Prompt::Development)
                            || args.action
                                == crate::ui::components::grid_text_field::FieldEdit::Backspace
                    }),
            )
        },
        |ws, ui, _, args| {
            let input = ws.plugins.manager.prompt.as_mut().unwrap();
            if matches!(input.kind, Prompt::Search | Prompt::Development) {
                input
                    .field
                    .apply(&mut input.value, args.action, args.extend);
            } else {
                super::pop_grapheme(&mut input.value);
            }
            ws.plugin_refresh(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<Place, ()>(
        "plugins.place_caret",
        definition("plugins.place_caret", "plugin_controls.place_caret")
            .parameter(Parameter::new("byte", Type::Unsigned))
            .parameter(Parameter::new("extend", Type::Bool).default_value(false)),
        |ws, _, args| {
            check(
                ws.manager_ready()
                    && ws.plugins.composition.is_empty()
                    && ws.plugins.manager.prompt.as_ref().is_some_and(|input| {
                        matches!(input.kind, Prompt::Search | Prompt::Development)
                            && input.value.is_char_boundary(args.byte)
                    }),
            )
        },
        |ws, ui, _, args| {
            let input = ws.plugins.manager.prompt.as_mut().unwrap();
            input.field.place(&input.value, args.byte, args.extend);
            ws.plugin_refresh(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    Ok(())
}

impl Workspace {
    fn invalid_manager_input(
        &mut self,
        req: &Invocation,
        message: &'static str,
        ui: Ui<'_, '_, Self>,
    ) -> Execution<()> {
        Execution::failure(self.plugin_manager_failure(
            req,
            Failure::failed("plugin_input_invalid"),
            nanobug::i18n::text(message).into(),
            ui.window,
            ui.cx,
        ))
    }

    pub(in crate::grid::workspace) fn plugin_manager_mode(&self) -> &'static str {
        let plugin = &self.plugins;
        if plugin.protects_input() {
            "credential"
        } else if plugin.file_busy
            || plugin
                .management
                .iter()
                .any(|pending| pending.prompt.is_some() || pending.comparison.is_some())
            || plugin.close_draft.as_ref().is_some_and(|p| p.waiting)
        {
            "waiting"
        } else if plugin.manager.help {
            "help"
        } else if plugin.manager.prompt.is_some() {
            "input"
        } else if plugin.manager.confirm_remove.is_some() {
            "remove"
        } else if let Some(review) = &plugin.view.review {
            if plugin.manager.inspector.review == Some(review.token) {
                "document"
            } else {
                "review"
            }
        } else if plugin
            .language
            .as_ref()
            .is_some_and(|results| results.is_completion())
        {
            "completion"
        } else if plugin.language.is_some()
            || plugin.outline.is_some()
            || plugin.formatting.choices.is_some()
        {
            "results"
        } else if !plugin
            .manager
            .split_browser(&plugin.view, plugin.has_operation_rows())
        {
            "browse"
        } else if plugin.manager.detail.is_some() {
            "detail"
        } else {
            "list"
        }
    }

    fn manager_ready(&self) -> bool {
        self.shortcut_modal() == Some("plugins")
            && !matches!(self.plugin_manager_mode(), "credential" | "waiting")
    }

    fn can_manage(&self, id: &str, req: &Invocation) -> bool {
        let mode = self.plugin_manager_mode();
        if self.shortcut_modal() != Some("plugins") {
            return false;
        }
        if mode == "waiting" {
            return id == "plugins.escape" && self.plugins.close_draft.is_some();
        }
        if !self.manager_ready() {
            return false;
        }
        let browser = matches!(mode, "list" | "detail");
        let browse = browser || matches!(mode, "browse" | "results" | "completion");
        match id {
            "plugins.back" | "plugins.escape" | "plugins.help" => browse || mode == "help",
            "plugins.activate" => browse && self.manager_can_activate(),
            "plugins.toggle_pane" => {
                browser && self.plugin_manager_view().browser_namespace().is_some()
            }
            "plugins.filter" => browser,
            "plugins.development" => browser && self.plugins.view.development,
            "plugins.cancel_input" => mode == "input",
            "plugins.finish_input" | "plugins.paste" => {
                mode == "input" && self.plugins.composition.is_empty() && genuine(req)
            }
            "plugins.accept_review" | "plugins.cancel_review" => {
                matches!(mode, "review" | "remove") && genuine(req)
            }
            "plugins.review_previous" | "plugins.review_next" => mode == "review",
            "plugins.review_document" => {
                mode == "review"
                    && self
                        .plugins
                        .view
                        .review
                        .as_ref()
                        .is_some_and(|r| !r.readmes.documents().is_empty())
            }
            "plugins.close_document" => mode == "document",
            _ => false,
        }
    }

    fn manager_package_action(
        &mut self,
        action: BrowserAction,
        req: &Invocation,
        ui: Ui<'_, '_, Self>,
    ) -> Execution<()> {
        if matches!(
            action,
            BrowserAction::Enable
                | BrowserAction::Disable
                | BrowserAction::Retry
                | BrowserAction::Uninstall
        ) {
            return self.change_package(action, req);
        }
        if action == BrowserAction::Zip {
            return self.choose_plugin_zip(req, ui.window, ui.cx);
        }
        if matches!(action, BrowserAction::Install | BrowserAction::Update) {
            let Some(index) = self
                .plugin_manager_view()
                .market_index()
                .or_else(|| self.selected_catalog_update())
            else {
                return Execution::failure(Failure::unavailable("package_changed"));
            };
            return self.request_package(
                PackageOperation::InspectCatalog(self.plugins.view.catalog[index].clone()),
                req,
            );
        }
        if action == BrowserAction::Commands {
            let context = self.plugin_command_context();
            let ui = &mut self.plugins;
            ui.manager.open_commands(&ui.view, ui.active, context);
        } else if let Some(namespace) = self.plugin_manager_view().browser_namespace() {
            self.plugins.manager.open_settings(namespace);
        }
        self.plugin_refresh(ui.window, ui.cx);
        Execution::success(())
    }

    fn manage_plugins(
        &mut self,
        id: &str,
        req: &Invocation,
        ui: Ui<'_, '_, Self>,
    ) -> Execution<()> {
        let (window, cx) = (ui.window, ui.cx);
        match id {
            "plugins.escape"
                if matches!(self.plugin_manager_mode(), "list" | "detail")
                    && !self.plugins.manager.search.is_empty() =>
            {
                self.plugins.manager.focus_source();
                self.plugins.manager.apply_search(String::new());
            }
            "plugins.back" | "plugins.escape" if self.plugins.manager.help => {
                self.plugins.manager.help = false
            }
            "plugins.back" | "plugins.escape" if self.pending_install_visible() => {
                return self.invoke_command(
                    runtime::CANCEL_INSTALL,
                    NoArgs {},
                    req.call.clone(),
                    window,
                    cx,
                );
            }
            "plugins.back" | "plugins.escape" => self.plugin_back(),
            "plugins.help" => self.plugins.manager.help = !self.plugins.manager.help,
            "plugins.toggle_pane" if self.plugins.manager.detail.is_some() => {
                self.plugins.manager.focus_source()
            }
            "plugins.toggle_pane" => {
                self.focus_inspector(self.plugins.manager.detail_page);
            }
            "plugins.activate"
                if self.plugins.manager.showing_commands()
                    && !self.plugins.has_operation_rows() =>
            {
                let Some((key, id)) = self
                    .plugins
                    .manager
                    .selected_command(&self.plugins.view, self.plugins.active)
                else {
                    return Execution::failure(Failure::unavailable("stale_plugin_command"));
                };
                self.plugins.manager.close_commands();
                self.plugins.open = false;
                self.plugin_refresh(window, cx);
                let child = self.execute_plugin_action(key, id, req.call.clone(), window, cx);
                return Self::control_result(child, req, cx);
            }
            "plugins.activate"
                if self.pending_install_visible() && self.plugins.view.waiting_for_operations =>
            {
                return self.invoke_command(
                    runtime::CANCEL_INSTALL,
                    NoArgs {},
                    req.call.clone(),
                    window,
                    cx,
                );
            }
            "plugins.activate" if self.plugins.file_plan.is_some() => {
                return self.invoke_command(APPLY_FILES, NoArgs {}, req.call.clone(), window, cx);
            }
            "plugins.activate" if self.plugins.edit_plan.is_some() => {
                return self.invoke_command(APPLY_EDITS, NoArgs {}, req.call.clone(), window, cx);
            }
            "plugins.activate" => {
                if let Some(command) = self
                    .draft_command()
                    .or_else(|| self.setting_row_command())
                    .or_else(|| self.runtime_operation().map(|(command, _)| command))
                {
                    return self.invoke_command(command, NoArgs {}, req.call.clone(), window, cx);
                }
                if let Some(result) = self.dispatch_manager_row(req, Ui::new(window, cx)) {
                    return result;
                }
                self.activate_manager_selection(window, cx);
            }
            "plugins.filter" => self.plugins.manager.open_search(),
            "plugins.development" => {
                self.plugins.manager.focus_source();
                self.plugins.manager.prompt = Some(Input::new(Prompt::Development, String::new()));
            }
            "plugins.finish_input" | "plugins.cancel_input" => {
                if id == "plugins.finish_input"
                    && let Some(command) = self
                        .draft_command()
                        .or_else(|| self.setting_prompt_command())
                {
                    return self.invoke_command(command, NoArgs {}, req.call.clone(), window, cx);
                }
                if !self.finish_plugin_prompt(id == "plugins.cancel_input", window, cx) {
                    self.plugin_refresh(window, cx);
                    return Execution::failure(Failure::failed("plugin_input_invalid"));
                }
                self.plugins.composition.clear();
            }
            "plugins.paste" => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.plugin_commit(&text, window, cx);
                }
            }
            "plugins.accept_review" | "plugins.cancel_review"
                if self.plugins.manager.confirm_remove.is_some() =>
            {
                return self.answer_plugin_removal(id == "plugins.accept_review", req, window, cx);
            }
            "plugins.accept_review" | "plugins.cancel_review" => {
                return self.answer_install(id == "plugins.accept_review", req, window, cx);
            }
            "plugins.review_previous" | "plugins.review_next" => {
                let token = self.plugins.view.review.as_ref().unwrap().token;
                self.advance_install_review(token, id == "plugins.review_next");
            }
            "plugins.review_document" => {
                self.plugins.manager.inspector.review =
                    self.plugins.view.review.as_ref().map(|r| r.token)
            }
            "plugins.close_document" => self.plugins.manager.inspector.review = None,
            _ => return Execution::failure(Failure::unavailable("plugin_manager_unavailable")),
        }
        self.plugin_refresh(window, cx);
        Execution::success(())
    }

    pub(super) fn manager_command(
        &mut self,
        id: &str,
        args: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_user_command(id, args, Call::user(Source::Pointer), window, cx)
    }
}
