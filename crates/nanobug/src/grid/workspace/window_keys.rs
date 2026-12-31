//! Parse Ctrl+w sequences and apply them to the current tab's retained panes.

mod commands;
mod dividers;
mod keys;
pub(super) use commands::{accepts_count, register_commands, split_id};
pub(super) use keys::default_bindings;

#[cfg(all(test, windows))]
use super::projects::SplitDocument;
use super::{Workspace, layout::Focus, projects::Project};
#[cfg(all(test, windows))]
use gpui::KeyDownEvent;
#[cfg(test)]
use gpui::Keystroke;
use gpui::{Context, Window};
use nanobug::i18n;
use std::path::Path;

/// Window commands accept counts on either side of a shortcut prefix.
#[derive(Default)]
pub(super) struct WindowSequence {
    /// Numeric prefix captured from the pane.
    pub(super) before: Option<usize>,
    /// Numeric continuation collected before a subcommand.
    after: Option<usize>,
    /// Count inherited on entry to each nested group that edited it.
    parents: Vec<(usize, Option<usize>)>,
}

impl WindowSequence {
    /// Multiply counts on both sides of the prefix, or return the one given.
    pub(super) fn count(&self) -> Option<usize> {
        match (self.before, self.after) {
            (Some(before), Some(after)) => Some(before.saturating_mul(after)),
            (before, after) => before.or(after),
        }
    }

    /// Update a post-prefix count from `key` when it is a digit or Delete.
    pub(super) fn edit_count(&mut self, key: &str, depth: usize) -> bool {
        let previous = self.after;
        if let [digit @ b'0'..=b'9'] = key.as_bytes()
            && (*digit != b'0' || self.after.is_some())
        {
            self.after =
                Some((self.after.unwrap_or(0) * 10 + usize::from(*digit - b'0')).min(9999));
        } else if key.eq_ignore_ascii_case("delete")
            && let Some(count) = self.after
        {
            self.after = (count >= 10).then_some(count / 10);
        } else {
            return false;
        }
        // Multiple digits or Delete at the same depth share one undo point.
        // Leaving the first level ends the entire sequence.
        if depth > 1 && self.parents.last().is_none_or(|(level, _)| *level < depth) {
            self.parents.push((depth, previous));
        }
        true
    }

    pub(super) fn back_to(&mut self, depth: usize) {
        while let Some(&(level, previous)) = self.parents.last()
            && level > depth
        {
            self.after = previous;
            self.parents.pop();
        }
    }
}

/// Effect of a recognized window command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowCommand {
    /// Move to an adjacent pane along the requested direction.
    Direction(&'static str),
    /// Cycle toward the next or previous pane, or focus a numbered pane.
    Cycle { reverse: bool },
    /// Focus the first or last visible pane.
    Edge(bool),
    /// Restore the last focused visible pane.
    Previous,
    /// Open a second editor along the requested split axis.
    Split { stacked: bool },
    /// Open an untitled buffer in a new horizontal split.
    SplitEmpty,
    /// Open the file under the caret in a horizontal split, optionally using its line number.
    SplitFile { line: bool },
    /// Fork the previous or numbered buffer into a horizontal split.
    SplitAlternate,
    /// Jump to an identifier or a macro definition in this buffer or a local include in a new split.
    SplitInclude { defines: bool },
    /// Focus the current tabpage's dedicated preview split.
    PreviewFocus,
    /// Close the current tabpage's dedicated preview split.
    PreviewClose,
    /// Transfer the active editor and its buffers to a new tabpage.
    MoveToTab,
    /// Close an optionally numbered pane, or quit when the last one is closed.
    Close { quit: bool },
    /// Close the other pane and keep an optionally numbered pane.
    Only,
    /// Shift the pane order and keep the current focus, optionally towards the leading edge.
    Rotate { reverse: bool },
    /// Exchange panes and focus the occupant of the old location.
    Exchange,
    /// Move the focused pane to an edge and align the split to that edge.
    Move { stacked: bool, first: bool },
    /// Adjust or set the size of the focused pane along an axis.
    Resize { stacked: bool, amount: Resize },
    /// Set the visible panes to equal sizes along their shared axis.
    Equalize,
    /// Navigate to the next, previous, or last accessed tab.
    Tab(i32),
    /// Open the file under the cursor in a separate editor-only tab.
    OpenFile { line: bool },
    /// Show the current buffer's diagnostics for the entire caret line.
    Diagnostic,
    /// Wait for a second subcommand key.
    TabPrefix,
}

/// Size adjustment relative to the focused pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resize {
    /// Add the count to the current size.
    Grow,
    /// Subtract the count from the current size.
    Shrink,
    /// Set the size to the count, or the largest allowed size when omitted.
    Set,
}

/// One displayed row of equivalent commands, a translation, and a shared handler.
struct Binding {
    /// Native defaults and literal Ex aliases.
    keys: &'static [&'static str],
    /// Translation key for the command's description.
    caption: &'static str,
    /// Effect used by the dispatcher.
    action: WindowCommand,
}

/// Prefix table used by both dispatch and the localized hint.
const WINDOW_BINDINGS: &[Binding] = &[
    Binding {
        keys: &["s", "S"],
        caption: "vim_window.split_stacked",
        action: WindowCommand::Split { stacked: true },
    },
    Binding {
        keys: &["v"],
        caption: "vim_window.split_side_by_side",
        action: WindowCommand::Split { stacked: false },
    },
    Binding {
        keys: &["n"],
        caption: "vim_window.split_empty",
        action: WindowCommand::SplitEmpty,
    },
    Binding {
        keys: &["f"],
        caption: "vim_window.split_file",
        action: WindowCommand::SplitFile { line: false },
    },
    Binding {
        keys: &["F"],
        caption: "vim_window.split_file_line",
        action: WindowCommand::SplitFile { line: true },
    },
    Binding {
        keys: &["^"],
        caption: "vim_window.split_alternate",
        action: WindowCommand::SplitAlternate,
    },
    Binding {
        keys: &["i", "tab"],
        caption: "vim_window.split_include",
        action: WindowCommand::SplitInclude { defines: false },
    },
    Binding {
        keys: &["ctrl-d"],
        caption: "vim_window.split_define",
        action: WindowCommand::SplitInclude { defines: true },
    },
    Binding {
        keys: &["P"],
        caption: "vim_window.preview_focus",
        action: WindowCommand::PreviewFocus,
    },
    Binding {
        keys: &["z"],
        caption: "vim_window.preview_close",
        action: WindowCommand::PreviewClose,
    },
    Binding {
        keys: &["T"],
        caption: "vim_window.move_to_tab",
        action: WindowCommand::MoveToTab,
    },
    Binding {
        keys: &["h", "left", "backspace"],
        caption: "vim_window.left",
        action: WindowCommand::Direction("h"),
    },
    Binding {
        keys: &["j", "down"],
        caption: "vim_window.down",
        action: WindowCommand::Direction("j"),
    },
    Binding {
        keys: &["k", "up"],
        caption: "vim_window.up",
        action: WindowCommand::Direction("k"),
    },
    Binding {
        keys: &["l", "right"],
        caption: "vim_window.right",
        action: WindowCommand::Direction("l"),
    },
    Binding {
        keys: &["w"],
        caption: "vim_window.cycle",
        action: WindowCommand::Cycle { reverse: false },
    },
    Binding {
        keys: &["W"],
        caption: "vim_window.cycle_reverse",
        action: WindowCommand::Cycle { reverse: true },
    },
    Binding {
        keys: &["t"],
        caption: "vim_window.first",
        action: WindowCommand::Edge(true),
    },
    Binding {
        keys: &["b"],
        caption: "vim_window.last",
        action: WindowCommand::Edge(false),
    },
    Binding {
        keys: &["p"],
        caption: "vim_window.previous",
        action: WindowCommand::Previous,
    },
    Binding {
        keys: &["c"],
        caption: "vim_window.close",
        action: WindowCommand::Close { quit: false },
    },
    Binding {
        keys: &["q"],
        caption: "vim_window.quit",
        action: WindowCommand::Close { quit: true },
    },
    Binding {
        keys: &["o"],
        caption: "vim_window.only",
        action: WindowCommand::Only,
    },
    Binding {
        keys: &["r"],
        caption: "vim_window.rotate",
        action: WindowCommand::Rotate { reverse: false },
    },
    Binding {
        keys: &["R"],
        caption: "vim_window.rotate_reverse",
        action: WindowCommand::Rotate { reverse: true },
    },
    Binding {
        keys: &["x"],
        caption: "vim_window.exchange",
        action: WindowCommand::Exchange,
    },
    Binding {
        keys: &["H"],
        caption: "vim_window.move_left",
        action: WindowCommand::Move {
            stacked: false,
            first: true,
        },
    },
    Binding {
        keys: &["J"],
        caption: "vim_window.move_down",
        action: WindowCommand::Move {
            stacked: true,
            first: false,
        },
    },
    Binding {
        keys: &["K"],
        caption: "vim_window.move_up",
        action: WindowCommand::Move {
            stacked: true,
            first: true,
        },
    },
    Binding {
        keys: &["L"],
        caption: "vim_window.move_right",
        action: WindowCommand::Move {
            stacked: false,
            first: false,
        },
    },
    Binding {
        keys: &["="],
        caption: "vim_window.equalize",
        action: WindowCommand::Equalize,
    },
    Binding {
        keys: &["+"],
        caption: "vim_window.grow_height",
        action: WindowCommand::Resize {
            stacked: true,
            amount: Resize::Grow,
        },
    },
    Binding {
        keys: &["-"],
        caption: "vim_window.shrink_height",
        action: WindowCommand::Resize {
            stacked: true,
            amount: Resize::Shrink,
        },
    },
    Binding {
        keys: &["_"],
        caption: "vim_window.set_height",
        action: WindowCommand::Resize {
            stacked: true,
            amount: Resize::Set,
        },
    },
    Binding {
        keys: &[">"],
        caption: "vim_window.grow_width",
        action: WindowCommand::Resize {
            stacked: false,
            amount: Resize::Grow,
        },
    },
    Binding {
        keys: &["<"],
        caption: "vim_window.shrink_width",
        action: WindowCommand::Resize {
            stacked: false,
            amount: Resize::Shrink,
        },
    },
    Binding {
        keys: &["|"],
        caption: "vim_window.set_width",
        action: WindowCommand::Resize {
            stacked: false,
            amount: Resize::Set,
        },
    },
    Binding {
        keys: &["g"],
        caption: "vim_window.tabs",
        action: WindowCommand::TabPrefix,
    },
    Binding {
        keys: &["d"],
        caption: "vim_window.diagnostic",
        action: WindowCommand::Diagnostic,
    },
];

