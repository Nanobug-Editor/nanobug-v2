//! Translate native editor keys and apply edits through the window's active Vim model.

use super::{Buffer, EditorWindow, wrap};
use crate::{
    grid::render::Rect,
    ui::{
        keys::normal_character,
        text::{TextSpacing, UNITS_PER_COLUMN},
    },
};
use gpui::Keystroke;
use nanobug::shortcuts::vim::normal;
use nanobug::vim::{
    Action, EditorCommand, HorizontalScroll, Mode, PlainMotion, Register, ScreenMotionResolver, Vim,
};
use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Normal-mode commands that can complete behind the help popup without taking its input.
const HELP_CHORDS: &[&str] = &[
    // Motions, searches for existing terms, and scrolling.
    normal::PREV_BIG,
    normal::BIG_END,
    normal::LAST_LINE,
    normal::SCREEN_TOP,
    normal::SCREEN_BOTTOM,
    normal::SCREEN_MIDDLE,
    normal::REVERSE_SEARCH,
    normal::NEXT_BIG,
    normal::SEARCH_WORD_BACK,
    normal::LINE_END,
    normal::MATCH_PAIR,
    normal::NONBLANK,
    normal::SEARCH_WORD,
    normal::SENTENCE_BACK,
    normal::SENTENCE_FORWARD,
    normal::PARAGRAPH_BACK,
    normal::PARAGRAPH_FORWARD,
    normal::COUNT_LINE,
    normal::NEXT_LINE,
    normal::COLUMN,
    normal::ARROW_LEFT,
    normal::ARROW_RIGHT,
    normal::ARROW_UP,
    normal::ARROW_DOWN,
    normal::HOME,
    normal::END,
    normal::PAGE_UP,
    normal::PAGE_DOWN,
    normal::NEWER_TAB,
    normal::BACKSPACE,
    normal::ENTER,
    nanobug::shortcuts::vim::insert::BREAK_LINE,
    normal::BACK_PAGE,
    normal::HALF_DOWN,
    normal::SCROLL_DOWN,
    normal::FORWARD_PAGE,
    normal::NEWER,
    normal::OLDER,
    normal::HALF_UP,
    normal::SCROLL_UP,
    // Complete buffer edits, including repeat substitution and redo.
    normal::DELETE_TAIL,
    normal::JOIN,
    normal::PUT_BEFORE,
    normal::UNDO_LINE,
    normal::DELETE_PREV,
    normal::YANK_TAIL,
    normal::TOGGLE_CASE,
    normal::REPEAT_SUBSTITUTION,
    normal::DELETE_KEY,
    normal::INCREMENT,
    normal::REDO,
    normal::DECREMENT,
];

/// Effects returned to the workspace after a document operation.
pub(in crate::grid) struct EditResult {
    /// Filesystem or window action requested by Vim.
    pub action: Action,
    /// Personal dictionary updates made by this exact input, including scripts.
    pub spelling: Vec<nanobug::vim::SpellingChange>,
    /// Modified file whose manager transfer history must be invalidated.
    pub changed_path: Option<PathBuf>,
}

/// A consumed native key and the status-line behavior of that operation.
pub(in crate::grid) struct NativeKeyResult {
    /// Document edit and external action to dispatch.
    pub edit: EditResult,
    /// Page navigation retains operation feedback; ordinary editing clears it.
    pub clear_status: bool,
    /// Explicit first display row requested by a modal viewport command.
    pub view_top: Option<usize>,
    /// Explicit first measured column requested by a modal viewport command.
    pub view_left: Option<usize>,
}

impl Buffer {
    /// Run a Vim input operation and report the path when it modifies the buffer.
    fn apply_input(&mut self, input: impl FnOnce(&mut Self) -> Action) -> EditResult {
        self.refresh_shared_document();
        self.vim
            .route_line_edits(self.policy.0 == nanobug::view::ViewContext::Editor);
        let before = self.vim.doc.revision;
        let action = input(self);
        let changed =
            self.vim.doc.revision != before && !self.vim.doc.metadata_revised_since(before);
        self.refresh_markdown_folds();
        if changed {
            self.vim.acknowledge_ex_options_editor_edit();
        }
        let changed_path = changed.then(|| self.vim.doc.path.clone()).flatten();
        EditResult {
            action,
            spelling: self.vim.take_spelling_changes(),
            changed_path,
        }
    }
}

