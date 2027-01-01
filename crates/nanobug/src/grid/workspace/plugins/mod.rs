//! Coordinate plugin sessions, editor operations and the two independent plugin windows.

use crate::grid::windows::plugin_surface::{SurfaceWindow, canvas};

mod command_context;
#[cfg(all(test, windows))]
mod command_tests;
mod commands;
#[cfg(all(test, windows))]
mod credential_tests;
#[cfg(all(test, windows))]
mod cursor_tests;
mod diagnostics;
#[cfg(all(test, windows))]
mod edit_group_test;
mod edits;
mod repository_save;
mod workspace_request;
pub(super) use workspace_request::register_workspace_request;
mod ex_languages;
mod field;
mod file_ops;
#[cfg(all(test, windows))]
mod filetype_test;
mod formatting;
use super::deadline;
mod file_surface;
#[cfg(all(test, windows))]
mod file_sync_test;
#[cfg(all(test, windows))]
mod git_native_panel_test;
pub(super) mod hover;
mod interaction;
pub(super) mod language;
mod loading_hint;
mod save_hooks;
pub(super) mod surface_commands;

mod closing;
#[cfg(all(test, windows))]
mod legacy_surface_tests;
mod manager_browser;
pub(super) mod manager_commands;
mod manager_input;
#[cfg(all(test, windows))]
mod native_checkbox_tests;
#[cfg(all(test, windows))]
mod native_editing_tests;
mod native_field;
mod native_panel;
#[cfg(all(test, windows))]
mod ui_delivery_tests;
#[cfg(all(test, windows))]
mod ui_publication_test;
#[cfg(all(test, windows))]
mod ui_update_baseline;
pub(in crate::grid::workspace) use native_panel::commands as panel_commands;
#[cfg(all(test, windows))]
mod fullscreen_tests;
#[cfg(all(test, windows))]
mod native_notice_tests;
mod native_syntax;
#[cfg(all(test, windows))]
mod native_syntax_tests;
mod navigation;
mod outline;
mod presentation;
mod readme_syntax;
pub(super) use presentation::ManagerRecipient;
mod project_session;
mod prompts;
pub(super) use prompts::register_credentials;
mod profiles;
#[cfg(all(test, windows))]
mod rust_analyzer_test;
#[cfg(all(test, windows))]
mod rust_plugin_test;
mod session_link;
pub(super) mod settings_data;
#[cfg(all(test, windows))]
mod shortcut_io;
pub(super) mod shortcuts;
mod surface_link;
mod syntax_selection;
pub(super) mod trust;
#[cfg(all(test, windows))]
mod trust_tests;
mod workflow;

use super::{Workspace, editor_close::CloseTarget};
use crate::grid::windows::plugin_manager::{
    Detail, Input, ManagerView, ManagerWindow, Page, Presentation, Prompt, rows,
    secondary_description,
};
use crate::grid::windows::plugin_surface::SurfaceSnapshot;
use crate::{
    grid::render::{Metrics, Panel, Rect, dashed_outline_element},
    ui::{
        ime::Composition,
        text::UNITS_PER_COLUMN,
        theme::{ACCENT, GOLD, GridFont, MUTED, PLUGIN_ERROR, SELECTION, TEXT, style},
    },
};
use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, KeyDownEvent, MouseDownEvent,
    ParentElement, Styled, Task, Window, div, rgba,
};
use nanobug::i18n;
use nanobug::plugins::session::{
    Action, ConfigEdit, ConfigScope, CredentialTarget, Options, Project, Rule, Session, Trace, View,
};
use nanobug_plugin_sdk::{
    DocumentSnapshot, Permission,
    canvas::{Appearance, EditorFont, EditorTheme, Language, ThemeColors, Viewport},
};
pub(super) use project_session::PluginWindowsSnapshot;
use rows::{Row, Target};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
pub(super) use trust::TrustPrompt;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::{Zeroize, Zeroizing};

/// A masked setting staged only for the current editor session.
struct CredentialDraft {
    target: CredentialTarget,
    value: Zeroizing<String>,
}

struct DraftSubmission {
    done: nanobug::commands::Completion<()>,
    input: Option<Box<Input>>,
    _stop: Task<()>,
}

struct DraftClose {
    submission: Option<DraftSubmission>,
    target: CloseTarget,
    project: Option<u64>,
    draining: bool,
    waiting: bool,
    error: Option<String>,
    /// The active acknowledgement also identifies this close attempt and can be canceled.
    pending: Option<async_channel::Receiver<Result<(), String>>>,
}

