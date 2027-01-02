//! Connect the picker to workspace tabs, native input, and background filesystem work.

mod commands;
mod focused;
mod operations;
pub(super) use commands::{default_bindings, register_commands};
use nanobug::commands::{Call, Completion, Execution, Failure, Invocation, Source};
use serde_json::{Value, json};
#[cfg(all(test, windows))]
mod native_tests;

use super::file_operations::Operation;
use super::{
    Workspace,
    layout::{FOOTER_ROWS, ShellWindow},
};
use crate::grid::{
    PreviewHighlighter,
    render::{GridLayer, MessageLevel, Metrics, Panel, Rect},
    windows::{
        editor::EditorWindow,
        file_picker::{Browse, FilePicker, Listing, PickerLayout, Preview, Prompt, PromptKind},
    },
};
use focused::FocusedFile;
use gpui::{
    AppContext, ClipboardItem, Context, Entity, KeyDownEvent, MouseDownEvent, Task, Window,
};
use nanobug::filesystem::FileTransfers;
use nanobug::{animation::scroll::ScrollInput, i18n};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// How the workspace uses the entry activated in one picker session.
enum PickerMode {
    /// Open a project or standalone file, with the workspace's usual starting location.
    Open,
    /// Enter chooses the highlighted directory; l continues browsing without selecting it.
    ChooseDirectory {
        request: u64,
        finish: SelectionHandler,
    },
    /// Enter directories and return a matching file path to the caller.
    Choose {
        /// Allowed file extensions without dots. An empty list permits every regular file.
        extensions: &'static [&'static str],
        /// Receives the selected file, or None when the picker closes without a selection.
        finish: SelectionHandler,
    },
}

/// Completion after dropping the picker, with its result and the originating workspace window.
type SelectionHandler =
    Box<dyn FnOnce(&mut Workspace, Option<PathBuf>, &mut Window, &mut Context<Workspace>)>;

/// State and retained panels owned by a single opening of the picker.
pub(super) struct PickerSession {
    /// Activation behavior and optional extension restriction for this opening.
    mode: PickerMode,
    /// Logical browsing state.
    pub(super) state: FilePicker,
    /// Fixed picker border, headings and footer.
    pub(super) panel: Entity<Panel>,
    /// Directory rows and preview gutter, clipped independently for each column.
    pub(super) content_panel: Entity<Panel>,
    /// Right-column text and syntax colors.
    pub(super) text_panel: Entity<Panel>,
    /// Current mode's bottom shortcut row.
    pub(super) footer_panel: Entity<Panel>,
    /// Measured with the retained footer so the caret cannot overlap rebound keys.
    command_slot: std::ops::Range<usize>,
    /// Pending directory load, canceled when the session closes.
    scan: Option<Task<()>>,
    /// Independent query generation; cancelling a task does not retract an already queued reply.
    scan_request: u64,
    /// Path of the pending or displayed preview.
    preview_path: Option<PathBuf>,
    /// Same-path refreshes invalidate pending loads without changing selection or scroll position.
    preview_invalidated: bool,
    /// Request token checked by both content and syntax deliveries, together with panel identity.
    preview_generation: u64,
    /// Preview delivery, replaced when its selected path changes.
    preview: Option<Task<()>>,
    /// Active filesystem operation whose result must be reconciled.
    operation: bool,
    /// One scan, preview or prompt can own a suspended command.
    pending: Option<Completion<Value>>,
    cancel_prompt: Option<Task<()>>,
    /// Copy or cut clipboard and transaction staging.
    transfers: FileTransfers,
    /// Two-column preview entered from the list, if any.
    focused: Option<FocusedFile>,
}

impl PickerSession {
    /// Current directory interests with this picker opening's identity and installed scan version.
    pub(super) fn file_watch_scope(
        &self,
    ) -> (
        gpui::EntityId,
        u64,
        Vec<nanobug::filesystem::changes::DirectoryInterest>,
    ) {
        let directories = self
            .state
            .directory()
            .into_iter()
            .flat_map(|path| [Some(path), path.parent()])
            .flatten()
            .map(|path| nanobug::filesystem::changes::DirectoryInterest::new(path, true))
            .collect();
        (
            self.panel.entity_id(),
            self.state.scan_generation,
            directories,
        )
    }

    /// Retained layers share the workspace grid for painting and pointer hit testing.
    pub(super) fn panels(&self) -> [&Entity<Panel>; 3] {
        [&self.panel, &self.content_panel, &self.text_panel]
    }