/// Ctrl+w g entries implemented by the tab host.
const TAB_BINDINGS: &[Binding] = &[
    Binding {
        keys: &["t"],
        caption: "vim_window.next_tab",
        action: WindowCommand::Tab(1),
    },
    Binding {
        keys: &["T"],
        caption: "vim_window.previous_tab",
        action: WindowCommand::Tab(-1),
    },
    Binding {
        keys: &["tab"],
        caption: "vim_window.last_tab",
        action: WindowCommand::Tab(0),
    },
    Binding {
        keys: &["f"],
        caption: "vim_window.file_tab",
        action: WindowCommand::OpenFile { line: false },
    },
    Binding {
        keys: &["F"],
        caption: "vim_window.file_tab_line",
        action: WindowCommand::OpenFile { line: true },
    },
];

/// Alternate control chords accepted after Ctrl+w, shared by dispatch and help.
pub(super) const CONTROL_ALIASES: &[&str] = &[
    "b", "f", "g", "h", "i", "j", "k", "l", "n", "o", "p", "q", "r", "s", "t", "v", "w", "x", "z",
    "tab",
];

/// Determine the neighboring pane for `direction` in the project's two-pane `split`
/// (stacked and editor first), assuming both panes are available.
pub(super) fn direction_target(
    focus: Focus,
    split: (bool, bool),
    direction: &str,
) -> Option<Focus> {
    let (stacked, editor_first) = split;
    let first = (focus == Focus::Editor) == editor_first;
    let can_move = match direction {
        "h" => !stacked && !first,
        "l" => !stacked && first,
        "k" => stacked && !first,
        "j" => stacked && first,
        _ => false,
    };
    can_move.then_some(focus.other())
}

impl Workspace {
    /// Execute Ex `:wincmd` with the same command table as Ctrl+w.
    pub(super) fn ex_window_command(
        &mut self,
        keys: &str,
        count: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (table, key) = if keys.chars().count() == 2 && keys.starts_with('g') {
            (TAB_BINDINGS, &keys[1..])
        } else {
            (WINDOW_BINDINGS, keys)
        };
        let Some(binding) = table.iter().find(|binding| {
            binding.keys.contains(&key) && binding.action != WindowCommand::TabPrefix
        }) else {
            self.set_vim_result(nanobug::commands::Execution::failure(
                nanobug::commands::Failure::unavailable("invalid_window_command"),
            ));
            return;
        };
        // The same command checks authority and availability for Ex and physical keys.
        let (id, mut args) = commands::route(binding.action);
        if let Some(n) = count.filter(|_| accepts_count(id)) {
            args["count"] = n.into();
        }
        self.vim_window_action(id, args, window, cx);
    }

    pub(super) fn vim_window_action(
        &mut self,
        id: &str,
        args: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vim_destination(id, args, window, cx);
    }

    /// Whether closing the focused window can leave another workspace window or tab open.
    pub(super) fn can_close_leader_window(&self) -> bool {
        self.projects.active_project().is_some_and(|project| {
            (project.focus == Focus::Editor && project.split_count() > 1)
                || (project.manager.is_some() && project.hidden_pane.is_none())
                || self.projects.len() > 1
        })
    }

