//! Actual native input publishes visible projections without transferring the whole document.
use super::super::{layout::Focus, native_test};
use anyhow::{Result, ensure};
use gpui::{AppContext, EntityInputHandler, KeyDownEvent, Keystroke};
use nanobug::plugins::session::{DocumentSyntax, Options};
use std::{
    fs,
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires Windows DirectWrite and DirectX"]
fn native_large_editor_versions_follow_input_undo_and_save() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("workspace");
    fs::create_dir(&project)?;
    let path = project.join("large.rs");
    // A supplied stress sample is copied into this test's private workspace;
    // the original corpus is never edited by native input or save assertions.
    let source = match std::env::var_os("NANOBUG_EDITOR_STRESS_SOURCE") {
        Some(path) => fs::read_to_string(path)?,
        None => "fn 中文🙂() {}\n".repeat(50_000),
    };
    fs::write(&path, &source)?;
    let options = Options::take(
        &mut vec![
            "--no-plugins".into(),
            "--plugin-profile".into(),
            temp.path().join("profile").into_os_string(),
        ],
        temp.path(),
    )?;
    native_test::run_async_visible(
        project,
        options,
        |_| {},
        async move |handle, app| {
            let _keep = temp;
            app.update(|app| {
                handle.update(app, |ws, window, cx| {
                    let started = Instant::now();
                    ws.open(path.clone(), window, cx);
                    ws.projects.active_mut().focus_pane(Focus::Editor);
                    ws.sync(window, cx);
                    eprintln!(
                        "LARGE_EDITOR_OPEN bytes={} elapsed_ms={}",
                        ws.projects.active().editor.vim().doc.text.len(),
                        started.elapsed().as_secs_f64() * 1000.
                    );
                })
            })?;
            let mut samples = Vec::new();
            for iteration in 0..20 {
                let before =
                    app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
                let elapsed = app.update(|app| {
                    handle.update(app, |ws, window, cx| -> Result<_> {
                        let editor = &mut ws.projects.active_mut().editor;
                        let doc = &editor.vim().doc;
                        let stale = Arc::new(DocumentSyntax {
                            grammar: None,
                            path: path.clone(),
                            version: (doc.opening, doc.revision),
                            highlights: vec![],
                        });
                        let started = Instant::now();
                        ws.key_down(
                            &KeyDownEvent {
                                keystroke: Keystroke::parse("i")?,
                                is_held: false,
                                prefer_character_input: false,
                            },
                            window,
                            cx,
                        );
                        ws.replace_text_in_range(None, "变化", window, cx);
                        ws.key_down(
                            &KeyDownEvent {
                                keystroke: Keystroke::parse("escape")?,
                                is_held: false,
                                prefer_character_input: false,
                            },
                            window,
                            cx,
                        );
                        let elapsed = started.elapsed().as_secs_f64() * 1000.;
                        ensure!(
                            !ws.projects
                                .active_mut()
                                .editor
                                .set_preview_syntax(Some(stale))
                        );
                        Ok(elapsed)
                    })
                })??;
                samples.push(elapsed);
                app.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
                let after =
                    app.update_window(handle.into(), |_, window, _| window.render_to_image())??;
                ensure!(
                    before.as_raw() != after.as_raw(),
                    "input did not repaint while idle"
                );
                app.update(|app| {
                    handle.update(app, |ws, window, cx| -> Result<()> {
                        let stamp = ws
                            .editor_panels
                            .text
                            .read(cx)
                            .presented_document()
                            .ok_or_else(|| anyhow::anyhow!("unpainted editor"))?;
                        let doc = &ws.projects.active().editor.vim().doc;
                        ensure!((stamp.opening, stamp.revision) == (doc.opening, doc.revision));
                        ensure!(doc.text.starts_with("变化")); eprintln!("undo iteration={iteration}, focus={:?}, revision={}, prefix={:?}, modal={} await={}", ws.projects.active().focus, doc.revision, ws.keymap.resolver.prefix(), ws.modal_open(), ws.projects.active().editor.vim().awaiting_key());
                        ws.key_down(
                            &KeyDownEvent {
                                keystroke: Keystroke::parse("u")?,
                                is_held: false,
                                prefer_character_input: false,
                            },
                            window,
                            cx,
                        );
                        ensure!(ws.projects.active().editor.vim().doc.text == source, "undo mismatch: mode={:?}, bytes={}, expected={}, prefix={:?}", ws.projects.active().editor.vim().mode, ws.projects.active().editor.vim().doc.text.len(), source.len(), ws.projects.active().editor.vim().doc.text.chars().take(36).collect::<String>());
                        Ok(())
                    })
                })??;
            }
            app.update(|app| {
                handle.update(app, |ws, _, _| {
                    ws.projects.active_mut().editor.edit(|vim, _| {
                        vim.doc.save(None).unwrap();
                        nanobug::vim::Action::None
                    })
                })
            })?;
            ensure!(fs::read_to_string(path)? == source);
            samples.sort_by(f64::total_cmp);
            eprintln!(
                "LARGE_EDITOR_INPUT_BATCH p95_ms={} p99_ms={} (three local actions, not pixel latency)",
                samples[18], samples[19]
            );
            Ok(())
        },
    )
}
