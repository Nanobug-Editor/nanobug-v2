//! Host interactions stay outside Vim and plugin input. Only the native modal resumes a command.
mod controls;
mod input;
mod view;
pub(in crate::grid::workspace) use controls::{prompt_bindings, prompt_controls};

use super::{super::input_fields, HostRegistry, Workspace};
use crate::{
    grid::render::{MessageLevel, Rect},
    ui::{
        components::{grid_confirm::GridConfirm, grid_dialog::GridDialog},
        ime::Composition,
        text::TextSpacing,
    },
};
use gpui::{Context, KeyDownEvent, MouseButton, MouseDownEvent, Window};
use input::Draft;
use nanobug::{
    commands::{
        Call, CommandResult, Completion, Execution, Failure, Interaction, NoArgs, Source, Status,
        TargetKind, Ui,
    },
    i18n,
};
use serde_json::{Value, json};
use zeroize::Zeroizing;

const INPUT_ROW: usize = 3;

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    controls::register_commands(registry)?;
    registry.register_named::<input_fields::FieldArgs, ()>(
        "prompt.text",
        input_fields::definition("prompt.text", "commands.prompt_text", TargetKind::Global),
        |ws, req, _| {
            ws.check_protected_response(
                req,
                ws.command_prompt.is_some() && ws.accepts_native_text(),
            )
        },
        |ws, ui, _, args| {
            let prompt = ws.command_prompt.as_mut().unwrap();
            prompt
                .input
                .as_mut()
                .unwrap()
                .edit(args.action, args.extend);
            ws.sync(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        "prompt.paste",
        input_fields::paste_definition("prompt.paste", "commands.prompt_paste", TargetKind::Global),
        |ws, req, _| {
            ws.check_protected_response(
                req,
                ws.command_prompt.is_some() && ws.accepts_native_text(),
            )
        },
        |ws, ui, _, _| {
            if let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) {
                ws.command_prompt_text(&Zeroizing::new(text), ui.window, ui.cx);
            }
            Execution::success(())
        },
    )
}

#[derive(Clone, Copy)]
enum Choice {
    Confirm,
    Cancel,
    Next(usize),
    Previous,
}

pub(in crate::grid::workspace) struct CommandPrompt {
    owner: nanobug::shortcuts::bindings::Context,
    request: Interaction,
    completion: Completion<Value>,
    input: Option<Draft>,
    details: String,
    ex_modifiers: Option<nanobug::vim::WindowModifiers>,
    picker_file: Option<super::super::file_operations::Stamp>,
    overwrite: Option<super::super::file_commands::Overwrite>,
    pages: Vec<usize>,
    _stop: gpui::Task<()>,
}

impl CommandPrompt {
    pub(in crate::grid::workspace) fn belongs_to(
        &self,
        token: &nanobug::commands::Cancellation,
    ) -> bool {
        self.request.cancellation().same_request(token)
    }

    pub(in crate::grid::workspace) fn composition(&self) -> Option<&Composition> {
        self.input.as_ref().map(|field| &field.composition)
    }

    pub(in crate::grid::workspace) fn composition_mut(&mut self) -> Option<&mut Composition> {
        self.input.as_mut().map(|field| &mut field.composition)
    }

    pub(in crate::grid::workspace) fn masked(&self) -> bool {
        self.input.as_ref().is_some_and(|field| field.sensitive)
    }

    pub(in crate::grid::workspace) fn cancel(self) {
        self.completion.finish(Err(Failure::cancelled()));
    }
}

impl Workspace {
    /// Do not transfer an answer or prefix to another underlying input owner.
    pub(in crate::grid::workspace) fn retire_stale_prompt(&mut self) -> bool {
        let Some(prompt) = self.command_prompt.as_ref() else {
            return false;
        };
        let current = self.shortcut_context_for(prompt.owner.modal);
        if prompt.owner.same_target(&current)
            && prompt
                .request
                .review()
                .target
                .project
                .is_none_or(|owner| Some(owner) == current.project)
        {
            return false;
        }
        self.keymap.protected.cancel();
        self.keymap.interrupt = None;
        self.command_prompt.take().unwrap().cancel();
        true
    }

    pub(super) fn open_command_prompt(
        &mut self,
        request: Interaction,
        ui: Ui<'_, '_, Self>,
    ) -> Execution {
        let picker_file = if request.review().id == "picker.external"
            && self.shortcut_context().modal == Some("picker")
        {
            let Ok(stamp) = self.picker_external_target() else {
                return Execution::failure(Failure::unavailable("stale_path"));
            };
            Some(stamp)
        } else {
            None
        };
        if self.modal_open() && picker_file.is_none() {
            return Execution::failure(Failure::unavailable("modal_busy"));
        }
        let overwrite = match self.review_overwrite(&request) {
            Ok(guard) => guard,
            Err(error) => return Execution::failure(error),
        };
        self.finish_text_input(ui.window, ui.cx);
        let (job, completion) = request.pending();
        self.dismiss_definition_hover(ui.cx);
        self.dismiss_completion(ui.cx);
        self.dismiss_sequence_hint(ui.cx);
        let input = request
            .review()
            .missing
            .first()
            .map(|field| Draft::new(field.kind.is_sensitive()));
        let cancellation = request.cancellation().clone();
        let stop = ui.cx.spawn_in(ui.window, async move |workspace, cx| {
            cancellation.cancelled().await;
            let _ = cx.update(|window, cx| {
                workspace.update(cx, |ws, cx| {
                    if ws
                        .command_prompt
                        .as_ref()
                        .is_some_and(|prompt| prompt.completion.is_cancelled())
                    {
                        ws.finish_command_prompt(false, window, cx);
                    }
                })
            });
        });
        let mut details = self.command_review_details(&request);
        if input.is_none()
            && let Some(stamp) = &picker_file
        {
            details.push('\n');
            details.push_str(
                &nanobug::filesystem::display_path(&stamp.path).replace(char::is_control, "�"),
            );
        }
        self.notifications.clear_prompt_notices();
        self.command_prompt = Some(CommandPrompt {
            owner: self.shortcut_context(),
            picker_file,
            overwrite,
            request,
            ex_modifiers: completion
                .invocation()
                .is_command_line()
                .then(|| self.active_ex_window_modifiers.clone()),
            completion,
            input,
            details,
            pages: Vec::new(),
            _stop: stop,
        });
        #[cfg(windows)]
        self.sync_native_ime(ui.window, ui.cx, true);
        self.sync(ui.window, ui.cx);
        job
    }