    /// Start a session in `mode` with retained panels using grid `metrics` and workspace `cx`.
    fn new(mode: PickerMode, metrics: Metrics, cx: &mut Context<Workspace>) -> Self {
        Self {
            mode,
            state: FilePicker::default(),
            panel: cx.new(|_| Panel::new(metrics)),
            content_panel: cx.new(|_| Panel::new(metrics)),
            text_panel: cx.new(|_| Panel::new(metrics)),
            footer_panel: cx.new(|_| Panel::new(metrics)),
            command_slot: 0..0,
            scan: None,
            scan_request: 0,
            preview_path: None,
            preview_invalidated: false,
            preview_generation: 0,
            preview: None,
            operation: false,
            pending: None,
            cancel_prompt: None,
            transfers: FileTransfers::default(),
            focused: None,
        }
    }

    /// Whether Enter chooses a file for a caller.
    pub(super) fn choosing_file(&self) -> bool {
        matches!(
            self.mode,
            PickerMode::Choose { .. } | PickerMode::ChooseDirectory { .. }
        )
    }

    /// File extensions allowed in the listings for this session.
    fn extensions(&self) -> &'static [&'static str] {
        match self.mode {
            PickerMode::Open | PickerMode::ChooseDirectory { .. } => &[],
            PickerMode::Choose { extensions, .. } => extensions,
        }
    }

    /// Install `listing` with `keep_queries`, updating the ordinary browser's `last` location.
    fn install_listing(
        &mut self,
        listing: Listing,
        keep_queries: bool,
        last: &mut Option<PathBuf>,
    ) {
        if !self.choosing_file() {
            last.clone_from(&listing.directory);
        }
        self.state.install(listing, keep_queries);
    }

    /// Whether this session is displaying a file instead of the directory columns.
    pub(super) fn previewing_file(&self) -> bool {
        self.focused.is_some()
    }

    /// Active read-only editor, when the focused file is text.
    pub(super) fn focused_editor(&self) -> Option<&EditorWindow> {
        self.focused.as_ref()?.editor()
    }

    /// Active read-only editor for input.
    pub(super) fn focused_editor_mut(&mut self) -> Option<&mut EditorWindow> {
        self.focused.as_mut()?.editor_mut()
    }
}