impl EditorWindow {
    /// Set the native text field's Normal-mode policy, cancelling any old operator/count prefix.
    pub(in crate::grid) fn set_normal_navigation(&mut self, enabled: bool) {
        if enabled && !self.normal_navigation && self.vim().mode == Mode::Normal {
            self.buffers[self.active].vim.cancel_pending();
        }
        self.normal_navigation = enabled;
    }

    /// Supply plugin-provided candidates for the active buffer's native Ex prompt.
    pub(in crate::grid) fn set_language_completion(
        &mut self,
        servers: Vec<String>,
        filetypes: Vec<String>,
    ) {
        self.buffers[self.active]
            .vim
            .set_language_completion(servers, filetypes);
    }

    /// Execute a menu `path` through this pane's input, using its `area` and `spacing` for wrapped motions.
    pub(in crate::grid) fn activate_vim_menu(
        &mut self,
        path: &[String],
        area: Rect,
        spacing: &TextSpacing,
    ) -> EditResult {
        let width = self.text_area(area).w;
        let wrapped = self.visual_rows(width, spacing).is_wrapped();
        let buffer = &mut self.buffers[self.active];
        buffer.apply_input(|buffer| {
            if wrapped {
                let mut resolve = wrap::motion_resolver(
                    &buffer.wraps,
                    &buffer.markdown_source,
                    width,
                    spacing,
                    &self.composition.text,
                );
                buffer
                    .vim
                    .activate_menu(&mut self.register, path, &mut resolve)
            } else {
                buffer
                    .vim
                    .activate_menu(&mut self.register, path, &mut |_, _, _, _| None)
            }
        })
    }

    /// Resolve a pending language table prefix after the input timeout.
    pub(in crate::grid) fn finish_mapping_timeout(
        &mut self,
        area: Rect,
        spacing: &TextSpacing,
    ) -> EditResult {
        let width = self.text_area(area).w;
        let wrapped = self.visual_rows(width, spacing).is_wrapped();
        let buffer = &mut self.buffers[self.active];
        buffer.apply_input(|buffer| {
            if wrapped {
                let mut resolve = wrap::motion_resolver(
                    &buffer.wraps,
                    &buffer.markdown_source,
                    width,
                    spacing,
                    &self.composition.text,
                );
                buffer
                    .vim
                    .finish_mapping_timeout(&mut self.register, &mut resolve)
            } else {
                buffer
                    .vim
                    .finish_mapping_timeout(&mut self.register, &mut |_, _, _, _| None)
            }
        })
    }

    /// Resume Vim playback after a sleep using the measured rows of `area` and `spacing`.
    pub(in crate::grid) fn resume_sleep(
        &mut self,
        area: Rect,
        spacing: &TextSpacing,
    ) -> EditResult {
        let width = self.text_area(area).w;
        let wrapped = self.visual_rows(width, spacing).is_wrapped();
        let buffer = &mut self.buffers[self.active];
        buffer.apply_input(|buffer| {
            if wrapped {
                let mut resolve = wrap::motion_resolver(
                    &buffer.wraps,
                    &buffer.markdown_source,
                    width,
                    spacing,
                    &self.composition.text,
                );
                buffer.vim.resume_sleep(&mut self.register, &mut resolve)
            } else {
                buffer
                    .vim
                    .resume_sleep(&mut self.register, &mut |_, _, _, _| None)
            }
        })
    }

    /// Apply parser `nodes` for `version` and resume playback using this pane's measured rows.
    pub(in crate::grid) fn apply_syntax_selection(
        &mut self,
        version: (u64, u64),
        nodes: Arc<[Range<usize>]>,
        area: Rect,
        spacing: &TextSpacing,
    ) -> EditResult {
        let width = self.text_area(area).w;
        let wrapped = self.visual_rows(width, spacing).is_wrapped();
        let buffer = &mut self.buffers[self.active];
        buffer.apply_input(|buffer| {
            if wrapped {
                let mut resolve = wrap::motion_resolver(
                    &buffer.wraps,
                    &buffer.markdown_source,
                    width,
                    spacing,
                    &self.composition.text,
                );
                buffer.vim.apply_syntax_selection_with_screen_rows(
                    version,
                    nodes,
                    &mut self.register,
                    &mut resolve,
                )
            } else {
                buffer
                    .vim
                    .apply_syntax_selection(version, nodes, &mut self.register)
            }
        })
    }

