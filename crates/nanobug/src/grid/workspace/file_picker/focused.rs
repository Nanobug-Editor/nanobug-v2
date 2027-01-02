//! Full-file preview, read-only input, and shortcut captions for the picker.

use super::{PickerSession, Workspace};
use crate::{
    grid::{
        FilePreviewProvider, PluginPreview, PreviewHighlighter, PreviewShortcut,
        render::{Frame, GridLayer, MessageLevel, Metrics, Panel},
        windows::{
            WindowFrame,
            editor::EditorWindow,
            file_picker::{PickerLayout, Preview, SyntaxColors},
        },
        workspace::{keymap::Hints, viewport::CursorSpace},
    },
    ui::{
        components::grid_key_hints::GridKeyHints,
        text::{TextSpacing, UNITS_PER_COLUMN},
        theme::{MUTED, TEXT, ThemeComponent},
    },
};
use gpui::{AppContext, ClipboardItem, Context, Entity, KeyDownEvent, Task, Window};
use nanobug::{
    animation::scroll::ScrollInput,
    document::Document,
    i18n,
    vim::{Action, Mode},
};
use std::{
    ops::Range,
    path::{Path, PathBuf},
};

/// One file entered from the directory list. Dropping it cancels background delivery.
pub(super) struct FocusedFile {
    /// Unique load attempt, including reopens of the same path in the same picker.
    request: u64,
    /// Absolute file path used for preview, provider selection and external opening.
    pub(super) path: PathBuf,
    content: FileContent,
    load: Option<Task<()>>,
}

/// Loaded UI state for a full-file preview.
enum FileContent {
    Loading,
    Text {
        editor: Box<EditorWindow>,
        colors: SyntaxColors,
        numbers: Entity<Panel>,
    },
    Plugin(Box<dyn PluginPreview>),
    Unavailable(Option<String>),
}

/// Preview data delivered from the background worker without window entities.
enum LoadedFile {
    Text(Box<Document>, SyntaxColors),
    Plugin(Box<dyn PluginPreview>),
    Unavailable(Option<String>),
}

impl LoadedFile {
    /// Read `path` as editor text, then ask the optional `provider` about other file types.
    /// `highlighter` colors only decoded text.
    fn read(
        path: &Path,
        provider: Option<FilePreviewProvider>,
        highlighter: Option<PreviewHighlighter>,
    ) -> Self {
        let document = (!Preview::requires_system_open(path)).then(|| {
            std::fs::metadata(path)?;
            Document::open(path)
        });
        if let Some(Ok(doc)) = document {
            let colors = highlighter.map_or_else(SyntaxColors::default, |service| {
                SyntaxColors::new(&doc.text, (service.0)(path, &doc.text))
            });
            return Self::Text(Box::new(doc), colors);
        }
        if let Some(provider) = provider {
            match (provider.0)(path) {
                Ok(Some(preview)) => return Self::Plugin(preview),
                Ok(None) => {}
                Err(error) => return Self::Unavailable(Some(format!("{error:#}"))),
            }
        }
        Self::Unavailable(
            document
                .and_then(Result::err)
                .map(|error| format!("{error:#}")),
        )
    }
}

impl FocusedFile {
    /// Borrow the editor once text has loaded.
    pub(super) fn editor(&self) -> Option<&EditorWindow> {
        match &self.content {
            FileContent::Text { editor, .. } => Some(editor),
            _ => None,
        }
    }

    /// Borrow the active editor for input or viewport movement.
    pub(super) fn editor_mut(&mut self) -> Option<&mut EditorWindow> {
        match &mut self.content {
            FileContent::Text { editor, .. } => Some(editor),
            _ => None,
        }
    }

    /// Return the placeholder for an unavailable or pending preview.
    pub(super) fn status(&self) -> Option<&str> {
        match &self.content {
            FileContent::Loading => Some(i18n::text("picker.loading")),
            FileContent::Unavailable(reason) => Some(
                reason
                    .as_deref()
                    .unwrap_or_else(|| i18n::text("picker.unavailable")),
            ),
            _ => None,
        }
    }