    /// Dispatch a resolved `command` with optional `count` to the active window through `cx`.
    fn apply_window_command(
        &mut self,
        command: WindowCommand,
        count: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            WindowCommand::MoveToTab => {
                self.move_editor_split_to_page(count, window, cx);
                return;
            }
            WindowCommand::PreviewFocus => {
                if let Some(id) = self.projects.active().preview_pane() {
                    self.focus_editor_pane(id, window, cx);
                    self.sync(window, cx);
                }
                return;
            }
            _ => {}
        }
        if let WindowCommand::Equalize = command {
            self.equalize_visible_editors();
            self.sync(window, cx);
            return;
        }
        if self.apply_split_window_command(command, count, window, cx) {
            self.sync(window, cx);
            return;
        }
        let project = self.projects.active();
        let focus = project.focus;
        let first = if project.editor_first {
            Focus::Editor
        } else {
            Focus::Manager
        };
        let both = project.manager.is_some() && project.hidden_pane.is_none();
        let numbered = |n: usize| {
            if !both {
                focus
            } else if n == 1 {
                first
            } else {
                first.other()
            }
        };
        let split = (project.stacked, project.editor_first);
        let mut target = None;
        match command {
            WindowCommand::Direction(key) => {
                target = direction_target(focus, split, key).filter(|_| both)
            }
            WindowCommand::Cycle { .. } => {
                target =
                    Some(count.map_or_else(|| if both { focus.other() } else { focus }, numbered))
            }
            WindowCommand::Edge(start) => target = Some(numbered(if start { 1 } else { 2 })),
            WindowCommand::Previous => target = project.previous_focus.filter(|_| both),
            WindowCommand::Rotate { .. } if both && !count.unwrap_or(1).is_multiple_of(2) => {
                let project = self.projects.active_mut();
                project.editor.end_window_selection();
                project.editor_first = !project.editor_first;
            }
            WindowCommand::Exchange
                if both && count.is_none_or(|n| n <= 2 && numbered(n) != focus) =>
            {
                self.projects.active_mut().editor_first = !self.projects.active().editor_first;
                target = Some(focus.other());
            }
            WindowCommand::Move { stacked, first } if both => {
                let project = self.projects.active_mut();
                project.stacked = stacked;
                project.editor_first = (focus == Focus::Editor) == first;
                if count.is_some() {
                    self.resize_window_pane(stacked, Resize::Set, count);
                }
            }
            WindowCommand::Resize { stacked, amount } if both && stacked == project.stacked => {
                self.resize_window_pane(stacked, amount, count);
            }
            WindowCommand::Tab(direction) => {
                self.projects.active_mut().editor.end_window_selection();
                self.navigate_vim_tab(direction, count, window, cx);
                return;
            }
            WindowCommand::OpenFile { line } if focus == Focus::Editor => {
                self.open_window_file_tab(line, window, cx)
            }
            WindowCommand::Diagnostic if focus == Focus::Editor => {
                self.show_line_diagnostics(window, cx);
                return;
            }
            _ => {}
        }
        if let Some(pane) = target.filter(|&pane| pane != focus) {
            self.clear_canvas_focus();
            let project = self.projects.active_mut();
            project.editor.end_window_selection();
            project.editor.cancel_pending();
            project.focus_pane(pane);
        }
        self.sync(window, cx);
    }

    /// Resolve a counted path under the cursor without changing the current layout.
    fn window_file_at_cursor(
        &mut self,
        with_line: bool,
        count: Option<usize>,
    ) -> Option<(std::path::PathBuf, usize)> {
        let project = self.projects.active();
        let vim = project.editor.vim();
        let Some((file, line)) = vim.path_reference_under_cursor(with_line) else {
            self.set_status(i18n::text("vim_window.no_file").into());
            return None;
        };
        let local = vim
            .doc
            .path
            .as_deref()
            .and_then(Path::parent)
            .map(|dir| dir.join(file));
        let directory = self.ex_current_dir();
        let mut candidates = [local, Some(directory.join(file))]
            .into_iter()
            .flatten()
            .filter_map(|path| path.canonicalize().ok().filter(|path| path.is_file()))
            .collect::<Vec<_>>();
        candidates.dedup();
        let occurrence = count.unwrap_or(1).max(1);
        for nth in 1..=occurrence.saturating_add(candidates.len()) {
            if candidates.len() >= occurrence {
                break;
            }
            let Some(candidate) = nanobug::vim::find_file(
                directory,
                vim.doc.path.as_deref(),
                &vim.file_search_path(),
                file,
                nth,
            ) else {
                break;
            };
            if !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
        let Some(path) = candidates.into_iter().nth(occurrence - 1) else {
            self.set_status(i18n::format("vim_g.missing_file", &[("path", &file)]));
            return None;
        };
        // A file jump without an address starts at line one, even if another pane
        // already owns a modified view with a different cursor.
        Some((path, line.unwrap_or(1)))
    }

    /// Give `command` and `count` to the editor splits before the outer panes handle them.
    /// Return whether a split or the pane order handled the command in `window` through `cx`.
    fn apply_split_window_command(
        &mut self,
        command: WindowCommand,
        count: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match command {
            WindowCommand::Cycle { reverse } => self.cycle_editor_split(reverse, count, window, cx),
            WindowCommand::Edge(start) => {
                self.cycle_editor_split(false, Some(if start { 1 } else { usize::MAX }), window, cx)
            }
            _ if self.projects.active().focus != Focus::Editor => false,
            WindowCommand::Direction(key) => {
                let (horizontal, vertical) = match key {
                    "h" => (-1, 0),
                    "j" => (0, 1),
                    "k" => (0, -1),
                    "l" => (1, 0),
                    _ => unreachable!("window bindings only contain cardinal directions"),
                };
                self.focus_editor_split(horizontal, vertical, count.unwrap_or(1), window, cx)
            }
            WindowCommand::Previous => self.focus_previous_editor_split(window, cx),
            WindowCommand::Rotate { reverse } if self.projects.active().split_count() > 1 => {
                let area = self.layout.editor;
                self.projects
                    .active_mut()
                    .splits_mut()
                    .rotate(area, count.unwrap_or(1), reverse);
                true
            }
            WindowCommand::Exchange if self.projects.active().split_count() > 1 => {
                let area = self.layout.editor;
                if let Some(id) = self
                    .projects
                    .active_mut()
                    .splits_mut()
                    .exchange(area, count)
                {
                    self.focus_editor_pane(id, window, cx);
                }
                true
            }
            WindowCommand::Move { stacked, first } if self.projects.active().split_count() > 1 => {
                use super::editor_splits::SplitAxis;
                let axis = if stacked {
                    SplitAxis::Rows
                } else {
                    SplitAxis::Columns
                };
                let area = self.layout.editor;
                let project = self.projects.active_mut();
                if project.editor_zoomed() {
                    project.toggle_editor_zoom();
                }
                let splits = project.splits_mut();
                if splits.move_to_edge(axis, first)
                    && let Some(size) = count
                    && let Some(pane) = splits.rect(splits.active(), area)
                {
                    let current = if stacked { pane.h } else { pane.w };
                    let delta = size.min(isize::MAX as usize) as isize - current as isize;
                    splits.resize(area, axis, delta);
                }
                true
            }
            WindowCommand::Resize { stacked, amount } => {
                let area = self.active_editor_area();
                let (current, total) = if stacked {
                    (area.h, self.layout.editor.h)
                } else {
                    (area.w, self.layout.editor.w)
                };
                let size = count.unwrap_or(1).min(isize::MAX as usize) as isize;
                let delta = match amount {
                    Resize::Grow => size,
                    Resize::Shrink => -size,
                    Resize::Set => {
                        count.unwrap_or(total).min(isize::MAX as usize) as isize - current as isize
                    }
                };
                self.resize_editor_split(!stacked, delta, window, cx)
            }
            _ => false,
        }
    }

    /// Resize the focused pane along the `stacked` axis according to `amount` and `count`.
    fn resize_window_pane(&mut self, stacked: bool, amount: Resize, count: Option<usize>) {
        let project = self.projects.active_mut();
        let (manager, editor) = if stacked {
            let total = self.layout.rows - super::layout::FOOTER_ROWS - 1;
            let manager = if self.layout.tree.y == self.layout.editor.y {
                project.manager_height.unwrap_or(total / 2).min(total)
            } else {
                self.layout.tree.h
            };
            (manager, total.saturating_sub(manager))
        } else {
            let total = self.layout.cols.saturating_sub(1);
            let manager = if self.layout.tree.x == self.layout.editor.x {
                project.sidebar.min(total)
            } else {
                self.layout.tree.w
            };
            (manager, total.saturating_sub(manager))
        };
        let current = if project.focus == Focus::Manager {
            manager
        } else {
            editor
        };
        let value = match amount {
            Resize::Grow => current.saturating_add(count.unwrap_or(1)),
            Resize::Shrink => current.saturating_sub(count.unwrap_or(1)),
            Resize::Set => count.unwrap_or(manager + editor),
        };
        let manager = if project.focus == Focus::Manager {
            value
        } else {
            (manager + editor).saturating_sub(value)
        };
        if stacked {
            project.manager_height = Some(manager);
        } else {
            project.sidebar = manager;
        }
    }

    /// Open the filename under the caret in a tab, honoring `line` for Ctrl+w gF.
    fn open_window_file_tab(&mut self, line: bool, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.projects.active();
        let Some((file, line)) = project.editor.vim().path_under_cursor(line) else {
            self.set_status(i18n::text("vim_window.no_file").into());
            return;
        };
        let path = match self.vim_file_path(&file).canonicalize() {
            Ok(path) => path,
            Err(error) => {
                self.set_status(error.to_string());
                return;
            }
        };
        if self.projects.ordered().any(|project| {
            project
                .editor
                .buffers()
                .iter()
                .any(|buffer| buffer.vim.doc.path.as_deref() == Some(path.as_path()))
        }) {
            self.set_status(i18n::text("vim_window.already_open").into());
            return;
        }
        match self.open_standalone_file(path, window, cx) {
            Ok(()) => {
                self.projects.active_mut().editor.end_window_selection();
                if let Some(line) = line {
                    let editor = &mut self.projects.active_mut().editor;
                    let row = line.saturating_sub(1).min(editor.vim().line_count() - 1);
                    editor.jump_to(editor.vim().doc.starts[row]);
                }
            }
            Err(error) => self.set_status(format!("{error:#}")),
        }
    }
}

