//! The editor samples the viewport. The command uses validated byte coordinates,
//! independent of the current animation frame and the input device.
use super::super::command_bus::HostRegistry;
use super::Workspace;
use crate::grid::{render::Rect, windows::editor::PointerHit};
use gpui::{Context, Pixels, Point, Window};
use nanobug::commands::{
    Call, CommandResult, Definition, Execution, Failure, FocusTarget, Invocation, Parameter, Risk,
    Source, Status, TargetKind, Type, declare_commands,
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

fn definition(title: &'static str) -> Definition {
    Definition::new(title, TargetKind::Focused)
        .permission("edit.navigate")
        .risk(Risk::Low)
}

fn active(ws: &Workspace, request: &Invocation) -> CommandResult<()> {
    (request.target.focus == Some(FocusTarget::Editor) && ws.current_file(&request.target))
        .then_some(())
        .ok_or_else(|| Failure::unavailable("inactive_focus"))
}

declare_commands! {
    pub(in crate::grid::workspace) fn register_commands(registry:&mut HostRegistry) {
        const SELECT: Command<Range, ()> = "edit.select_range" {
            definition: definition("commands.select_range")
                .parameter(Parameter::new("cursor",Type::Unsigned))
                .parameter(Parameter::new("anchor",Type::Unsigned).optional()),
            available: |ws, request, args| {
                active(ws,request)?;
                let text=&ws.projects.active().editor.vim().doc.text;
                if !text.is_char_boundary(args.cursor) || args.anchor.is_some_and(|n|!text.is_char_boundary(n)) {
                    return Err(Failure::failed("invalid_position"));
                }
                Ok(())
            },
            handler: |ws, _, _, args| {
                ws.projects.active_mut().editor.select_bytes(args.anchor,args.cursor);
                Execution::success(())
            },
        }
        const OPEN: Command<Fold, ()> = "edit.open_fold" {
            definition: definition("commands.open_fold").parameter(Parameter::new("line",Type::Unsigned)),
            available: |ws,request,args| {
                active(ws,request)?;
                if args.line==0 || args.line>ws.projects.active().editor.vim().doc.starts.len() {
                    return Err(Failure::failed("invalid_position"));
                }
                Ok(())
            },
            handler: |ws, _, _, args| {
                if ws.projects.active_mut().editor.open_header(args.line-1) {
                    Execution::success(())
                } else { Execution::failure(Failure::unavailable("fold_unavailable")) }
            },
        }
    }
}

impl Workspace {
    pub(super) fn press_source(
        &mut self,
        position: Point<Pixels>,
        area: Rect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hit = self.projects.active_mut().editor.press_target(
            position,
            area,
            self.metrics,
            &self.spacing,
        );
        let call = Call::user(Source::Pointer);
        match hit {
            Some(PointerHit::Fold(row)) => {
                self.invoke_command(OPEN, Fold { line: row + 1 }, call, window, cx);
            }
            Some(PointerHit::Caret(cursor)) => {
                let result = self.invoke_command(
                    SELECT,
                    Range {
                        cursor,
                        anchor: None,
                    },
                    call,
                    window,
                    cx,
                );
                if result.status() == Status::Success {
                    self.projects.active_mut().editor.arm_selection(position);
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
        self.invoke_command(
            SELECT,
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