/// Retain host-owned input and the latest scene independently of plugin processes.
pub(super) struct PluginCoordinator {
    bindings_dirty: bool,
    markdown_context: bool,
    registrations: BTreeMap<String, nanobug::plugins::session::RegisteredCommand>,
    /// This transient context is authored by the native menu, never by command arguments.
    captured_command: commands::MenuArgument,
    /// Unified project trust confirmation; plugin modules never own separate authorization prompts.
    trust_dialog: Option<trust::Dialog>,
    /// One not-yet-dispatched user command waiting for the committed trust publication.
    trust_command: Option<trust::DeferredCommand>,
    management: Vec<manager_commands::PendingPackage>,
    removal: Option<manager_commands::Removal>,
    pub(super) surface: SurfaceWindow,
    options: Option<Options>,
    trace: Option<Trace>,
    traced_doc: Option<(u64, u64)>,
    /// Last document revision represented by the native workspace scene.
    traced_scene: Option<(u64, u64)>,
    pub(super) session: Option<Session>,
    /// Opening and last applied storage for the unified settings dialog.
    pub(super) settings_sources: BTreeMap<String, settings_data::Source>,
    view: Arc<View>,
    panel: Entity<Panel>,
    /// Passive language-loading popup, independent of the interactive popup's retained frame.
    pub(super) loading_panel: Entity<Panel>,
    /// Retained plugin entries scroll independently of tabs and footer actions.
    pub(in crate::grid::workspace) list_panel: Entity<Panel>,
    pub(in crate::grid::workspace) inspector_panel: Entity<Panel>,
    manager: ManagerWindow,
    /// A reopened browser may have the same project and selected package as its predecessor.
    manager_opening: u64,
    /// Directory project whose navigation currently occupies the native plugin windows.
    project_windows_scope: Option<u64>,
    /// Window to reattach when the new plugin instance publishes its first scene.
    pending_project_surface: Option<SurfaceSnapshot>,
    /// Command-requested panel owner and old publication, preventing passive focus theft.
    pending_native_open: Option<(nanobug::plugins::session::Key, native_panel::Opening)>,
    pending_selection: Option<native_panel::Selection>,
    panel_controls: native_panel::controls::Controls,
    workspace_dispatch: Option<(u64, nanobug::commands::Cancellation)>,
    /// Request, owner and command of an activity awaiting its first response.
    opening_activity: Option<command_context::OpeningActivity>,
    /// Suppress repeated delivery while the supervisor receives the operation acknowledgement.
    handled_open_files: BTreeMap<(nanobug::plugins::session::Key, u64, u64), navigation::Delivery>,
    /// Browsing state before close confirmation temporarily borrows the plugin manager.
    closing_project_windows: Option<PluginWindowsSnapshot>,
    snapshots: BTreeMap<u64, Arc<DocumentSnapshot>>,
    open_snapshots: BTreeMap<(u64, u64), Arc<DocumentSnapshot>>,
    /// Snapshots for additional visible panes that only the built-in highlighter reads.
    visible_syntax: Vec<Arc<DocumentSnapshot>>,
    /// Independent requests for language colors in guest-owned historical text panes.
    native_syntax: native_syntax::State,
    /// One syntax-only request for the currently visible plugin overview.
    readme_syntax: readme_syntax::State,
    active: Option<u64>,
    projects: Vec<Project>,
    /// Profile overrides in the last project snapshot sent to the supervisor.
    profile_overrides: BTreeMap<u64, String>,
    /// File type overrides in the last project snapshot sent to the supervisor.
    document_filetypes: nanobug::plugins::session::DocumentFiletypes,
    document_saves: nanobug::plugins::session::DocumentSaves,
    pub(super) open: bool,
    pub(super) composition: Composition,
    credential_draft: Option<CredentialDraft>,
    credential_waiting: bool,
    credential_close: Option<CloseTarget>,
    interaction: interaction::State,
    legacy_controls: surface_commands::Controls,
    images: BTreeMap<usize, Arc<gpui::RenderImage>>,
    retired_images: BTreeMap<usize, Arc<gpui::RenderImage>>,
    image_retirement_queued: bool,
    close_draft: Option<DraftClose>,
    edit_plan: Option<edits::Plan>,
    edit_check: Option<u64>,
    file_plan: Option<file_ops::Plan>,
    file_report: Vec<String>,
    pub(super) file_busy: bool,
    file_close: Option<CloseTarget>,
    language: Option<language::LanguageResults>,
    /// Definition replies accumulate without opening a list or taking editor focus.
    pending_definition: Option<language::LanguageResults>,
    /// Detail text and the native query tied to the current normal-mode caret.
    definition_hover: Option<hover::DefinitionHover>,
    /// Global diagnostic decorations preference, independent of the published language data.
    pub(in crate::grid::workspace) diagnostic_marks: bool,
    /// Insert-mode results retain editor input and render beside its caret.
    completion: Option<language::CompletionPopup>,
    /// The timer for the latest eligible edit, cancelled by new input or dismissal.
    completion_delay: Option<Task<()>>,
    /// Outline of the current version, shown by the existing plugin list popup.
    outline: Option<outline::Outline>,
    request_id: u64,
    skip_draft_close: bool,
    formatting: formatting::Tasks,
}