    /// Draw the preview in `layout` with the current focus and optional syntax colors.
    pub(super) fn refresh(
        &self,
        layout: PickerLayout,
        active: bool,
        spacing: &TextSpacing,
        text_panel: &Entity<Panel>,
        cx: &mut Context<Workspace>,
    ) {
        let area = layout.preview_editor_area();
        let frame = match &self.content {
            FileContent::Text {
                editor,
                colors,
                numbers,
            } => {
                let context = WindowFrame {
                    area,
                    selected: active,
                    modal_open: !active,
                    controls_hovered: false,
                    spacing,
                };
                let (mut gutter, mut frame) =
                    editor.content_frames(context, |byte| colors.at(byte));
                editor.bind_document_frame(&mut gutter);
                editor.bind_document_frame(&mut frame);
                numbers.update(cx, |panel, cx| panel.set(gutter, cx));
                frame
            }
            FileContent::Plugin(preview) => {
                let body = EditorWindow::body(area);
                preview.frame(body.w, body.h, spacing)
            }
            _ => return,
        };
        text_panel.update(cx, |panel, cx| panel.set(frame, cx));
    }

    /// Append the focused content layers to `layers`, clipping them to the preview pane.
    pub(super) fn layers(
        &self,
        layout: PickerLayout,
        metrics: Metrics,
        text_panel: &Entity<Panel>,
        layers: &mut Vec<GridLayer>,
    ) {
        let area = layout.preview_editor_area();
        match &self.content {
            FileContent::Text {
                editor, numbers, ..
            } => {
                layers.extend(editor.content_layers(area, metrics, numbers, text_panel));
            }
            FileContent::Plugin(_) => {
                let bounds = EditorWindow::body(area).pixels(metrics);
                layers.push(GridLayer {
                    panel: text_panel.clone(),
                    bounds,
                    clip: Some(bounds),
                    feather: Default::default(),
                });
            }
            _ => {}
        }
    }
}

fn hint_key(key: &str) -> &str {
    if key == "Escape" { "Esc" } else { key }
}

fn external_hint(path: &Path) -> &'static str {
    if cfg!(windows)
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        "picker.hint_run"
    } else {
        "picker.hint_external"
    }
}

/// Return the area in `width` columns reserved for preview command input.
fn command_slot(
    width: usize,
    spacing: &TextSpacing,
    keys: &Hints<'_>,
    plain: bool,
) -> (Range<usize>, GridKeyHints) {
    let end = width.saturating_sub(1);
    let mut hints = GridKeyHints::new(end.saturating_sub(4));
    if plain {
        for (label, id) in [
            ("commands.find_next", "search.next"),
            ("picker.hint_cancel", "search.close"),
            ("commands.find_previous", "search.previous"),
        ] {
            let bindings = keys.keys(id, &serde_json::json!({}));
            let keys = bindings.iter().map(|key| Some(hint_key(key)));
            if !hints.push_keys(i18n::text(label), keys, spacing) && bindings.len() > 1 {
                hints.push(i18n::text(label), hint_key(&bindings[0]), spacing);
            }
        }
    } else {
        for (label, operation) in [
            ("picker.hint_apply", "vim.prompt.submit"),
            ("picker.hint_cancel", "vim.leave_mode"),
        ] {
            if let Some(key) = preview_key(keys, operation) {
                hints.push(i18n::text(label), hint_key(&key), spacing);
            }
        }
    }
    (1..end.saturating_sub(hints.width() + 2).max(1), hints)
}

fn plain_preview_hints(hints: &mut GridKeyHints, keys: &Hints<'_>, spacing: &TextSpacing) {
    let directions = ["left", "down", "up", "right"];
    for (label, id, movements) in [
        ("picker.hint_move", "edit.move", directions.as_slice()),
        ("picker.hint_find", "search.open", &[]),
        ("picker.hint_copy_text", "edit.copy", &[]),
        ("picker.hint_select", "edit.select", &directions),
        ("commands.select_all", "edit.select_all", &[]),
        ("picker.hint_page", "edit.move", &["page_down", "page_up"]),
    ] {
        let action = i18n::text(label);
        if movements.is_empty() {
            hints.push_keys(action, [keys.primary(id)], spacing);
        } else {
            let bindings = movements
                .iter()
                .map(|to| keys.primary_for(id, &serde_json::json!({"to": to})));
            hints.push_keys(action, bindings, spacing);
        }
    }
}

fn preview_key(keys: &Hints<'_>, operation: &str) -> Option<String> {
    keys.primary_for("picker.vim", &serde_json::json!({"operation":operation}))
}

