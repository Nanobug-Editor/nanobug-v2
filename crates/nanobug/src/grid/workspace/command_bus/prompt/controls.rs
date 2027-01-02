//! Only the choices on this page are actionable. No response accepts answer data.
use super::{Choice, CommandPrompt, HostRegistry, Rect, TextSpacing, Workspace, input_fields};
use crate::{
    grid::workspace::keymap::Hints,
    ui::components::{
        grid_confirm::{ConfirmLayout, ConfirmRow, GridConfirm},
        grid_shortcut::GridShortcut,
    },
};
use nanobug::{
    commands::{CommandResult, Definition, Execution, NoArgs, OriginKind, Risk, TargetKind},
    i18n,
    shortcuts::bindings::{Binding, Layer},
};

pub(super) fn register_commands(registry: &mut HostRegistry) -> CommandResult<()> {
    for (id, label) in [
        ("prompt.confirm", "commands.prompt_confirm"),
        ("prompt.cancel", "commands.prompt_cancel"),
        ("prompt.next_page", "commands.prompt_next_page"),
        ("prompt.previous_page", "commands.prompt_previous_page"),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            Definition::new(label, TargetKind::Global)
                .permission(id)
                .sources([OriginKind::User])
                .risk(Risk::Low),
            |ws, req, _| ws.check_protected_response(req, ws.prompt_choice(&req.id).is_some()),
            |ws, ui, req, _| {
                let choice = ws.prompt_choice(&req.id).expect("validated prompt action");
                ws.command_prompt_action(choice, ui.window, ui.cx);
                Execution::success(())
            },
        )?;
    }
    Ok(())
}

pub(in crate::grid::workspace) fn prompt_bindings(keys: &mut Vec<Binding>) {
    keys.extend(input_fields::bindings("command_prompt", "prompt.text"));
    keys.extend(input_fields::paste_bindings("prompt.paste").map(|b| b.modal("command_prompt")));
    keys.extend(prompt_controls());
}

pub(in crate::grid::workspace) fn prompt_controls() -> impl Iterator<Item = Binding> {
    [
        ("Enter", "prompt.confirm", Some(true)),
        ("Escape", "prompt.cancel", None),
        ("y", "prompt.confirm", Some(false)),
        ("Y", "prompt.confirm", Some(false)),
        ("n", "prompt.cancel", Some(false)),
        ("N", "prompt.cancel", Some(false)),
        ("PageDown", "prompt.next_page", Some(false)),
        ("PageUp", "prompt.previous_page", Some(false)),
    ]
    .into_iter()
    .map(|(key, id, text)| {
        let mut binding = Binding::new(Layer::Host, key, id)
            .unwrap()
            .modal("command_prompt");
        binding.text = text;
        binding
    })
}

impl Choice {
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Confirm => "prompt.confirm",
            Self::Cancel => "prompt.cancel",
            Self::Next(_) => "prompt.next_page",
            Self::Previous => "prompt.previous_page",
        }
    }
}

impl Workspace {
    pub(in crate::grid::workspace) fn prompt_choice_available(&self, id: &str) -> bool {
        self.prompt_choice(id).is_some()
    }

    fn prompt_choice(&self, id: &str) -> Option<Choice> {
        let prompt = self.command_prompt.as_ref()?;
        prompt
            .choices(self.command_prompt_area()?, &self.spacing)
            .into_iter()
            .find(|choice| choice.id() == id)
    }
}

impl CommandPrompt {
    /// The review text, input and actions must fit together inside `area`.
    pub(super) fn fits(area: Rect) -> bool {
        area.w >= 28 && area.h >= 8
    }

    fn choices(&self, area: Rect, spacing: &TextSpacing) -> Vec<Choice> {
        if !Self::fits(area) {
            return vec![Choice::Cancel];
        }
        if self.input.is_some() {
            return vec![Choice::Confirm, Choice::Cancel];
        }
        let mut choices = Vec::new();
        if !self.pages.is_empty() {
            choices.push(Choice::Previous);
        }
        choices.push(
            self.page(area, spacing)
                .1
                .map_or(Choice::Confirm, Choice::Next),
        );
        choices.push(Choice::Cancel);
        choices
    }

    /// Center this page's active `hints` above the border of `area` using grid `spacing`.
    pub(super) fn buttons(
        &self,
        area: Rect,
        spacing: &TextSpacing,
        hints: &Hints<'_>,
    ) -> ConfirmLayout<Choice> {
        let choices = self.choices(area, spacing).into_iter().map(|choice| {
            let key = hints.primary(choice.id()).map(|key| match key.as_str() {
                "Escape" => "Esc".into(),
                "PageUp" => "PgUp".into(),
                "PageDown" => "PgDn".into(),
                _ => key,
            });
            let button = match choice {
                Choice::Confirm if self.input.is_some() => GridShortcut::assigned_button("✓", key),
                Choice::Cancel if self.input.is_some() => GridShortcut::assigned_button("✕", key),
                Choice::Confirm => {
                    GridShortcut::assigned_label(i18n::text("command_prompt.yes"), key.as_deref())
                }
                Choice::Cancel => {
                    GridShortcut::assigned_label(i18n::text("command_prompt.no"), key.as_deref())
                }
                Choice::Previous => GridShortcut::assigned_button("↑", key),
                Choice::Next(_) => GridShortcut::assigned_button("↓", key),
            };
            (choice, button)
        });
        GridConfirm::new(choices).layout(area, ConfirmRow::bottom(1).centered(), spacing)
    }
}
