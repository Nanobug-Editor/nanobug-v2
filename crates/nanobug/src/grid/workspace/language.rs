//! Modal language selection on the shared lower-right popup surface.

use super::Workspace;
use crate::{
    grid::render::{Frame, LabelStyle, Metrics, Rect},
    ui::{
        components::{
            grid_button_row::{ButtonAlign, ButtonSlot, GridButtonRow},
            grid_shortcut::GridShortcut,
        },
        theme::{ACCENT, SELECTION, TEXT},
    },
};
use gpui::{Bounds, Context, Pixels, Point, Window, px};
use nanobug::{
    animation::scroll::ScrollInput,
    commands::{
        Call, CommandResult, Definition, Execution, Failure, History, NoArgs, OriginKind,
        Parameter, Repeat, Risk, Source, TargetKind, Type,
    },
    i18n::{self, Locale},
    shortcuts::bindings::{Binding, Layer},
};

/// Supported choices in display order, with labels written in their own languages.
const LANGUAGES: [(Locale, &str); 2] = [
    (Locale::English, "language.english"),
    (Locale::SimplifiedChinese, "language.chinese"),
];
/// Width of the picker in grid columns.
const PICKER_COLUMNS: usize = 28;
/// Total vertical padding in grid rows, split evenly above and below the choices.
const LIST_SPACER_ROWS: usize = 1;
/// Footer row after the title, choices and both halves of the padding.
const PICKER_FOOTER_ROW: usize = 1 + LANGUAGES.len() + LIST_SPACER_ROWS;
/// Total height through the footer and bottom border.
const PICKER_ROWS: usize = PICKER_FOOTER_ROW + 2;

/// Position the choice rows inside `area` with half the padding above them, using `metrics`.
pub(super) fn language_list_bounds(area: Rect, metrics: Metrics) -> Bounds<Pixels> {
    let mut bounds = area.pixels(metrics);
    bounds.origin.y += px((1. + LIST_SPACER_ROWS as f32 / 2.) * metrics.lh);
    bounds.size.height = px(LANGUAGES.len() as f32 * metrics.lh);
    bounds
}

#[derive(serde::Deserialize)]
struct Selection {
    locale: Option<String>,
}

pub(super) fn register_commands(
    registry: &mut super::command_bus::HostRegistry,
) -> CommandResult<()> {
    let unavailable = || Failure::unavailable("language_unavailable");
    registry.register_named::<NoArgs, ()>(
        "ui.language",
        Definition::new("leader.change_language", TargetKind::Global)
            .permission("ui.language")
            .risk(Risk::Low),
        move |ws, _, _| {
            matches!(ws.shortcut_modal(), None | Some("picker"))
                .then_some(())
                .ok_or_else(unavailable)
        },
        |ws, ui, _, _| {
            ws.open_language_picker(ui.window, ui.cx);
            Execution::success(())
        },
    )?;
    registry.register_named::<NoArgs, ()>(
        "ui.cancel_locale",
        Definition::new("locale_commands.cancel", TargetKind::Global)
            .permission("ui.language")
            .risk(Risk::Low),
        move |ws, _, _| {
            (ws.shortcut_modal() == Some("language"))
                .then_some(())
                .ok_or_else(unavailable)
        },
        |ws, ui, _, _| Execution::ready(ws.finish_language_picker(None, ui.window, ui.cx)),
    )?;
    for (id, name, apply) in [
        ("ui.select_locale", "locale_commands.select", false),
        ("ui.set_locale", "locale_commands.apply", true),
    ] {
        let argument = Parameter::new("locale", Type::choices(["en", "zh-CN"]));
        let definition = Definition::new(name, TargetKind::Global)
            .risk(if apply { Risk::Medium } else { Risk::Low })
            .permission(id)
            .sources([OriginKind::User]);
        registry.register_named::<Selection, ()>(
            id,
            if apply {
                definition
                    .parameter(argument.optional())
                    .history(History::Irreversible)
            } else {
                definition.parameter(argument).repeat(Repeat::Allowed)
            },
            move |ws, _, args| {
                (ws.shortcut_modal() == Some("language")
                    || apply && args.locale.is_some() && ws.shortcut_modal().is_none())
                .then_some(())
                .ok_or_else(unavailable)
            },
            move |ws, ui, _, args| {
                let selected = args
                    .locale
                    .as_deref()
                    .and_then(ex_locale)
                    .or(ws.language_selection);
                if apply {
                    return Execution::ready(ws.finish_language_picker(selected, ui.window, ui.cx));
                }
                ws.language_selection = selected;
                ws.refresh_language_picker(ui.cx);
                ws.update_cursor(ui.window, ui.cx);
                ui.cx.notify();
                Execution::success(())
            },
        )?;
    }
    Ok(())
}