fn vim_preview_hints(hints: &mut GridKeyHints, keys: &Hints<'_>, spacing: &TextSpacing) {
    let groups: &[(&str, &[&str], &str)] = &[
        (
            "picker.hint_move",
            &[
                "vim.motion.left",
                "vim.motion.down",
                "vim.motion.up",
                "vim.motion.right",
            ],
            "/",
        ),
        (
            "picker.hint_find",
            &[
                "vim.motion.search",
                "vim.motion.search_back",
                "vim.motion.search_next",
                "vim.motion.search_previous",
            ],
            " ",
        ),
        (
            "picker.hint_select",
            &[
                "vim.selection.character",
                "vim.selection.line",
                "vim.selection.block",
            ],
            "/",
        ),
        ("picker.hint_copy", &["vim.operator.yank"], "/"),
        (
            "picker.hint_page",
            &["vim.scroll.half_down", "vim.scroll.half_up"],
            "/",
        ),
    ];
    for &(name, labels, separator) in groups {
        let key = labels
            .iter()
            .filter_map(|operation| preview_key(keys, operation))
            .collect::<Vec<_>>()
            .join(separator);
        if !key.is_empty() && !hints.push(i18n::text(name), &key, spacing) {
            break;
        }
    }
}

impl PickerSession {
    pub(in crate::grid::workspace) fn preview_actions(&self) -> Option<(u64, &[PreviewShortcut])> {
        let file = self.focused.as_ref()?;
        let FileContent::Plugin(preview) = &file.content else {
            return None;
        };
        (!self.operation && !self.state.busy).then(|| (file.request, preview.shortcuts()))
    }

    pub(super) fn activate_preview(&mut self, id: &str) -> bool {
        let Some(FocusedFile {
            content: FileContent::Plugin(preview),
            ..
        }) = self.focused.as_mut()
        else {
            return false;
        };
        preview.shortcuts().iter().any(|a| a.id == id) && preview.activate(id)
    }

    pub(super) fn unavailable_preview_path(&self) -> Option<PathBuf> {
        let file = self.focused.as_ref()?;
        matches!(file.content, FileContent::Unavailable(_)).then(|| file.path.clone())
    }