    pub(in crate::grid::workspace) fn command_prompt_area(&self) -> Option<Rect> {
        let prompt = self.command_prompt.as_ref()?;
        let area = self.layout.visible_region(self.layout.pane_area());
        Some(GridDialog::new(area).centered(84, if prompt.input.is_some() { 8 } else { 12 }))
    }

    pub(in crate::grid::workspace) fn command_prompt_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.retire_stale_prompt() {
            self.sync(window, cx);
            return;
        }
        if let Some(field) = self
            .command_prompt
            .as_mut()
            .and_then(|prompt| prompt.input.as_mut())
        {
            if !field.insert(text) {
                self.warn_command_prompt(i18n::text("command_prompt.invalid").into(), window, cx);
            }
            self.sync(window, cx);
        }
    }

    pub(in crate::grid::workspace) fn command_prompt_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if input_fields::prompt_interrupt(&crate::ui::keys::chord(&event.keystroke)) {
            if !event.is_held {
                self.protected_response(
                    "prompt.cancel",
                    json!({}),
                    Call::user(Source::Keyboard),
                    window,
                    cx,
                );
            }
        } else if !self.protected_response_key(event, window, cx) {
            return !self.accepts_native_text();
        }
        if !event.is_held && self.command_prompt.is_none() {
            self.held_close_key = Some(event.keystroke.key.clone());
        }
        true
    }

    pub(in crate::grid::workspace) fn press_command_prompt(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(area) = self.command_prompt_area() else {
            return;
        };
        let prompt = self.command_prompt.as_ref().unwrap();
        let (x, y) = self.metrics.cell(event.position);
        if event.button != MouseButton::Left || event.click_count != 1 || !area.contains(x, y) {
            return;
        }
        self.keymap.protected.cancel();
        if y == area.y + area.h.saturating_sub(2)
            && let Some(choice) = GridConfirm::hit(
                &prompt.slots(area, &self.spacing, &self.command_hints()),
                x - area.x,
            )
        {
            self.protected_response(
                choice.id(),
                json!({}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
        } else if y == area.y + INPUT_ROW
            && let Some(input) = &mut self.command_prompt.as_mut().unwrap().input
        {
            let offset = f32::from(event.position.x - area.pixels(self.metrics).left())
                / self.metrics.cw
                - 2.;
            input.place(
                offset,
                area.w.saturating_sub(4),
                &self.spacing,
                event.modifiers.shift,
            );
            self.sync(window, cx);
        }
    }

    fn command_prompt_action(
        &mut self,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(prompt) = self.command_prompt.as_mut() else {
            return;
        };
        self.notifications.clear_prompt_notices();
        self.keymap.protected.cancel();
        match choice {
            Choice::Previous => {
                prompt.pages.pop();
            }
            Choice::Next(next) => prompt.pages.push(next),
            Choice::Cancel | Choice::Confirm => {
                return self.finish_command_prompt(matches!(choice, Choice::Confirm), window, cx);
            }
        }
        self.sync(window, cx);
    }

    fn finish_command_prompt(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.keymap.protected.cancel();
        let Some(prompt) = self.command_prompt.take() else {
            return;
        };
        if !accept || prompt.completion.is_cancelled() {
            prompt.cancel();
        } else if prompt
            .picker_file
            .as_ref()
            .is_some_and(|file| self.picker_external_target().as_ref().ok() != Some(file))
            || prompt
                .overwrite
                .as_ref()
                .is_some_and(|file| !file.unchanged())
        {
            self.show_notice(
                MessageLevel::Warning,
                i18n::text("file_history.stale").into(),
                window,
                cx,
            );
            prompt
                .completion
                .finish(Err(Failure::unavailable("stale_path")));
        } else {
            let registry = self.command_registry.clone();
            let job = if let Some(input) = &prompt.input {
                let Ok(answer) = prompt.request.parse_answer(input.value.clone()) else {
                    self.command_prompt = Some(prompt);
                    self.warn_command_prompt(
                        i18n::text("command_prompt.invalid").into(),
                        window,
                        cx,
                    );
                    return;
                };
                prompt
                    .request
                    .answer(answer, &registry, self, Ui::new(window, cx))
            } else if let Some(modifiers) = prompt.ex_modifiers {
                // A parser-issued approval may open a new tab or a vertical split.
                self.with_ex_window_modifiers(modifiers, |ws| {
                    prompt.request.approve(&registry, ws, Ui::new(window, cx))
                })
            } else {
                prompt.request.approve(&registry, self, Ui::new(window, cx))
            };
            if job.status() == Status::Running {
                cx.spawn(async move |_, _| {
                    prompt.completion.finish_guarded(job.wait_guarded().await)
                })
                .detach();
            } else if let Some(result) = job.into_guarded() {
                prompt.completion.finish_guarded(result);
            }
        }
        #[cfg(windows)]
        self.sync_native_ime(window, cx, true);
        self.sync(window, cx);
    }
}