pub(super) fn default_bindings(keys: &mut Vec<Binding>) {
    super::keyboard::leader_bindings(keys, "L", "ui.language", true);
    for (key, id) in [("Enter", "ui.set_locale"), ("Escape", "ui.cancel_locale")] {
        keys.push(
            Binding::new(Layer::Profile, key, id)
                .unwrap()
                .modal("language"),
        );
    }
    for (key, locale) in [("j", "zh-CN"), ("Down", "zh-CN"), ("k", "en"), ("Up", "en")] {
        keys.push(
            Binding::new(Layer::Profile, key, "ui.select_locale")
                .unwrap()
                .modal("language")
                .args(serde_json::json!({"locale":locale})),
        );
    }
}

impl Workspace {
    fn locale_buttons(&self, width: usize) -> Vec<ButtonSlot<bool>> {
        let hints = self.command_hints();
        GridButtonRow::new(
            [
                (true, "language.apply", "ui.set_locale"),
                (false, "language.close", "ui.cancel_locale"),
            ]
            .map(|(ok, label, id)| {
                (
                    ok,
                    GridShortcut::assigned(i18n::text(label), hints.primary(id)).button(),
                )
            }),
        )
        .slots(
            1..width.saturating_sub(1),
            ButtonAlign::Center,
            1,
            &self.spacing,
        )
    }