    /// Apply `input` to the current buffer and report any changed path without running host actions.
    pub(in crate::grid) fn edit(
        &mut self,
        input: impl FnOnce(&mut Vim, &mut Register) -> Action,
    ) -> EditResult {
        self.edit_buffer(self.active, input)
    }

    /// Apply `input` to retained buffer `index` and report the same effects as active input.
    pub(in crate::grid) fn edit_buffer(
        &mut self,
        index: usize,
        input: impl FnOnce(&mut Vim, &mut Register) -> Action,
    ) -> EditResult {
        self.buffers[index].apply_input(|buffer| input(&mut buffer.vim, &mut self.register))
    }

    /// Leave modifier chords from a language input table with its owner.
    pub(in crate::grid) fn wants_language_chord(&self, keystroke: &Keystroke) -> bool {
        self.native_language_key(keystroke).is_some()
    }

    /// Match a physical chord while leaving printable text in input modes to native IME.
    fn native_language_key(&self, keystroke: &Keystroke) -> Option<String> {
        let key = Self::language_key_token(keystroke, self.vim().accepts_text())?;
        self.vim()
            .accepts_language_chord(&key, &self.register)
            .then_some(key)
    }

    /// Leave printable text to native IME. Only a language table can claim this chord.
    fn language_key_token(keystroke: &Keystroke, accepts_text: bool) -> Option<String> {
        let raw = keystroke.key.as_str();
        let modifiers = keystroke.modifiers;
        if modifiers.platform || modifiers.function {
            return None;
        }
        let named = match raw {
            "escape" => Some("Escape"),
            "enter" => Some("Enter"),
            "backspace" => Some("Backspace"),
            "insert" => Some("Insert"),
            "delete" => Some("Delete"),
            "tab" => Some("Tab"),
            "left" => Some("Left"),
            "right" => Some("Right"),
            "up" => Some("Up"),
            "down" => Some("Down"),
            "home" => Some("Home"),
            "end" => Some("End"),
            "pageup" => Some("PageUp"),
            "pagedown" => Some("PageDown"),
            _ => None,
        };
        let mut prefix = String::new();
        if modifiers.control {
            prefix.push_str("Ctrl+");
        }
        if modifiers.alt {
            prefix.push_str("Alt+");
        }
        let symbolic = named.map(str::to_owned).or_else(|| {
            raw.strip_prefix('f')
                .and_then(|n| n.parse::<u8>().ok())
                .filter(|n| (1..=24).contains(n))
                .map(|n| format!("F{n}"))
        });
        let key = if let Some(symbolic) = symbolic {
            if modifiers.shift {
                prefix.push_str("Shift+");
            }
            format!("{prefix}{symbolic}")
        } else if modifiers.control && !modifiers.alt && matches!(raw, "6" | "^") {
            "Ctrl+6".into()
        } else if modifiers.control && !modifiers.alt && !modifiers.shift {
            match raw {
                "i" => "Tab".into(),
                "m" => "Enter".into(),
                "[" => "Escape".into(),
                "space" => "Ctrl+space".into(),
                _ if raw.len() == 1 => format!("Ctrl+{raw}"),
                _ => return None,
            }
        } else {
            if prefix.is_empty() && accepts_text {
                return None;
            }
            if modifiers.control && !modifiers.alt && modifiers.shift {
                prefix.push_str("Shift+");
            }
            let mut character_key = keystroke.clone();
            character_key.modifiers.control = false;
            character_key.modifiers.alt = false;
            let character = normal_character(&character_key)?;
            format!("{prefix}{character}")
        };
        Some(key)
    }

