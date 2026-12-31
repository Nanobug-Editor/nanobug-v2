//! Bind shortcut and spelling releases to the candidate that received the press.

use super::super::{keymap::HintRow, sleep::Source, ui_updates::ShellStamp};
use super::{ActiveHint, Workspace};
use gpui::{
    Context, InteractiveElement, IntoElement, MouseButton, StatefulInteractiveElement, Styled,
    Window, div,
};
use std::time::Instant;

/// GPUI carries a press across redraws of the same slot, even if its command changes.
#[derive(Clone)]
pub(in crate::grid::workspace) struct CandidatePress {
    owner: ShellStamp,
    generation: usize,
    index: usize,
    choice: Candidate,
}

#[derive(Clone)]
pub(super) enum Candidate {
    Shortcut(Option<Instant>, HintRow),
    Spelling(SpellingTarget),
}

/// The spelling picker may belong to a scratch editor outside the shell document.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct SpellingTarget {
    source: Source,
    opening: u64,
    revision: u64,
    cursor: usize,
}

impl Workspace {
    pub(super) fn spelling_target(&self) -> Option<SpellingTarget> {
        let (source, editor) = self.active_vim_input()?;
        let doc = &editor.vim().doc;
        Some(SpellingTarget {
            source,
            opening: doc.opening,
            revision: doc.revision,
            cursor: doc.cursor,
        })
    }

    fn release_hint_candidate(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(press) = self.keymap.pressed_hint.take() else {
            return;
        };
        if press.index != index
            || press.generation != self.keymap.hint_generation
            || !self.shell_action_is_current(&press.owner)
        {
            return;
        }
        match (&press.choice, self.visible_sequence_hint()) {
            (Candidate::Shortcut(deadline, row), Some(ActiveHint::Shortcut(current)))
                if current
                    .rows
                    .get(index)
                    .is_some_and(|entry| entry.same_choice(row)) =>
            {
                self.activate_registered_hint(*deadline, row, window, cx);
            }
            (Candidate::Spelling(target), Some(ActiveHint::Spelling(words)))
                if index < words.len() && self.spelling_target() == Some(*target) =>
            {
                self.run_user_command(
                    self.spelling_choice_command(),
                    serde_json::json!({"index":index + 1}),
                    nanobug::commands::Call::user(nanobug::commands::Source::Pointer),
                    window,
                    cx,
                );
            }
            _ => {}
        }
    }

    pub(super) fn candidate_element(
        &self,
        owner: ShellStamp,
        index: usize,
        choice: Candidate,
        cx: &Context<Self>,
    ) -> impl IntoElement + Styled + use<> {
        let id = match choice {
            Candidate::Shortcut(..) => "shortcut-continuation",
            Candidate::Spelling(..) => "spelling-suggestion",
        };
        let press = CandidatePress {
            owner,
            generation: self.keymap.hint_generation,
            index,
            choice,
        };
        div()
            .id((id, index))
            .absolute()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, _, _, cx| {
                    ws.keymap.pressed_hint = Some(Box::new(press.clone()));
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |ws, _, window, cx| {
                ws.release_hint_candidate(index, window, cx);
                cx.stop_propagation();
            }))
    }
}