/// Whether `command` has a target within the current `project` and its layout.
fn window_binding_available(project: &Project, command: WindowCommand) -> bool {
    let both = project.manager.is_some() && project.hidden_pane.is_none();
    let split = project.split_count() > 1;
    let editor = project.focus == Focus::Editor;
    match command {
        WindowCommand::OpenFile { .. }
        | WindowCommand::Diagnostic
        | WindowCommand::Split { .. }
        | WindowCommand::SplitEmpty
        | WindowCommand::SplitFile { .. }
        | WindowCommand::SplitAlternate
        | WindowCommand::SplitInclude { .. } => editor,
        WindowCommand::PreviewFocus | WindowCommand::PreviewClose => {
            project.preview_pane().is_some()
        }
        WindowCommand::MoveToTab => editor && split,
        WindowCommand::Direction(key) => {
            (split && editor)
                || (both
                    && direction_target(
                        project.focus,
                        (project.stacked, project.editor_first),
                        key,
                    )
                    .is_some())
        }
        WindowCommand::Cycle { .. } | WindowCommand::Edge(_) | WindowCommand::Only => both || split,
        WindowCommand::Equalize => {
            split && !project.editor_zoomed() && project.hidden_pane != Some(Focus::Editor)
        }
        WindowCommand::Rotate { .. } | WindowCommand::Exchange | WindowCommand::Move { .. } => {
            both || (split && editor)
        }
        WindowCommand::Previous => (split && editor) || (both && project.previous_focus.is_some()),
        WindowCommand::Resize { stacked, .. } => {
            (split && editor) || (both && stacked == project.stacked)
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ctrl aliases, arrows, and shifted commands resolve to the same shared binding table.
    #[test]
    fn window_command_aliases_preserve_shift_and_cancel() {
        use nanobug::shortcuts::bindings::{Context as Owner, Keymap};
        let mut defaults = Vec::new();
        default_bindings(&mut defaults);
        let map = Keymap::new(defaults);
        let mut owner = Owner::default();
        owner.variables.set_host("window_keys", true).unwrap();
        for (key, action) in [
            ("ctrl-h", WindowCommand::Direction("h")),
            ("backspace", WindowCommand::Direction("h")),
            ("down", WindowCommand::Direction("j")),
            ("ctrl-w", WindowCommand::Cycle { reverse: false }),
            ("shift-w", WindowCommand::Cycle { reverse: true }),
            ("shift-s", WindowCommand::Split { stacked: true }),
            ("ctrl-s", WindowCommand::Split { stacked: true }),
            ("ctrl-v", WindowCommand::Split { stacked: false }),
            ("ctrl-n", WindowCommand::SplitEmpty),
            ("ctrl-f", WindowCommand::SplitFile { line: false }),
            ("shift-f", WindowCommand::SplitFile { line: true }),
            ("ctrl-6", WindowCommand::SplitAlternate),
            ("ctrl-i", WindowCommand::SplitInclude { defines: false }),
            ("ctrl-d", WindowCommand::SplitInclude { defines: true }),
            ("shift-p", WindowCommand::PreviewFocus),
            ("ctrl-z", WindowCommand::PreviewClose),
            ("shift-t", WindowCommand::MoveToTab),
            (
                "shift-k",
                WindowCommand::Move {
                    stacked: true,
                    first: true,
                },
            ),
            ("ctrl-q", WindowCommand::Close { quit: true }),
        ] {
            let stroke = crate::ui::keys::stroke(&Keystroke::parse(key).unwrap()).unwrap();
            let keys = format!("Ctrl+w {stroke}").parse().unwrap();
            let binding = map
                .resolve(&keys, &owner)
                .unwrap_or_else(|| panic!("Missing {keys}"));
            let (id, args) = commands::route(action);
            assert_eq!(binding.command.as_deref(), Some(id), "{key}");
            assert_eq!(binding.args, args, "{key}");
        }
        for key in ["Ctrl+c", "Alt+w"] {
            assert!(
                map.resolve(&format!("Ctrl+w {key}").parse().unwrap(), &owner)
                    .is_none()
            );
        }
        assert_eq!(
            map.resolve(&"Ctrl+w Ctrl+g t".parse().unwrap(), &owner)
                .unwrap()
                .command
                .as_deref(),
            Some("tabpage.navigate")
        );
    }

    /// Exercise argument-list counts and the retained preview split from native keys.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_argument_and_preview_window_keys() -> anyhow::Result<()> {
        use super::super::native_test;
        use anyhow::ensure;
        use gpui::AppContext;
        use nanobug::plugins::session::Options;
        use std::{fs, time::Duration};

        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        fs::create_dir(&project)?;
        for file in ["first.txt", "two words.txt", "last.txt", "preview.txt"] {
            fs::write(project.join(file), file)?;
        }
        let options = Options::take(
            &mut vec![
                "--plugin-profile".into(),
                temp.path().join("profile").into_os_string(),
                "--no-plugins".into(),
            ],
            temp.path(),
        )?;
        native_test::run_async(
            project,
            options,
            |_| {},
            async move |handle, app| {
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(gpui::size(gpui::px(920.), gpui::px(580.)));
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| {
                        workspace.sync(window, cx);
                        let send = |workspace: &mut Workspace,
                                    keys: &[&'static str],
                                    window: &mut Window,
                                    cx: &mut Context<Workspace>|
                         -> anyhow::Result<()> {
                            for key in keys {
                                workspace.key_down(
                                    &KeyDownEvent {
                                        keystroke: Keystroke::parse(key)?,
                                        is_held: false,
                                        prefer_character_input: false,
                                    },
                                    window,
                                    cx,
                                );
                            }
                            Ok(())
                        };
                        let shown = |workspace: &Workspace, file: &str| {
                            workspace
                                .projects
                                .active()
                                .editor
                                .vim()
                                .doc
                                .path
                                .as_deref()
                                .and_then(Path::file_name)
                                .is_some_and(|name| name == file)
                        };
                        workspace.run_vim(
                            |vim, register| {
                                vim.key(":", register);
                                vim.commit_text(
                                    "args first.txt two\\ words.txt last.txt",
                                    register,
                                );
                                vim.key("Enter", register)
                            },
                            window,
                            cx,
                        );
                        ensure!(
                            shown(workspace, "first.txt"),
                            ":args failed: {:?}, status {:?}, Vim {:?}",
                            workspace.projects.active().editor.vim().doc.path,
                            workspace.projects.active().status,
                            workspace.projects.active().editor.vim().message
                        );
                        send(workspace, &["2", "]", "a"], window, cx)?;
                        ensure!(shown(workspace, "last.txt"));
                        send(workspace, &["[", "a"], window, cx)?;
                        ensure!(shown(workspace, "two words.txt"));
                        send(workspace, &["[", "shift-a"], window, cx)?;
                        ensure!(
                            shown(workspace, "first.txt"),
                            "[A failed: {:?}, status {:?}",
                            workspace.projects.active().editor.vim().doc.path,
                            workspace.projects.active().status
                        );
                        send(workspace, &["]", "shift-a"], window, cx)?;
                        ensure!(shown(workspace, "last.txt"));
                        let original = workspace.projects.active().active_editor_id();
                        workspace.run_vim(
                            |vim, register| {
                                vim.key(":", register);
                                vim.commit_text("pedit preview.txt", register);
                                vim.key("Enter", register)
                            },
                            window,
                            cx,
                        );
                        ensure!(workspace.projects.active().active_editor_id() == original);
                        ensure!(workspace.projects.active().preview_pane().is_some());
                        send(workspace, &["ctrl-w", "shift-p"], window, cx)?;
                        ensure!(shown(workspace, "preview.txt"));
                        send(workspace, &["ctrl-w", "ctrl-z"], window, cx)?;
                        ensure!(workspace.projects.active().preview_pane().is_none());
                        ensure!(workspace.projects.active().active_editor_id() == original);
                        Ok(())
                    })
                })?
            },
        )
    }

    /// Exercise counted blank splits, file targets and preservation of a moved editor on Windows.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_window_keys_create_and_transfer_splits() -> anyhow::Result<()> {
        use super::super::native_test;
        use anyhow::ensure;
        use gpui::AppContext;
        use nanobug::plugins::session::Options;
        use std::{fs, time::Duration};

        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        fs::create_dir(&project)?;
        fs::write(
            project.join("README.md"),
            "second.txt:2\nmissing.txt\n#include \"header.h\"\nreturn native_value;",
        )?;
        fs::write(project.join("second.txt"), "first\nsecond\nthird\n")?;
        fs::write(project.join("header.h"), "\nint native_value;\n")?;
        let options = Options::take(
            &mut vec![
                "--plugin-profile".into(),
                temp.path().join("profile").into_os_string(),
                "--no-plugins".into(),
            ],
            temp.path(),
        )?;
        native_test::run_async(
            project,
            options,
            |_| {},
            async move |handle, app| {
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(gpui::size(gpui::px(920.), gpui::px(580.)))
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                        workspace.sync(window, cx);
                        let mut send = |workspace: &mut Workspace,
                                        keys: &[&'static str]|
                         -> anyhow::Result<()> {
                            for key in keys {
                                workspace.key_down(
                                    &KeyDownEvent {
                                        keystroke: Keystroke::parse(key)?,
                                        is_held: false,
                                        prefer_character_input: false,
                                    },
                                    window,
                                    cx,
                                );
                            }
                            Ok(())
                        };
                        let original = workspace.projects.active().active_editor_id();
                        send(workspace, &["ctrl-w", "shift-f"])?;
                        let project = workspace.projects.active_mut();
                        let pane = project.active_editor_id();
                        let doc = &project.editor.vim().doc;
                        ensure!(
                            doc.path
                                .as_deref()
                                .and_then(Path::file_name)
                                .is_some_and(|name| name == "second.txt")
                        );
                        ensure!(doc.location(doc.cursor).0 == 1);
                        project.editor.edit(|vim, register| {
                            vim.text("ifresh-", register);
                            vim.key("Escape", register)
                        });
                        let buffer = project.editor.buffer().id;
                        let opening = project.editor.vim().doc.opening;
                        ensure!(project.editor.vim().doc.modified());
                        send(workspace, &["ctrl-w", "1", "shift-t"])?;
                        let project = workspace.projects.active();
                        ensure!(project.active_page() == 0 && project.page_count() == 2);
                        ensure!(project.previous_page() == Some(1) && project.split_count() == 1);
                        ensure!(
                            project.active_editor_id() == pane
                                && project.editor.buffer().id == buffer
                        );
                        ensure!(project.document_owner(opening) == Some((pane, 0)));
                        ensure!(project.editor.vim().doc.text.contains("fresh-second"));
                        ensure!(project.editor.vim().doc.modified());
                        let retained_cursor = project.editor.vim().doc.cursor;
                        send(workspace, &["g", "t"])?;
                        ensure!(workspace.projects.active().active_editor_id() == original);
                        ensure!(workspace.projects.active().split_count() == 1);

                        send(workspace, &["ctrl-w", "ctrl-f"])?;
                        let project = workspace.projects.active();
                        let doc = &project.editor.vim().doc;
                        let retained = &project.editor_by_id(pane).unwrap().vim().doc;
                        ensure!(doc.location(doc.cursor).0 == 0);
                        ensure!(doc.buffer_number() == retained.buffer_number());
                        ensure!(doc.modified() && doc.text.contains("fresh-second"));
                        ensure!(retained.cursor == retained_cursor);
                        send(workspace, &["ctrl-w", "c"])?;
                        send(workspace, &["j", "ctrl-w", "f"])?;
                        ensure!(workspace.projects.active().active_editor_id() == original);
                        ensure!(workspace.projects.active().split_count() == 1);

                        send(workspace, &["ctrl-w", "8", "ctrl-n"])?;
                        let project = workspace.projects.active();
                        ensure!(project.editor.vim().doc.path.is_none());
                        ensure!(project.editor.vim().doc.text.is_empty());
                        ensure!(project.split_count() == 2);
                        ensure!(workspace.active_editor_area().h == 8);
                        send(workspace, &["ctrl-w", "c", "shift-g", "w"])?;
                        let project = workspace.projects.active();
                        let origin = project.editor.vim().doc.cursor;
                        ensure!(project.active_editor_id() == original);
                        send(workspace, &["ctrl-w", "i"])?;
                        let project = workspace.projects.active();
                        let doc = &project.editor.vim().doc;
                        ensure!(
                            doc.path
                                .as_deref()
                                .and_then(Path::file_name)
                                .is_some_and(|name| name == "header.h")
                        );
                        ensure!(doc.location(doc.cursor) == (1, 4));
                        ensure!(project.editor_by_id(original).unwrap().vim().doc.cursor == origin);
                        Ok(())
                    })
                })?
            },
        )
    }

    /// Digits before and after Ctrl+w multiply, while Delete removes a continuation digit.
    #[test]
    fn window_count_can_be_edited_after_the_prefix() {
        let mut sequence = WindowSequence {
            before: Some(2),
            ..WindowSequence::default()
        };
        assert!(!sequence.edit_count("0", 1));
        assert!(sequence.edit_count("1", 1));
        assert!(sequence.edit_count("2", 1));
        assert_eq!(sequence.count(), Some(24));
        assert!(sequence.edit_count("delete", 1));
        assert_eq!(sequence.count(), Some(2));
        assert!(sequence.edit_count("delete", 1));
        assert_eq!(sequence.after, None);
        assert_eq!(sequence.count(), Some(2));
    }

    /// Direction follows the real split axis and pane order after moving a pane.
    #[test]
    fn directional_commands_follow_reordered_panes() {
        for (split, toward_manager, toward_editor) in [
            ((false, false), "h", "l"),
            ((false, true), "l", "h"),
            ((true, false), "k", "j"),
            ((true, true), "j", "k"),
        ] {
            assert_eq!(
                direction_target(Focus::Editor, split, toward_manager),
                Some(Focus::Manager)
            );
            assert_eq!(
                direction_target(Focus::Manager, split, toward_editor),
                Some(Focus::Editor)
            );
            assert_eq!(direction_target(Focus::Editor, split, toward_editor), None);
        }
    }

    /// Equalize the nested editor pane tree from either focus while keeping Explorer geometry.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_equalize_preserves_explorer_size_and_visible_split_structure() -> anyhow::Result<()> {
        use super::super::native_test;
        use anyhow::ensure;
        use gpui::AppContext;
        use nanobug::plugins::session::Options;
        use std::time::Duration;

        let temp = tempfile::tempdir()?;
        let options = Options::take(&mut vec!["--no-plugins".into()], temp.path())?;
        native_test::run_async(
            temp.path().to_owned(),
            options,
            |_| {},
            async move |handle, app| {
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(gpui::size(gpui::px(1000.), gpui::px(620.)));
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| -> anyhow::Result<()> {
                        workspace.sync(window, cx);
                        let bottom = workspace.projects.active().active_editor_id();
                        workspace.open_editor_split(true, None, window, cx);
                        let top_right = workspace.projects.active().active_editor_id();
                        workspace.open_editor_split(false, None, window, cx);
                        let top_left = workspace.projects.active().active_editor_id();
                        let send = |workspace: &mut Workspace,
                                    window: &mut Window,
                                    cx: &mut Context<Workspace>|
                         -> anyhow::Result<()> {
                            for key in ["ctrl-w", "="] {
                                workspace.key_down(
                                    &KeyDownEvent {
                                        keystroke: Keystroke::parse(key)?,
                                        is_held: false,
                                        prefer_character_input: false,
                                    },
                                    window,
                                    cx,
                                );
                            }
                            Ok(())
                        };
                        for stacked in [false, true] {
                            let mut expected = None;
                            for (focus, pane) in [
                                (Focus::Editor, top_left),
                                (Focus::Manager, top_left),
                                (Focus::Editor, bottom),
                            ] {
                                let project = workspace.projects.active_mut();
                                project.focus_pane(Focus::Editor);
                                project.stacked = stacked;
                                project.sidebar = 20;
                                project.manager_height = Some(7);
                                workspace.sync(window, cx);
                                let before = workspace.layout.tree;
                                workspace.focus_editor_pane(top_left, window, cx);
                                ensure!(workspace.resize_editor_split(true, 4, window, cx));
                                ensure!(workspace.resize_editor_split(false, 3, window, cx));
                                workspace.focus_editor_pane(pane, window, cx);
                                workspace.projects.active_mut().focus_pane(focus);
                                send(workspace, window, cx)?;
                                ensure!(workspace.projects.active().focus == focus);
                                ensure!(workspace.projects.active().active_editor_id() == pane);
                                let panes = workspace.editor_rects();
                                ensure!(
                                    panes
                                        .iter()
                                        .map(|(id, _)| *id)
                                        .eq([top_left, top_right, bottom])
                                );
                                let [left, right, bottom] = [panes[0].1, panes[1].1, panes[2].1];
                                let explorer = workspace.layout.tree;
                                ensure!(
                                    left.x + left.w + 1 == right.x && left.y + left.h == bottom.y
                                );
                                ensure!(
                                    right.x + right.w == bottom.x + bottom.w && left.x == bottom.x
                                );
                                ensure!(
                                    left.w.abs_diff(right.w) <= 1 && left.h.abs_diff(bottom.h) <= 1
                                );
                                ensure!(explorer == before);
                                let layout = (explorer, panes);
                                ensure!(expected.as_ref().is_none_or(|other| other == &layout));
                                expected = Some(layout);
                            }
                        }
                        let project = workspace.projects.active_mut();
                        project.toggle_editor_zoom();
                        let split_sizes = project.splits().clone();
                        workspace.sync(window, cx);
                        let explorer = workspace.layout.tree;
                        send(workspace, window, cx)?;
                        ensure!(workspace.layout.tree == explorer);
                        ensure!(workspace.projects.active().splits() == &split_sizes);
                        workspace.projects.active_mut().toggle_editor_zoom();
                        workspace.hide_pane(Focus::Manager, window, cx);
                        workspace.sync(window, cx);
                        let hidden_height = workspace.projects.active().manager_height;
                        send(workspace, window, cx)?;
                        ensure!(workspace.projects.active().manager_height == hidden_height);
                        ensure!(workspace.projects.active().hidden_pane == Some(Focus::Manager));
                        Ok(())
                    })
                })?
            },
        )
    }

    /// Route real window key events through focus, layout, viewport, and close handling.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_window_keys_reorder_and_resize_panes() -> anyhow::Result<()> {
        use super::super::{native_test, tabs::CaptionTarget};
        use anyhow::ensure;
        use gpui::{AppContext, EntityInputHandler, MouseButton, MouseDownEvent};
        use nanobug::plugins::session::Options;
        use std::{fs, time::Duration};

        let temp = tempfile::tempdir()?;
        let project = temp.path().join("project");
        fs::create_dir(&project)?;
        fs::write(project.join("README.md"), "second.txt:2")?;
        fs::write(project.join("second.txt"), "one\ntwo")?;
        fs::write(project.join("split.txt"), "split file")?;
        fs::write(project.join("upper.txt"), "upper file")?;
        let options = Options::take(
            &mut vec![
                "--plugin-profile".into(),
                temp.path().join("profile").into_os_string(),
                "--no-plugins".into(),
            ],
            temp.path(),
        )?;
        native_test::run_async(
            project,
            options,
            |_| {},
            async move |handle, app| {
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(gpui::size(gpui::px(920.), gpui::px(580.)))
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| {
                        workspace.sync(window, cx);
                        let send = |workspace: &mut Workspace,
                                    keys: &[&'static str],
                                    window: &mut Window,
                                    cx: &mut Context<Workspace>|
                         -> anyhow::Result<()> {
                            for key in keys {
                                workspace.key_down(
                                    &KeyDownEvent {
                                        keystroke: Keystroke::parse(key)?,
                                        is_held: false,
                                        prefer_character_input: false,
                                    },
                                    window,
                                    cx,
                                );
                            }
                            Ok(())
                        };
                        let original = workspace.layout.editor;
                        send(workspace, &["ctrl-w", "shift-k"], window, cx)?;
                        ensure!(workspace.layout.editor.y < workspace.layout.tree.y);
                        ensure!(workspace.layout.editor.x == workspace.layout.tree.x);
                        let height = workspace.layout.editor.h;
                        send(workspace, &["ctrl-w", "2", "+"], window, cx)?;
                        ensure!(workspace.layout.editor.h == height + 2);
                        send(workspace, &["ctrl-w", "down"], window, cx)?;
                        ensure!(workspace.projects.active().focus == Focus::Manager);
                        send(workspace, &["ctrl-w", "p", "ctrl-w", "shift-l"], window, cx)?;
                        ensure!(workspace.projects.active().focus == Focus::Editor);
                        ensure!(workspace.layout.editor == original);
                        let now = workspace.scroll_epoch.elapsed().as_secs_f64();
                        workspace.projects.active_mut().open_page(None, now)?;
                        workspace.sync(window, cx);
                        send(workspace, &["ctrl-w", "shift-k"], window, cx)?;
                        ensure!(workspace.layout.editor.y < workspace.layout.tree.y);
                        send(workspace, &["g", "shift-t"], window, cx)?;
                        ensure!(workspace.projects.active().active_page() == 0);
                        ensure!(workspace.layout.editor == original);
                        send(workspace, &["i"], window, cx)?;
                        workspace.replace_and_mark_text_in_range(None, "中国", None, window, cx);
                        ensure!(workspace.projects.active().editor.composition().text == "中国");
                        let caption = |target| {
                            workspace
                                .tabs
                                .click_targets(workspace.tab_metrics())
                                .find_map(|(candidate, bounds)| {
                                    (candidate == target).then_some(bounds)
                                })
                                .ok_or_else(|| anyhow::anyhow!("Missing caption target {target:?}"))
                        };
                        let project = caption(CaptionTarget::Project(0))?;
                        let first_page = caption(CaptionTarget::Page(0))?;
                        let second_page = caption(CaptionTarget::Page(1))?;
                        ensure!(project.origin.y == second_page.origin.y);
                        ensure!(project.right() < first_page.origin.x);
                        let position = second_page.center();
                        let press = workspace.caption_tab_press(position).ok_or_else(|| {
                            anyhow::anyhow!("Second page must accept a caption press")
                        })?;
                        workspace.finish_caption_tab_click(press, position, window, cx);
                        ensure!(workspace.projects.active().active_page() == 1);
                        ensure!(
                            workspace
                                .projects
                                .active()
                                .editor
                                .composition()
                                .text
                                .is_empty()
                        );
                        ensure!(!workspace.accepts_native_text());
                        send(workspace, &["i"], window, cx)?;
                        ensure!(workspace.accepts_native_text());
                        workspace.replace_text_in_range(None, "中", window, cx);
                        ensure!(
                            workspace
                                .projects
                                .active()
                                .editor
                                .vim()
                                .doc
                                .text
                                .starts_with("中")
                        );
                        send(workspace, &["escape"], window, cx)?;
                        let area = workspace.layout.editor;
                        let editor = &workspace.projects.active().editor;
                        let buffer = editor.buffer().id;
                        let header =
                            editor.header(area, &workspace.spacing, workspace.layout.visible_cols);
                        let file = (area.x..area.x + area.w)
                            .find(|&x| {
                                header.target_at(x, area.y)
                                    == Some(crate::grid::windows::editor::HeaderTarget::Buffer(
                                        buffer,
                                    ))
                            })
                            .ok_or_else(|| anyhow::anyhow!("File label must be visible"))?;
                        let close_file = MouseDownEvent {
                            button: MouseButton::Middle,
                            position: workspace.metrics.at(file as f32 + 0.5, area.y as f32 + 0.5),
                            click_count: 1,
                            ..Default::default()
                        };
                        workspace.middle_mouse_down(&close_file, window, cx);
                        ensure!(workspace.editor_close.is_some());
                        send(workspace, &["escape", "u"], window, cx)?;
                        workspace.middle_mouse_down(&close_file, window, cx);
                        ensure!(workspace.editor_close.is_none());
                        ensure!(workspace.projects.active().hidden_pane == Some(Focus::Editor));
                        ensure!(workspace.projects.active().editor.vim().doc.path.is_none());
                        workspace.select_editor_page(0, window, cx);
                        ensure!(
                            workspace.projects.active().editor.vim().doc.text == "second.txt:2"
                        );
                        workspace.select_editor_page(1, window, cx);
                        ensure!(workspace.projects.active_mut().close_page(now));
                        workspace.sync(window, cx);
                        ensure!(workspace.layout.editor == original);
                        ensure!(
                            workspace
                                .tabs
                                .click_targets(workspace.tab_metrics())
                                .all(|(target, _)| matches!(target, CaptionTarget::Project(_)))
                        );
                        send(workspace, &["ctrl-w", "r"], window, cx)?;
                        ensure!(workspace.layout.editor.x < workspace.layout.tree.x);
                        send(workspace, &["ctrl-w", "x"], window, cx)?;
                        ensure!(workspace.projects.active().focus == Focus::Manager);
                        ensure!(workspace.layout.editor == original);
                        send(
                            workspace,
                            &["ctrl-w", "2", "w", "ctrl-w", "g", "shift-f"],
                            window,
                            cx,
                        )?;
                        ensure!(workspace.projects.len() == 2);
                        let vim = workspace.projects.active().editor.vim();
                        ensure!(vim.doc.location(vim.doc.cursor).0 == 1);
                        send(workspace, &["ctrl-w", "g", "tab"], window, cx)?;
                        ensure!(workspace.projects.active().manager.is_some());
                        send(workspace, &["ctrl-w", "o"], window, cx)?;
                        ensure!(workspace.projects.active().hidden_pane == Some(Focus::Manager));

                        let original = workspace.active_editor_area();
                        let right_id = workspace.projects.active().active_editor_id();
                        send(workspace, &["space", "|"], window, cx)?;
                        let new_right = workspace.active_editor_area();
                        ensure!(new_right.x > original.x && new_right.y == original.y);
                        let split_rects = workspace.editor_rects();
                        send(workspace, &["space", "w", "m"], window, cx)?;
                        ensure!(workspace.editor_rects().len() == 1);
                        ensure!(workspace.active_editor_area() == original);
                        ensure!(workspace.editor_dividers().is_empty());
                        send(workspace, &["space", "w", "m"], window, cx)?;
                        ensure!(workspace.editor_rects() == split_rects);
                        send(workspace, &["space", "-"], window, cx)?;
                        let below = workspace.active_editor_area();
                        ensure!(below.y > new_right.y && below.x == new_right.x);
                        send(workspace, &["space", "w", "d"], window, cx)?;
                        send(workspace, &["space", "w", "d"], window, cx)?;
                        ensure!(workspace.projects.active().active_editor_id() == right_id);
                        ensure!(workspace.active_editor_area() == original);

                        send(workspace, &["ctrl-w"], window, cx)?;
                        let hint = workspace
                            .registered_hint()
                            .ok_or_else(|| anyhow::anyhow!("Missing window command hint"))?;
                        for (label, key) in [
                            ("s", "vim_window.split_stacked"),
                            ("S", "vim_window.split_stacked"),
                            ("v", "vim_window.split_side_by_side"),
                        ] {
                            ensure!(
                                hint.rows
                                    .iter()
                                    .any(|row| row.label == label && row.name == i18n::text(key)),
                                "missing {label}"
                            );
                        }
                        send(workspace, &["v"], window, cx)?;
                        let left = workspace.active_editor_area();
                        let left_id = workspace.projects.active().active_editor_id();
                        ensure!(left_id != right_id);
                        ensure!(
                            left.x == original.x && left.w < original.w && left.h == original.h
                        );
                        let path = workspace.projects.active().root.join("split.txt");
                        workspace.open(path, window, cx);
                        workspace.sync(window, cx);
                        ensure!(workspace.projects.active().editor.vim().doc.text == "split file");
                        send(workspace, &["ctrl-w", "l"], window, cx)?;
                        ensure!(workspace.projects.active().active_editor_id() == right_id);
                        ensure!(
                            workspace.projects.active().editor.vim().doc.text == "second.txt:2"
                        );
                        let right = workspace.active_editor_area();
                        ensure!(right.x > left.x && right.y == left.y);

                        send(workspace, &["ctrl-w", "s"], window, cx)?;
                        let upper = workspace.active_editor_area();
                        ensure!(workspace.projects.active().split_count() == 3);
                        ensure!(upper.y == right.y && upper.h < right.h && upper.x == right.x);
                        send(workspace, &["ctrl-w", "2", "+"], window, cx)?;
                        ensure!(workspace.active_editor_area().h == upper.h + 2);
                        // Closing one view leaves the edited document in the surviving split.
                        send(workspace, &["i"], window, cx)?;
                        workspace.replace_text_in_range(None, "中", window, cx);
                        send(workspace, &["escape", "ctrl-w", "c"], window, cx)?;
                        ensure!(workspace.editor_close.is_none());
                        ensure!(workspace.projects.active().split_count() == 2);
                        ensure!(
                            workspace
                                .projects
                                .active()
                                .editor
                                .vim()
                                .doc
                                .text
                                .contains('中')
                        );
                        send(workspace, &["u", "ctrl-w", "s"], window, cx)?;
                        ensure!(
                            workspace.projects.active().editor.vim().doc.text == "second.txt:2"
                        );

                        // Closing the only view of a different dirty document must prompt.
                        let path = workspace.projects.active().root.join("upper.txt");
                        workspace.open(path, window, cx);
                        workspace.sync(window, cx);
                        ensure!(workspace.projects.active().editor.vim().doc.text == "upper file");
                        send(workspace, &["i"], window, cx)?;
                        workspace.replace_text_in_range(None, "中", window, cx);
                        send(workspace, &["escape", "ctrl-w", "c"], window, cx)?;
                        ensure!(workspace.editor_close.is_some());
                        ensure!(workspace.projects.active().split_count() == 3);
                        send(workspace, &["escape", "u", "ctrl-w", "c"], window, cx)?;
                        ensure!(workspace.editor_close.is_none());
                        ensure!(workspace.projects.active().split_count() == 2);

                        workspace.projects.active_mut().open_page(None, now)?;
                        workspace.sync(window, cx);
                        ensure!(workspace.projects.active().split_count() == 1);
                        send(workspace, &["g", "shift-t"], window, cx)?;
                        ensure!(workspace.projects.active().split_count() == 2);
                        send(workspace, &["ctrl-w", "h"], window, cx)?;
                        ensure!(workspace.projects.active().active_editor_id() == left_id);
                        ensure!(workspace.projects.active().editor.vim().doc.text == "split file");

                        send(workspace, &[":"], window, cx)?;
                        ensure!(workspace.accepts_native_text());
                        workspace.replace_text_in_range(None, "vsplit README.md", window, cx);
                        send(workspace, &["enter"], window, cx)?;
                        ensure!(workspace.projects.active().split_count() == 3);
                        ensure!(
                            workspace.projects.active().editor.vim().doc.text == "second.txt:2"
                        );
                        ensure!(
                            workspace
                                .projects
                                .active()
                                .editor_by_id(left_id)
                                .unwrap()
                                .vim()
                                .doc
                                .text
                                == "split file"
                        );
                        Ok(())
                    })
                })?
            },
        )
    }

    /// Drag both axes of a nested editor layout and keep input in the focused pane.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires Windows DirectWrite and DirectX"]
    fn native_editor_dividers_resize_both_axes_without_moving_focus() -> anyhow::Result<()> {
        use super::super::native_test;
        use anyhow::{Context as _, ensure};
        use gpui::{
            AppContext, EntityInputHandler, MouseButton, MouseDownEvent, MouseMoveEvent,
            MouseUpEvent,
        };
        use nanobug::plugins::session::Options;
        use std::time::Duration;

        let temp = tempfile::tempdir()?;
        let options = Options::take(
            &mut vec![
                "--plugin-profile".into(),
                temp.path().join("profile").into_os_string(),
                "--no-plugins".into(),
            ],
            temp.path(),
        )?;
        native_test::run_async(
            temp.path().to_owned(),
            options,
            |_| {},
            async move |handle, app| {
                app.update_window(handle.into(), |_, window, _| {
                    window.resize(gpui::size(gpui::px(920.), gpui::px(580.)))
                })?;
                app.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                app.update(|app| {
                    handle.update(app, |workspace, window, cx| {
                        workspace.sync(window, cx);
                        let lower_id = workspace.projects.active().active_editor_id();
                        workspace.open_editor_split_at(
                            false,
                            true,
                            SplitDocument::Current,
                            None,
                            window,
                            cx,
                        );
                        let left_id = workspace.projects.active().active_editor_id();
                        ensure!(workspace.focus_editor_pane(lower_id, window, cx));
                        workspace.open_editor_split_at(
                            true,
                            true,
                            SplitDocument::Current,
                            None,
                            window,
                            cx,
                        );
                        let upper_id = workspace.projects.active().active_editor_id();
                        ensure!(workspace.focus_editor_pane(left_id, window, cx));
                        workspace.sync(window, cx);

                        workspace.key_down(
                            &KeyDownEvent {
                                keystroke: Keystroke::parse("i")?,
                                is_held: false,
                                prefer_character_input: false,
                            },
                            window,
                            cx,
                        );
                        workspace.replace_and_mark_text_in_range(None, "中国", None, window, cx);
                        ensure!(workspace.projects.active().editor.composition().text == "中国");

                        let area = |workspace: &Workspace, id| {
                            workspace
                                .editor_rects()
                                .into_iter()
                                .find_map(|(pane, rect)| (pane == id).then_some(rect))
                                .with_context(|| format!("Editor pane {id} must be visible"))
                        };
                        let drag =
                            |workspace: &mut Workspace,
                             start,
                             end,
                             release,
                             window: &mut Window,
                             cx: &mut Context<Workspace>| {
                                let [start, end, release] =
                                    [start, end, release].map(|(x, y)| workspace.metrics.at(x, y));
                                workspace.mouse_down(
                                    &MouseDownEvent {
                                        button: MouseButton::Left,
                                        position: start,
                                        click_count: 1,
                                        ..Default::default()
                                    },
                                    window,
                                    cx,
                                );
                                workspace.mouse_move(
                                    &MouseMoveEvent {
                                        position: end,
                                        pressed_button: Some(MouseButton::Left),
                                        ..Default::default()
                                    },
                                    window,
                                    cx,
                                );
                                workspace.mouse_up(
                                    &MouseUpEvent {
                                        button: MouseButton::Left,
                                        position: release,
                                        click_count: 1,
                                        ..Default::default()
                                    },
                                    window,
                                    cx,
                                );
                            };

                        let left = area(workspace, left_id)?;
                        let upper = area(workspace, upper_id)?;
                        let lower = area(workspace, lower_id)?;
                        let gutter = (left.x + left.w) as f32 + 0.5;
                        let row = (left.y + 2) as f32 + 0.5;
                        let outside_row = workspace.layout.rows as f32 + 10.;
                        drag(
                            workspace,
                            (gutter, row),
                            (gutter + 3., row),
                            (gutter + 3., outside_row),
                            window,
                            cx,
                        );
                        let wide_left = area(workspace, left_id)?;
                        let narrow_upper = area(workspace, upper_id)?;
                        let narrow_lower = area(workspace, lower_id)?;
                        ensure!(wide_left.w == left.w + 3 && wide_left.h == left.h);
                        ensure!(narrow_upper.x == upper.x + 3 && narrow_upper.h == upper.h);
                        ensure!(narrow_lower.x == lower.x + 3 && narrow_lower.y == lower.y);

                        let column = (narrow_upper.x + 2) as f32 + 0.5;
                        // The six-pixel resize band follows the painted border during transitions.
                        let gutter = workspace
                            .editor_dividers()
                            .into_iter()
                            .enumerate()
                            .find_map(|(index, (axis, gap))| {
                                (axis == crate::grid::workspace::editor_splits::SplitAxis::Rows)
                                    .then(|| workspace.animated_divider_bounds(index, axis, gap))
                            })
                            .context("stacked editor resize band")?;
                        let gutter = f32::from(gutter.center().y - workspace.metrics.origin.y)
                            / workspace.metrics.lh;
                        drag(
                            workspace,
                            (column, gutter),
                            (column, gutter - 2.),
                            (-2., gutter - 2.),
                            window,
                            cx,
                        );
                        ensure!(area(workspace, left_id)? == wide_left);
                        let short_upper = area(workspace, upper_id)?;
                        let tall_lower = area(workspace, lower_id)?;
                        ensure!(
                            short_upper.h == narrow_upper.h - 2 && short_upper.w == narrow_upper.w
                        );
                        ensure!(
                            tall_lower.y == narrow_lower.y - 2
                                && tall_lower.h == narrow_lower.h + 2
                        );
                        ensure!(workspace.projects.active().active_editor_id() == left_id);
                        ensure!(workspace.projects.active().editor.composition().text == "中国");

                        // A later press outside this window can enter while already held.
                        let released = workspace.editor_rects();
                        workspace.mouse_move(
                            &MouseMoveEvent {
                                position: workspace.metrics.at(column, gutter + 2.),
                                pressed_button: Some(MouseButton::Left),
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                        ensure!(workspace.editor_rects() == released);
                        let history =
                            |ws: &mut Workspace,
                             id: &str,
                             window: &mut Window,
                             cx: &mut Context<Workspace>| {
                                ws.execute_command(
                                    id,
                                    serde_json::json!({}),
                                    nanobug::commands::Call::user(
                                        nanobug::commands::Source::Palette,
                                    ),
                                    window,
                                    cx,
                                )
                                .into_ready()
                                .unwrap()
                            };
                        history(workspace, "workspace.undo_layout", window, cx)?;
                        ensure!(
                            area(workspace, upper_id)? == narrow_upper
                                && area(workspace, left_id)? == wide_left
                        );
                        history(workspace, "workspace.undo_layout", window, cx)?;
                        ensure!(
                            area(workspace, left_id)? == left
                                && area(workspace, upper_id)? == upper
                        );
                        ensure!(history(workspace, "workspace.undo_layout", window, cx).is_err());
                        history(workspace, "workspace.redo_layout", window, cx)?;
                        history(workspace, "workspace.redo_layout", window, cx)?;
                        ensure!(workspace.editor_rects() == released);
                        ensure!(workspace.projects.active().editor.composition().text == "中国");
                        Ok(())
                    })
                })?
            },
        )
    }
}