    /// Generate a footer of complete shortcuts for the current picker input mode.
    pub(super) fn footer_frame(
        &self,
        width: usize,
        spacing: &TextSpacing,
        keys: &Hints<'_>,
    ) -> (Frame, Range<usize>) {
        let mut frame = Frame::new(width, 1);
        frame.set_theme_component(ThemeComponent::Footer);
        let mut hints = GridKeyHints::new(width.saturating_sub(2));
        let mut assigned = |action: &'static str, ids: &[&str]| {
            let bindings = ids
                .iter()
                .map(|id| keys.primary(id).map(|key| hint_key(&key).to_owned()));
            hints.push_keys(i18n::text(action), bindings, spacing);
        };
        if let Some(file) = &self.focused {
            match &file.content {
                FileContent::Text { editor, .. }
                    if matches!(editor.vim().mode, Mode::Command | Mode::Search) =>
                {
                    let (slot, hints) = command_slot(width, spacing, keys, editor.vim().is_plain());
                    let hints_start = slot.end + 2;
                    let command = spacing
                        .ellipsize(&editor.command_text(), slot.len())
                        .into_owned();
                    frame.label(0, slot.clone(), &command, TEXT, spacing);
                    frame.key_hints(0, hints_start, &hints, (MUTED, MUTED), spacing);
                    return (frame, slot);
                }
                FileContent::Text { editor, .. } if editor.vim().mode == Mode::Plain => {
                    assigned("picker.hint_back", &["picker.back"]);
                    assigned("picker.hint_help", &["shortcuts.open"]);
                    plain_preview_hints(&mut hints, keys, spacing);
                }
                FileContent::Text { editor, .. } => {
                    if editor.vim().mode.is_visual() || editor.vim().awaiting_key() {
                        if let Some(key) = preview_key(keys, "vim.leave_mode") {
                            hints.push(i18n::text("picker.hint_normal"), hint_key(&key), spacing);
                        }
                    } else {
                        assigned("picker.hint_back", &["picker.back"]);
                        assigned("picker.hint_help", &["shortcuts.open"]);
                    }
                    vim_preview_hints(&mut hints, keys, spacing);
                }
                FileContent::Plugin(preview) => {
                    assigned("picker.hint_back", &["picker.back"]);
                    let actions: &[PreviewShortcut] = preview.shortcuts();
                    for action in actions {
                        if let Some(key) = keys.primary_for(
                            "picker.preview_action",
                            &serde_json::json!({"action":action.id}),
                        ) && !hints.push(&action.action, &key, spacing)
                        {
                            break;
                        }
                    }
                }
                FileContent::Unavailable(_) | FileContent::Loading => {
                    assigned("picker.hint_back", &["picker.back"]);
                    if matches!(file.content, FileContent::Unavailable(_)) {
                        assigned(external_hint(&file.path), &["picker.external"]);
                    }
                }
            }
        } else if self.state.prompt.is_some() || self.state.delete.is_some() {
            if matches!(self.input_mode(), Some("filename" | "confirm")) {
                assigned("picker.hint_apply", &["files.confirm"]);
                assigned("picker.hint_cancel", &["files.cancel"]);
            } else {
                assigned("picker.hint_apply", &["picker.confirm"]);
                assigned("picker.hint_cancel", &["picker.cancel"]);
            }
        } else if self.state.busy {
            if !self.operation {
                assigned("picker.hint_exit", &["picker.close"]);
            }
        } else {
            let escape = if !self.state.search.is_empty() {
                "picker.hint_clear_search"
            } else if !self.state.filter.is_empty() {
                "picker.hint_clear_filter"
            } else {
                "picker.hint_exit"
            };
            assigned(escape, &["picker.close"]);
            if matches!(self.state.preview, Preview::Unavailable)
                && let Some(entry) = self.state.entry().filter(|entry| !entry.directory)
            {
                assigned(external_hint(&entry.path), &["picker.external"]);
            }
            if !self.state.search.is_empty() {
                assigned("picker.hint_jump", &["picker.next", "picker.previous"]);
            }
            assigned("picker.hint_move", &["picker.down", "picker.up"]);
            if self.choosing_file() {
                let directory = self.state.entry().is_some_and(|entry| entry.directory);
                let activate = if matches!(self.mode, super::PickerMode::ChooseDirectory { .. }) {
                    if directory {
                        "picker.hint_select_directory"
                    } else {
                        "picker.hint_select_current_directory"
                    }
                } else if directory {
                    "picker.hint_enter"
                } else {
                    "picker.hint_select"
                };
                assigned(activate, &["picker.accept"]);
                assigned("picker.hint_browse", &["picker.parent", "picker.enter"]);
            } else {
                assigned("picker.hint_enter", &["picker.enter"]);
                assigned("picker.hint_open", &["picker.accept"]);
            }
            assigned("picker.hint_find", &["picker.search"]);
            assigned("picker.hint_filter", &["picker.filter"]);
            assigned("picker.hint_mark", &["picker.mark"]);
            assigned("picker.hint_help", &["shortcuts.open"]);
        }
        frame.key_hints(0, 1, &hints, (TEXT, MUTED), spacing);
        (frame, 0..0)
    }
}