    /// A missing binding must never invoke a second table of editing operations.
    pub(in crate::grid) fn accepts_grammar(&self, keystroke: &Keystroke) -> bool {
        let vim = self.vim();
        if vim.is_plain() {
            return false;
        }
        if self.wants_language_chord(keystroke)
            || vim.awaits_literal_argument()
            || vim.awaits_recording_register()
            || matches!(vim.command_position(), "argument" | "confirm")
        {
            return true;
        }
        let Ok(stroke) = crate::ui::keys::stroke(keystroke) else {
            return false;
        };
        let key = stroke.as_str();
        if vim.awaiting_key() && matches!(key, "Escape" | "Ctrl+[" | "Ctrl+c") {
            return true;
        }
        match vim.command_position() {
            "command" | "operator" => {
                vim.consumes_count_key(key) || matches!(key.as_bytes(), [b'1'..=b'9'])
            }
            "z" => matches!(key.as_bytes(), [b'0'..=b'9']),
            "select" => stroke.printable(),
            _ => false,
        }
    }

    /// Forward only outstanding syntax and literal arguments after keymap resolution.
    pub(in crate::grid) fn grammar_input(
        &mut self,
        keystroke: &Keystroke,
        area: Rect,
        spacing: &TextSpacing,
        directory: &Path,
    ) -> Option<NativeKeyResult> {
        if !self.accepts_grammar(keystroke) {
            return None;
        }
        self.key(keystroke, area, spacing, directory, false)
    }

    /// Handle native `keystroke` in `area` with its measured text `spacing`.
    /// Printable text for editing and literal arguments uses native IME.
    /// Resolve file completion relative to `directory`.
    /// The result includes explicit viewport placements.
    /// With `help_chord`, accept complete Normal-mode commands.
    pub(in crate::grid) fn key(
        &mut self,
        keystroke: &Keystroke,
        area: Rect,
        spacing: &TextSpacing,
        directory: &Path,
        help_chord: bool,
    ) -> Option<NativeKeyResult> {
        let raw = keystroke.key.as_str();
        let modifiers = keystroke.modifiers;
        let character = normal_character(keystroke);
        let navigation = self.normal_navigation && self.vim().mode == Mode::Normal;
        if navigation && self.vim().awaiting_key() {
            self.buffers[self.active].vim.cancel_pending();
        }
        let mapped_chord = if navigation {
            None
        } else {
            self.native_language_key(keystroke)
        };
        let mapped = mapped_chord.is_some();
        if help_chord && mapped {
            return None;
        }
        let prompt = matches!(self.vim().mode, Mode::Command | Mode::Search);
        let shifted_literal = self.vim().mode.accepts_text()
            && modifiers.shift
            && modifiers.control
            && matches!(raw, "v" | "q" | "2" | "@");
        if mapped_chord.is_none()
            && (modifiers.alt
                || modifiers.function
                || modifiers.shift
                    && (modifiers.control || modifiers.platform)
                    && !(modifiers.control && matches!(raw, "6" | "^"))
                    && !shifted_literal)
        {
            return None;
        }
        let key = if let Some(key) = mapped_chord {
            key
        } else if modifiers.control || modifiers.platform {
            match raw {
                "v" if shifted_literal => "Ctrl+Shift+v".into(),
                "q" if shifted_literal => "Ctrl+Shift+q".into(),
                "2" | "@" if shifted_literal => "Ctrl+@".into(),
                "left" if prompt => "Ctrl+Left".into(),
                "right" if prompt => "Ctrl+Right".into(),
                _ => format!("Ctrl+{raw}"),
            }
        } else {
            match crate::ui::keys::chord(keystroke).as_ref() {
                normal::SHIFT_ENTER if !self.vim().accepts_text() => normal::PAGE_DOWN.into(),
                normal::SHIFT_UP if !self.vim().mode.is_insert() => normal::PAGE_UP.into(),
                normal::SHIFT_DOWN if !self.vim().mode.is_insert() => normal::PAGE_DOWN.into(),
                _ => match raw {
                    "escape" => "Escape".into(),
                    "enter" => "Enter".into(),
                    "backspace" => "Backspace".into(),
                    "insert" if !modifiers.shift => "Insert".into(),
                    "delete" => "Delete".into(),
                    "tab" if modifiers.shift && self.vim().mode == Mode::Command => {
                        "Shift+Tab".into()
                    }
                    "tab" => "Tab".into(),
                    "left" if modifiers.shift && prompt => "Shift+Left".into(),
                    "right" if modifiers.shift && prompt => "Shift+Right".into(),
                    "left" if modifiers.shift && !self.vim().accepts_text() => "Shift+Left".into(),
                    "right" if modifiers.shift && !self.vim().accepts_text() => {
                        "Shift+Right".into()
                    }
                    "left" => "Left".into(),
                    "right" => "Right".into(),
                    "up" => "Up".into(),
                    "down" => "Down".into(),
                    "home" => "Home".into(),
                    "end" => "End".into(),
                    "pageup" => "PageUp".into(),
                    "pagedown" => "PageDown".into(),
                    key if key
                        .strip_prefix('f')
                        .and_then(|n| n.parse::<u8>().ok())
                        .is_some_and(|n| (1..=24).contains(&n)) =>
                    {
                        key.to_ascii_uppercase()
                    }
                    _ if !self.vim().accepts_text() => character?,
                    _ => return None,
                },
            }
        };
        let vim = self.vim();
        // A deleted host binding must not fall through to the standalone Vim key table.
        if !mapped
            && vim.mode == Mode::Normal
            && !vim.awaiting_key()
            && matches!(key.as_str(), "Ctrl+6" | "Ctrl+^" | "Ctrl+tab" | "Ctrl+Tab")
        {
            return None;
        }
        if help_chord
            && (vim.mode != Mode::Normal
                || vim.awaiting_key()
                || !HELP_CHORDS.contains(&key.as_str()))
        {
            return None;
        }
        let page = (!mapped
            && matches!(
                key.as_str(),
                normal::FORWARD_PAGE | normal::BACK_PAGE | normal::PAGE_UP | normal::PAGE_DOWN
            ))
        .then_some(key.as_str());
        Some(
            self.apply_editor_input(area, spacing, directory, page, |vim, register, resolve| {
                if navigation {
                    vim.navigation_key(&key, register, resolve)
                } else {
                    vim.key_with_screen_rows(&key, register, resolve)
                }
            }),
        )
    }