impl Workspace {
    /// Explicit live preview dependencies, including a file outside the project root.
    pub(super) fn picker_file_interests(&self) -> Vec<PathBuf> {
        self.file_picker
            .as_ref()
            .map(|picker| {
                picker
                    .state
                    .entry()
                    .filter(|entry| !entry.directory)
                    .map(|entry| entry.path.clone())
                    .into_iter()
                    .chain(picker.focused.as_ref().map(|file| file.path.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Refresh only previews of `path`, retaining the picker's selection, prompts and viewport.
    pub(super) fn invalidate_picker_file(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = &mut self.file_picker else {
            return;
        };
        if picker
            .preview_path
            .as_deref()
            .is_some_and(|current| nanobug::filesystem::normalized_path(current) == path)
        {
            picker.preview_invalidated = true;
        }
        let focused = picker
            .focused
            .as_ref()
            .filter(|file| nanobug::filesystem::normalized_path(&file.path) == path)
            .map(|file| file.path.clone());
        if let Some(path) = focused {
            self.enter_file_preview(path, window, cx);
        }
        self.sync_picker_preview(window, cx);
    }

    /// Publish checked directory changes for the same picker `owner` and listing `generation`.
    pub(super) fn observe_picker_directories(
        &mut self,
        owner: gpui::EntityId,
        generation: u64,
        observations: &[nanobug::filesystem::changes::DirectoryObservation],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> nanobug::commands::CommandResult<bool> {
        let session = self
            .file_picker
            .as_mut()
            .filter(|session| {
                session.panel.entity_id() == owner
                    && session.state.scan_generation == generation
                    && !session.state.busy
            })
            .ok_or_else(|| Failure::unavailable("stale_directory"))?;
        if !session
            .state
            .observe_directories(observations, session.extensions())
        {
            return Ok(false);
        }
        self.update_picker(window, cx);
        Ok(true)
    }

    fn initial_picker_location(&self) -> Option<Browse> {
        self.projects.active_project().map(|project| {
            if project.manager.is_some() {
                Browse::reveal_directory(&project.root)
            } else {
                Browse::Path(project.root.clone(), project.editor.vim().doc.path.clone())
            }
        })
    }

    /// Browse in `window` through `cx`, showing files matching `extensions`.
    /// Try `remembered_directory` first, then `fallback_directory` or the chooser's default location.
    /// Replace an idle browser underneath the caller. `finish` receives the path on selection
    /// or None on dismissal. Returns whether the chooser opened.
    pub(super) fn choose_file(
        &mut self,
        fallback_directory: Option<PathBuf>,
        remembered_directory: Option<PathBuf>,
        extensions: &'static [&'static str],
        finish: impl FnOnce(&mut Workspace, Option<PathBuf>, &mut Window, &mut Context<Workspace>)
        + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .file_picker
            .as_ref()
            .is_some_and(|session| session.choosing_file() || session.state.busy)
        {
            return false;
        }
        self.finish_file_picker(None, window, cx);
        self.start_file_picker(
            PickerMode::Choose {
                extensions,
                finish: Box::new(finish),
            },
            fallback_directory.map(|path| Browse::Path(path, None)),
            remembered_directory,
            window,
            cx,
        )
    }

    /// A stale plugin request cannot dismiss a picker opened by another caller.
    pub(super) fn plugin_directory_request(&self) -> Option<u64> {
        match &self.file_picker.as_ref()?.mode {
            PickerMode::ChooseDirectory { request, .. } => Some(*request),
            _ => None,
        }
    }

    /// Use the built-in browser for directory selection, preserving the original plugin callback.
    pub(super) fn choose_directory(
        &mut self,
        request: u64,
        initial: Option<PathBuf>,
        finish: impl FnOnce(&mut Workspace, Option<PathBuf>, &mut Window, &mut Context<Workspace>)
        + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.file_picker.is_some() {
            return false;
        }
        self.start_file_picker(
            PickerMode::ChooseDirectory {
                request,
                finish: Box::new(finish),
            },
            initial.map(|path| Browse::Path(path, None)),
            None,
            window,
            cx,
        )
    }

    /// Open `mode` in `window` through `cx`, trying `remembered_directory` before `initial`.
    fn start_file_picker(
        &mut self,
        mode: PickerMode,
        initial: Option<Browse>,
        remembered_directory: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.file_picker.is_some() {
            return false;
        }
        self.finish_text_input(window, cx);
        let ordinary_location = match mode {
            PickerMode::Open => self.file_picker_directory.as_ref(),
            PickerMode::Choose { .. } | PickerMode::ChooseDirectory { .. } => None,
        };
        let initial = initial.or_else(|| {
            ordinary_location
                .or_else(|| self.recent_projects.roots.first())
                .cloned()
                .or_else(dirs::home_dir)
                .or_else(|| std::env::current_dir().ok())
                .map(|path| Browse::Path(path, None))
        });
        let initial = match (remembered_directory, initial) {
            (Some(directory), Some(fallback)) => {
                Some(Browse::RememberedDirectory(directory, Box::new(fallback)))
            }
            (Some(directory), None) => Some(Browse::Path(directory, None)),
            (None, initial) => initial,
        };
        self.hovered_controls = None;
        self.pane_resize = None;
        self.wheel = 0.;
        self.file_picker = Some(PickerSession::new(mode, self.metrics, cx));
        if let Some(initial) = initial {
            self.browse_picker(initial, window, cx);
        } else {
            self.show_picker_message(
                MessageLevel::Warning,
                i18n::text("picker.no_directory").into(),
                window,
                cx,
            );
            self.sync(window, cx);
        }
        true
    }

    /// End the session in `window` through `cx`, delivering `selected` to its caller if any.
    pub(super) fn finish_file_picker(
        &mut self,
        selected: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_picker_question();
        if let Some(session) = &mut self.file_picker {
            session.end_request(Err(Failure::cancelled()));
        }
        let Some(PickerSession { mode, .. }) = self.file_picker.take() else {
            return;
        };
        self.wheel = 0.;
        self.hovered_controls = None;
        if let PickerMode::Choose { finish, .. } | PickerMode::ChooseDirectory { finish, .. } = mode
        {
            finish(self, selected, window, cx);
        }
    }

    /// The ordinary directory list can remain behind a shell dialog. A chooser, text
    /// prompt or suspended operation must keep ownership until it answers its caller.
    pub(super) fn idle_picker_browsing(&self) -> bool {
        self.shortcut_modal() == Some("picker")
            && self.file_picker.as_ref().is_some_and(|session| {
                !session.choosing_file()
                    && !session.previewing_file()
                    && !session.operation
                    && session.pending.is_none()
                    && !session.state.busy
                    && session.state.prompt.is_none()
                    && session.state.delete.is_none()
            })
    }

    /// Whether a picker operation still needs to apply its result before the window can close.
    pub(super) fn picker_operation_pending(&self) -> bool {
        self.file_picker
            .as_ref()
            .is_some_and(|session| session.operation)
    }

    /// Position the picker over the work area below the project tabs.
    pub(super) fn file_picker_layout(&self) -> PickerLayout {
        let area = Rect {
            x: 0,
            y: 1,
            w: self.layout.cols,
            h: self.layout.rows.saturating_sub(1 + FOOTER_ROWS),
        };
        if self
            .file_picker
            .as_ref()
            .is_some_and(PickerSession::previewing_file)
        {
            PickerLayout::for_file(area)
        } else {
            PickerLayout::new(
                area,
                self.file_picker.as_ref().map(|session| &session.state),
            )
        }
    }

    /// Return the active search or filter prompt in workspace grid coordinates.
    pub(super) fn file_picker_prompt_area(&self) -> Option<Rect> {
        self.file_picker
            .as_ref()?
            .state
            .floating_prompt_area(self.file_picker_layout())
    }

    /// Whether opening the picker shortcuts would leave the current operation intact.
    pub(super) fn file_picker_help_available(&self) -> bool {
        self.file_picker
            .as_ref()
            .is_some_and(|session| !session.state.busy && session.state.delete.is_none())
    }

    /// Open the picker shortcuts from its keyboard binding.
    pub(super) fn open_file_picker_help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.small_modal_open() || self.help.is_open() || !self.file_picker_help_available() {
            return;
        }
        self.cancel_registered_prefix(cx);
        let owner = self.shortcut_context();
        let session = self.file_picker.as_mut().expect("active picker");
        session.state.composition.clear();
        let text_preview = session.focused_editor().is_some();
        if let Some(editor) = session.focused_editor_mut() {
            editor.composition_mut().clear();
            editor.cancel_pending();
        }
        self.hovered_controls = None;
        self.help.open_file_picker(
            self.projects.manager_available(),
            text_preview,
            session.choosing_file(),
        );
        self.populate_shortcut_help(owner);
        self.sync(window, cx);
    }

    /// Refresh picker and floating panels through `cx`, clamping resized viewports.
    pub(super) fn refresh_file_picker(&mut self, cx: &mut Context<Self>) {
        let layout = self.file_picker_layout();
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let active = !self.help.is_open() && !self.small_modal_open();
        let Some(session) = &self.file_picker else {
            return;
        };
        let hints = self.command_hints();
        let (footer, command_slot) =
            session.footer_frame(self.layout.footer_cols, &self.spacing, &hints);
        let responses = session
            .state
            .delete
            .as_ref()
            .map(|_| hints.file_responses(true));
        let session = self.file_picker.as_mut().unwrap();
        session.command_slot = command_slot;
        session.state.responses = responses;
        let frame = if let Some(file) = &session.focused {
            session.state.advance_file_parent(layout, now);
            let content = session
                .state
                .file_content_frame(layout, &file.path, &self.spacing);
            session
                .content_panel
                .update(cx, |panel, cx| panel.set(content, cx));
            file.refresh(layout, active, &self.spacing, &session.text_panel, cx);
            session
                .state
                .file_frame(layout, &file.path, file.status(), active, &self.spacing)
        } else {
            session.state.advance(layout, now);
            let content = session.state.content_frame(layout, active, &self.spacing);
            session
                .content_panel
                .update(cx, |panel, cx| panel.set(content, cx));
            if let Some(frame) = session.state.text_frame(layout, &self.spacing) {
                session
                    .text_panel
                    .update(cx, |panel, cx| panel.set(frame, cx));
            }
            session.state.frame(layout, active, &self.spacing)
        };
        session.panel.update(cx, |panel, cx| panel.set(frame, cx));
        session
            .footer_panel
            .update(cx, |panel, cx| panel.set(footer, cx));
        if let Some(frame) = session.state.floating_prompt_frame(layout, &self.spacing) {
            self.popup_panel
                .update(cx, |panel, cx| panel.set(frame, cx));
        }
    }

    /// Return the picker chrome and text preview in draw order.
    pub(super) fn file_picker_layers(&self) -> Option<Vec<GridLayer>> {
        let session = self.file_picker.as_ref()?;
        let layout = self.file_picker_layout();
        let fractions = session.state.scroll_fractions();
        let mut layers = vec![GridLayer {
            panel: session.panel.clone(),
            bounds: layout.area.pixels(self.metrics),
            clip: None,
            feather: Default::default(),
        }];
        if let Some(file) = &session.focused {
            let mut bounds = layout.area.pixels(self.metrics);
            bounds.origin.y -= gpui::px(fractions[0] * self.metrics.lh);
            bounds.size.height += gpui::px(self.metrics.lh);
            let clip = Rect {
                x: layout.area.x + layout.parent.x,
                y: layout.area.y + layout.parent.y,
                ..layout.parent
            };
            layers.push(GridLayer {
                panel: session.content_panel.clone(),
                bounds,
                clip: Some(clip.pixels(self.metrics)),
                feather: Default::default(),
            });
            file.layers(layout, self.metrics, &session.text_panel, &mut layers);
        } else {
            for (index, rect) in [layout.parent, layout.current, layout.preview]
                .into_iter()
                .enumerate()
            {
                let mut bounds = layout.area.pixels(self.metrics);
                bounds.origin.y -= gpui::px(fractions[index] * self.metrics.lh);
                bounds.size.height += gpui::px(self.metrics.lh);
                let clip = Rect {
                    x: layout.area.x + rect.x,
                    y: layout.area.y + rect.y,
                    ..rect
                };
                layers.push(GridLayer {
                    panel: session.content_panel.clone(),
                    bounds,
                    clip: Some(clip.pixels(self.metrics)),
                    feather: Default::default(),
                });
            }
            if session.state.delete.is_none() && matches!(session.state.preview, Preview::Text(_)) {
                layers.push(GridLayer::scrolled(
                    &session.text_panel,
                    layout.text_area(),
                    fractions[2],
                    self.metrics,
                ));
            }
        }
        layers.push(GridLayer {
            panel: session.footer_panel.clone(),
            bounds: self.footer_bounds(),
            clip: None,
            feather: Default::default(),
        });
        Some(layers)
    }

    /// Scan the new `request`, preserving the current listing until it succeeds.
    fn browse_picker(&mut self, request: Browse, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.file_picker.as_mut().expect("active picker");
        session.state.busy = true;
        let extensions = session.extensions();
        session.scan_request = session
            .scan_request
            .checked_add(1)
            .expect("picker query generation exhausted");
        let request_generation = session.scan_request;
        let owner = session.panel.entity_id();
        let load = cx
            .background_executor()
            .spawn(async move { Listing::read(request, extensions) });
        session.scan = Some(cx.spawn_in(window, async move |view, cx| {
            let listing = load.await;
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |workspace, cx| {
                    workspace.complete_picker_scan(owner, request_generation, listing, window, cx);
                });
            });
        }));
        self.sync(window, cx);
    }

    /// Stale replies cannot clear a newer query's busy state, rows, prompt, or preview.
    fn complete_picker_scan(
        &mut self,
        owner: gpui::EntityId,
        generation: u64,
        listing: anyhow::Result<Listing>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = self.file_picker.as_mut().filter(|session| {
            session.panel.entity_id() == owner && session.scan_request == generation
        }) else {
            return false;
        };
        session.state.busy = false;
        if session
            .pending
            .as_ref()
            .is_some_and(Completion::is_cancelled)
        {
            session.end_request(Err(Failure::cancelled()));
            self.sync(window, cx);
            return false;
        }
        let result = listing
            .as_ref()
            .map(|_| Value::Null)
            .map_err(|_| Failure::failed("picker_scan_failed"));
        session.end_request(result);
        match listing {
            Ok(listing) => session.install_listing(listing, false, &mut self.file_picker_directory),
            Err(error) => {
                self.show_picker_message(MessageLevel::Error, format!("{error:#}"), window, cx)
            }
        }
        self.update_picker(window, cx);
        true
    }

    /// Read the newly selected preview and then apply any installed language service colors.
    fn sync_picker_preview(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(session) = &mut self.file_picker else {
            return;
        };
        let target = session
            .state
            .entry()
            .map(|entry| (entry.path.clone(), entry.directory));
        let same_path = session.preview_path.as_ref() == target.as_ref().map(|(path, _)| path);
        if same_path && !session.preview_invalidated {
            return;
        }
        session.preview_invalidated = false;
        session.preview_generation += 1;
        let generation = session.preview_generation;
        let owner = session.panel.entity_id();
        session.preview = None;
        session.preview_path = target.as_ref().map(|(path, _)| path.clone());
        if !same_path {
            session.state.reset_preview_scroll();
        }
        session.state.preview = Preview::Empty;
        let Some((path, directory)) = target else {
            return;
        };
        session.state.preview = Preview::Loading;
        let highlighter = cx
            .try_global::<PreviewHighlighter>()
            .map(|provider| provider.0.clone());
        let requested = path.clone();
        let extensions = session.extensions();
        let reader = cx
            .background_executor()
            .spawn(async move { Preview::read(&requested, directory, extensions) });
        session.preview = Some(cx.spawn_in(window, async move |view, cx| {
            let preview = reader.await;
            let text = match &preview {
                Preview::Text(text) => Some(text.text.clone()),
                _ => None,
            };
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |workspace, cx| {
                    if let Some(session) = workspace.file_picker.as_mut().filter(|session| {
                        session.panel.entity_id() == owner
                            && session.preview_generation == generation
                            && session.preview_path.as_ref() == Some(&path)
                    }) {
                        let warning = if let Preview::Failed(error) = &preview {
                            Some(error.clone())
                        } else {
                            None
                        };
                        session.state.preview = if warning.is_some() {
                            Preview::Unavailable
                        } else {
                            preview
                        };
                        workspace.refresh_file_picker(cx);
                        if let Some(error) = warning {
                            workspace.show_picker_message(MessageLevel::Warning, error, window, cx);
                        }
                        cx.notify();
                    }
                });
            });
            if let (Some(text), Some(highlighter)) = (text, highlighter) {
                let requested = path.clone();
                let colors = cx
                    .background_executor()
                    .spawn(async move { highlighter(&requested, &text) })
                    .await;
                let _ = cx.update(|_, cx| {
                    let _ = view.update(cx, |workspace, cx| {
                        if let Some(session) = workspace.file_picker.as_mut().filter(|session| {
                            session.panel.entity_id() == owner
                                && session.preview_generation == generation
                                && session.preview_path.as_ref() == Some(&path)
                        }) && let Preview::Text(preview) = &mut session.state.preview
                        {
                            preview.set_colors(colors);
                            workspace.refresh_file_picker(cx);
                            cx.notify();
                        }
                    });
                });
            }
        }));
    }

    /// Refresh selection, preview and native input in `window`.
    fn update_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_picker_preview(window, cx);
        self.sync(window, cx);
    }

    /// Show `message` at `level` in `window` and schedule its two-second dismissal through `cx`.
    fn show_picker_message(
        &mut self,
        level: MessageLevel,
        message: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.show_notice(level, message, window, cx);
    }

    /// Route an active picker `event`. False leaves text and IME keys to native input.
    pub(super) fn file_picker_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .file_picker
            .as_ref()
            .is_some_and(PickerSession::previewing_file)
        {
            return self.focused_file_key(event, window, cx);
        }
        !self.accepts_native_text()
    }

    /// Start editing `kind` with its initial `value` selected through byte `end`.
    fn start_picker_prompt(&mut self, kind: PromptKind, value: String, end: usize) {
        let state = &mut self.file_picker.as_mut().expect("active picker").state;
        state.prompt = Some(Prompt::new(kind, value, end));
        state.composition.clear();
    }

    /// Commit `text` to the preview or picker prompt and refresh `window` through `cx`.
    /// `typed` indicates whether the preview may apply language maps and abbreviations.
    pub(super) fn file_picker_commit(
        &mut self,
        text: &str,
        typed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.file_picker.as_mut().expect("active picker");
        if let Some(editor) = session.focused_editor_mut() {
            editor.composition_mut().clear();
            let before = editor.register().yank_revision();
            let edit = editor.edit(|vim, register| {
                if typed {
                    vim.commit_text(text, register)
                } else {
                    vim.paste_text(text, register)
                }
            });
            if editor.register().yank_revision() != before {
                cx.write_to_clipboard(ClipboardItem::new_string(editor.register().text.clone()));
            }
            self.finish_focused_file_action(edit.action, "", [ScrollInput::Reveal; 2], window, cx);
            return;
        }
        let state = &mut session.state;
        let preferred = state.entry().map(|entry| entry.path.clone());
        let Some(prompt) = &mut state.prompt else {
            return;
        };
        if prompt.insert(text) {
            state.update_prompt_matches(preferred.as_deref());
        }
        state.composition.clear();
        self.update_picker(window, cx);
    }

    /// Activate the highlighted entry in `window` through `cx` for the current picker mode.
    fn activate_picker_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.file_picker.as_ref().expect("active picker");
        let state = &session.state;
        if matches!(session.mode, PickerMode::ChooseDirectory { .. }) {
            let path = state
                .entry()
                .filter(|entry| entry.directory)
                .map(|entry| entry.path.clone())
                .or_else(|| state.directory().map(Path::to_path_buf));
            if path.is_some() {
                self.held_close_key = Some("enter".into());
                self.finish_file_picker(path, window, cx);
                self.sync(window, cx);
            }
            return;
        }
        let Some(entry) = state.entry() else { return };
        if session.choosing_file() {
            let path = entry.path.clone();
            if entry.directory {
                self.browse_picker(Browse::Path(path, None), window, cx);
            } else {
                self.held_close_key = Some("enter".into());
                self.finish_file_picker(Some(path), window, cx);
                self.sync(window, cx);
            }
            return;
        }
        if !entry.directory
            && !nanobug::document::is_preview_path(&entry.path)
            && (matches!(state.preview, Preview::Unavailable)
                || Preview::requires_system_open(&entry.path))
        {
            let path = entry.path.clone();
            self.warn_file_open(&path);
            self.sync(window, cx);
            return;
        }
        let path = entry.path.clone();
        self.open_picker_path(&path, window, cx);
    }

    /// Open `path` or reveal it in selection mode, using `window` and `cx` for feedback.
    fn open_picker_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.file_picker
            && session.choosing_file()
        {
            session.focused = None;
            self.last_cursor_space = None;
            self.browse_picker(Browse::Path(path.to_path_buf(), None), window, cx);
            return;
        }
        if !path.is_dir() && !self.allow_file_open(path) {
            self.sync(window, cx);
            return;
        }
        let result = fs::canonicalize(path)
            .map_err(anyhow::Error::from)
            .and_then(|path| {
                if path.is_dir() {
                    // Keep the picker open when the directory cannot be read as a project.
                    fs::read_dir(&path)?;
                    self.open_project_path(path, window, cx);
                    Ok(())
                } else {
                    self.open_standalone_file(path, window, cx)
                }
            });
        match result {
            Ok(()) => self.dismiss_file_picker("enter", window, cx),
            Err(error) => {
                self.show_picker_message(MessageLevel::Error, format!("{error:#}"), window, cx);
                self.sync(window, cx);
            }
        }
    }

    /// Dismiss the picker, ignoring repeats of the `key` that closed it.
    fn dismiss_file_picker(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close_grid_window(ShellWindow::FilePicker, window, cx);
        self.held_close_key = Some(key.into());
        self.sync(window, cx);
    }

    /// Apply a background `operation`, then reconcile open buffers and refresh the listing.
    fn run_picker_operation(
        &mut self,
        operation: Operation,
        req: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution {
        let (job, reply) = req.pending();
        let cancellation = req.call.cancellation().clone();
        let dirty = self.projects.dirty_paths().collect::<Vec<_>>();
        let roots = self.file_operation_roots();
        let session = self.file_picker.as_mut().expect("active picker");
        let directory = session.state.directory().map(Path::to_path_buf);
        let history_scope = directory.as_ref().map(|directory| {
            roots
                .iter()
                .filter(|root| directory.starts_with(root))
                .max_by_key(|root| root.components().count())
                .cloned()
                .unwrap_or_else(|| directory.clone())
        });
        let history = self
            .file_history
            .store
            .as_ref()
            .zip(history_scope)
            .map(|(store, scope)| {
                nanobug::filesystem::OperationHistory::new(store.clone(), scope)
                    .with_roots(roots.clone())
            });
        let previous = session.state.entry().map(|entry| entry.path.clone());
        let extensions = session.extensions();
        let mut transfers = std::mem::take(&mut session.transfers);
        transfers.set_history(history);
        session.state.busy = true;
        session.operation = true;
        let owner = session.panel.entity_id();
        let worker = cx.background_executor().spawn(async move {
            if cancellation.is_cancelled() {
                return (None, transfers, None);
            }
            let refresh = !matches!(operation, Operation::External(_));
            let outcome = operation.run(
                directory.as_deref(),
                &mut transfers,
                &dirty,
                &roots,
                &cancellation,
            );
            let listing = if refresh {
                directory.as_deref().and_then(|directory| {
                    let target = directory.ancestors().find(|path| path.is_dir())?;
                    Some(Listing::read(
                        Browse::Path(target.to_path_buf(), outcome.select.clone().or(previous)),
                        extensions,
                    ))
                })
            } else {
                None
            };
            (Some(outcome), transfers, listing)
        });
        cx.spawn_in(window, async move |view, cx| {
            let (outcome, transfers, listing) = worker.await;
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |workspace, cx| {
                    if let Some(outcome) = &outcome {
                        workspace.reconcile_file_operations(&outcome.changes);
                    }
                    let Some(session) = workspace
                        .file_picker
                        .as_mut()
                        .filter(|s| s.panel.entity_id() == owner)
                    else {
                        reply.finish(Err(Failure::unavailable("inactive_target")));
                        return;
                    };
                    session.operation = false;
                    session.transfers = transfers;
                    session.state.busy = false;
                    let Some(outcome) = outcome else {
                        reply.finish(Err(Failure::cancelled()));
                        workspace.sync(window, cx);
                        return;
                    };
                    let mut message = outcome.status;
                    let mut level = outcome.level;
                    if let Some(listing) = listing {
                        session.preview = None;
                        session.preview_path = None;
                        match listing {
                            Ok(listing) => {
                                let same_directory =
                                    session.state.directory() == listing.directory.as_deref();
                                session.install_listing(
                                    listing,
                                    same_directory,
                                    &mut workspace.file_picker_directory,
                                );
                            }
                            Err(error) => {
                                level = MessageLevel::Error;
                                message = if message.is_empty() {
                                    format!("{error:#}")
                                } else {
                                    format!("{message} · {error:#}")
                                };
                            }
                        }
                    }
                    session.state.marked.retain(|path| {
                        !outcome
                            .changes
                            .iter()
                            .any(|change| path.starts_with(&change.from))
                    });
                    workspace.show_picker_message(level, message, window, cx);
                    workspace.update_picker(window, cx);
                    reply.finish(if level == MessageLevel::Error {
                        Err(Failure::failed("file_mutation_failed"))
                    } else {
                        Ok(Value::Null)
                    });
                });
            });
        })
        .detach();
        self.show_picker_message(
            MessageLevel::Info,
            i18n::text("picker.working").into(),
            window,
            cx,
        );
        self.sync(window, cx);
        job
    }

    /// Select or activate a visible row or delete button from a pointer `event`.
    pub(super) fn press_file_picker(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (x, y) = self.metrics.cell(event.position);
        let layout = self.file_picker_layout();
        let session = self.file_picker.as_mut().expect("active picker");
        if session.state.busy || !layout.area.contains(x, y) {
            return;
        }
        if session.previewing_file() {
            let area = layout.preview_editor_area();
            if let Some(editor) = session.focused_editor_mut()
                && !editor.vim().accepts_text()
                && EditorWindow::body(area).contains(x, y)
            {
                editor.press(event.position, area, self.metrics, &self.spacing);
                self.sync(window, cx);
            }
            return;
        }
        if session.state.delete.is_some() {
            if let Some(choices) = &session.state.responses
                && let Some(confirm) = layout
                    .delete_buttons(&self.spacing, choices)
                    .click((x, y), event.click_count)
            {
                self.picker_response(confirm, Source::Pointer, window, cx);
            }
            return;
        }
        let (x, y) = (x - layout.area.x, y - layout.area.y);
        if session.state.prompt.is_some() {
            session.state.press_prompt(
                layout,
                event.position,
                self.metrics,
                &self.spacing,
                event.modifiers.shift,
            );
            self.sync(window, cx);
            return;
        }
        if layout.current.contains(x, y) {
            let local_y = (f32::from(event.position.y - self.metrics.origin.y) / self.metrics.lh)
                - (layout.area.y + layout.current.y) as f32;
            let Some(row) = session.state.current_rows(layout.current.h).hit(local_y) else {
                return;
            };
            let activate = session.state.selected_row() == Some(row) && event.click_count > 1;
            let (id, args) = if activate {
                ("picker.accept", json!({}))
            } else {
                ("picker.select", json!({"row":row}))
            };
            self.run_user_command(id, args, Call::user(Source::Pointer), window, cx);
            return;
        } else if layout.parent.contains(x, y) {
            let local_y = (f32::from(event.position.y - self.metrics.origin.y) / self.metrics.lh)
                - (layout.area.y + layout.parent.y) as f32;
            let Some(row) = session.state.parent_rows(layout.parent.h).hit(local_y) else {
                return;
            };
            if let Some(entry) = session
                .state
                .listing
                .as_ref()
                .and_then(|listing| listing.parent.get(row))
                && entry.directory
            {
                self.run_user_command(
                    "picker.select",
                    json!({"parent":true,"row":row}),
                    Call::user(Source::Pointer),
                    window,
                    cx,
                );
                return;
            }
        }
        self.update_picker(window, cx);
    }

    /// Scroll the middle selection or right preview under pointer cell `x`, `y`.
    pub(super) fn scroll_file_picker(
        &mut self,
        x: usize,
        y: usize,
        rows: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let layout = self.file_picker_layout();
        if !layout.area.contains(x, y) {
            return;
        }
        let session = self.file_picker.as_mut().expect("active picker");
        if session.previewing_file() {
            if let Some(editor) = session.focused_editor()
                && editor.composition().is_empty()
                && EditorWindow::body(layout.preview_editor_area()).contains(x, y)
            {
                self.scroll_frame(
                    [
                        ScrollInput::Advance,
                        ScrollInput::Wheel(rows),
                        ScrollInput::Advance,
                    ],
                    window,
                    cx,
                );
            }
            return;
        }
        let (x, y) = (x - layout.area.x, y - layout.area.y);
        let state = &mut session.state;
        if state.busy || state.prompt.is_some() {
            return;
        }
        let to = if layout.preview.contains(x, y) {
            "preview"
        } else if state.delete.is_none() && layout.current.contains(x, y) {
            "list"
        } else {
            return;
        };
        self.run_user_command(
            "picker.scroll",
            json!({"to":to,"rows":rows}),
            Call::user(Source::Pointer),
            window,
            cx,
        );
    }
}