impl PluginCoordinator {
    pub(super) fn new(
        options: Option<Options>,
        trace: Option<Trace>,
        metrics: Metrics,
        cx: &mut Context<Workspace>,
    ) -> Self {
        Self {
            bindings_dirty: false,
            markdown_context: false,
            registrations: BTreeMap::new(),
            captured_command: Default::default(),
            trust_dialog: None,
            trust_command: None,
            management: Vec::new(),
            removal: None,
            surface: SurfaceWindow::default(),
            options,
            trace,
            traced_doc: None,
            traced_scene: None,
            session: None,
            settings_sources: BTreeMap::new(),
            view: Arc::new(View::default()),
            panel: cx.new(|_| Panel::new(metrics)),
            loading_panel: cx.new(|_| Panel::new(metrics)),
            list_panel: cx.new(|_| Panel::new(metrics)),
            inspector_panel: cx.new(|_| Panel::new(metrics)),
            manager: ManagerWindow::default(),
            manager_opening: 0,
            project_windows_scope: None,
            pending_project_surface: None,
            pending_native_open: None,
            pending_selection: None,
            panel_controls: Default::default(),
            workspace_dispatch: None,
            opening_activity: None,
            handled_open_files: BTreeMap::new(),
            closing_project_windows: None,
            snapshots: BTreeMap::new(),
            open_snapshots: BTreeMap::new(),
            visible_syntax: Vec::new(),
            native_syntax: native_syntax::State::default(),
            readme_syntax: readme_syntax::State::default(),
            active: None,
            projects: Vec::new(),
            profile_overrides: BTreeMap::new(),
            document_filetypes: Default::default(),
            document_saves: Default::default(),
            open: false,
            composition: Composition::default(),
            credential_draft: None,
            credential_waiting: false,
            credential_close: None,
            interaction: interaction::State::default(),
            legacy_controls: Default::default(),
            images: BTreeMap::new(),
            retired_images: BTreeMap::new(),
            image_retirement_queued: false,
            close_draft: None,
            edit_plan: None,
            edit_check: None,
            file_plan: None,
            file_report: Vec::new(),
            file_busy: false,
            file_close: None,
            language: None,
            pending_definition: None,
            definition_hover: None,
            diagnostic_marks: true,
            completion: None,
            completion_delay: None,
            outline: None,
            request_id: 0,
            skip_draft_close: false,
            formatting: formatting::Tasks::default(),
        }
    }

    pub(super) fn owns_input(&self) -> bool {
        self.open || self.surface.focused
    }

    /// Credential entry and its review use only the host's protected input commands.
    pub(super) fn protects_input(&self) -> bool {
        self.open
            && (self.credential_draft.is_some()
                || self.credential_waiting
                || self
                    .manager
                    .prompt
                    .as_ref()
                    .is_some_and(|input| matches!(input.kind, Prompt::Credential { .. })))
    }

    /// Whether the open manager owns a text prompt.
    pub(super) fn manager_accepts_text(&self) -> bool {
        self.open && self.manager.prompt.is_some()
    }

    pub(super) fn accepts_text(&self) -> bool {
        if self.open {
            self.manager_accepts_text()
        } else {
            self.surface.focused
                && self
                    .surface
                    .native()
                    .is_none_or(|panel| panel.accepts_text())
        }
    }

    fn send(&mut self, action: Action) -> bool {
        self.try_send(action).is_ok()
    }