    pub(in crate::grid) fn execute_vim_command(
        &mut self,
        command: EditorCommand,
        area: Rect,
        spacing: &TextSpacing,
        directory: &Path,
    ) -> NativeKeyResult {
        self.apply_editor_input(
            area,
            spacing,
            directory,
            command.page_motion(),
            |vim, register, resolve| vim.execute_command(command, register, resolve),
        )
    }

    pub(in crate::grid) fn move_plain(
        &mut self,
        motion: PlainMotion,
        extend: bool,
        area: Rect,
        spacing: &TextSpacing,
        directory: &Path,
    ) -> NativeKeyResult {
        self.apply_editor_input(area, spacing, directory, None, |vim, _, resolve| {
            vim.move_plain(motion, extend, resolve);
            Action::None
        })
    }

    /// Keep document change tracking and measured viewport behavior identical across input sources.
    fn apply_editor_input(
        &mut self,
        area: Rect,
        spacing: &TextSpacing,
        directory: &Path,
        page: Option<&str>,
        apply: impl FnOnce(&mut Vim, &mut Register, &mut ScreenMotionResolver<'_>) -> Action,
    ) -> NativeKeyResult {
        let body = self.text_area(area);
        let width = body.w;
        let (wrapped, has_continuations, physical_top) = {
            let rows = self.visual_rows(width, spacing);
            let buffer = self.buffer();
            let top = buffer.scroll.y().target();
            let physical_top = if rows.is_wrapped() || self.native_presentation.is_some() {
                let row = rows.nearest_row(top.min(rows.len().saturating_sub(1)));
                row.map_or(0, |row| buffer.vim.doc.display_row(row.line))
            } else {
                top
            };
            let has_continuations = (rows.is_wrapped() || self.native_presentation.is_some())
                && rows.len() > buffer.vim.doc.display_rows();
            (rows.is_wrapped(), has_continuations, physical_top)
        };
        // Recorded keys replay in Vim's physical viewport, so use that same path while recording.
        if has_continuations
            && !self.register.is_recording_macro()
            && let Some(key) = page
            && let Some(input) = self.page_wrapped(key, body, spacing)
        {
            return input;
        }
        let alternate_path = self.alternate_path().map(std::path::Path::to_owned);
        let buffer = &mut self.buffers[self.active];
        buffer.vim.set_view(physical_top, Self::body(area).h);
        let left = buffer.scroll.x().target();
        buffer.vim.set_view_width(left, width);
        buffer.vim.set_completion_directory(directory);
        buffer.vim.set_alternate_file(alternate_path);
        let edit = buffer.apply_input(|buffer| {
            if wrapped {
                let mut resolve = wrap::motion_resolver(
                    &buffer.wraps,
                    &buffer.markdown_source,
                    width,
                    spacing,
                    &self.composition.text,
                );
                apply(&mut buffer.vim, &mut self.register, &mut resolve)
            } else {
                apply(&mut buffer.vim, &mut self.register, &mut |_, _, _, _| None)
            }
        });
        let buffer = &mut self.buffers[self.active];
        let view_left = buffer
            .vim
            .take_horizontal_scroll()
            .map(|horizontal| match horizontal {
                HorizontalScroll::Position(left) => left,
                HorizontalScroll::CursorLeft | HorizontalScroll::CursorRight => {
                    let row = buffer.cursor_row();
                    let (line, _) = buffer.displayed_line(row, "");
                    let span = buffer.caret_span(row, &line, spacing);
                    if horizontal == HorizontalScroll::CursorLeft {
                        span.start / UNITS_PER_COLUMN
                    } else {
                        span.end.div_ceil(UNITS_PER_COLUMN).saturating_sub(width)
                    }
                }
            });
        let view_top = buffer.vim.take_view_top();
        self.refresh_native_folds();
        let view_top = if wrapped || self.native_presentation.is_some() {
            view_top.map(|top| {
                let rows = self.visual_rows(width, spacing);
                rows.first_row(self.vim().doc.document_row(top))
            })
        } else {
            view_top
        };
        NativeKeyResult {
            edit,
            clear_status: !matches!(page, Some(normal::PAGE_UP | normal::PAGE_DOWN)),
            view_top,
            view_left,
        }
    }

    /// 在软折行或原生对齐投影的显示行上分页；未完成命令与输入法交给普通按键路径。
    fn page_wrapped(
        &mut self,
        key: &str,
        body: Rect,
        spacing: &TextSpacing,
    ) -> Option<NativeKeyResult> {
        let page_key = matches!(key, normal::PAGE_UP | normal::PAGE_DOWN);
        let projection = self
            .native_presentation
            .as_ref()
            .map(|view| view.rows.clone());
        let buffer = &mut self.buffers[self.active];
        let count = if buffer.vim.mode.is_insert() {
            if !page_key || buffer.vim.awaiting_key() || !self.composition.is_empty() {
                return None;
            }
            1
        } else {
            buffer.vim.take_window_count()?.unwrap_or(1)
        };
        let (top, offset) = {
            let rows = match projection {
                Some(rows) => wrap::VisualRows::projected(&buffer.vim.doc, rows),
                None => buffer.measure_visual_rows(body.w, spacing, &self.composition.text),
            };
            let last = rows.len().saturating_sub(1);
            let (row, span) = buffer.visual_caret(&rows, spacing, &self.composition.text);
            let (top, next) = Vim::page_scroll(
                buffer.scroll.y().target().min(last),
                body.h,
                last,
                row,
                count,
                matches!(key, normal::FORWARD_PAGE | normal::PAGE_DOWN),
            );
            let offset = rows.nearest_row(next).filter(|_| next != row).map(|row| {
                let x = span.start as f64 / UNITS_PER_COLUMN as f64;
                buffer.offset_in_visual_row(row, x, spacing, &self.composition.text)
            });
            (top, offset)
        };
        if let Some(offset) = offset {
            buffer.vim.set_cursor(offset);
        }
        Some(NativeKeyResult {
            edit: EditResult {
                spelling: Vec::new(),
                action: Action::None,
                changed_path: None,
            },
            clear_status: !page_key,
            view_top: Some(top),
            view_left: None,
        })
    }
}