impl Workspace {
    /// Enter a selected `path` from the directory list and load its content for `window` through `cx`.
    pub(super) fn enter_file_preview(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.allow_file_open(&path) {
            self.sync(window, cx);
            return;
        }
        let provider = cx.try_global::<FilePreviewProvider>().cloned();
        let highlighter = cx.try_global::<PreviewHighlighter>().cloned();
        let requested = path.clone();
        let read = cx
            .background_executor()
            .spawn(async move { LoadedFile::read(&requested, provider, highlighter) });
        static NEXT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let request = NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let owner = self
            .file_picker
            .as_ref()
            .expect("active picker")
            .panel
            .entity_id();
        let task_path = path.clone();
        let load = cx.spawn_in(window, async move |view, cx| {
            let loaded = read.await;
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |workspace, cx| {
                    let Some(file) = workspace
                        .file_picker
                        .as_mut()
                        .filter(|session| session.panel.entity_id() == owner)
                        .and_then(|session| session.focused.as_mut())
                        .filter(|file| file.path == task_path && file.request == request)
                    else {
                        return;
                    };
                    let mut warning = None;
                    let retained = match (&mut file.content, &loaded) {
                        (
                            FileContent::Text { editor, colors, .. },
                            LoadedFile::Text(doc, new_colors),
                        ) => {
                            if let Some(version) = doc.disk_baseline() {
                                let observed = nanobug::filesystem::changes::FileObservation {
                                    path: nanobug::filesystem::normalized_path(&task_path),
                                    result: Ok(nanobug::filesystem::changes::DiskSnapshot {
                                        version,
                                        bytes: Some(std::sync::Arc::new(doc.file_bytes())),
                                    }),
                                };
                                editor.edit(|vim, _| {
                                    if let Err(error) =
                                        vim.doc.apply_disk_observation(&observed, true)
                                    {
                                        warning = Some(format!("{error:#}"));
                                    }
                                    Action::None
                                });
                                let _ = (colors, new_colors);
                                true
                            } else {
                                false
                            }
                        }
                        _ => false,
                    };
                    if retained {
                        if let LoadedFile::Text(_, next) = loaded
                            && let FileContent::Text { colors, .. } = &mut file.content
                        {
                            *colors = next;
                        }
                    } else {
                        file.content = match loaded {
                            LoadedFile::Text(doc, colors) => FileContent::Text {
                                editor: Box::new(EditorWindow::read_only(*doc)),
                                colors,
                                numbers: cx.new(|_| Panel::new(workspace.metrics)),
                            },
                            LoadedFile::Plugin(preview) => FileContent::Plugin(preview),
                            LoadedFile::Unavailable(reason) => {
                                warning = reason;
                                FileContent::Unavailable(None)
                            }
                        };
                    }
                    file.load = None;
                    let session = workspace.file_picker.as_mut().unwrap();
                    if session
                        .pending
                        .as_ref()
                        .is_some_and(super::Completion::is_cancelled)
                    {
                        session.focused = None;
                        session.end_request(Err(super::Failure::cancelled()));
                    } else {
                        session.end_request(if warning.is_some() {
                            Err(super::Failure::failed("preview_failed"))
                        } else {
                            Ok(super::Value::Null)
                        });
                    }
                    if let Some(error) = warning {
                        workspace.show_picker_message(MessageLevel::Warning, error, window, cx);
                    }
                    workspace.sync(window, cx);
                });
            });
        });
        let session = self.file_picker.as_mut().expect("active picker");
        let content = session
            .focused
            .take()
            .filter(|file| file.path == path)
            .map(|file| file.content)
            .unwrap_or(FileContent::Loading);
        session.focused = Some(FocusedFile {
            request,
            path,
            content,
            load: Some(load),
        });
        let owner = session.panel.entity_id();
        self.clear_picker_notices(owner);
        self.last_cursor_space = None;
        self.sync(window, cx);
    }

    /// Restore directory browsing after an unmodified Escape or Vim close request.
    pub(super) fn leave_file_preview(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.file_picker.as_mut().expect("active picker").focused = None;
        self.held_close_key = Some(key.into());
        self.last_cursor_space = None;
        self.sync(window, cx);
    }

    /// Handle a native key in the focused preview, leaving text entry to native IME.
    pub(super) fn focused_file_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let area = self.file_picker_layout().preview_editor_area();
        let session = self.file_picker.as_mut().expect("active picker");
        if session.operation {
            return true;
        }
        let file = session.focused.as_mut().expect("active preview");
        let key = &event.keystroke;
        let FileContent::Text { editor, .. } = &mut file.content else {
            return true;
        };
        if !editor.composition().is_empty()
            && !(cfg!(windows)
                && editor.vim().awaits_literal_argument()
                && key.key == "escape"
                && !key.modifiers.modified())
        {
            return false;
        }
        let before = editor.register().yank_revision();
        let directory = file.path.parent().unwrap_or_else(|| Path::new("."));
        let Some(result) = editor.grammar_input(key, area, &self.spacing, directory) else {
            return false;
        };
        if editor.register().yank_revision() != before {
            cx.write_to_clipboard(ClipboardItem::new_string(editor.register().text.clone()));
        }
        self.finish_focused_file_action(
            result.edit.action,
            &key.key,
            [
                result
                    .view_top
                    .map_or(ScrollInput::Reveal, ScrollInput::PositionWithTail),
                result
                    .view_left
                    .map_or(ScrollInput::Reveal, ScrollInput::PositionWithTail),
            ],
            window,
            cx,
        );
        true
    }

    /// Dispatch an `action` from a focused preview, including one returned by asynchronous replay.
    pub(in crate::grid::workspace) fn finish_focused_file_action(
        &mut self,
        action: Action,
        close_key: &str,
        [rows, columns]: [ScrollInput; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let warning = match action {
            Action::Close(_) | Action::QuitAll(_) => {
                self.vim_destination("picker.back", serde_json::json!({}), window, cx);
                if self
                    .file_picker
                    .as_ref()
                    .is_some_and(|s| !s.previewing_file())
                {
                    self.held_close_key = Some(close_key.into());
                }
                return;
            }
            Action::Open(name) | Action::OpenFile(name, None) => {
                self.vim_destination(
                    "picker.accept",
                    serde_json::json!({"path":name}),
                    window,
                    cx,
                );
                return;
            }
            Action::None => self
                .file_picker
                .as_ref()
                .and_then(PickerSession::focused_editor)
                .is_some_and(|editor| {
                    editor.vim().message == i18n::text("editor.read_only_preview")
                }),
            Action::SyntaxSelection => {
                self.request_syntax_selection(true, window, cx);
                return;
            }
            Action::Sleep(seconds) => {
                self.sleep_editor(seconds, window, cx);
                return;
            }
            Action::WindowExtras(nanobug::vim::WindowCommand::Sleep {
                duration,
                hide_caret,
            }) => {
                self.sleep_editor_for(duration, hide_caret, window, cx);
                return;
            }
            Action::CommandWindow(_)
            | Action::Help(_)
            | Action::HelpTags { .. }
            | Action::CheckHealth(_)
            | Action::QuitWithCode(_)
            | Action::Restart { .. }
            | Action::VimMenu { .. }
            | Action::VimInfo { .. }
            | Action::TerminalOpen(_)
            | Action::Save(_)
            | Action::WriteFile { .. }
            | Action::SaveAs { .. }
            | Action::ReadFile { .. }
            | Action::WriteAll
            | Action::WriteQuitAll
            | Action::SaveVimConfig
            | Action::ListBuffers
            | Action::SelectBuffer(_)
            | Action::NavigateBuffer { .. }
            | Action::DeleteBuffer { .. }
            | Action::WindowCommand { .. }
            | Action::OpenFile(_, Some(_))
            | Action::LineEdit(_)
            | Action::JumpHistory { .. }
            | Action::ShowListing(_)
            | Action::ShowStyledListing(_)
            | Action::RedirectFile { .. }
            | Action::RedirectClipboard { .. }
            | Action::EditableListing(_)
            | Action::IncludeSplit { .. }
            | Action::Files(_)
            | Action::BufferLifecycle(_)
            | Action::SessionExport(_)
            | Action::Recovery(_)
            | Action::Sign(_)
            | Action::Filetype(_)
            | Action::LanguageServer { .. }
            | Action::UndoFile { .. }
            | Action::WindowModified { .. }
            | Action::ExState { .. }
            | Action::MessageModified { .. }
            | Action::WindowExtras(_)
            | Action::Shell(_)
            | Action::RegisterEx(_)
            | Action::ExPipeline(_)
            | Action::UserEx { .. }
            | Action::Autocmd { .. }
            | Action::NoAutocmd(_)
            | Action::ClipboardEx
            | Action::DeleteNumberedMarks(_)
            | Action::FinishSource
            | Action::ListScripts
            | Action::EditSourcedScript { .. }
            | Action::Source { .. }
            | Action::Runtime { .. }
            | Action::RunBatch { .. }
            | Action::UndoBatch
            | Action::AlternateBuffer(_)
            | Action::OpenFileMark { .. }
            | Action::OpenExternal(_)
            | Action::TabNavigate(_, _)
            | Action::TabEndpoint(_)
            | Action::TabMove(_)
            | Action::ListTabs
            | Action::TabNew(_)
            | Action::TabClose
            | Action::TabOnly
            | Action::Only
            | Action::EmptyBuffer
            | Action::EmptySplit(_)
            | Action::CloseWindow(_)
            | Action::Arguments { .. }
            | Action::PreviewOpen(_)
            | Action::PreviewClose
            | Action::Split { .. }
            | Action::SaveClose
            | Action::BracketBuffer { .. }
            | Action::BracketDiagnostic { .. }
            | Action::Filter { .. }
            | Action::Format(_)
            | Action::LanguageProfile { .. }
            | Action::CancelFormat
            | Action::UndoPlugin
            | Action::PluginComplete
            | Action::InsertCandidates { .. }
            | Action::PluginDiagnose
            | Action::Quickfix { .. }
            | Action::FilterList { .. }
            | Action::ExportDiagnostics(_)
            | Action::PluginDefinition
            | Action::PluginHover
            | Action::PluginOutline
            | Action::PluginFold
            | Action::PluginCommand(_)
            | Action::ManageProjectTrust
            | Action::Appearance(_, _) => true,
        };
        if warning {
            self.show_picker_message(
                MessageLevel::Warning,
                i18n::text("editor.read_only_preview").into(),
                window,
                cx,
            );
        }
        self.repaint([ScrollInput::Advance, rows, columns], window, cx);
    }

    /// Scroll the read-only editor with the same inputs and caret animation as the main pane.
    pub(in crate::grid::workspace) fn advance_file_preview(
        &mut self,
        inputs: [ScrollInput; 2],
        cx: &mut Context<Self>,
    ) -> bool {
        let area = self.file_picker_layout().preview_editor_area();
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let Some(editor) = self
            .file_picker
            .as_mut()
            .and_then(PickerSession::focused_editor_mut)
        else {
            return false;
        };
        let (changed, rows, columns) = editor.track_view(area, true, &self.spacing, inputs, now);
        if self.last_cursor_space == Some(CursorSpace::FilePreviewText) {
            let editor = self
                .file_picker
                .as_ref()
                .and_then(PickerSession::focused_editor)
                .expect("preview editor");
            let buffer = editor.buffer();
            self.follow_cursor_scroll(
                buffer.scroll.y(),
                rows,
                Some((buffer.scroll.x(), columns)),
                cx,
            );
        }
        changed
    }

    /// Resolve the preview's document or command caret within the picker.
    pub(in crate::grid::workspace) fn file_preview_caret(
        &self,
        editor: &EditorWindow,
    ) -> (f32, f32, f32, bool, bool) {
        if matches!(editor.vim().mode, Mode::Command | Mode::Search) {
            let slot = &self
                .file_picker
                .as_ref()
                .expect("active preview")
                .command_slot;
            let units = self
                .spacing
                .fitting_cells(&editor.command_caret_text(), slot.len() * UNITS_PER_COLUMN)
                .last()
                .map_or(0, |cell| cell.end);
            let (x, y) = self
                .footer_caret_position(slot.start as f32 + units as f32 / UNITS_PER_COLUMN as f32);
            return (x, y, 1., true, true);
        }
        editor.body_caret(
            self.file_picker_layout().preview_editor_area(),
            &self.spacing,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{FontId, NoopTextSystem};
    use std::sync::Arc;

    /// A provider with one action and a changing grid frame.
    struct Pages {
        page: usize,
        actions: [PreviewShortcut; 1],
    }

    impl PluginPreview for Pages {
        fn frame(&self, columns: usize, rows: usize, _: &TextSpacing) -> Frame {
            let mut frame = Frame::new(columns, rows);
            frame.text(0, 0, &self.page.to_string(), TEXT, columns);
            frame
        }

        fn shortcuts(&self) -> &[PreviewShortcut] {
            &self.actions
        }

        fn activate(&mut self, id: &str) -> bool {
            if id != "pages.next" {
                return false;
            }
            self.page += 1;
            true
        }
    }

    /// A binary file delegates both its rendering and its operation to the registered provider.
    #[test]
    fn binary_preview_uses_the_providers_action_and_frame() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.glb");
        std::fs::write(&path, b"glTF\0").unwrap();
        let provider = FilePreviewProvider(Arc::new(|path| {
            assert_eq!(path.extension().unwrap(), "glb");
            Ok(Some(Box::new(Pages {
                page: 1,
                actions: [PreviewShortcut {
                    id: "pages.next".into(),
                    action: "Next page".into(),
                    key: "Space".into(),
                }],
            })))
        }));
        let LoadedFile::Plugin(mut preview) = LoadedFile::read(&path, Some(provider), None) else {
            panic!("expected provider preview");
        };
        assert_eq!(preview.shortcuts()[0].key, "Space");
        let spacing = TextSpacing::new(Arc::new(NoopTextSystem::new()), FontId(0), 16., 9.);
        let before = preview.frame(20, 5, &spacing);
        assert!(!preview.activate("space"));
        assert!(preview.activate("pages.next"));
        assert!(before != preview.frame(20, 5, &spacing));
        assert_eq!(std::fs::read(&path).unwrap(), b"glTF\0");
        assert!(matches!(
            LoadedFile::read(&path, None, None),
            LoadedFile::Unavailable(None)
        ));
    }
}
