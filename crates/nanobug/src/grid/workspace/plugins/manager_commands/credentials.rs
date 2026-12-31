//! Local responses can act only on the current masked field or on a visible review row.
use super::super::Target;
use super::*;
use nanobug::shortcuts::bindings::{Binding, Layer};

pub(in crate::grid::workspace) fn credential_controls() -> impl Iterator<Item = Binding> {
    let answers = [
        ("Enter", "credential.confirm", None),
        ("Escape", "credential.cancel", None),
        ("q", "credential.cancel", Some(false)),
    ]
    .into_iter()
    .map(|(key, id, text)| {
        let mut binding = Binding::new(Layer::Host, key, id)
            .unwrap()
            .modal("credential");
        binding.text = text;
        binding
    });
    let navigation = [
        ("Up", "previous"),
        ("k", "previous"),
        ("Down", "next"),
        ("j", "next"),
        ("Home", "first"),
        ("End", "last"),
    ]
    .into_iter()
    .map(|(key, to)| {
        let mut binding = Binding::new(Layer::Host, key, "credential.move")
            .unwrap()
            .modal("credential")
            .args(json!({"to":to}));
        binding.text = Some(false);
        binding
    });
    answers.chain(navigation)
}

#[derive(Deserialize)]
struct ReviewClick {
    index: usize,
    activate: bool,
}

pub(super) fn register(registry: &mut HostRegistry) -> CommandResult<()> {
    for (id, label, cancel) in [
        (
            "credential.confirm",
            "plugin_controls.credential_confirm",
            false,
        ),
        (
            "credential.cancel",
            "plugin_controls.credential_cancel",
            true,
        ),
    ] {
        registry.register_named::<NoArgs, ()>(
            id,
            definition(id, label).sources([OriginKind::User]),
            move |ws, req, _| {
                ws.check_protected_response(
                    req,
                    ws.credential_ui_active() && (ws.credential_field() || ws.credential_review()),
                )
            },
            move |ws, ui, _, _| ws.answer_credential(cancel, ui),
        )?;
    }
    registry.register_named::<Move, ()>(
        "credential.move",
        definition("credential.move", "plugin_controls.credential_move")
            .sources([OriginKind::User])
            .parameter(
                Parameter::new("to", Type::choices(["next", "previous", "first", "last"]))
                    .default_value("next"),
            )
            .repeat(Repeat::Allowed),
        |ws, req, _| {
            ws.check_protected_response(req, ws.credential_ui_active() && ws.credential_review())
        },
        |ws, ui, _, args| {
            let view = ws.plugin_manager_view();
            let area = ws.plugin_manager_area();
            let count = view.plugin_row_count(area);
            let delta = args.to.delta(view.entries_area(area).h.max(1) as isize);
            let previous = ws.plugins.manager.selection;
            ws.plugins.manager.move_list_selection(delta, count);
            if ws.plugins.manager.selection != previous {
                ws.keymap.protected.changed_target();
            }
            ws.plugin_refresh(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<ReviewClick, ()>(
        "credential.select",
        definition("credential.select", "plugin_controls.credential_select")
            .sources([OriginKind::User])
            .parameter(Parameter::new("index", Type::Unsigned))
            .parameter(Parameter::new("activate", Type::Bool).default_value(false)),
        |ws, req, args| {
            ws.check_protected_response(
                req,
                matches!(req.call.origin(), Origin::User(Source::Pointer))
                    && ws.credential_ui_active()
                    && ws.credential_review()
                    && args.index
                        < ws.plugin_manager_view()
                            .plugin_row_count(ws.plugin_manager_area()),
            )
        },
        |ws, ui, _, args| {
            ws.keymap.protected.cancel();
            ws.plugins.manager.select_row(args.index);
            if args.activate {
                return ws.answer_credential(false, ui);
            }
            ws.plugin_refresh(ui.window, ui.cx);
            Execution::success(())
        },
    )
}

impl Workspace {
    fn credential_review(&self) -> bool {
        self.plugins.manager.prompt.is_none() && self.plugins.credential_draft.is_some()
    }

    fn answer_credential(&mut self, cancel: bool, ui: Ui<'_, '_, Self>) -> Execution<()> {
        self.keymap.protected.cancel();
        let mut job = Execution::success(());
        if self.credential_field() {
            // A non-empty field always goes to review, including on cancellation.
            self.finish_plugin_prompt(cancel, ui.window, ui.cx);
        } else if cancel {
            self.edit_plugin_credential();
        } else {
            match self.selected_manager_action() {
                Some(Target::ApplyCredential) => {
                    job = self.save_plugin_credential(ui.window, ui.cx)
                }
                Some(Target::EditCredential) => self.edit_plugin_credential(),
                Some(Target::DiscardCredential) => {
                    self.plugins.credential_draft = None;
                    self.finish_credential_close(ui.window, ui.cx);
                }
                _ => {
                    return Execution::failure(Failure::unavailable(
                        "credential_draft_unavailable",
                    ));
                }
            }
        }
        self.plugin_refresh(ui.window, ui.cx);
        job
    }
}