    pub(super) fn request_locale(
        &mut self,
        locale: Option<Locale>,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, args) = match locale {
            Some(locale) => ("ui.set_locale", serde_json::json!({"locale":locale.tag()})),
            None => ("ui.cancel_locale", serde_json::json!({})),
        };
        let call = self.playback_call(id).unwrap_or_else(|| Call::user(source));
        self.run_user_command(id, args, call, window, cx);
    }

    /// Query or set Nanobug's interface locale through the same preference as the picker.
    pub(super) fn ex_language(
        &mut self,
        arguments: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (first, remainder) = arguments
            .split_once(char::is_whitespace)
            .unwrap_or((arguments, ""));
        let messages = first.len() >= 3 && "messages".starts_with(first);
        if ["ctype", "time", "collate"]
            .iter()
            .any(|name| first.len() >= 3 && name.starts_with(first))
        {
            self.set_status(i18n::text("language.os_locale_unsupported").into());
            self.set_vim_result(Execution::failure(Failure::failed("unsupported_locale")));
            return;
        }
        let name = if messages {
            remainder.trim()
        } else {
            arguments.trim()
        };
        if name.is_empty() {
            let locale = i18n::locale().tag();
            self.show_ex_setting(i18n::format("language.current", &[("locale", &locale)]));
        } else if let Some(locale) = ex_locale(name) {
            self.vim_destination(
                "ui.set_locale",
                serde_json::json!({"locale": locale.tag()}),
                window,
                cx,
            );
        } else {
            self.set_status(i18n::format("language.unsupported", &[("locale", &name)]));
            self.set_vim_result(Execution::failure(Failure::failed("unsupported_locale")));
        }
    }

    /// Open the picker in `window` with the active language highlighted, then repaint through `cx`.
    pub(super) fn open_language_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.language_selection = Some(i18n::locale());
        self.hovered_controls = None;
        self.pane_resize = None;
        if let Some(project) = self.projects.active_project_mut() {
            project.editor.stop_drag();
            if let Some(manager) = &mut project.manager {
                manager.clear_click();
            }
        }
        self.repaint([ScrollInput::Advance; 3], window, cx);
    }

    /// Return the picker's grid rectangle while it owns input.
    pub(super) fn language_picker_area(&self) -> Option<Rect> {
        self.language_selection
            .map(|_| self.corner_dialog(PICKER_COLUMNS, PICKER_ROWS))
    }

    /// Return the selected choice's row-start caret in workspace grid coordinates.
    pub(super) fn language_caret(&self) -> Option<(f32, f32)> {
        let area = self.language_picker_area()?;
        let row = LANGUAGES
            .iter()
            .position(|&(locale, _)| self.language_selection == Some(locale))?;
        let list = language_list_bounds(area, self.metrics);
        let top = f32::from(list.origin.y - self.metrics.origin.y) / self.metrics.lh;
        Some(((area.x + 1) as f32, top + row as f32))
    }

    /// Retain the picker border and footer separately from the vertically inset choices through `cx`.
    pub(super) fn refresh_language_picker(&self, cx: &mut Context<Self>) {
        let (Some(selected), Some(area)) = (self.language_selection, self.language_picker_area())
        else {
            return;
        };
        let current = i18n::locale();
        let spacing = &self.spacing;
        let mut frame = Frame::titled(area, i18n::text("language.title"), spacing);
        for button in self.locale_buttons(area.w) {
            frame.button(PICKER_FOOTER_ROW, &button, ACCENT, spacing);
        }
        self.popup_panel
            .update(cx, |panel, cx| panel.set(frame, cx));

        let mut choices = Frame::new(area.w, LANGUAGES.len());
        for (row, (locale, key)) in LANGUAGES.into_iter().enumerate() {
            let color = if locale == selected {
                choices.tint(row, 1, area.w.saturating_sub(1), SELECTION);
                ACCENT
            } else {
                TEXT
            };
            choices.label(
                row,
                3..area.w.saturating_sub(4),
                i18n::text(key),
                color,
                spacing,
            );
            if locale == current {
                choices.styled_label(
                    row,
                    area.w.saturating_sub(3)..area.w.saturating_sub(1),
                    "✓",
                    ACCENT,
                    spacing,
                    LabelStyle::Symbol,
                );
            }
        }
        self.language_list
            .update(cx, |panel, cx| panel.set(choices, cx));
    }

    /// Handle a left press at window-local `position`, returning whether the picker consumed it.
    /// Activate a clicked option or footer control, or dismiss on an outside click in `window` through `cx`.
    pub(super) fn press_language_picker(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(area) = self.language_picker_area() else {
            return false;
        };
        let (x, y) = self.metrics.cell(position);
        if !area.contains(x, y) {
            self.request_locale(None, Source::Pointer, window, cx);
            return true;
        }
        let row = y - area.y;
        let column = x - area.x;
        if row == PICKER_FOOTER_ROW {
            if let Some(apply) = GridButtonRow::hit(&self.locale_buttons(area.w), column) {
                self.request_locale(
                    self.language_selection.filter(|_| apply),
                    Source::Pointer,
                    window,
                    cx,
                );
            }
        } else if column > 0 && column < area.w - 1 {
            let list = language_list_bounds(area, self.metrics);
            if list.contains(&position) {
                let index = (f32::from(position.y - list.origin.y) / self.metrics.lh) as usize;
                if let Some(&(locale, _)) = LANGUAGES.get(index) {
                    self.request_locale(Some(locale), Source::Pointer, window, cx);
                }
            }
        }
        true
    }

    /// Apply and save a confirmed `choice`, then repaint `window` through `cx` with pane input restored.
    fn finish_language_picker(
        &mut self,
        choice: Option<Locale>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CommandResult<()> {
        self.language_selection = None;
        if let Some(locale) = choice {
            let result = self.appearance_settings_path.as_deref().map_or_else(
                || i18n::save_locale(locale),
                |path| i18n::save_locale_to(path, locale),
            );
            if let Err(error) = result {
                self.warn_file_change(
                    i18n::format(
                        "language.save_failed",
                        &[("error", &format_args!("{error:#}"))],
                    ),
                    window,
                    cx,
                );
                self.repaint([ScrollInput::Advance; 3], window, cx);
                return Err(Failure::failed("locale_write_failed"));
            }
            if i18n::set_locale(locale) {
                // Status feedback is already formatted in the previous language.
                if let Some(page) = self.projects.start_mut() {
                    page.status.clear();
                }
                for project in self.projects.iter_mut() {
                    project.status.clear();
                    project.editor.clear_messages();
                }
            }
        }
        self.repaint([ScrollInput::Advance; 3], window, cx);
        Ok(())
    }
}

/// Resolve bundled locales and their common native identifiers without changing process settings.
fn ex_locale(name: &str) -> Option<Locale> {
    let lower = name.to_ascii_lowercase();
    let tag = lower
        .strip_suffix(".utf-8")
        .or_else(|| lower.strip_suffix(".utf8"))
        .unwrap_or(&lower);
    Some(match tag {
        "c" | "posix" | "en" | "en-us" | "en_us" | "en-gb" | "en_gb" => Locale::English,
        "zh-cn" | "zh_cn" | "zh-hans" | "zh_hans" | "zh-hans-cn" => Locale::SimplifiedChinese,
        _ => return None,
    })
}
