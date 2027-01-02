//! The editor samples the viewport. The command uses validated byte coordinates,
//! independent of the current animation frame and the input device.
use super::super::command_bus::HostRegistry;
use super::{EditorWindow, Workspace};
use crate::grid::workspace::sleep::Source as Editor;
use crate::grid::{render::Rect, windows::editor::PointerHit};
use gpui::{Context, Pixels, Point, Window};
use nanobug::commands::{
    Call, Command, CommandResult, Definition, Execution, Failure, Origin, OriginKind, Parameter,
    Risk, Source, Status, Type,
};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Range {
    #[serde(skip_serializing_if = "Option::is_none")]
    anchor: Option<usize>,
    cursor: usize,
}

#[derive(Serialize, Deserialize)]
struct Fold {
    line: usize,
}

impl Editor {
    fn selection(self) -> Command<Range, ()> {
        Command::new(match self {
            Self::Editor => "edit.select_range",
            Self::Preview => "picker.select_range",
            Self::History => "command_history.select_range",
        })
    }

    fn fold(self) -> Command<Fold, ()> {
        Command::new(match self {
            Self::Editor => "edit.open_fold",
            Self::Preview => "picker.open_fold",
            Self::History => "command_history.open_fold",
        })
    }

    fn editor_mut(self, ws: &mut Workspace) -> &mut EditorWindow {
        match self {
            Self::Editor => &mut ws.projects.active_mut().editor,
            Self::Preview => ws
                .file_picker
                .as_mut()
                .unwrap()
                .focused_editor_mut()
                .unwrap(),
            Self::History => &mut ws.command_window.as_mut().unwrap().editor,
        }
    }
}

pub(in crate::grid::workspace) fn register_commands(
    registry: &mut HostRegistry,
) -> CommandResult<()> {
    for (owner, select, open) in [
        (
            Editor::Editor,
            "commands.select_range",
            "commands.open_fold",
        ),
        (
            Editor::Preview,
            "commands.preview_range",
            "commands.preview_fold",
        ),
        (
            Editor::History,
            "commands.history_range",
            "commands.history_fold",
        ),
    ] {
        let definition = |title| {
            let d = Definition::new(title, owner.target_kind())
                .permission("edit.navigate")
                .risk(Risk::Low);
            if owner == Editor::Editor {
                d
            } else {
                d.sources([OriginKind::User])
            }
        };
        registry.register(
            owner.selection(),
            definition(select)
                .parameter(Parameter::new("cursor", Type::Unsigned))
                .parameter(Parameter::new("anchor", Type::Unsigned).optional()),
            move |ws, request, args| {
                let text = &owner.checked_editor(ws, request)?.vim().doc.text;
                if !text.is_char_boundary(args.cursor)
                    || args.anchor.is_some_and(|n| !text.is_char_boundary(n))
                {
                    return Err(Failure::failed("invalid_position"));
                }
                Ok(())
            },
            move |ws, ui, request, args| {
                owner.editor_mut(ws).select_bytes(args.anchor, args.cursor);
                if !matches!(request.call.origin(), Origin::User(Source::Pointer)) {
                    ws.sync(ui.window, ui.cx);
                }
                Execution::success(())
            },
        )?;
        registry.register(
            owner.fold(),
            definition(open).parameter(Parameter::new("line", Type::Unsigned)),
            move |ws, request, args| {
                let doc = &owner.checked_editor(ws, request)?.vim().doc;
                if args.line == 0 || args.line > doc.starts.len() {
                    return Err(Failure::failed("invalid_position"));
                }
                Ok(())
            },
            move |ws, ui, request, args| {
                if !owner.editor_mut(ws).open_header(args.line - 1) {
                    return Execution::failure(Failure::unavailable("fold_unavailable"));
                }
                if !matches!(request.call.origin(), Origin::User(Source::Pointer)) {
                    ws.sync(ui.window, ui.cx);
                }
                Execution::success(())
            },
        )?;
    }
    Ok(())
}

impl Workspace {
    pub(in crate::grid::workspace) fn press_source(
        &mut self,
        position: Point<Pixels>,
        area: Rect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((owner, _)) = self.active_vim_input() else {
            return;
        };
        let metrics = self.metrics;
        let hit = match owner {
            Editor::Editor => self.projects.active_mut().editor.press_target(
                position,
                area,
                metrics,
                &self.spacing,
            ),
            Editor::History => self.command_window.as_mut().unwrap().editor.press_target(
                position,
                area,
                metrics,
                &self.spacing,
            ),
            Editor::Preview => self
                .file_picker
                .as_mut()
                .unwrap()
                .focused_editor_mut()
                .unwrap()
                .press_target(position, area, metrics, &self.spacing),
        };
        let call = Call::user(Source::Pointer);
        match hit {
            Some(PointerHit::Fold(row)) => {
                self.invoke_command(owner.fold(), Fold { line: row + 1 }, call, window, cx);
            }
            Some(PointerHit::Caret(cursor)) => {
                let result = self.invoke_command(
                    owner.selection(),
                    Range {
                        cursor,
                        anchor: None,
                    },
                    call,
                    window,
                    cx,
                );
                if result.status() == Status::Success {
                    owner.editor_mut(self).arm_selection(position);
                }
            }
            None => {}
        }
    }

    pub(super) fn extend_source(
        &mut self,
        anchor: usize,
        cursor: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((owner, _)) = self.active_vim_input() else {
            return;
        };
        self.invoke_command(
            owner.selection(),
            Range {
                cursor,
                anchor: Some(anchor),
            },
            Call::user(Source::Pointer),
            window,
            cx,
        );
    }
}
