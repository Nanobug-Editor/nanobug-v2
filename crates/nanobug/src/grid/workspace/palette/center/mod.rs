//! Manage physical bindings without executing the selected command.
mod catalog;
mod edit;
mod feedback;
mod sequences;
mod transfer;
use super::{
    Binding, Call, CommandResult, Context, Execution, Failure, HostRegistry, Invocation,
    KeyDownEvent, Kind, Layer, Location, MouseDownEvent, Palette, Parameter, Press, Rect, Row,
    Source, Type, Window, Workspace, command, declare_commands, i18n, json,
};
use crate::grid::{
    keymap::{Entry, Location as Scope},
    render::MessageLevel,
    windows::palette::center::{
        Assignment, Catalog, Choice, Op, Preferences, Replacement, Review, action,
    },
    workspace::keymap::key_label,
};
use nanobug::commands::{Origin, Status};
use serde::{Deserialize, Serialize};

/// An answer about a draft or review belongs to the user viewing that page.
fn authorize_center_write(call: &Call) -> CommandResult<()> {
    if !matches!(
        call.origin(),
        Origin::User(Source::Keyboard | Source::Pointer | Source::Menu)
    ) || call.chain().count() != 1
        || !call.permits("keymap.write")
    {
        return Err(Failure::denied("direct_user_required"));
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Control {
    action: Op,
}

declare_commands! {
    pub(in crate::grid::workspace) fn register_commands(registry:&mut HostRegistry) {
        const CONTROL: Command<Control,()> = "keymap.control" {
            definition:command("key_center.manage").parameter(Parameter::new("action",Type::choices(["record","stop","save","edit","close","add","primary","toggle","unbind","delete","search","clear","global","project","profiles","vim","reset","confirm","replace","more","inspect","provider","composites","new","bind","input","output","move_up","move_down","copy","execute","local","promote","export","import","restore","review_imports"]))),
            available: |ws,_,args| if ws.is_keymap_center()&&ws.palette.as_ref().is_some_and(|p|p.enabled(args.action)){Ok(())}else{Err(Failure::unavailable("palette_closed"))},
            handler: |ws,ui,invocation,args| {
                ws.run_center_action(args.action, invocation, ui.window, ui.cx)
            },
        }
    }
}

pub(super) fn captions(
    hints: &super::Hints<'_>,
) -> crate::grid::windows::palette::center::Captions {
    crate::grid::windows::palette::center::Captions::from_keys(|op| {
        hints.primary_for(CONTROL.id, &action(op))
    })
}

pub(super) fn default_bindings(bindings: &mut Vec<Binding>) {
    for &(op, label) in Op::SHORTCUTS {
        let caption =
            crate::ui::components::grid_shortcut::GridShortcut::localized_button(i18n::text(label));
        let key = caption.legend().to_ascii_lowercase();
        let mut binding = Binding::new(Layer::Profile, &key, CONTROL.id)
            .unwrap()
            .modal("keymap")
            .args(action(op));
        binding.text = Some(false);
        bindings.push(binding);
    }
    for (keys, op) in [("Tab", Op::Search), ("Ctrl+s", Op::Save)] {
        bindings.push(
            Binding::new(Layer::Profile, keys, CONTROL.id)
                .unwrap()
                .modal("keymap")
                .args(action(op)),
        );
    }
}

impl Workspace {
    pub(super) fn is_keymap_center(&self) -> bool {
        self.palette
            .as_ref()
            .is_some_and(|p| p.kind() == Kind::Bindings)
    }

    pub(super) fn open_bindings(
        &mut self,
        location: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_palette(window, cx);
        let scope = [Scope::Project, Scope::Session]
            .into_iter()
            .find(|&scope| {
                self.keymap_source(scope).is_some_and(|prefix| {
                    location
                        .origin
                        .as_deref()
                        .is_some_and(|o| o.starts_with(&format!("{prefix}#")))
                })
            })
            .unwrap_or(Scope::Global);
        let catalog = self.binding_catalog(scope);
        let query = location
            .command
            .or_else(|| location.keys.clone())
            .unwrap_or_default();
        let mut page = Palette::bindings(catalog, query, scope);
        page.locate(location.origin.as_deref(), location.keys.as_deref());
        self.palette = Some(page);
        self.sync(window, cx);
    }

    pub(super) fn update_center(&self, page: &mut Palette) {
        if let Some(scope) = page.center_scope() {
            self.refresh_sequences(page, scope);
            page.reload_bindings(self.binding_catalog(scope));
        }
    }

    pub(super) fn edit_selected_key(
        &mut self,
        adding: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parameters = self
            .palette
            .as_ref()
            .and_then(Palette::selected)
            .and_then(|row| {
                self.command_registry().definition(&row.id).map(|def| {
                    let preset = def
                        .aliases
                        .iter()
                        .find(|a| a.id == row.id)
                        .map(|a| &a.preset);
                    def.parameters
                        .iter()
                        .filter(|p| !preset.is_some_and(|a| a.get(&p.name).is_some()))
                        .cloned()
                        .collect()
                })
            })
            .unwrap_or_default();
        let owner = self
            .palette
            .as_ref()
            .and_then(Palette::center_scope)
            .and_then(|scope| self.keymap_source(scope));
        if let Some(page) = self.palette.as_mut() {
            page.edit_binding(adding, owner, parameters);
        }
        self.sync(window, cx);
    }

    pub(super) fn finish_center_field(&mut self) -> CommandResult<()> {
        if let Some(page) = self.palette.as_mut() {
            page.finish_field(false).map_err(Failure::failed)?;
        }
        Ok(())
    }

    fn accept_binding_selection(
        &mut self,
        req: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        self.finish_text_input(window, cx);
        if self.palette.as_ref().and_then(Palette::review).is_some() {
            self.close_palette(window, cx);
            return Execution::success(());
        }
        if let Some((scope, choice)) = self.palette.as_ref().and_then(Palette::preference) {
            let (id, args) = match choice {
                Choice::Action(op) => {
                    if let Some(page) = self.palette.as_mut()
                        && page.back()
                        && page.enabled(op)
                    {
                        return self.center_action(op, req, window, cx);
                    }
                    return Execution::failure(Failure::unavailable("palette_selection"));
                }
                Choice::Profile(Some(profile)) => (
                    "keymap.select_profile",
                    json!({"scope":scope,"profile":profile}),
                ),
                Choice::Profile(None) => ("keymap.reset_profile", json!({"scope":scope})),
                Choice::Vim(Some(enabled)) => {
                    ("keymap.set_vim", json!({"scope":scope,"enabled":enabled}))
                }
                Choice::Vim(None) => ("keymap.set_vim", json!({"scope":scope})),
            };
            let task = self.execute_command(id, args, req.call.clone(), window, cx);
            if task.status() == Status::Success {
                self.close_palette(window, cx);
            }
            return Self::control_result(task, req, cx);
        }
        if let Some(page) = self.palette.as_mut()
            && page.draft().is_some()
        {
            let entering_keys = page.editing_keys();
            if let Err(message) = page.activate_field() {
                return Execution::failure(Failure::failed(message));
            } else if entering_keys {
                self.warn_center_keys(window, cx);
            }
            self.sync(window, cx);
        } else if self
            .palette
            .as_ref()
            .and_then(Palette::selected)
            .is_some_and(|row| self.missing_plugin_binding(&row.id).is_some())
        {
            return self.center_action(Op::Provider, req, window, cx);
        } else {
            self.edit_selected_key(false, window, cx);
        }
        Execution::success(())
    }

    pub(super) fn press_center(
        &mut self,
        event: &MouseDownEvent,
        area: Rect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let origin = area.pixels(self.metrics).origin;
        let x = f32::from(event.position.x - origin.x) / self.metrics.cw;
        let y = f32::from(event.position.y - origin.y) / self.metrics.lh;
        self.finish_text_input(window, cx);
        let buttons = Self::palette_buttons(&self.command_hints());
        let Some(p) = self.palette.as_mut() else {
            return;
        };
        let press = if x < 0. || y < 0. || x >= area.w as f32 || y >= area.h as f32 {
            Some(Press::Button(Op::Close))
        } else {
            p.press_center(
                area,
                (x, y),
                event.click_count == 2,
                &buttons,
                &self.spacing,
            )
        };
        if let Some(op) = self.palette_press_action(press, window, cx) {
            self.run_user_command(
                CONTROL.id,
                action(op),
                Call::user(Source::Pointer),
                window,
                cx,
            );
        } else {
            self.sync(window, cx);
        }
    }

    pub(super) fn record_center_stroke(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(p) = self.palette.as_mut().filter(|p| p.recording()) else {
            return false;
        };
        if !event.is_held && !event.prefer_character_input {
            // The draft owns the task. A new stroke, Stop, blur, or dropping the
            // page cancels the previous timeout, including when opening another draft.
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1500);
            let delay = super::super::deadline::timeout(cx.background_executor(), deadline);
            let timer = cx.spawn_in(window, async move |view, cx| {
                delay.await;
                let _ = cx.update(|window, cx| {
                    let _ = view.update(cx, |ws, cx| {
                        if ws.palette.as_ref().is_some_and(Palette::recording) {
                            ws.set_recording(false, window, cx);
                        }
                    });
                });
            });
            if !crate::ui::keys::stroke(&event.keystroke).is_ok_and(|k| p.record(&k, timer)) {
                self.show_notice(
                    MessageLevel::Warning,
                    i18n::text("key_center.invalid").into(),
                    window,
                    cx,
                );
            }
            self.refresh_palette(cx);
        }
        true
    }

    fn set_recording(&mut self, recording: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_text_input(window, cx);
        if let Some(p) = self.palette.as_mut() {
            p.toggle_record(recording);
        }
        if !recording {
            self.warn_center_keys(window, cx);
        }
        self.sync(window, cx);
    }

    /// Palette commands and center buttons can navigate without consuming a key.
    pub(super) fn run_center_action(
        &mut self,
        op: Op,
        req: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        let before = self
            .palette
            .as_ref()
            .filter(|_| self.keymap.resolver.prefix().is_some())
            .map(Palette::center_target);
        let result = self.center_action(op, req, window, cx);
        if before.is_some() && before != self.palette.as_ref().map(Palette::center_target) {
            self.cancel_registered_prefix(cx);
        }
        result
    }

    fn center_action(
        &mut self,
        op: Op,
        req: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        if op != Op::Close && self.palette.as_ref().is_some_and(Palette::in_transfer) {
            return Execution::ready(self.manage_transfer(op, &req.call, window, cx));
        }
        if op != Op::Close && self.palette.as_ref().is_some_and(Palette::in_sequences) {
            return self.manage_sequences(op, req, window, cx);
        }
        if matches!(op, Op::Record | Op::Save)
            && let Err(error) = self.finish_center_field()
        {
            return Execution::failure(error);
        }
        match op {
            Op::Export | Op::Import | Op::Restore | Op::ReviewImports => {
                return Execution::ready(self.manage_transfer(op, &req.call, window, cx));
            }
            Op::Composites
            | Op::New
            | Op::Bind
            | Op::Input
            | Op::Output
            | Op::MoveUp
            | Op::MoveDown
            | Op::Copy
            | Op::Execute
            | Op::Local
            | Op::Promote => return self.manage_sequences(op, req, window, cx),
            Op::Edit => return self.accept_binding_selection(req, window, cx),
            Op::Provider => {
                if let Some(id) = self
                    .palette
                    .as_ref()
                    .and_then(Palette::selected)
                    .map(|row| row.id.clone())
                {
                    self.close_palette(window, cx);
                    self.repair_plugin_binding(&id, window, cx);
                }
            }
            Op::Reset | Op::Confirm | Op::Replace => {
                self.finish_text_input(window, cx);
                return Execution::ready(self.review_bindings(op, req.call.clone(), window, cx));
            }
            Op::Clear => {
                self.finish_text_input(window, cx);
                if let Some(page) = self.palette.as_mut() {
                    page.clear_parameter();
                }
                self.sync(window, cx);
            }
            Op::Inspect => {
                let task = self.execute_command(
                    super::DIAGNOSE.id,
                    json!({}),
                    req.call.clone(),
                    window,
                    cx,
                );
                return Self::control_result(task, req, cx);
            }
            Op::Profiles | Op::Vim | Op::More => {
                self.finish_text_input(window, cx);
                if let Some(p) = self.palette.as_mut() {
                    p.pick_preference(op);
                }
                self.sync(window, cx);
            }
            Op::Global | Op::Project => {
                self.finish_text_input(window, cx);
                let scope = if op == Op::Global {
                    Scope::Global
                } else {
                    Scope::Project
                };
                let catalog = self.binding_catalog(scope);
                if let Some(p) = self.palette.as_mut() {
                    p.set_scope(scope);
                    p.reload_bindings(catalog);
                }
                self.sync(window, cx);
            }
            Op::Add | Op::Search => {
                self.finish_text_input(window, cx);
                if op == Op::Add {
                    self.edit_selected_key(true, window, cx);
                    return Execution::success(());
                }
                if let Some(p) = self.palette.as_mut() {
                    p.toggle_search();
                }
                self.sync(window, cx);
            }
            Op::Close => self.close_palette(window, cx),
            Op::Record | Op::Stop => self.set_recording(op == Op::Record, window, cx),
            Op::Save | Op::Delete | Op::Toggle | Op::Unbind | Op::Primary => {
                self.warn_center_keys(window, cx);
                return Execution::ready(self.edit_assignment(op, req.call.clone(), window, cx));
            }
        }
        Execution::success(())
    }
}
