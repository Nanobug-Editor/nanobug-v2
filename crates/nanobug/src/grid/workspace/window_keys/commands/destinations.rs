//! Open resolved Vim destinations without reparsing paths as Ex expressions.
use super::{
    Args, CommandResult, Definition, Execution, Failure, Focus, History, HostRegistry, Invocation,
    Parameter, Risk, SplitDocument, TargetKind, Type, Ui, Workspace, available, unavailable,
};
use nanobug::commands::GuardedValue;
use std::path::PathBuf;

const LISTING: &str = "workspace.open_listing";
const PREVIEW: &str = "preview.open_location";

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct Destination {
    path: Option<PathBuf>,
    row: usize,
    column: usize,
}

pub(super) fn register(registry: &mut HostRegistry) -> CommandResult<()> {
    for (id, title) in [
        (LISTING, "commands.open_listing"),
        ("workspace.open_location", "commands.open_location"),
        (PREVIEW, "commands.preview_location"),
    ] {
        let def = Definition::new(title, TargetKind::Document)
            .permission(if id == PREVIEW {
                "preview.open"
            } else {
                "workspace.split_horizontal"
            })
            .navigates()
            .risk(Risk::Medium)
            .history(History::Conditional("layout".into()));
        let def = if id == LISTING {
            def.parameter(
                Parameter::new("text", Type::String)
                    .sensitive("edit.vim")
                    .optional(),
            )
        } else {
            def.parameter(Parameter::new("path", Type::String).optional())
                .parameter(Parameter::new("row", Type::Unsigned).default_value(0))
                .parameter(Parameter::new("column", Type::Unsigned).default_value(0))
        };
        registry.register_named::<Destination, ()>(id, def, check, open)?;
    }
    Ok(())
}

fn check(ws: &Workspace, req: &Invocation, dest: &Destination) -> CommandResult<()> {
    available(ws, req, &Args::default())?;
    if !ws.current_file(&req.target) || ws.projects.active().focus != Focus::Editor {
        return Err(unavailable());
    }
    if dest.path.is_some() && !req.call.permits("file.open") {
        return Err(Failure::denied("permission_denied"));
    }
    Ok(())
}

impl Workspace {
    pub(in crate::grid::workspace) fn open_vim_listing(
        &mut self,
        list: String,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let args = if list.is_empty() {
            GuardedValue::public(serde_json::json!({}))
        } else {
            match GuardedValue::protected_text(list.into(), "edit.vim") {
                Ok(text) => GuardedValue::object([("text", text)]),
                Err(err) => {
                    self.set_vim_result(Execution::failure(err));
                    return;
                }
            }
        };
        let result = self.execute_guarded_command(
            LISTING,
            args,
            self.command_line_call(LISTING),
            window,
            cx,
        );
        self.follow_ex_command(result, window, cx);
    }
}

fn open(
    ws: &mut Workspace,
    ui: Ui<'_, '_, Workspace>,
    req: &Invocation,
    dest: Destination,
) -> Execution<()> {
    ws.layout_history.boundary();
    let before = ws.projects.active().layout_before();
    let count = ws.projects.active().editors().count();
    let opened = if req.id == PREVIEW {
        ws.open_include_preview(dest.path, dest.row, dest.column, ui.window, ui.cx)
    } else {
        let source = if req.id == LISTING {
            // The registry redacts protected operands in deserialized arguments.
            // Only expose the text to the receiving editor after permission checks.
            let text = match req.guarded_inputs() {
                Some(inputs) => match inputs.expose(&req.call, ws) {
                    Ok(value) => value["text"].as_str().expect("validated listing"),
                    Err(error) => return Execution::failure(error),
                },
                None => "",
            };
            SplitDocument::Editable(nanobug::document::Document::new(text))
        } else {
            SplitDocument::Include(dest.path, dest.row, dest.column)
        };
        ws.open_editor_split_at(true, req.id != LISTING, source, None, ui.window, ui.cx);
        ws.projects.active().editors().count() > count
    };
    if !opened {
        return Execution::failure(Failure::failed("split_failed"));
    }
    ws.record_layout(before, None);
    Execution::success(())
}
