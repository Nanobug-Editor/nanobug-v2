//! Commands run against the original focus after dismissing the palette.
mod catalog;
pub(super) mod center;
mod details;
mod diagnosis;
use super::{Workspace, command_bus::HostRegistry, input_fields, keymap::Hints};
use crate::{
    grid::{
        render::{MessageLevel, Rect},
        windows::palette::{Action, Buttons, Kind, Palette, Press, Row, center::Op},
    },
    ui::components::grid_dialog::GridDialog,
};
pub(super) use diagnosis::{Diagnosis, Location};
use gpui::{Context, KeyDownEvent, MouseButton, MouseDownEvent, ScrollEvent, Window, px};
use nanobug::animation::scroll::ScrollInput;
use nanobug::{
    commands::{
        Call, CommandResult, Definition, Execution, Failure, Invocation, NoArgs, Origin,
        OriginKind, Parameter, Repeat, Risk, Source, TargetKind, Type, declare_commands,
    },
    i18n,
    shortcuts::bindings::{Binding, Layer},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Serialize, Deserialize)]
struct Move {
    rows: i64,
    #[serde(default)]
    page: bool,
    pointer: Option<PointerMove>,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum PointerMove {
    Wheel,
    Select,
}

fn command(name: &'static str) -> Definition {
    Definition::new(name, TargetKind::Global)
        .sources([OriginKind::User])
        .risk(Risk::Low)
}

declare_commands! {
    pub(super) fn register_commands(registry: &mut HostRegistry) {
        pub(super) const OPEN: Command<NoArgs, ()> = "palette.open" {
            definition: command("palette.title"),
            available: |ws, _, _| can_open(ws),
            handler: |ws, ui, _, _| {
                ws.open_palette(ui.window, ui.cx);
                Execution::success(())
            },
        }
        pub(super) const DIAGNOSE: Command<NoArgs, ()> = "keymap.diagnose" {
            definition: command("palette.diagnose"),
            available: |ws, _, _| {
                if ws.palette.as_ref().is_some_and(Palette::can_diagnose) && ws.command_prompt.is_none() && !ws.plugins.protects_input() {Ok(())} else {can_open(ws)}
            },
            handler: |ws, ui, _, _| {
                ws.start_diagnosis(ui.window, ui.cx);
                Execution::success(())
            },
        }
        pub(super) const SETTINGS: Command<Location, ()> = "keymap.open" {
            definition: command("palette.settings")
                .parameter(Parameter::new("command",Type::String).optional())
                .parameter(Parameter::new("keys",Type::String).optional())
                .parameter(Parameter::new("origin",Type::String).optional()),
            available: |ws, _, _| can_open(ws),
            handler: |ws, ui, _, location| {
                ws.open_bindings(location,ui.window,ui.cx);
                Execution::success(())
            },
        }
        const TEXT: Command<input_fields::FieldArgs, ()> = "palette.text" {
            definition: input_fields::schema(command("palette.text").permission(TEXT.id)),
            available: |ws, invocation, _| {
                input_fields::permit(ws, invocation, matches!(ws.shortcut_modal(), Some("palette" | "keymap")))
            },
            handler: |ws, ui, _, args| {
                ws.palette.as_mut().unwrap().edit(args.action, args.extend);
                ws.sync(ui.window, ui.cx);
                Execution::success(())
            },
        }
        const PASTE: Command<NoArgs, ()> = "palette.paste" {
            definition: command("palette.paste").permission(PASTE.id)
                .permission("clipboard.read").risk(Risk::Medium),
            available: |ws, invocation, _| {
                input_fields::permit(ws, invocation, matches!(ws.shortcut_modal(), Some("palette" | "keymap")))
            },
            handler: |ws, ui, _, _| {
                if let Some(text) = ui.cx.read_from_clipboard().and_then(|item| item.text()) {
                    ws.commit_pasted_text(&text, ui.window, ui.cx);
                }
                Execution::success(())
            },
        }
        const RUN: Command<NoArgs, ()> = "palette.execute" {
            definition: command("palette.run"),
            available: |ws, _, _| has_palette(ws),
            handler: |ws, ui, invocation, _| {
                if ws.is_keymap_center() {
                    return ws.run_center_action(Op::Edit, invocation, ui.window, ui.cx)
                }
                ws.run_selection(invocation, ui.window, ui.cx)
            },
        }
        const MOVE: Command<Move, ()> = "palette.move" {
            definition: command("palette.navigate").repeat(Repeat::Allowed)
                .parameter(Parameter::new("rows",Type::Integer))
                .parameter(Parameter::new("page",Type::Bool).default_value(false))
                .parameter(Parameter::new("pointer",Type::choices(["wheel","select"])).optional()),
            available: |ws, req, args| ws.check_palette_move(req, args),
            handler: |ws, ui, _, args| {
                if matches!(args.pointer, Some(PointerMove::Wheel)) {
                    ws.repaint_palette(ScrollInput::Wheel(args.rows as isize), ui.window, ui.cx);
                    return Execution::success(());
                }
                let before = ws.palette.as_ref().map(Palette::navigation_target);
                if let Err(error) = ws.finish_center_field() {
                    return Execution::failure(error);
                }
                if let Some(area) = ws.palette_area() && let Some(palette) = &mut ws.palette {
                    let selecting = matches!(args.pointer, Some(PointerMove::Select));
                    if selecting {
                        let index = args.rows as usize;
                        if !palette.can_select(area, index) {
                            return Execution::failure(Failure::unavailable("palette_selection"));
                        }
                        palette.select_row(index);
                    } else {
                        let step = if args.page {palette.body(area).h.max(1)} else {1};
                        palette.move_by((args.rows as isize).saturating_mul(step as isize));
                    }
                    if before != Some(palette.navigation_target())
                        && (selecting || ws.keymap.resolver.prefix().is_some())
                    {
                        ws.cancel_registered_prefix(ui.cx);
                    }
                    if !selecting {
                        ws.repaint_palette(ScrollInput::Reveal, ui.window,ui.cx);
                    }
                }
                Execution::success(())
            },
        }
        const DETAILS: Command<NoArgs, ()> = "palette.details" {
            definition: command("palette.details"),
            available: |ws, _, _| match ws.palette.as_ref() {
                Some(p) if matches!(p.kind(),Kind::Commands|Kind::Details) && p.selected().is_some() => Ok(()),
                _ => Err(Failure::unavailable("palette_closed")),
            },
            handler: |ws, ui, _, _| {
                ws.toggle_details(ui.window, ui.cx);
                Execution::success(())
            },
        }
        const CLOSE: Command<NoArgs, ()> = "palette.close" {
            definition: command("palette.close"),
            available: |ws, _, _| has_palette(ws),
            handler: |ws, ui, invocation, _| {
                if ws.is_keymap_center() {
                    return ws.run_center_action(Op::Close, invocation, ui.window, ui.cx)
                }
                ws.close_palette(ui.window, ui.cx);
                Execution::success(())
            },
        }
    }
}

fn can_open(ws: &Workspace) -> CommandResult<()> {
    if ws.modal_open() || ws.plugins.protects_input() {
        Err(Failure::unavailable("modal_busy"))
    } else {
        Ok(())
    }
}

fn has_palette(ws: &Workspace) -> CommandResult<()> {
    ws.palette
        .as_ref()
        .map(|_| ())
        .ok_or_else(|| Failure::unavailable("palette_closed"))
}

pub(super) fn default_bindings(bindings: &mut Vec<Binding>) {
    bindings.push(Binding::new(Layer::Profile, "Ctrl+Shift+P", OPEN.id).expect("command palette"));
    center::default_bindings(bindings);
    for modal in ["palette", "keymap"] {
        bindings.extend(input_fields::bindings(modal, TEXT.id));
        bindings.extend(input_fields::paste_bindings(PASTE.id).map(|b| b.modal(modal)));
    }
    for modal in ["palette", "key_inspector", "keymap"] {
        for (key, rows, page) in [
            ("Up", -1, false),
            ("Down", 1, false),
            ("PageUp", -1, true),
            ("PageDown", 1, true),
        ] {
            bindings.push(
                Binding::new(Layer::Profile, key, MOVE.id)
                    .expect("palette navigation")
                    .modal(modal)
                    .args(json!({"rows":rows,"page":page})),
            );
        }
        for (key, id) in [
            ("Enter", RUN.id),
            ("Escape", CLOSE.id),
            ("Ctrl+d", DIAGNOSE.id),
            ("Tab", DETAILS.id),
        ] {
            if modal == "keymap" && id == DETAILS.id {
                continue;
            }
            bindings.push(
                Binding::new(Layer::Profile, key, id)
                    .expect("palette key")
                    .modal(modal),
            );
        }
    }
}

impl Workspace {
    fn prepare_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_text_input(window, cx);
        self.palette = None;
        self.diagnosis = None;
        self.dismiss_sequence_hint(cx);
        // A count on its own has no sequence hint to dismiss.
        self.cancel_pending_pane_input();
        self.dismiss_completion(cx);
        self.dismiss_definition_hover(cx);
        self.pane_resize = None;
        self.hovered_controls = None;
    }

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_palette(window, cx);
        self.palette = Some(Palette::new(self.palette_rows()));
        self.sync(window, cx);
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.as_ref().is_some_and(Palette::editing_field) {
            self.finish_text_input(window, cx);
            if let Some(page) = self.palette.as_mut() {
                let _ = page.finish_field(true);
            }
            self.sync(window, cx);
            return;
        }
        if self
            .palette
            .as_mut()
            .is_some_and(Palette::leave_sequence_section)
        {
            self.sync(window, cx);
            return;
        }
        if self.palette.as_mut().is_some_and(Palette::back) {
            self.sync(window, cx);
            return;
        }
        self.finish_text_input(window, cx);
        self.palette = None;
        self.diagnosis = None;
        self.dismiss_sequence_hint(cx);
        self.sync(window, cx);
    }

    /// Only an actual keyboard or pointer gesture on this palette originates here.
    pub(super) fn palette_source(&self, id: &str, source: Source) -> Source {
        if id == RUN.id && self.palette.is_some() && !self.is_keymap_center() {
            Source::Palette
        } else {
            source
        }
    }

    fn run_selection(
        &mut self,
        req: &Invocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Execution<()> {
        if self
            .palette
            .as_ref()
            .is_some_and(|p| p.kind() == Kind::Details)
        {
            self.close_palette(window, cx);
            return Execution::success(());
        }
        let Some(item) = self
            .palette
            .as_ref()
            .and_then(Palette::selected)
            .filter(|row| row.disabled.is_none())
        else {
            return Execution::failure(Failure::unavailable("palette_selection"));
        };
        if item
            .registration
            .as_ref()
            .is_some_and(|stamp| !stamp.current(self.command_registry(), &item.id))
        {
            self.refresh_palette_keymap(cx);
            self.repaint_palette(ScrollInput::Reveal, window, cx);
            return Execution::failure(Failure::unavailable("changed_command"));
        }
        let Some(target) = item.target.clone() else {
            return Execution::failure(Failure::unavailable("inactive_target"));
        };
        let id = item.id.clone();
        let args = item.args.clone();
        let kind = self.palette.as_ref().map(Palette::kind);
        let id = if kind == Some(Kind::Report) {
            SETTINGS.id.to_owned()
        } else {
            id
        };
        self.close_palette(window, cx);
        let task = self.execute_recorded_command(
            &id,
            args,
            req.call.clone().with_initial_target(target),
            window,
            cx,
        );
        Self::control_result(task, req, cx)
    }

    pub(super) fn palette_area(&self) -> Option<Rect> {
        let palette = self.palette.as_ref()?;
        let visible = self.layout.visible_region(self.layout.pane_area());
        Some(GridDialog::new(visible).centered(96, palette.height()))
    }

    fn palette_buttons(hints: &Hints<'_>) -> Buttons {
        let physical = |id| hints.primary(id).map(|key| format!(" {key}"));
        Buttons {
            center: center::captions(hints),
            run: physical(RUN.id),
            diagnose: physical(DIAGNOSE.id),
            close: physical(CLOSE.id),
            details: physical(DETAILS.id),
            previous: hints.primary_for(MOVE.id, &json!({"rows":-1})),
            next: hints.primary_for(MOVE.id, &json!({"rows":1})),
        }
    }

    fn palette_pointer_enabled(&self) -> bool {
        matches!(
            self.shortcut_modal(),
            Some("palette" | "keymap" | "key_inspector")
        ) && !self.has_active_composition()
    }

    fn check_palette_move(&self, req: &Invocation, args: &Move) -> CommandResult<()> {
        has_palette(self)?;
        let Some(pointer) = args.pointer else {
            return Ok(());
        };
        if args.page
            || !self.palette_pointer_enabled()
            || !req.call.chain().eq([&Origin::User(Source::Pointer)])
        {
            return Err(Failure::unavailable("inactive_focus"));
        }
        let valid = match pointer {
            PointerMove::Wheel => args.rows != 0,
            PointerMove::Select => {
                self.palette
                    .as_ref()
                    .zip(self.palette_area())
                    .is_some_and(|(p, area)| {
                        usize::try_from(args.rows).is_ok_and(|row| p.can_select(area, row))
                    })
            }
        };
        valid
            .then_some(())
            .ok_or_else(|| Failure::unavailable("palette_selection"))
    }

    pub(super) fn wheel_palette(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.palette_pointer_enabled() {
            return;
        }
        let delta = f32::from(event.delta.pixel_delta(px(self.metrics.lh)).y);
        let palette = self.palette.as_mut().unwrap();
        let rows = palette.take_wheel_rows(-delta / self.metrics.lh);
        if rows != 0 {
            self.run_user_command(
                MOVE.id,
                json!({"rows":rows,"pointer":"wheel"}),
                Call::user(Source::Pointer),
                window,
                cx,
            );
        }
    }

    fn palette_press_action<T>(
        &mut self,
        press: Option<Press<T>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<T> {
        let (row, action) = match press? {
            Press::Button(action) => return Some(action),
            Press::Row(row, action) => (row, action),
        };
        let result = self.invoke_command(
            MOVE,
            Move {
                rows: row as i64,
                page: false,
                pointer: Some(PointerMove::Select),
            },
            Call::user(Source::Pointer),
            window,
            cx,
        );
        if let Err(error) = result.into_ready().expect("synchronous row selection") {
            if let Some(label) = i18n::lookup(&error.code) {
                self.show_notice(MessageLevel::Warning, label.into(), window, cx);
            }
            return None;
        }
        action
    }

    /// Stop a pointer event if committing the search moved another result under it.
    pub(super) fn flush_palette_hit(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.palette.is_none()
            || event.button != MouseButton::Left
            || !self.palette_pointer_enabled()
        {
            return false;
        }
        if self
            .palette
            .as_mut()
            .is_some_and(|p| p.follows_rejected_click(event.click_count))
        {
            return true;
        }
        if self.pending_text_opening().is_none() {
            return false;
        }
        let hit = |ws: &Self| {
            ws.palette
                .as_ref()?
                .search_hit(ws.palette_area()?, event.position, ws.metrics)
        };
        let Some(row) = hit(self) else {
            return false;
        };
        self.flush_pending_text(window, cx);
        let replaced = hit(self) != Some(row);
        if replaced
            && event.click_count == 1
            && let Some(palette) = self.palette.as_mut()
        {
            palette.reject_first_click();
        }
        replaced
    }

    pub(super) fn press_palette(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(area) = self.palette_area() else {
            return;
        };
        if event.button != MouseButton::Left || event.click_count > 2 {
            return;
        }
        if self.flush_palette_hit(event, window, cx) {
            return;
        }
        if self.is_keymap_center() {
            self.press_center(event, area, window, cx);
            return;
        }
        let buttons = Self::palette_buttons(&self.command_hints());
        let (x, y) = self.metrics.cell(event.position);
        let press = if !area.contains(x, y) {
            Some(Press::Button(Action::Close))
        } else {
            let origin = area.pixels(self.metrics).origin;
            let x = f32::from(event.position.x - origin.x) / self.metrics.cw;
            let y = f32::from(event.position.y - origin.y) / self.metrics.lh;
            self.palette.as_mut().and_then(|p| {
                p.press(
                    area,
                    (x, y),
                    event.click_count == 2,
                    &buttons,
                    &self.spacing,
                )
            })
        };
        if let Some(action) = self.palette_press_action(press, window, cx) {
            let command = match action {
                Action::Run => RUN.id,
                Action::Close => CLOSE.id,
                Action::Diagnose => DIAGNOSE.id,
                Action::Details => DETAILS.id,
            };
            let source = self.palette_source(command, Source::Pointer);
            self.run_user_command(command, json!({}), Call::user(source), window, cx);
        } else {
            self.sync(window, cx);
        }
    }

    pub(super) fn refresh_palette_commands(&mut self, cx: &mut Context<Self>) {
        if self.palette.as_ref().is_some_and(|palette| {
            matches!(
                palette.kind(),
                Kind::Commands | Kind::Details | Kind::Bindings
            )
        }) {
            self.refresh_palette_keymap(cx);
        }
    }

    pub(super) fn refresh_palette_keymap(&mut self, cx: &mut Context<Self>) {
        let Some(mut palette) = self.palette.take() else {
            return;
        };
        let details = palette.kind() == Kind::Details;
        if palette.kind() != Kind::Bindings {
            while palette.back() {}
        }
        match palette.kind() {
            Kind::Commands => {
                if palette.replace_rows(self.palette_rows()) && details {
                    palette = self.show_key_details(palette);
                }
                self.palette = Some(palette);
            }
            // A background reload must never let an inspected stroke reach the editor.
            // Drop the partial sequence and its timer, or keep the finished report.
            Kind::Capture => self.arm_diagnosis(),
            Kind::Report => self.palette = Some(palette),
            Kind::Bindings => {
                self.update_center(&mut palette);
                self.palette = Some(palette);
            }
            Kind::Details => return,
        }
        self.refresh_palette(cx);
    }

    pub(super) fn refresh_palette(&self, cx: &mut Context<Self>) {
        if let Some((palette, area)) = self.palette.as_ref().zip(self.palette_area()) {
            let (frame, body) = palette.frames(
                area,
                &Self::palette_buttons(&self.command_hints()),
                &self.spacing,
            );
            self.palette_body
                .update(cx, |panel, cx| panel.set(body, cx));
            self.popup_panel
                .update(cx, |panel, cx| panel.set(frame, cx));
        }
    }

    pub(super) fn advance_palette(
        &mut self,
        input: ScrollInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let before = self.palette.as_ref().map(Palette::navigation_target);
        let now = self.scroll_epoch.elapsed().as_secs_f64();
        let area = self.palette_area();
        let changed = self
            .palette
            .as_mut()
            .zip(area)
            .is_some_and(|(p, area)| p.fit_transfer_details(area, &self.spacing));
        let area = if changed { self.palette_area() } else { area };
        let repaint = self
            .palette
            .as_mut()
            .zip(area)
            .is_some_and(|(p, area)| p.track(input, area, now))
            || changed;
        if before != self.palette.as_ref().map(Palette::navigation_target)
            && self.keymap.resolver.prefix().is_some()
            && self.palette_pointer_enabled()
        {
            if self.pending_text_opening().is_some() {
                self.flush_pending_text(window, cx);
            } else {
                self.cancel_registered_prefix(cx);
            }
        }
        repaint
    }

    /// Even a user rule explicitly targeting the inspector cannot turn a diagnostic
    /// report into an ordinary command surface. Only browsing and leaving are active.
    pub(super) fn inspector_allows(&self, id: &str) -> bool {
        !self
            .palette
            .as_ref()
            .is_some_and(|p| matches!(p.kind(), Kind::Capture | Kind::Report))
            || [RUN.id, MOVE.id, CLOSE.id, DIAGNOSE.id].contains(&id)
    }

    pub(super) fn palette_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.record_center_stroke(event, window, cx) {
            return true;
        }
        if self.diagnosis.is_some() {
            self.inspect_stroke(event, window, cx);
            return true;
        }
        if self.has_active_composition() || event.prefer_character_input {
            return false;
        }
        // Search fields can own explicit printable prefixes. Leave recording,
        // diagnosis and native composition with their dedicated input paths.
        if self.pending_text_opening().is_some() {
            self.sync_registered_prefix(window, cx);
            if self.sequence_control_key(event, window, cx) {
                return true;
            }
        }
        if self.dispatch_registered_key(event, window, cx) || !self.accepts_native_text() {
            return true;
        }
        let mods = event.keystroke.modifiers;
        mods.control || mods.platform || mods.alt
    }
}
