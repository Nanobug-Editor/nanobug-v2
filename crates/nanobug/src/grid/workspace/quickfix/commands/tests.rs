//! Real result splits keep the source identity when local bindings and editing mode change.
use super::*;
use crate::grid::workspace::{
    keymap,
    layout::Focus,
    native_test,
    quickfix::{
        ResultList,
        model::{Entry, List},
    },
};
use anyhow::{Result, ensure};
use gpui::{EntityInputHandler, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent};
use nanobug::{plugins::session::Options, shortcuts::bindings::Keymap, vim::QuickfixCommand};
use nanobug_plugin_sdk::DiagnosticSeverity;
use serde_json::json;
use std::fs;

#[test]
#[ignore = "uses a native offscreen Windows workspace"]
fn native_results_open_close_rebind_and_double_click_keep_the_original_pane() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    fs::create_dir(&root)?;
    fs::write(root.join("README.md"), "ab\ncd")?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async(
        root,
        options,
        |ws| ws.projects.active_mut().focus_pane(Focus::Editor),
        async move |handle, app| {
            native_test::prepare_project_layout(handle, app).await?;
            handle.update(app, |ws, window, cx| -> Result<()> {
                let key = |ws: &mut Workspace,
                           name: &'static str,
                           window: &mut Window,
                           cx: &mut Context<Workspace>|
                 -> Result<()> {
                    ws.key_down(
                        &KeyDownEvent {
                            keystroke: Keystroke::parse(name)?,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    Ok(())
                };
                let project = ws.projects.active_mut();
                let pane = project.active_editor_id();
                let doc = &project.editor.vim().doc;
                let opening = doc.opening;
                let entries = [0, 3]
                    .into_iter()
                    .enumerate()
                    .map(|(line, offset)| Entry {
                        buffer: doc.buffer_number(),
                        path: doc.path.clone(),
                        revision: doc.revision,
                        offset,
                        line,
                        column: 0,
                        severity: DiagnosticSeverity::Warning,
                        message: format!("结果 {line}"),
                        source: "fixture".into(),
                    })
                    .collect();
                project
                    .result_lists
                    .history(ResultList::Quickfix)
                    .push(List {
                        entries,
                        ..Default::default()
                    });
                ws.execute_command(
                    "keymap.edit",
                    json!({"scope":"session","bindings":[
                        {"keys":"<Leader> x q","unbind":true},
                        {"keys":"<Leader> s q","unbind":true},
                        {"keys":"F6","command":"results.toggle","args":{"list":"quickfix"}},
                        {"keys":"F7","command":"results.search","args":{"list":"quickfix"}}
                    ]}),
                    Call::user(Source::Menu),
                    window,
                    cx,
                )
                .into_ready()
                .unwrap()?;
                for name in ["space", "x", "q", "space", "s", "q"] {
                    key(ws, name, window, cx)?;
                }
                ensure!(
                    ws.projects.active().active_editor_id() == pane
                        && ws.projects.active().split_count() == 1
                );
                ensure!(!ws.accepts_native_text());
                key(ws, "f6", window, cx)?;
                ensure!(ws.shortcut_context().results && !ws.accepts_native_text());
                key(ws, "f6", window, cx)?;
                ensure!(ws.projects.active().split_count() == 1);
                key(ws, "f7", window, cx)?;
                ensure!(ws.shortcut_context().results && ws.accepts_native_text());
                key(ws, "escape", window, cx)?;
                key(ws, "q", window, cx)?;
                ensure!(ws.projects.active().active_editor_id() == pane);
                for enabled in [true, false] {
                    ws.execute_command(
                        "keymap.set_vim",
                        json!({"scope":"project", "enabled":enabled}),
                        Call::user(Source::Menu),
                        window,
                        cx,
                    )
                    .into_ready()
                    .unwrap()?;
                    ws.quickfix_command(false, QuickfixCommand::Open(None), window, cx);
                    let mut bindings = keymap::defaults();
                    bindings.extend([
                        Binding::unbind(Layer::User, "Enter")?,
                        Binding::unbind(Layer::User, "q")?,
                        Binding::new(Layer::User, "F8", "results.open")?,
                        Binding::new(Layer::User, "F9", "results.close")?,
                    ]);
                    ws.replace_keymap(Keymap::new(bindings), cx);
                    for name in ["j", "enter", "q"] {
                        key(ws, name, window, cx)?;
                        ensure!(
                            ws.shortcut_context().results && !ws.accepts_native_text(),
                            "{enabled} {name}"
                        );
                    }
                    key(ws, "f8", window, cx)?;
                    let project = ws.projects.active();
                    ensure!(
                        project.active_editor_id() == pane
                            && project.editor.vim().doc.opening == opening
                    );
                    ensure!(project.editor.vim().doc.cursor == 3);
                    ws.quickfix_command(false, QuickfixCommand::Open(None), window, cx);
                    key(ws, "f9", window, cx)?;
                    ensure!(ws.projects.active().split_count() == 1);
                    ws.replace_keymap(Keymap::new(keymap::defaults()), cx);
                    ws.quickfix_command(false, QuickfixCommand::Open(None), window, cx);
                    let area = ws
                        .projects
                        .active()
                        .editor
                        .text_area(ws.active_editor_area());
                    ws.mouse_down(
                        &MouseDownEvent {
                            button: MouseButton::Left,
                            position: ws.metrics.at(area.x as f32 + 1.5, area.y as f32 + 0.5),
                            click_count: 2,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    let project = ws.projects.active();
                    ensure!(
                        project.active_editor_id() == pane && project.editor.vim().doc.cursor == 0
                    );
                    ws.quickfix_command(false, QuickfixCommand::Open(None), window, cx);
                    key(ws, "/", window, cx)?;
                    ensure!(ws.accepts_native_text());
                    ws.replace_text_in_range(None, "结果 1", window, cx);
                    key(ws, "enter", window, cx)?;
                    ensure!(!ws.accepts_native_text() && ws.shortcut_context().results);
                    key(ws, "enter", window, cx)?;
                    ensure!(ws.projects.active().active_editor_id() == pane);
                    ensure!(ws.projects.active().editor.vim().doc.cursor == 3);
                    ws.quickfix_command(false, QuickfixCommand::Open(None), window, cx);
                    key(ws, "q", window, cx)?;
                    ensure!(ws.projects.active().split_count() == 1);
                }
                Ok(())
            })?
        },
    )
}