    fn try_send(&mut self, action: Action) -> anyhow::Result<()> {
        let selection = self.take_selection();
        self.session
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Plugin manager is starting"))
            .and_then(|session| {
                if let Some(selected) = selection {
                    if selected.same_panel_row(&action) {
                        return session.send_after_selection(selected, action);
                    }
                    session.send(*selected)?;
                }
                session.send(action)
            })
    }

    fn scope(&self) -> Option<ConfigScope> {
        self.manager.scope(self.active)
    }

    /// Publish the confirmed surface draft and retain it until the session acknowledges it.
    fn request_draft(&mut self) {
        if let Some(key) = self.surface.key.clone()
            && let Some(session) = &self.session
        {
            session.draft(key, self.surface.draft.clone());
            self.surface.pending_draft = Some(self.surface.draft.clone());
        }
    }

    fn update_view(&mut self, mappings: &nanobug::vim::InputMappings) {
        let Some(session) = &self.session else {
            return;
        };
        let next = session.view();
        if self.view.profile_definitions != next.profile_definitions {
            mappings
                .set_profile_commands(next.profile_definitions.values().map(|p| p.command.clone()));
        }
        if next.installations_loaded
            && (!self.view.installations_loaded
                || !Arc::ptr_eq(&next.installed, &self.view.installed))
        {
            nanobug::plugins::preview::bind_extensions(&next.installed);
        }
        self.view = next;
        let review = self.view.review.as_ref().map(|review| review.token);
        if self.manager.review_token != review {
            self.manager.review_token = review;
            self.manager.review_page = 0;
            self.manager.inspector.review = None;
        }
        if let Some(key) = &self.surface.key
            && let Some(surface) = self.view.surfaces.get(key)
            && self
                .surface
                .pending_draft
                .as_ref()
                .is_none_or(|value| value == &surface.draft)
        {
            if self.surface.draft != surface.draft {
                self.surface.draft.clone_from(&surface.draft);
                self.surface.field = Default::default();
            }
            self.surface.pending_draft = None;
        }
    }

    fn collect_retired_images(&mut self) {
        let mut live = BTreeMap::new();
        for surface in self.view.surfaces.values() {
            if let Some(drawing) = &surface.drawing {
                for asset in drawing.assets.values() {
                    if let nanobug::plugins::drawing::Asset::Image(image) = asset {
                        live.entry(image.id.0).or_insert_with(|| Arc::clone(image));
                    }
                }
            }
        }
        for (id, image) in std::mem::replace(&mut self.images, live) {
            if !self.images.contains_key(&id) {
                self.retired_images.insert(id, image);
            }
        }
    }

    #[cfg(all(test, windows))]
    fn rows(&self) -> Vec<Row> {
        if self.has_operation_rows() {
            workflow::rows(self)
        } else {
            rows::build(&self.row_context(None))
        }
    }
}

fn pop_grapheme(text: &mut String) {
    if let Some((start, _)) = text.grapheme_indices(true).next_back() {
        text.truncate(start);
    }
}

fn snapshot_from(doc: &nanobug::document::Document) -> DocumentSnapshot {
    DocumentSnapshot {
        path: doc.path.clone(),
        opening: doc.opening,
        revision: doc.revision,
        text: doc.text.clone(),
    }
}

impl PluginCoordinator {
    /// Whether an editor operation temporarily replaces the package browser's rows.
    fn has_operation_rows(&self) -> bool {
        self.credential_waiting
            || self.credential_draft.is_some()
            || self.formatting.choices.is_some()
            || self.file_busy
            || self.file_plan.is_some()
            || !self.file_report.is_empty()
            || self.language.is_some()
            || self.outline.is_some()
            || self.edit_plan.is_some()
            || self.edit_check.is_some()
            || self.close_draft.is_some()
    }

    /// Publish immutable package facts; native text layout contributes only its byte count.
    fn row_context(&self, activate: Option<String>) -> rows::RowContext<'_> {
        rows::RowContext {
            activate,
            module_text: None,
            manager: &self.manager,
            view: &self.view,
            active: self.active,
            projects: &self.projects,
            snapshots: &self.snapshots,
            surface: self.surface.key.as_ref(),
            native_field_bytes: self
                .surface
                .native_field
                .as_ref()
                .map_or(0, |field| field.owned_layout_bytes()),
        }
    }
}
